//! ファイル操作 (開く、保存、名前を付けて保存、再読み込み、閉じる、終了)。
//!
//! 元の版の `memo/fileops.py` (と windows ブランチの `tkui/fileops.py`) の移植で、確認の流れと文言は同じ。
//! 元の版と同じく、確認が非同期なので、続きの処理は callback (`Done` など) で渡す。ダイアログの
//! 答えは `Link` 経由で `App` に戻ってくる (`dialogs.rs`)。
//!
//! 流れの中でタブは番号 (`Tab::id`) で持つ。確認を待つ間にタブが閉じられても、別のタブと取り違えない。
//!
//! 元の版からの違い:
//! - 「このメモを削除しますか?」の補足は、データの場所の実際のパス (`~/.xmemo` や `%APPDATA%\xmemo` など)
//!   を出す (元の Ubuntu 版は固定の `~/.memo`、Windows 版は実際のパス)。
//! - 名前を付けて保存の初めの名前は、Windows ではファイル名に使えない文字も `_` にする (Windows 版と同じ)。
//! - 名前のあるタブの「名前を付けて保存」は、そのファイルのある場所から始める (Windows 版と同じ)。

use std::io;
use std::path::{Path, PathBuf};

use memo_core::editor::{Editor, NOT_LOADED_MSG};
use memo_core::location::{DocPath, RemoteLocation};
use memo_core::osdep;
use memo_core::preview::abspath;
use memo_core::storage::{PlaceTab, RemoteLast};
use memo_core::textio::{
    self, AUTO_ENCODINGS, DiskStamp, DiskState, REPLACEMENT, ReadError, TextEncoding,
};

use crate::app::{App, Link};
use crate::dialogs::{Choice, FileReq};

/// 続きの処理。引数は、流れが成功したか (先へ進んでよいか)。
pub type Done = Box<dyn FnOnce(&mut App, bool)>;

/// 再読み込みの確認 (補足にはファイルのパスを出す)。
pub const RELOAD_CHANGED_MSG: &str = "ディスク上のファイルが変更されています。";
/// 保存のときの確認。
pub const SAVE_CHANGED_MSG: &str =
    "ディスク上のファイルが、読み込んだ後に変更されています。上書きしますか?";

/// OS のエラーメッセージ (Python の `strerror` 相当。` (os error N)` を除く)。
pub fn os_msg(e: &io::Error) -> String {
    let s = e.to_string();
    match s.rfind(" (os error ") {
        Some(i) if s.ends_with(')') => s[..i].to_string(),
        _ => s,
    }
}

/// 解決済み (シンボリックリンクを辿った) パス。実体が無ければ字面で絶対にしたもの。
pub fn resolve(p: &Path) -> PathBuf {
    std::fs::canonicalize(p).unwrap_or_else(|_| abspath(p))
}

pub fn same_path(a: &Path, b: &Path) -> bool {
    resolve(a) == resolve(b)
}

/// 文書の場所の同一判定。ローカル同士だけ解決済みパスで比べ、リモートが絡めば false (元の `_same_path`)。
/// リモートの同一判定は、サーバーでの実パスが要るので `App::find_remote_tab` が行う。
pub fn same_doc_path(a: &DocPath, b: &DocPath) -> bool {
    match (a, b) {
        (DocPath::Local(a), DocPath::Local(b)) => same_path(a, b),
        _ => false,
    }
}

fn remove_quiet(p: &Path) {
    let _ = std::fs::remove_file(p);
}

/// CP932 として開いたときのエコー (開くときだけ。セッションの復元では出さない)。
pub fn opened_as_cp932_message(path: &Path) -> String {
    opened_as_cp932_text(&path.display().to_string())
}

/// `opened_as_cp932_message` の、場所の表示 (`display_full`) を受ける版。
pub fn opened_as_cp932_text(name: &str) -> String {
    format!("Shift_JIS (CP932) として開きました: {name}")
}

/// 保存の成功のエコー。`replaced` は Shift_JIS で表せずに置き換えた文字の数 (文字そのものは出さない)。
/// `to_utf8` は、UTF-8 以外のタブを名前を付けて保存して UTF-8 に変わったとき真。
pub fn saved_message(path: &Path, replaced: usize, to_utf8: bool) -> String {
    saved_text(&path.display().to_string(), replaced, to_utf8)
}

/// `saved_message` の、場所の表示 (`display_full`) を受ける版。
pub fn saved_text(p: &str, replaced: usize, to_utf8: bool) -> String {
    if to_utf8 {
        format!("UTF-8 で保存しました: {p}")
    } else if replaced > 0 {
        format!(
            "Shift_JIS で表せない文字 {replaced} 個を {REPLACEMENT} に置き換えて保存しました: {p}"
        )
    } else {
        format!("保存しました: {p}")
    }
}

/// パッケージ (MSIX) 版で、保存が自分の `LocalCache` に振り替えられたときのエコー。
/// `replaced` と `to_utf8` は `saved_message` と同じで、その内容も伝える。
/// ステータスバーは 1 行で、長いと後ろが切れるので、してほしいことを先に書く。
pub fn redirected_message(path: &Path, replaced: usize, to_utf8: bool) -> String {
    let saved = if to_utf8 {
        "UTF-8 で保存しました。".to_owned()
    } else if replaced > 0 {
        format!("Shift_JIS で表せない文字 {replaced} 個を {REPLACEMENT} に置き換えて保存しました。")
    } else {
        String::new()
    };
    format!(
        "別の場所に保存してください。{saved}Store 版専用の場所に入り、\
         ほかのアプリから見えず、アンインストールで消えます: {}",
        path.display()
    )
}

/// 名前を付けて保存の初めの名前 (無名タブの見出しから作る)。`windows` なら、ファイル名に使えない
/// 文字 (`\ / : * ? " < > |` と制御文字) をすべて `_` にする。そうでなければ `/` だけ。
pub fn suggest_name(title: &str, windows: bool) -> String {
    let t: String = title
        .chars()
        .map(|c| {
            let bad = if windows {
                matches!(c, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|') || c < ' '
            } else {
                c == '/' || c == '\0'
            };
            if bad { '_' } else { c }
        })
        .collect();
    format!("{t}.txt")
}

/// `posixpath.dirname` (リモートの場所の親)。
fn remote_dirname(p: &str) -> String {
    match p.rfind('/') {
        Some(0) | None => "/".to_string(),
        Some(i) => p[..i].to_string(),
    }
}

impl App {
    // ---- ダイアログの下請け ----

    /// ダイアログを出しているか。出している間は、キー、メニュー、マウスを受けない。
    pub fn modal_open(&self) -> bool {
        self.ui.upgrade().is_some_and(|ui| {
            ui.get_dlg_visible()
                || ui.get_font_dlg_visible()
                || ui.get_secret_visible()
                || ui.get_fd_visible()
        })
    }

    /// 認証の入力のダイアログを出しているか (`RMEMO_DEBUG` のキーの記録を止める)。
    pub fn secret_open(&self) -> bool {
        self.ui.upgrade().is_some_and(|ui| ui.get_secret_visible())
    }

    fn link(&self) -> Link {
        self.link.clone()
    }

    /// 確認を出し、押されたボタンの番号で `k` を実行する。
    pub(crate) fn ask(
        &mut self,
        message: &str,
        detail: &str,
        buttons: &[&str],
        cancel: usize,
        k: impl FnOnce(&mut App, usize) + 'static,
    ) {
        let link = self.link();
        self.dialogs.clone().choose(
            Choice {
                message: message.to_string(),
                detail: detail.to_string(),
                buttons: buttons.iter().map(|b| b.to_string()).collect(),
                cancel,
            },
            Box::new(move |i| link.post(Box::new(move |a| k(a, i)))),
        );
    }

    /// タブの場所の表示用の文字列 (ローカルはパス、リモートは `display_full`)。
    fn path_text(&self, idx: usize) -> String {
        self.tabs[idx]
            .ed
            .path
            .as_ref()
            .map(DocPath::display_full)
            .unwrap_or_default()
    }

    fn error_dialog(&self, message: &str) {
        self.dialogs.error(message);
    }

    fn show_open_error(&self, path: &Path, e: &ReadError) {
        match e {
            ReadError::Decode(d) => self.error_dialog(&d.to_string()),
            ReadError::Io(e) => {
                self.error_dialog(&format!("開けません: {}: {}", path.display(), os_msg(e)));
            }
        }
    }

    /// 本文を読む。読む前にディスクの状態を取る (読んだ後に取ると、その間の外部の変更を見逃す)。
    fn read_file(path: &Path) -> Result<(textio::Document, Option<DiskStamp>), ReadError> {
        let stamp = textio::disk_stamp(path)?;
        let doc = textio::read_text(path, AUTO_ENCODINGS)?;
        Ok((doc, stamp))
    }

    // ---- 開く ----

    /// ファイルを開く。すでに開いていればそのタブへ移り、空の無名タブは置き換える。開いたタブの番号を返す。
    pub fn open_path(&mut self, path: &Path) -> Option<u64> {
        let want = DocPath::Local(path.to_path_buf());
        if let Some(i) = self
            .tabs
            .iter()
            .position(|t| t.ed.path.as_ref().is_some_and(|p| same_doc_path(p, &want)))
        {
            self.select_tab(i);
            return Some(self.tabs[i].id);
        }
        let (doc, stamp) = match Self::read_file(path) {
            Ok(r) => r,
            Err(e) => {
                self.show_open_error(path, &e);
                return None;
            }
        };
        let ed = Editor::from_file(want, &doc, stamp);
        let cp932 = doc.encoding == TextEncoding::Cp932;
        let id = self.install_opened(ed);
        if cp932 {
            self.set_echo(opened_as_cp932_message(path));
            self.refresh(false);
        }
        self.save_session_now();
        Some(id)
    }

    /// 開いた文書のタブを入れる。空の無名タブは、その位置のまま置き換える。タブの番号を返す。
    pub(crate) fn install_opened(&mut self, ed: Editor) -> u64 {
        if self.ed().is_reusable_blank() {
            let idx = self.cur;
            if let Some(p) = self.tabs[idx].ed.discard_untitled() {
                remove_quiet(&p);
            }
            let t = self.make_tab(ed);
            let id = t.id;
            self.tabs[idx] = t;
            self.select_tab(idx);
            id
        } else {
            self.add_tab(ed)
        }
    }

    /// 場所を開く。ローカルは `open_path`、リモートは `open_remote` (非同期。開いたタブは分からない)。
    /// ローカルなら開いたタブの番号を返す。
    pub fn open_location(&mut self, p: &DocPath) -> Option<u64> {
        match p {
            DocPath::Local(p) => self.open_path(p),
            DocPath::Remote(loc) => {
                self.open_remote(loc.clone(), None);
                None
            }
        }
    }

    /// 「開く」(C-x C-f)。ファイルのダイアログは、最後の状態 (タブと場所) から始める。
    pub fn find_file(&mut self) {
        let link = self.link();
        let req = self.file_req();
        self.dialogs.clone().open_file(
            req,
            Box::new(move |p, last| {
                link.post(Box::new(move |a| {
                    a.file_dialog_closed(last);
                    if let Some(p) = p {
                        a.open_location(&p);
                        a.refresh(true);
                    }
                }));
            }),
        );
    }

    /// ファイルのダイアログの要求の土台: 最後の状態、リモートの操作を頼む口、接続先の候補。
    pub(crate) fn file_req(&self) -> FileReq {
        FileReq {
            last: self.remote_last.clone(),
            link: Some(self.link.clone()),
            hosts: self.remote.config_hosts(),
            ..FileReq::default()
        }
    }

    /// ファイルのダイアログが閉じた (決定も取り消しも)。最後の状態を覚え、セッションを保存する。
    /// 本物のダイアログだけが `last` を渡す (元の版の `FileDialog._close`)。
    pub(crate) fn file_dialog_closed(&mut self, last: Option<RemoteLast>) {
        if let Some(l) = last {
            self.remote_last = l.remembers().then_some(l);
            self.save_session_now();
        }
    }

    // ---- 外部の変更の検知・再読み込み ----

    /// 名前のあるタブのディスク上の状態。判定しない (無名、記録なし、stat の失敗) ときは None。
    pub(crate) fn disk_state_of(&self, idx: usize) -> Option<DiskState> {
        let ed = &self.tabs[idx].ed;
        let DocPath::Local(path) = ed.path.as_ref()? else {
            return None; // リモートは stat に接続が要る (`check_state`、`remote_save`)
        };
        let rec = ed.disk_stamp?;
        let cur = textio::disk_stamp(path).ok()?;
        Some(textio::disk_state(rec, cur))
    }

    /// 無名タブの保存先に書く、すぐ (元の `to_untitled` が呼ぶ `_autosave`)。
    pub(crate) fn autosave_now(&mut self, idx: usize) {
        let plan = self.tabs[idx].ed.autosave_plan();
        self.run_autosave_plan(idx, plan);
    }

    /// ファイルが無いタブを、内容を残したまま無名タブに移す。
    pub(crate) fn vanished(&mut self, idx: usize, echo: bool) {
        self.tabs[idx].ed.to_untitled(osdep::default_newline_here());
        self.autosave_now(idx);
        if echo {
            self.set_echo("ファイルが削除されました");
        }
        self.save_session_now();
    }

    fn do_reload(&mut self, idx: usize) {
        let Some(DocPath::Local(path)) = self.tabs[idx].ed.path.clone() else {
            return; // リモートは `remote_reload`
        };
        match Self::read_file(&path) {
            Ok((doc, stamp)) => {
                self.tabs[idx].ed.reload(&doc, stamp);
                self.tabs[idx].layout.clear();
                self.set_echo("最新のファイルを読み込みました");
            }
            Err(e) => self.show_open_error(&path, &e),
        }
    }

    /// 表示中のタブを、ディスク上のファイルが変わっていれば読み直す (C-l / F5)。
    pub fn reload_tab(&mut self) {
        let idx = self.cur;
        if matches!(self.tabs[idx].ed.path, Some(DocPath::Remote(_))) {
            return self.remote_reload(idx); // stat と読み込みはワーカーで
        }
        match self.disk_state_of(idx) {
            None | Some(DiskState::Same) => {}
            Some(DiskState::Missing) => self.vanished(idx, true),
            Some(DiskState::Changed) => {
                if !self.tabs[idx].ed.modified() {
                    self.do_reload(idx);
                    return;
                }
                let id = self.tabs[idx].id;
                let detail = self.path_text(idx);
                self.ask(
                    RELOAD_CHANGED_MSG,
                    &detail,
                    &["破棄・再読み込み", "無視"],
                    1,
                    move |a, i| {
                        let Some(idx) = a.index_of(id) else { return };
                        if a.tabs[idx].ed.path.is_none() {
                            return;
                        }
                        if i == 0 {
                            a.do_reload(idx);
                        }
                        // 「無視」は何も記録しない (次の再読み込みと保存で再び確かめる)
                    },
                );
            }
        }
    }

    // ---- 保存 ----

    /// タブ `id` を保存する。`path` があれば名前を付けて保存 (別のタブで開いている場所は断る)。
    /// リモートの場所への保存は `remote_save` (非同期)。
    pub(crate) fn write_tab(&mut self, id: u64, path: Option<DocPath>, done: Done) {
        let Some(idx) = self.index_of(id) else {
            return done(self, false);
        };
        let remote_target = match &path {
            Some(DocPath::Remote(loc)) => Some(loc.clone()),
            _ => None,
        };
        if remote_target.is_some()
            || (path.is_none() && matches!(self.tabs[idx].ed.path, Some(DocPath::Remote(_))))
        {
            return self.remote_save(id, remote_target, done, false, true);
        }
        let new_doc = path.clone();
        if let Some(nd) = &new_doc
            && self
                .tabs
                .iter()
                .any(|t| t.id != id && t.ed.path.as_ref().is_some_and(|q| same_doc_path(q, nd)))
        {
            self.error_dialog(&format!(
                "既に別のタブで開いています: {}",
                nd.display_full()
            ));
            return done(self, false);
        }
        let ed = &self.tabs[idx].ed;
        let Some(DocPath::Local(target)) = path.or_else(|| ed.path.clone()) else {
            return done(self, false);
        };
        // 上書きは今の文字コード、名前を付けて保存は UTF-8
        let encoding = if new_doc.is_none() {
            ed.encoding
        } else {
            TextEncoding::Utf8
        };
        let replaced = textio::count_unencodable(ed.text(), encoding);
        let old_encoding = ed.encoding;
        if let Err(e) = textio::write_text(&target, ed.text(), ed.newline, ed.bom, encoding) {
            self.error_dialog(&format!(
                "保存できません: {}: {}",
                target.display(),
                os_msg(&e)
            ));
            return done(self, false);
        }
        let stamp = textio::disk_stamp(&target).ok().flatten();
        let ed = &mut self.tabs[idx].ed;
        let orphan = ed.saved(new_doc, stamp);
        ed.encoding = encoding;
        if let Some(p) = orphan {
            remove_quiet(&p);
        }
        let to_utf8 = old_encoding != TextEncoding::Utf8 && encoding == TextEncoding::Utf8;
        let message = if self.save_redirected(&target) {
            redirected_message
        } else {
            saved_message
        };
        self.set_echo(message(&target, replaced, to_utf8));
        self.save_session_now();
        done(self, true);
    }

    /// 保存した直後の `target` が、パッケージ (MSIX) の `LocalCache` に振り替えられていたか。
    /// パッケージ版でなければ何も調べない。実際の場所が分からなければ、振り替えなしとする。
    fn save_redirected(&self, target: &Path) -> bool {
        osdep::package_local_cache(self.os, &self.env).is_some()
            && std::fs::canonicalize(target).is_ok_and(|actual| {
                osdep::is_redirected(self.os, &self.env, &abspath(target), &actual)
            })
    }

    /// 名前を付けて保存 (ダイアログを出す)。
    pub(crate) fn write_file(&mut self, id: u64, done: Done) {
        self.write_file_at(id, None, done)
    }

    /// 名前を付けて保存。`start_tab` はダイアログの初めのタブ (保存の失敗の「ローカルに名前を付けて保存」は
    /// ローカル)。None なら、名前のあるタブはそのファイルのある側、無名のタブは最後の状態。
    pub(crate) fn write_file_at(&mut self, id: u64, start_tab: Option<PlaceTab>, done: Done) {
        let Some(idx) = self.index_of(id) else {
            return done(self, false);
        };
        let ed = &self.tabs[idx].ed;
        if !ed.is_loaded() {
            self.set_echo(NOT_LOADED_MSG);
            return done(self, false);
        }
        // 初めの状態 (元の `Dialogs.save_file`): start_tab があればそのタブ。無ければ、名前のあるタブは
        // そのファイルのある側 (リモートなら親のディレクトリ)、無名のタブは最後の状態
        let (initial, mut dir, mut tab, mut remote) = match &ed.path {
            Some(DocPath::Local(p)) => (
                p.file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default(),
                p.parent().map(Path::to_path_buf),
                None,
                None,
            ),
            Some(p @ DocPath::Remote(l)) => (
                p.file_name(),
                None,
                None,
                RemoteLocation::new(
                    l.user.clone(),
                    l.host.clone(),
                    l.port,
                    &remote_dirname(&l.path),
                )
                .ok(),
            ),
            None => (suggest_name(&ed.title(), cfg!(windows)), None, None, None),
        };
        match &ed.path {
            Some(DocPath::Local(_)) => {
                remote = None;
                if matches!(start_tab, None | Some(PlaceTab::Local)) {
                    tab = Some(PlaceTab::Local);
                } else {
                    dir = None;
                }
            }
            Some(DocPath::Remote(_)) => {
                if matches!(start_tab, None | Some(PlaceTab::Remote)) {
                    tab = Some(PlaceTab::Remote);
                } else {
                    remote = None;
                }
            }
            None => {}
        }
        if start_tab.is_some() {
            tab = start_tab;
        }
        let link = self.link();
        let req = FileReq {
            name: initial,
            start_tab: tab,
            start_dir: dir,
            start_remote: remote,
            ..self.file_req()
        };
        self.dialogs.clone().save_file(
            req,
            Box::new(move |p, last| {
                link.post(Box::new(move |a| {
                    a.file_dialog_closed(last);
                    match p {
                        Some(p) => a.write_tab(id, Some(p), done),
                        None => done(a, false),
                    }
                }));
            }),
        );
    }

    /// 保存して `done(成功したか)` を呼ぶ。名前のあるタブは書く前にディスクの状態を確かめる。
    /// 変更されていれば上書きの確認 (キャンセルは `done(false)`)。ファイルが無ければ書かずに無名タブに移し、
    /// `done(quitting)` (終了の途中なら続け、タブを閉じる途中なら取り消す)。
    pub(crate) fn save_tab(&mut self, id: u64, done: Done, quitting: bool) {
        let Some(idx) = self.index_of(id) else {
            return done(self, false);
        };
        if !self.tabs[idx].ed.is_loaded() {
            self.set_echo(NOT_LOADED_MSG);
            return done(self, false);
        }
        match self.tabs[idx].ed.path {
            None => return self.write_file(id, done),
            // 保存の直前の確認は、書く操作の中 (ワーカーの stat) で行う
            Some(DocPath::Remote(_)) => return self.remote_save(id, None, done, quitting, true),
            Some(DocPath::Local(_)) => {}
        }
        match self.disk_state_of(idx) {
            Some(DiskState::Missing) => {
                self.vanished(idx, true);
                done(self, quitting);
            }
            Some(DiskState::Changed) => {
                let detail = self.path_text(idx);
                self.ask(
                    SAVE_CHANGED_MSG,
                    &detail,
                    &["上書き保存", "キャンセル"],
                    1,
                    move |a, i| {
                        // 確認を待つ間にタブが閉じられた・無名タブに移ったなら書かない
                        let alive = a.index_of(id).is_some_and(|i| a.tabs[i].ed.path.is_some());
                        if i == 0 && alive {
                            a.write_tab(id, None, done);
                        } else {
                            done(a, false);
                        }
                    },
                );
            }
            _ => self.write_tab(id, None, done),
        }
    }

    /// 表示中のタブを保存する (C-x C-s)。
    pub fn cmd_save(&mut self) {
        let id = self.tabs[self.cur].id;
        self.save_tab(id, Box::new(|_, _| {}), false);
    }

    /// 表示中のタブを名前を付けて保存する (C-x C-w)。
    pub fn cmd_write_file(&mut self) {
        let id = self.tabs[self.cur].id;
        self.write_file(id, Box::new(|_, _| {}));
    }

    // ---- 閉じる・終了 ----

    /// 名前付きで変更のあるタブの確認。`cb(true)` なら先へ進んでよい。
    pub(crate) fn ask_named(&mut self, id: u64, cb: Done, quitting: bool) {
        let Some(idx) = self.index_of(id) else {
            return cb(self, false);
        };
        let detail = self.path_text(idx);
        self.ask(
            "変更を保存しますか?",
            &detail,
            &["保存", "保存しない", "キャンセル"],
            2,
            move |a, i| match i {
                0 => a.save_tab(id, cb, quitting),
                1 => cb(a, true),
                _ => cb(a, false),
            },
        );
    }

    /// タブ `i` を閉じる操作 (C-x k、× ボタン)。空の無名タブは確認なしで閉じ、それ以外は確認する。
    pub fn request_close_tab(&mut self, i: usize) {
        if i >= self.tabs.len() {
            return;
        }
        let id = self.tabs[i].id;
        if self.tabs[i].ed.path.is_none() && self.tabs[i].ed.is_empty() {
            if let Some(p) = self.tabs[i].ed.discard_untitled() {
                remove_quiet(&p);
            }
            self.close_tab(i);
            return;
        }
        self.confirm_close(
            id,
            Box::new(move |a| {
                if let Some(i) = a.index_of(id) {
                    a.close_tab(i);
                }
            }),
        );
    }

    fn confirm_close(&mut self, id: u64, on_done: Box<dyn FnOnce(&mut App)>) {
        let Some(idx) = self.index_of(id) else { return };
        if self.tabs[idx].ed.path.is_some() {
            if !self.tabs[idx].ed.modified() {
                return on_done(self);
            }
            self.ask_named(
                id,
                Box::new(move |a, ok| {
                    if ok && a.index_of(id).is_some() {
                        on_done(a);
                    }
                }),
                false,
            );
            return;
        }
        let detail = format!(
            "削除すると {} に保存された内容も消えます。",
            self.storage.dir().display()
        );
        self.ask(
            "このメモを削除しますか?",
            &detail,
            &["削除して閉じる", "名前を付けて保存", "キャンセル"],
            2,
            move |a, i| {
                let Some(idx) = a.index_of(id) else { return };
                match i {
                    0 => {
                        if let Some(p) = a.tabs[idx].ed.discard_untitled() {
                            remove_quiet(&p);
                        }
                        on_done(a);
                    }
                    1 => a.write_file(
                        id,
                        Box::new(move |a, ok| {
                            if ok && a.index_of(id).is_some() {
                                on_done(a);
                            }
                        }),
                    ),
                    _ => {}
                }
            },
        );
    }

    /// 終了の操作 (C-x C-c、ウィンドウの閉じるボタン、メニュー)。無名タブは保存して残し、
    /// 変更のある名前付きタブだけ確認する。キャンセルで中止。
    pub fn request_quit(&mut self) {
        if self.quitting || self.modal_open() {
            return;
        }
        self.quitting = true;
        self.confirm_quit(Box::new(|a, ok| {
            a.quitting = false;
            if !ok {
                return;
            }
            a.quit_confirmed = true;
            a.flush_untitled();
            a.session_ready = true;
            a.save_session_now();
            a.cleanup_preview();
            a.finish_quit();
        }));
    }

    /// 変更のある名前付きタブを順に確認する。`finish(true)` で全部済み、`finish(false)` で中止。
    pub(crate) fn confirm_quit(&mut self, finish: Done) {
        let pending: Vec<u64> = self
            .tabs
            .iter()
            .filter(|t| t.ed.path.is_some() && t.ed.modified())
            .map(|t| t.id)
            .collect();
        self.quit_step(pending, 0, finish);
    }

    fn quit_step(&mut self, pending: Vec<u64>, i: usize, finish: Done) {
        let Some(&id) = pending.get(i) else {
            return finish(self, true);
        };
        let Some(idx) = self.index_of(id) else {
            return self.quit_step(pending, i + 1, finish);
        };
        self.select_tab(idx);
        if matches!(self.tabs[idx].ed.path, Some(DocPath::Remote(_))) {
            // stat はワーカーで。結果を受けて先へ進む。失敗などの None は「同じ」と扱う
            return self.check_state(
                id,
                Box::new(move |a, state| {
                    let Some(idx) = a.index_of(id) else {
                        return a.quit_step(pending, i + 1, finish);
                    };
                    if state == Some(DiskState::Missing) {
                        a.vanished(idx, false);
                        return a.quit_step(pending, i + 1, finish);
                    }
                    a.ask_named(
                        id,
                        Box::new(move |a, ok| {
                            if ok {
                                a.quit_step(pending, i + 1, finish);
                            } else {
                                finish(a, false);
                            }
                        }),
                        true,
                    );
                }),
            );
        }
        if self.disk_state_of(idx) == Some(DiskState::Missing) {
            // 無名タブとして次の起動で戻る
            self.vanished(idx, false);
            return self.quit_step(pending, i + 1, finish);
        }
        self.ask_named(
            id,
            Box::new(move |a, ok| {
                if ok {
                    a.quit_step(pending, i + 1, finish);
                } else {
                    finish(a, false);
                }
            }),
            true,
        );
    }

    /// 無名タブの本文を保存先に書き出す。
    fn flush_untitled(&mut self) {
        for i in 0..self.tabs.len() {
            if self.tabs[i].ed.path.is_none() {
                let plan = self.tabs[i].ed.flush_autosave();
                self.run_autosave_plan(i, plan);
            }
        }
    }

    /// プレビューの一時ディレクトリを消す (S14 が `preview_dir` に入れる)。
    pub(crate) fn cleanup_preview(&mut self) {
        if let Some(d) = self.preview_dir.take() {
            // 開いているアプリが掴んでいて消せないものがあっても、残りは消す (中はファイルだけ)
            for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
                remove_quiet(&e.path());
            }
            let _ = std::fs::remove_dir_all(d);
        }
    }

    /// 確認が済んだ後で、アプリを終わらせる。
    fn finish_quit(&mut self) {
        use slint::ComponentHandle;
        self.remote.close();
        if let Some(h) = self.help.take() {
            let _ = h.hide();
        }
        if let Some(a) = self.about.take() {
            let _ = a.hide();
        }
        let _ = slint::quit_event_loop();
    }
}
