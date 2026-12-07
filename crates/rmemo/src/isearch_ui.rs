//! インクリメンタルサーチと置換 (query-replace) の UI。元の `memo/isearch_ui.py` の移植。
//!
//! `memo-core::search` のロジックを、ミニバッファの入力欄と本文の選択表示につなぐ。
//!
//! # 作り (元の版と同じ考え方)
//!
//! - isearch の検索語の入力は、入力欄を編集可能のままにして、入力欄の `edited` で検索語との差分を取り、
//!   `ISearch::add_char` / `backspace` に反映する。IME の確定した文字や、まとめて入る文字列も、この経路で扱う。
//!   特殊なキー (C-s C-r C-g RET DEL と、移動などのコマンドのキー) だけを `minibuffer_key` で先に受ける。
//!   DEL は `ISearch::backspace` (履歴の復元) を呼び、入力欄の表示を検索語に合わせ直す。
//! - 置換の確認中は入力欄を編集不可 (`read-only`) にして、フォーカスを残したままキーを `minibuffer_key` で受ける。
//! - 置換のセッション全体を `begin_user_action` / `end_user_action` 1 組で囲み、undo 1 回で戻す。
//! - 検索の一致は選択で示す (前向きはカーソルが末尾、後ろ向きは先頭)。画面外なら `refresh(true)` で見える位置へ動かす。
//! - 検索の状態は、タブの番号 (`Tab::id`) で結ぶ。途中でタブが閉じても取り違えない。
//!
//! # 元の版との違い
//!
//! - 入力欄からフォーカスが外れたことは、Slint では「どこへ移ったか」を区別できない (ウィンドウが
//!   非アクティブになっても `has-focus` が落ちる) ので、フォーカスを奪う操作 (編集領域のクリック、タブの操作、
//!   メニューからのほかのコマンド) の入り口で `search_focus_lost` を呼ぶ。動きは元の版と同じ
//!   (isearch は穏当に終え、置換は中断する)。
//! - IME のキー (変換・無変換など) は、`keys::key_input` が扱わないキーとして `None` を返し、`on_key` の入り口で
//!   そのまま入力欄に通る。変換中 (preedit) は、キーをすべて入力欄 (IME) に通す。

use memo_core::editor::NOT_LOADED_USE_MSG;
use memo_core::keymap::{Key, KeyInput, MinibufferKeys, ResultKind, strip_shift};
use memo_core::search::{
    ISearch, MSG_ABORTED, PROMPT_QR_NEEDLE, PROMPT_QR_REPLACEMENT, QueryReplace,
};

use crate::app::App;

/// 検索・置換の段階。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Isearch,
    /// 置換する文字列の入力
    Needle,
    /// 置換後の文字列の入力
    Repl,
    /// 一致ごとの確認 (y / n / ! / q)
    Confirm,
}

/// 検索・置換の状態。`App` が 1 つ持つ (`last_query` はタブをまたいで共有する)。
#[derive(Default)]
pub struct SearchUi {
    mode: Option<Mode>,
    tab_id: u64,
    isearch: Option<ISearch>,
    qr: Option<QueryReplace>,
    needle: String,
    /// 前回の検索語 (アプリ全体で 1 つ)。
    pub last_query: String,
}

impl SearchUi {
    pub fn active(&self) -> bool {
        self.mode.is_some()
    }

    /// 検索を、タブ `id` のものとして始めたことにする (テスト用)。
    #[cfg(test)]
    pub fn force_needle_mode(&mut self, id: u64) {
        self.tab_id = id;
        self.mode = Some(Mode::Needle);
    }

    /// 検索の持ち主のタブ。
    pub fn owner_tab(&self) -> u64 {
        self.tab_id
    }

    /// isearch の今の検索語 (テスト用)。
    #[cfg(test)]
    pub fn isearch_query(&self) -> &str {
        self.isearch.as_ref().map_or("", |i| i.query.as_str())
    }
}

/// 印字できる文字 1 つのキー (Ctrl / Alt なし)。元の `_char`。
fn plain_char(input: KeyInput) -> Option<char> {
    match input.key {
        Key::Char(c) if !input.ctrl && !input.alt && !c.is_control() => Some(c),
        _ => None,
    }
}

impl App {
    // ---- 共通 ----

    /// `key` がミニバッファのキーの集合 `pick` に入るか。C-S-g なども S- を除いて照合する。
    fn is_mb_key(&self, key: &str, pick: fn(&MinibufferKeys) -> &'static [&'static str]) -> bool {
        let group = pick(self.keymap.scheme().minibuffer_keys());
        group.contains(&key) || strip_shift(key).is_some_and(|k| group.contains(&k.as_str()))
    }

    /// 検索の対象のタブの今の位置 (閉じていれば None)。
    fn search_index(&self) -> Option<usize> {
        self.index_of(self.search.tab_id)
    }

    /// 入力欄の文字列を置き、カーソルを末尾に置く。
    fn set_entry(&self, text: &str) {
        if let Some(ui) = self.ui.upgrade() {
            ui.set_mb_text(text.into());
            ui.invoke_mb_set_cursor(text.len() as i32);
        }
    }

    fn entry_text(&self) -> String {
        self.ui
            .upgrade()
            .map(|ui| ui.get_mb_text().to_string())
            .unwrap_or_default()
    }

    fn set_prompt(&self, prompt: &str) {
        if let Some(ui) = self.ui.upgrade() {
            ui.set_mb_label(prompt.into());
        }
    }

    /// 一致を選択する (前向きはカーソルが末尾、後ろ向きは先頭)。見える位置へ動かす。
    fn select_hit(&mut self, i: usize, s: usize, e: usize, backward: bool) {
        let t = &mut self.tabs[i];
        t.ed.select_match(s, e, backward);
        t.goal_x = None;
        t.hit = None;
        if i == self.cur {
            self.refresh(true);
        }
    }

    fn close_minibuffer(&mut self) {
        self.hide_minibuffer();
    }

    /// キーボードや外部要因による中断。isearch は取り消し、置換は終了する。
    pub(crate) fn abort_search(&mut self) {
        match self.search.mode {
            Some(Mode::Isearch) => self.isearch_cancel(),
            Some(Mode::Confirm) => self.qr_finish(),
            Some(Mode::Needle | Mode::Repl) => self.end_input(Some(MSG_ABORTED)),
            None => {}
        }
    }

    /// 入力欄からフォーカスが外れた (外す操作をした)。isearch は穏当に終え、置換は中断する。
    pub(crate) fn search_focus_lost(&mut self) {
        match self.search.mode {
            Some(Mode::Isearch) => self.isearch_finish(),
            Some(_) => self.abort_search(),
            None => {}
        }
    }

    /// 動作中のセッションを穏当に終える (新しい検索・置換を始める前に呼ぶ)。
    pub(crate) fn end_active(&mut self) {
        match self.search.mode {
            Some(Mode::Isearch) => self.isearch_finish(),
            Some(Mode::Confirm) => {
                if let Some(q) = self.search.qr.as_mut() {
                    q.quit();
                }
                self.qr_finish();
            }
            Some(Mode::Needle | Mode::Repl) => self.end_input(None),
            None => {}
        }
    }

    // ---- キー ----

    /// ミニバッファを使っているときのキー。処理した (または捨てた) なら true。
    /// false なら Slint の既定の処理 (入力欄の編集と IME) に任せる。変換中の文字がある間は、
    /// この関数の前 (`on_key`) で IME に通している。
    pub(crate) fn minibuffer_key(&mut self, key: &str, input: KeyInput, text: &str) -> bool {
        match self.search.mode {
            None => {
                if self.is_mb_key(key, |k| k.cancel) {
                    self.hide_minibuffer();
                    true
                } else {
                    false
                }
            }
            Some(Mode::Isearch) => self.isearch_key(key, input, text),
            Some(Mode::Needle | Mode::Repl) => self.input_key(key),
            Some(Mode::Confirm) => self.confirm_key(key, input),
        }
    }

    /// 今のタブが未読み込みなら、エコーに理由を出して false を返す。本文が説明の文でしかないので、
    /// 検索・置換は始めない (読み込みの完了で本文が入れ替わると、位置が合わなくなる)。
    pub(crate) fn refuse_if_unloaded(&mut self) -> bool {
        if self.tabs[self.cur].ed.is_loaded() {
            return true;
        }
        self.keymap.reset();
        self.set_echo(NOT_LOADED_USE_MSG);
        false
    }

    // ---- isearch ----

    pub(crate) fn start_isearch(&mut self, backward: bool) {
        self.end_active();
        if !self.refuse_if_unloaded() {
            return;
        }
        let t = &self.tabs[self.cur];
        let (id, origin) = (t.id, t.ed.cursor());
        let is = ISearch::new(origin, backward, &self.search.last_query);
        let prompt = is.prompt();
        self.search.tab_id = id;
        self.search.isearch = Some(is);
        self.search.mode = Some(Mode::Isearch);
        self.show_minibuffer(prompt, "");
    }

    /// プロンプトと入力欄を検索の状態に合わせ、一致を選択する。
    fn isearch_update(&mut self) {
        let Some(is) = self.search.isearch.as_ref() else {
            return;
        };
        let prompt = is.prompt();
        let query = is.query.clone();
        let hit = if is.failing { None } else { is.r#match };
        let backward = is.backward;
        self.set_prompt(prompt);
        if query != self.entry_text() {
            self.set_entry(&query);
        }
        match (hit, self.search_index()) {
            (Some((s, e)), Some(i)) => self.select_hit(i, s, e, backward),
            _ => self.refresh(false),
        }
    }

    /// 入力欄が編集された (文字の入力、IME の確定、削除、貼り付けなど)。検索語との差分を `ISearch` に反映する。
    pub(crate) fn on_minibuffer_edited(&mut self) {
        if self.search.mode != Some(Mode::Isearch) {
            return;
        }
        let Some(i) = self.search_index() else { return };
        let Some(mut is) = self.search.isearch.take() else {
            return;
        };
        let new = self.entry_text();
        let old: Vec<char> = is.query.chars().collect();
        let new_chars: Vec<char> = new.chars().collect();
        let n = old
            .iter()
            .zip(&new_chars)
            .take_while(|(a, b)| a == b)
            .count();
        // 履歴には next / prev の分も入っているので、1 文字ずつ戻さず、検索語が共通部分になるまで戻す
        let keep: String = new_chars[..n].iter().collect();
        is.backspace_to(&keep);
        for &ch in &new_chars[n..] {
            is.add_char(self.tabs[i].ed.text(), ch);
        }
        self.search.isearch = Some(is);
        self.isearch_update();
    }

    fn isearch_key(&mut self, key: &str, input: KeyInput, text: &str) -> bool {
        let Some(i) = self.search_index() else {
            // 対象のタブが無い (閉じた)。後始末だけして、キーは通常どおりに扱わない
            self.search.mode = None;
            self.search.isearch = None;
            self.close_minibuffer();
            return true;
        };
        // 入力欄に選択があるとき、削除のキーは選択を消す (検索語の末尾の 1 文字ではない)
        if self.entry_has_selection() && (key == "Delete" || self.is_mb_key(key, |k| k.back)) {
            if key == "DEL" || key == "Delete" {
                // Slint の入力欄の既定の処理に任せる (`edited` で検索語に反映される)
                return false;
            }
            self.entry_backspace();
            self.on_minibuffer_edited();
            return true;
        }
        let Some(mut is) = self.search.isearch.take() else {
            return false;
        };
        if self.is_mb_key(key, |k| k.next) {
            is.next(self.tabs[i].ed.text());
        } else if self.is_mb_key(key, |k| k.prev) {
            is.prev(self.tabs[i].ed.text());
        } else if self.is_mb_key(key, |k| k.back) {
            is.backspace();
        } else if self.is_mb_key(key, |k| k.cancel) {
            self.search.isearch = Some(is);
            self.isearch_cancel();
            return true;
        } else if self.is_mb_key(key, |k| k.finish) {
            self.search.isearch = Some(is);
            self.isearch_finish();
            return true;
        } else if self.is_mb_key(key, |k| k.edit) {
            // Windows 風の C-v などは、検索を終えず入力欄の編集へ
            self.search.isearch = Some(is);
            return false;
        } else if plain_char(input).is_some() {
            // 入力欄に入力させる (IME を含む)
            self.search.isearch = Some(is);
            return false;
        } else {
            self.search.isearch = Some(is);
            return self.isearch_other(key, input, text);
        }
        self.search.isearch = Some(is);
        self.isearch_update();
        true
    }

    /// 移動キーなどで検索を終え、そのキーを通常のキー処理として実行する。
    fn isearch_other(&mut self, key: &str, input: KeyInput, text: &str) -> bool {
        let mods = key.starts_with("C-") || key.starts_with("M-");
        self.isearch_finish();
        if !mods {
            // 矢印キーなどは、検索を終えたうえで編集領域の既定の処理へ
            self.passthrough(input, key, text);
            self.refresh(true);
            return true;
        }
        let res = self.keymap.feed(key);
        match res.kind {
            ResultKind::Command => {
                if let Some(c) = res.command {
                    self.run_command(c);
                }
            }
            ResultKind::Prefix => self.set_echo(format!("{}-", res.keys)),
            ResultKind::Undefined => self.set_echo(format!("{} は未定義です", res.keys)),
            ResultKind::Passthrough => {}
        }
        self.refresh(false);
        true
    }

    /// 検索を確定する。カーソルは一致の位置 (前向きは末尾、後ろ向きは先頭)。
    fn isearch_finish(&mut self) {
        let Some(mut is) = self.search.isearch.take() else {
            return;
        };
        let off = is.finish();
        self.search.last_query = is.last_query.clone();
        self.search.mode = None;
        if let Some(i) = self.search_index() {
            let t = &mut self.tabs[i];
            t.ed.set_cursor(off);
            t.goal_x = None;
        }
        self.close_minibuffer();
        self.refresh(true);
    }

    /// 検索を取り消す。カーソルは検索を始めた位置に戻る。
    fn isearch_cancel(&mut self) {
        let Some(is) = self.search.isearch.take() else {
            return;
        };
        let off = is.cancel();
        self.search.last_query = is.last_query.clone();
        self.search.mode = None;
        if let Some(i) = self.search_index() {
            let t = &mut self.tabs[i];
            t.ed.set_cursor(off);
            t.goal_x = None;
        }
        self.close_minibuffer();
        self.keymap.reset();
        self.set_echo(MSG_ABORTED);
        self.refresh(true);
    }

    // ---- query-replace ----

    pub(crate) fn start_query_replace(&mut self) {
        self.end_active();
        if !self.refuse_if_unloaded() {
            return;
        }
        self.search.tab_id = self.tabs[self.cur].id;
        self.search.mode = Some(Mode::Needle);
        self.show_minibuffer(PROMPT_QR_NEEDLE, "");
    }

    /// 入力の段階 (置換する文字列 / 置換後の文字列) を終える。`msg` はエコーに出す。
    fn end_input(&mut self, msg: Option<&str>) {
        self.search.mode = None;
        self.close_minibuffer();
        self.keymap.reset();
        if let Some(m) = msg {
            self.set_echo(m);
        }
        self.refresh(false);
    }

    fn input_key(&mut self, key: &str) -> bool {
        if self.is_mb_key(key, |k| k.cancel) {
            self.end_input(Some(MSG_ABORTED));
            return true;
        }
        if self.is_mb_key(key, |k| k.back) && key != "DEL" {
            // C-h は BackSpace と同じ。選択があれば選択範囲、無ければ直前の 1 文字を消す
            self.entry_backspace();
            return true;
        }
        if !self.is_mb_key(key, |k| k.finish) {
            return false;
        }
        let text = self.entry_text();
        if self.search.mode == Some(Mode::Needle) {
            if text.is_empty() {
                self.end_input(Some(MSG_ABORTED));
                return true;
            }
            self.search.needle = text;
            self.search.mode = Some(Mode::Repl);
            self.show_minibuffer(PROMPT_QR_REPLACEMENT, "");
            return true;
        }
        let needle = std::mem::take(&mut self.search.needle);
        self.qr_start(&needle, &text);
        true
    }

    /// 入力欄に選択があるか。
    fn entry_has_selection(&self) -> bool {
        self.ui
            .upgrade()
            .is_some_and(|ui| ui.get_mb_cursor() != ui.get_mb_anchor())
    }

    /// 入力欄で BackSpace を押したのと同じ編集をする。
    fn entry_backspace(&mut self) {
        let Some(ui) = self.ui.upgrade() else { return };
        let text = ui.get_mb_text().to_string();
        let boundary = |mut b: usize| {
            b = b.min(text.len());
            while !text.is_char_boundary(b) {
                b -= 1;
            }
            b
        };
        let c = boundary(ui.get_mb_cursor().max(0) as usize);
        let a = boundary(ui.get_mb_anchor().max(0) as usize);
        let (s, e) = if c != a {
            (c.min(a), c.max(a))
        } else if c > 0 {
            let prev = text[..c].chars().next_back().map_or(0, char::len_utf8);
            (c - prev, c)
        } else {
            return;
        };
        let new = format!("{}{}", &text[..s], &text[e..]);
        ui.set_mb_text(new.into());
        ui.invoke_mb_set_cursor(s as i32);
    }

    fn qr_start(&mut self, needle: &str, repl: &str) {
        let Some(i) = self.search_index() else {
            self.end_input(None);
            return;
        };
        let ed = &self.tabs[i].ed;
        let q = QueryReplace::new(ed.text(), ed.cursor(), needle, repl);
        if q.done {
            self.search.mode = None;
            self.close_minibuffer();
            self.set_echo(q.message());
            self.refresh(false);
            return;
        }
        self.tabs[i].ed.begin_user_action();
        self.search.qr = Some(q);
        self.search.mode = Some(Mode::Confirm);
        if let Some(ui) = self.ui.upgrade() {
            ui.set_mb_read_only(true);
        }
        self.qr_show();
    }

    /// 確認のプロンプトを出し、今の一致を選択する。
    fn qr_show(&mut self) {
        let Some(q) = self.search.qr.as_ref() else {
            return;
        };
        let prompt = q.confirm_prompt();
        let cur = q.current;
        self.set_prompt(&prompt);
        self.set_entry("");
        match (cur, self.search_index()) {
            (Some((s, e)), Some(i)) => self.select_hit(i, s, e, false),
            _ => self.refresh(false),
        }
    }

    fn confirm_key(&mut self, key: &str, input: KeyInput) -> bool {
        let ch = plain_char(input).and_then(|c| c.to_lowercase().next());
        let Some(mut q) = self.search.qr.take() else {
            return true;
        };
        let mut edits: Vec<(usize, usize, String)> = Vec::new();
        if matches!(ch, Some('y' | ' ')) {
            edits.extend(q.replace());
        } else if ch == Some('n') || self.is_mb_key(key, |k| k.back) {
            q.skip();
        } else if ch == Some('!') {
            edits = q.replace_all();
        } else if ch == Some('q') || self.is_mb_key(key, |k| k.confirm_quit) {
            q.quit();
        } else {
            self.search.qr = Some(q);
            return true; // ほかのキーは受けるだけ
        }
        if !edits.is_empty()
            && let Some(i) = self.search_index()
        {
            self.tabs[i].ed.apply_replacements(&edits);
            self.tabs[i].goal_x = None;
        }
        let done = q.done;
        self.search.qr = Some(q);
        if done {
            self.qr_finish();
        } else {
            self.qr_show();
        }
        true
    }

    /// 置換を終える。undo のまとまりを閉じ、カーソルは今の位置に置く。
    fn qr_finish(&mut self) {
        let Some(q) = self.search.qr.take() else {
            return;
        };
        self.search.mode = None;
        if let Some(i) = self.search_index() {
            let t = &mut self.tabs[i];
            t.ed.end_user_action();
            t.ed.collapse_selection();
            t.goal_x = None;
        }
        self.close_minibuffer();
        self.keymap.reset();
        self.set_echo(q.message());
        self.refresh(true);
    }
}
