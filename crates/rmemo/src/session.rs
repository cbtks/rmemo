//! セッション (session.json) の保存と復元、無名タブの自動保存。
//!
//! 元の版の `fileops.py` の `build_session` / `save_session_now` / `restore_session` と、`tab.py` の
//! `_autosave` の移植。形式は `memo_core::storage` が持つ (Python 版と互換)。
//!
//! # 復元の順
//!
//! ウィンドウの大きさ、折り返し、ズーム、フォント、プレビューの設定、外観、キーアサイン → session に
//! あるタブ (見つからないものは飛ばし、名前のあるファイルは message に出す。無名は
//! データの場所の `memo-*.txt` だけ) → session に無い `memo-*.txt` (更新時刻順) → タブが無ければ空のタブ
//! → 表示するタブ (`active` が欠けたら手前の復元済みのエントリ) → メッセージを `; ` でつないで表示。
//! 復元が終わるまでは session.json を書かない (空の状態で上書きしない)。
//!
//! # 自動保存
//!
//! 無名タブは、最後の変更から 1 秒後に保存先 (`memo-YYYYMMDD-HHMMSS.txt`) へ書く。ファイルは常に
//! LF、BOM なし、UTF-8 (タブの改行コードが CRLF でも)。`refresh` のたびに `Editor::autosave_poll` で
//! 変更を見つけ、期限に合わせて 1 つの timer を掛ける。

use std::path::{Path, PathBuf};
use std::time::Duration;

use chrono::{Datelike, Timelike};
use memo_core::editor::{AutosavePlan, Editor};
use memo_core::location::{DocPath, local_from_text};
use memo_core::osdep;
use memo_core::storage::{LocalTime, Session, TabEntry};
use memo_core::textio::{self, Newline, ReadError, TextEncoding, UTF8_ONLY};
use slint::{ComponentHandle, LogicalSize};

use crate::app::App;
use crate::fileops::{os_msg, resolve};
use crate::placement::EndState;

/// システムの時計のローカル時刻 (無名メモの名前に使う)。
pub fn local_time() -> LocalTime {
    let n = chrono::Local::now();
    LocalTime::new(
        n.year(),
        n.month(),
        n.day(),
        n.hour(),
        n.minute(),
        n.second(),
    )
}

/// `memo-*.txt` に合う名前か (Python の `fnmatch.fnmatchcase(name, "memo-*.txt")`)。
fn is_untitled_name(name: &str) -> bool {
    name.len() >= "memo-.txt".len() && name.starts_with("memo-") && name.ends_with(".txt")
}

/// 復元のとき、整数をタブの本文の範囲に収める。
fn clamp_cursor(ed: &Editor, cursor: usize) -> usize {
    cursor.min(ed.len())
}

impl App {
    // ---- 自動保存 ----

    /// 起動してからの経過 (ミリ秒)。自動保存の時刻の基準。
    pub(crate) fn now_ms(&self) -> u64 {
        self.epoch.elapsed().as_millis() as u64
    }

    /// 無名タブの保存先へ書く。失敗はエコーに出す (例外にしない)。
    pub(crate) fn run_autosave_plan(&mut self, idx: usize, plan: AutosavePlan) {
        if plan == AutosavePlan::Nothing {
            return;
        }
        if plan == AutosavePlan::CreateAndWrite {
            match self.storage.new_untitled_path(&local_time()) {
                Ok(p) => self.tabs[idx].ed.untitled_path = Some(p),
                Err(e) => {
                    let dir = self.storage.dir().display().to_string();
                    self.set_echo(format!("自動保存できません: {dir}: {}", os_msg(&e)));
                    return;
                }
            }
        }
        let ed = &self.tabs[idx].ed;
        let Some(path) = ed.untitled_path.clone() else {
            return;
        };
        // 無名タブのファイルは、タブの改行コードによらず LF、BOM なし、UTF-8
        if let Err(e) = textio::write_text(&path, ed.text(), Newline::Lf, false, TextEncoding::Utf8)
        {
            self.set_echo(format!(
                "自動保存できません: {}: {}",
                path.display(),
                os_msg(&e)
            ));
        }
    }

    /// 時刻 `now` (ミリ秒) に、全タブの自動保存を進める。変更を見つけたらその時刻から数え、
    /// 1 秒経ったタブを書く。
    pub(crate) fn autosave_poll_all(&mut self, now: u64) {
        for i in 0..self.tabs.len() {
            let plan = self.tabs[i].ed.autosave_poll(now);
            self.run_autosave_plan(i, plan);
        }
    }

    /// 次の期限に timer を掛け直す。待つタブが無ければ止める。
    pub(crate) fn arm_autosave_timer(&mut self, now: u64) {
        let deadline = self
            .tabs
            .iter()
            .filter_map(|t| t.ed.autosave_deadline())
            .min();
        if deadline == self.armed_deadline {
            return;
        }
        self.armed_deadline = deadline;
        let Some(d) = deadline else {
            self.autosave_timer.stop();
            return;
        };
        let link = self.link.clone();
        // 少し遅らせて、期限を過ぎてから呼ぶ
        let wait = Duration::from_millis(d.saturating_sub(now) + 5);
        self.autosave_timer
            .start(slint::TimerMode::SingleShot, wait, move || {
                link.post(Box::new(|a| {
                    a.armed_deadline = None;
                    let now = a.now_ms();
                    a.autosave_at(now);
                }));
            });
    }

    /// 時刻 `now` で自動保存を進めて、次の期限を掛ける (timer から)。失敗のエコーを画面に出す。
    pub(crate) fn autosave_at(&mut self, now: u64) {
        self.autosave_poll_all(now);
        self.arm_autosave_timer(now);
        if let Some(ui) = self.ui.upgrade() {
            self.update_status(&ui);
        }
    }

    // ---- セッションの保存 ----

    /// ウィンドウの大きさ (論理 px)。画面から取れなければ最後に分かっている大きさ。
    fn window_size(&self) -> (u32, u32) {
        if let Some(ui) = self.ui.upgrade() {
            let size = ui.window().size();
            let f = ui.window().scale_factor().max(0.1);
            let (w, h) = (
                (size.width as f32 / f).round() as u32,
                (size.height as f32 / f).round() as u32,
            );
            if w > 0 && h > 0 {
                return (w, h);
            }
        }
        self.last_size
    }

    /// いまの状態から session を作る。保存待ちの無名タブは先に書き出す。
    pub(crate) fn build_session(&mut self) -> Session {
        let mut entries: Vec<TabEntry> = Vec::new();
        let mut active = 0;
        for i in 0..self.tabs.len() {
            let ed = &self.tabs[i].ed;
            if ed.path.is_none() {
                if ed.has_pending_autosave() || (ed.untitled_path.is_none() && !ed.is_empty()) {
                    let plan = self.tabs[i].ed.flush_autosave();
                    self.run_autosave_plan(i, plan);
                }
                if self.tabs[i].ed.untitled_path.is_none() {
                    continue;
                }
            }
            let ed = &self.tabs[i].ed;
            if i == self.cur {
                active = entries.len();
            }
            entries.push(TabEntry {
                path: match (&ed.path, &ed.untitled_path) {
                    (Some(p), _) => p.to_string(),
                    (None, Some(p)) => p.to_string_lossy().into_owned(),
                    (None, None) => String::new(),
                },
                untitled: ed.path.is_none(),
                cursor: ed.session_cursor(),
            });
        }
        // 最大化、最小化、全画面のときは、大きさも位置も前の値を残す。位置が取れないとき (Wayland など) は、
        // 位置だけ前の値を残す (#16)
        let state = match self.ui.upgrade() {
            Some(ui) => (self.end_state)(ui.window()),
            None => EndState::Normal(None),
        };
        let ((width, height), window_position) = match state {
            EndState::Normal(position) => {
                self.last_size = self.window_size();
                if position.is_some() {
                    self.last_position = position;
                }
                (self.last_size, self.last_position.clone())
            }
            EndState::NotNormal => (self.last_size, self.last_position.clone()),
        };
        Session {
            remote_last: self.remote_last.clone(),
            tabs: entries,
            active,
            width,
            height,
            window_position,
            wrap: self.wrap,
            zoom: self.zoom,
            font: self.font.clone(),
            preview_html: self.preview_html,
            preview_line_numbers: self.preview_line_numbers,
            appearance: self.appearance,
            keyscheme: self.keymap.scheme(),
        }
    }

    /// session.json を今すぐ書く。復元が終わるまでは何もしない。
    pub fn save_session_now(&mut self) {
        if !self.session_ready {
            return;
        }
        let s = self.build_session();
        if let Err(e) = self.storage.save_session(&s) {
            self.set_echo(format!("セッションを保存できません: {}", os_msg(&e)));
        }
    }

    // ---- セッションの復元 ----

    /// 無名タブのファイルを読んだ文書。
    fn read_untitled(path: &Path) -> Result<Editor, ReadError> {
        let doc = textio::read_text(path, UTF8_ONLY)?;
        Ok(Editor::from_untitled(
            path.to_path_buf(),
            &doc,
            osdep::default_newline_here(),
        ))
    }

    /// session.json と `memo-*.txt` からタブを復元する。表示したメッセージを返す。
    pub fn restore_session(&mut self) -> Vec<String> {
        self.session_ready = false;
        let msgs = self.restore_inner();
        self.session_ready = true;
        self.save_session_now();
        // 起動時に表示される未読み込みのリモートのタブは、ここで読み込みを始める (元の版の
        // `window.py` の `restore_session` と同じ。接続するのは表示するタブだけ)
        self.ensure_current_loaded();
        msgs
    }

    fn restore_inner(&mut self) -> Vec<String> {
        let mut msgs: Vec<String> = Vec::new();
        let data = match self.storage.load_session() {
            Ok(d) => d,
            Err(e) => {
                msgs.push(format!("セッションを読めません: {}", os_msg(&e)));
                Session::empty(self.os)
            }
        };
        self.last_position = data.window_position.clone();
        if data.width > 0 && data.height > 0 {
            self.last_size = (data.width, data.height);
            if let Some(ui) = self.ui.upgrade() {
                ui.window()
                    .set_size(LogicalSize::new(data.width as f32, data.height as f32));
            }
        }
        // 設定 (初めの空のタブがあるうちに反映する。タブは後で入れ替える)
        self.remote_last = data.remote_last.clone();
        self.set_wrap(data.wrap);
        self.set_zoom(data.zoom);
        self.set_font(&data.font);
        self.set_preview_html(data.preview_html);
        self.set_preview_line_numbers(data.preview_line_numbers);
        self.set_appearance(data.appearance);
        self.set_scheme(data.keyscheme);

        let before: Vec<u64> = self.tabs.iter().map(|t| t.id).collect();
        let mut seen: Vec<PathBuf> = Vec::new(); // 復元済みのファイルの解決済みパス
        let mut seen_remote: Vec<String> = Vec::new(); // 復元済みのリモートの場所 (文字列)
        let mut by_entry: Vec<Option<u64>> = vec![None; data.tabs.len()];
        let mdir = self
            .storage
            .memo_dir()
            .map(resolve)
            .unwrap_or_else(|_| resolve(self.storage.dir()));

        for (idx, e) in data.tabs.iter().enumerate() {
            if !e.untitled && e.path.starts_with("/ssh:") {
                // リモートのタブは接続せず「未読み込み」で作る。最初に表示したときに読み込む
                let loc = match DocPath::parse(&e.path) {
                    Ok(DocPath::Remote(l)) => l,
                    Ok(_) => continue,
                    Err(ex) => {
                        msgs.push(format!(
                            "場所が不正なため復元しませんでした: {}: {ex}",
                            e.path
                        ));
                        continue;
                    }
                };
                let key = loc.to_string();
                if seen_remote.contains(&key) {
                    continue;
                }
                seen_remote.push(key);
                let mut ed = Editor::unloaded_remote(loc);
                ed.set_cursor_offset(e.cursor);
                let t = self.make_tab(ed);
                by_entry[idx] = Some(t.id);
                self.tabs.push(t);
                continue;
            }
            let p = local_from_text(&e.path);
            let rp = resolve(&p);
            if seen.contains(&rp) {
                continue;
            }
            let mut ed = if e.untitled {
                let name_ok = rp
                    .file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(is_untitled_name);
                if rp.parent() != Some(mdir.as_path()) || !name_ok || !rp.is_file() {
                    continue;
                }
                match Self::read_untitled(&rp) {
                    Ok(ed) => ed,
                    Err(_) => continue,
                }
            } else {
                if !p.is_file() {
                    msgs.push(format!(
                        "見つからないため復元しませんでした: {}",
                        p.display()
                    ));
                    continue;
                }
                // 読む前にディスクの状態を取る
                let stamp = textio::disk_stamp(&p).ok().flatten();
                match textio::read_text(&p, textio::AUTO_ENCODINGS) {
                    Ok(doc) => Editor::from_file(DocPath::Local(p.clone()), &doc, stamp),
                    Err(ReadError::Decode(d)) => {
                        msgs.push(d.to_string());
                        continue;
                    }
                    Err(ReadError::Io(_)) => {
                        msgs.push(format!(
                            "見つからないため復元しませんでした: {}",
                            p.display()
                        ));
                        continue;
                    }
                }
            };
            seen.push(rp);
            let c = clamp_cursor(&ed, e.cursor);
            ed.set_cursor(c);
            let t = self.make_tab(ed);
            by_entry[idx] = Some(t.id);
            self.tabs.push(t);
        }

        // session に無い無名メモ (更新時刻順)
        for p in self.storage.list_untitled().unwrap_or_default() {
            let rp = resolve(&p);
            if seen.contains(&rp) {
                continue;
            }
            let Ok(ed) = Self::read_untitled(&p) else {
                continue;
            };
            seen.push(rp);
            let t = self.make_tab(ed);
            self.tabs.push(t);
        }

        // 初めの空のタブを外す。復元できたものが無ければ、空のタブを 1 つ作る
        self.tabs.retain(|t| !before.contains(&t.id));
        self.cur = 0;
        if self.tabs.is_empty() {
            let t = self.make_tab(Editor::new_blank());
            self.tabs.push(t);
        } else {
            // 表示するタブ。active が欠けたら、手前の復元済みのエントリ
            let start = data.active.min(data.tabs.len().saturating_sub(1));
            let target = (0..=start)
                .rev()
                .find_map(|i| by_entry.get(i).copied().flatten());
            if let Some(i) = target.and_then(|id| self.index_of(id)) {
                self.cur = i;
            }
        }
        self.after_tab_change();
        if !msgs.is_empty() {
            self.set_echo(msgs.join("; "));
            self.refresh(false);
        }
        msgs
    }
}
