//! 文書のモデル (本文、カーソル、マーク、undo のまとまり、kill-line の追記)。
//!
//! 元の版では GtkSourceBuffer / GtkSourceView と `memo/tab.py` / `memo/commands.py` が担っていたものを、
//! GUI に依存しない `Editor` 1 つにまとめた。UI は `Editor` の状態を描き、キーを `run_command` などに渡す。
//!
//! # 位置
//!
//! 公開 API の位置は、すべて **文字 (Unicode スカラ値) の位置**。元の版 (GTK のオフセット) と同じ。
//! - `line_col` / `status_pos`: 行と桁 (桁は文字数)。ステータスバーの `行 N, 列 M` は `status_pos`。
//! - `char_to_byte` / `byte_to_char`: UTF-8 のバイト位置との変換 (Slint の `TextInput` などに渡すとき)。
//!
//! # 本文
//!
//! 本文は ropey (`default-features = false`) で持つ。行の区切りは `\n` だけ。メモリ上の本文は
//! CRLF を LF にそろえてあり (`load` と挿入で `\r\n` を `\n` にする)、単独の `\r` はふつうの 1 文字。
//! 検索のために全文が欲しいときは `text()` を使う。`String` をキャッシュし、編集で捨てるので、
//! 編集の無いあいだ (isearch の連続した打鍵など) は 1 回しか作らない。
//!
//! # 選択・マーク・リージョン
//!
//! GTK のバッファと同じく、カーソル (`insert`) と選択の反対側 (`selection_bound`、ここでは `anchor`)
//! を持つ。`anchor == cursor` なら選択なし。それとは別に Emacs のマークとその状態を持つ。
//! - `mark_active` (C-SPC と C-x h で立つ) の間、移動は選択を広げる (`anchor` を動かさない)。
//! - `region_bounds`: 選択があればそれ、なければ (一度でもマークを置いていて) マークからカーソルまで、
//!   それも空なら無し。
//! - `mark_active` が下りる場面: 文字の入力 (`type_text`)、C-g (`keyboard_quit`)、左クリックの press
//!   (`primary_press`)、kill / copy / newline / delete / insert-tab / 貼り付けの各コマンドの後。
//!   undo / redo と query-replace、isearch の選択は下ろさない。
//!
//! # undo
//!
//! 自前の履歴 (`history.rs`)。編集 1 回は (位置, 消した文字列, 入れた文字列) の記録で、
//! `begin_user_action` / `end_user_action` (入れ子にできる) のあいだの編集が 1 つのまとまりになる。
//! 1 文字ずつの入力 (`type_text` の 1 文字) は、直前の入力のまとまりの続きにカーソルがあるあいだ
//! 同じまとまりにまとめる。ほかのコマンド・カーソルの移動・保存・undo / redo が挟まると切れる。
//!
//! `modified` は「保存した時点の状態」と今の状態の比較なので、undo で保存時点まで戻ると未変更に戻る。
//! `load` / `reload` は元に戻せない操作で、履歴を捨てる。
//!
//! # 未読み込みのタブ (remote-ssh)
//!
//! セッションから復元したリモートのタブは、接続せず `LoadState::Unloaded` で作り、本文にプレースホルダを
//! 入れる (`Editor::unloaded_remote`)。`Loaded` 以外のあいだ、本文は編集できない: `type_text`、
//! `replace_range`、`delete_selection`、`apply_replacements`、undo / redo と、編集のコマンド (kill、削除、
//! 改行、タブ、貼り付け) は何もしない。移動、選択、コピーはできる (UI は読み取り専用で描けばよい)。
//! 未変更で、保存できず (`NOT_LOADED_MSG`)、自動保存と外部変更の確認の対象にならない。
//! `fill_loaded` で本文を入れると `Loaded` になり、`pending_cursor` の位置にカーソルを置く。

use std::cell::OnceCell;
use std::path::PathBuf;

use ropey::Rope;
use unicode_segmentation::UnicodeSegmentation;

use crate::location::{DocPath, RemoteLocation};
use crate::textio::{DiskStamp, Newline, TextEncoding};

mod commands;
mod history;
mod tab;
#[cfg(test)]
mod tests;

pub use commands::CommandCtx;
pub use tab::{
    AUTOSAVE_MS, AutosavePlan, AutosaveTimer, LoadState, NOT_LOADED_MSG, NOT_LOADED_USE_MSG,
    TAB_LABEL_MAX, TITLE_LEN, autosave_due, ellipsize_label, encoding_label, new_file_newline,
    new_file_newline_here, newline_label,
};

use history::History;

/// コマンドが出すメッセージ (元の版と同じ文言)。
pub const MSG_MARK_SET: &str = "マークを設定しました";
pub const MSG_COPIED: &str = "コピーしました";
pub const MSG_NO_MARK: &str = "マークが設定されていません";
pub const MSG_CLIPBOARD_EMPTY: &str = "クリップボードが空です";
pub const MSG_BUFFER_END: &str = "バッファの末尾です";
pub const MSG_BUFFER_START: &str = "バッファの先頭です";
pub const MSG_CANNOT_UNDO: &str = "これ以上元に戻せません";
pub const MSG_CANNOT_REDO: &str = "これ以上やり直せません";
pub const MSG_QUIT: &str = "中断";

/// 書記素を探すとき、カーソルの前後に切り出す最大の文字数 (長い 1 行でも 1 打鍵を軽くするため)。
const GRAPHEME_WINDOW: usize = 256;

/// コマンドを実行した結果。UI が反映する。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Outcome {
    /// エコーエリアに出すメッセージ。
    pub message: Option<&'static str>,
    /// クリップボードに書く文字列 (Windows の CRLF 化は UI 側で行う)。
    pub clipboard: Option<String>,
    /// カーソルが見える位置までスクロールする (元の `scroll_mark_onscreen`)。
    pub scroll: bool,
}

impl Outcome {
    fn message(msg: &'static str) -> Self {
        Outcome {
            message: Some(msg),
            ..Outcome::default()
        }
    }

    fn scrolled() -> Self {
        Outcome {
            scroll: true,
            ..Outcome::default()
        }
    }
}

/// C-k の追記の状態 (元の `kill_append_state`)。
#[derive(Debug, Clone)]
struct KillAppend {
    /// kill した位置。
    pos: usize,
    /// kill の直後の `change_counter`。
    counter: u64,
    /// ここまでに kill した文字列。
    text: String,
}

/// 1 つのタブの文書。
pub struct Editor {
    rope: Rope,
    text_cache: OnceCell<String>,
    cursor: usize,
    /// 選択の反対側。選択が無ければ `cursor` と同じ。
    anchor: usize,
    mark: usize,
    mark_ever_set: bool,
    mark_active: bool,
    history: History,
    change_counter: u64,
    kill_append: Option<KillAppend>,
    autosave: AutosaveTimer,

    /// 開いているファイル。無名なら None。リモートのタブは `DocPath::Remote`。
    pub path: Option<DocPath>,
    /// リモートのタブ: サーバーで解決した実際の場所 (同じ場所の判定用)。読み込みか保存の後に UI が入れる。
    /// `to_untitled` と `saved` (名前の付け替え) で None に戻る。
    pub remote_real: Option<RemoteLocation>,
    /// 読み込みの状態。`Loaded` 以外のあいだは本文がプレースホルダで、編集できない
    /// (編集系のメソッドとコマンドはすべて何もしない)。`tab.rs` の `LoadState` を参照。
    load_state: LoadState,
    /// 未読み込みのあいだのカーソルの位置 (読み込んだら戻す。session.json の `cursor`)。
    pending_cursor: usize,
    /// 無名タブの自動保存先。
    pub untitled_path: Option<PathBuf>,
    pub newline: Newline,
    pub bom: bool,
    pub encoding: TextEncoding,
    /// 読み込み・保存の後のディスク上の状態。
    pub disk_stamp: Option<DiskStamp>,
    /// TAB の代わりに空白を入れる (GtkSourceView の既定は false)。
    pub insert_spaces: bool,
    /// TAB の幅 (GtkSourceView の既定は 8)。
    pub tab_width: usize,
    /// 複数行の選択で TAB を押すと字下げする (GtkSourceView の既定は true)。
    pub indent_on_tab: bool,
}

/// `\r\n` を `\n` にする。単独の `\r` はそのまま。
pub(crate) fn normalize_newlines(s: &str) -> std::borrow::Cow<'_, str> {
    if s.contains("\r\n") {
        std::borrow::Cow::Owned(s.replace("\r\n", "\n"))
    } else {
        std::borrow::Cow::Borrowed(s)
    }
}

/// 位置 `p` が、`pos` から `rm` 文字の削除と、その後の `pos` への `n` 文字の挿入で動く先。
/// `right` は右の重力 (挿入位置にあるとき、挿入した文字の後ろへ動く)。
fn adjust(p: usize, pos: usize, rm: usize, n: usize, right: bool) -> usize {
    let p = if p >= pos + rm {
        p - rm
    } else if p > pos {
        pos
    } else {
        p
    };
    if p > pos || (p == pos && right) {
        p + n
    } else {
        p
    }
}

impl Default for Editor {
    fn default() -> Self {
        Editor::new(Newline::Lf)
    }
}

impl Editor {
    /// 空の文書。改行コードは `newline`。
    pub fn new(newline: Newline) -> Self {
        Editor {
            rope: Rope::new(),
            text_cache: OnceCell::new(),
            cursor: 0,
            anchor: 0,
            mark: 0,
            mark_ever_set: false,
            mark_active: false,
            history: History::default(),
            change_counter: 0,
            kill_append: None,
            autosave: AutosaveTimer::default(),
            path: None,
            remote_real: None,
            load_state: LoadState::Loaded,
            pending_cursor: 0,
            untitled_path: None,
            newline,
            bom: false,
            encoding: TextEncoding::Utf8,
            disk_stamp: None,
            insert_spaces: false,
            tab_width: 8,
            indent_on_tab: true,
        }
    }

    /// 新しく作る文書 (改行コードは OS の既定。Windows は CRLF、Ubuntu は LF)。
    pub fn new_blank() -> Self {
        Editor::new(crate::osdep::default_newline_here())
    }

    /// 本文を `text` にした文書 (履歴なし・未変更)。テストと復元用。
    pub fn with_text(text: &str) -> Self {
        let mut e = Editor::default();
        e.load(text);
        e
    }

    // ---- 本文 ----

    /// 本文の文字数。
    pub fn len(&self) -> usize {
        self.rope.len_chars()
    }

    pub fn is_empty(&self) -> bool {
        self.rope.len_chars() == 0
    }

    /// 本文の全体 (メモリ上は LF)。編集まで同じ `String` を使い回す。
    pub fn text(&self) -> &str {
        self.text_cache.get_or_init(|| self.rope.to_string())
    }

    /// 描画用に ropey を直接見る (読み取りだけ)。
    pub fn rope(&self) -> &Rope {
        &self.rope
    }

    /// `[start, end)` の文字列。範囲は本文の長さに丸める。
    pub fn slice_string(&self, start: usize, end: usize) -> String {
        let end = end.min(self.len());
        let start = start.min(end);
        self.rope.slice(start..end).to_string()
    }

    /// 1 文字ずつ増える値。本文が変わるたびに増える (load、編集、undo、redo)。
    pub fn change_counter(&self) -> u64 {
        self.change_counter
    }

    // ---- 位置の変換 ----

    /// 行数 (末尾が改行なら、空の最終行も数える。GTK の `get_line_count` と同じ)。
    pub fn line_count(&self) -> usize {
        self.rope.len_lines()
    }

    /// `pos` のある行 (0 起点)。
    pub fn line_of(&self, pos: usize) -> usize {
        self.rope.char_to_line(pos.min(self.len()))
    }

    /// 行頭の文字位置。範囲外の行は本文の末尾。
    pub fn line_start(&self, line: usize) -> usize {
        if line >= self.line_count() {
            self.len()
        } else {
            self.rope.line_to_char(line)
        }
    }

    /// 行末 (改行の手前) の文字位置。範囲外の行は本文の末尾。
    pub fn line_end(&self, line: usize) -> usize {
        if line >= self.line_count() {
            return self.len();
        }
        let start = self.rope.line_to_char(line);
        let slice = self.rope.line(line);
        let mut n = slice.len_chars();
        if n > 0 && slice.char(n - 1) == '\n' {
            n -= 1;
        }
        start + n
    }

    /// 行の文字列 (改行を除く)。
    pub fn line_string(&self, line: usize) -> String {
        self.slice_string(self.line_start(line), self.line_end(line))
    }

    /// `pos` の (行, 桁)。どちらも 0 起点で、桁は文字数。
    pub fn line_col(&self, pos: usize) -> (usize, usize) {
        let pos = pos.min(self.len());
        let line = self.rope.char_to_line(pos);
        (line, pos - self.rope.line_to_char(line))
    }

    /// 行と桁から位置を求める。桁は行末に丸める。行が無ければ本文の末尾。
    pub fn pos_at(&self, line: usize, col: usize) -> usize {
        if line >= self.line_count() {
            return self.len();
        }
        (self.line_start(line) + col).min(self.line_end(line))
    }

    /// ステータスバーの `行 N, 列 M` の (N, M)。どちらも 1 起点。
    pub fn status_pos(&self) -> (usize, usize) {
        let (l, c) = self.line_col(self.cursor);
        (l + 1, c + 1)
    }

    /// 文字位置を UTF-8 のバイト位置にする (本文全体での位置)。
    pub fn char_to_byte(&self, pos: usize) -> usize {
        self.rope.char_to_byte(pos.min(self.len()))
    }

    /// UTF-8 のバイト位置を文字位置にする。文字の途中なら、その文字の位置。
    pub fn byte_to_char(&self, byte: usize) -> usize {
        self.rope.byte_to_char(byte.min(self.rope.len_bytes()))
    }

    /// 次の書記素の境界。末尾なら末尾。
    pub fn next_boundary(&self, pos: usize) -> usize {
        let len = self.len();
        if pos >= len {
            return len;
        }
        let end = (pos + GRAPHEME_WINDOW).min(len);
        let s = self.rope.slice(pos..end).to_string();
        let n = s.graphemes(true).next().map_or(1, |g| g.chars().count());
        pos + n
    }

    /// 前の書記素の境界。先頭なら先頭。
    pub fn prev_boundary(&self, pos: usize) -> usize {
        let pos = pos.min(self.len());
        if pos == 0 {
            return 0;
        }
        let start = pos.saturating_sub(GRAPHEME_WINDOW);
        let s = self.rope.slice(start..pos).to_string();
        let n = s
            .graphemes(true)
            .next_back()
            .map_or(1, |g| g.chars().count());
        pos - n
    }

    // ---- カーソル・選択・マーク ----

    pub fn cursor(&self) -> usize {
        self.cursor
    }

    /// 選択の反対側。選択が無ければカーソルと同じ。
    pub fn anchor(&self) -> usize {
        self.anchor
    }

    pub fn mark(&self) -> usize {
        self.mark
    }

    pub fn mark_ever_set(&self) -> bool {
        self.mark_ever_set
    }

    pub fn mark_active(&self) -> bool {
        self.mark_active
    }

    /// 選択範囲 (小さい方, 大きい方)。空なら None。
    pub fn selection(&self) -> Option<(usize, usize)> {
        (self.anchor != self.cursor)
            .then(|| (self.anchor.min(self.cursor), self.anchor.max(self.cursor)))
    }

    /// 選択範囲の文字列。
    pub fn selected_text(&self) -> Option<String> {
        self.selection().map(|(s, e)| self.slice_string(s, e))
    }

    /// kill / copy の対象。選択 → マークからカーソルまで → 無し の順。
    pub fn region_bounds(&self) -> Option<(usize, usize)> {
        if let Some(r) = self.selection() {
            return Some(r);
        }
        if self.mark_ever_set && self.mark != self.cursor {
            return Some((self.mark.min(self.cursor), self.mark.max(self.cursor)));
        }
        None
    }

    /// カーソルを `pos` に置いて選択を消す (GTK の `place_cursor`)。`mark_active` は変えない。
    pub fn set_cursor(&mut self, pos: usize) {
        self.cursor = pos.min(self.len());
        self.anchor = self.cursor;
        self.history.break_typing();
    }

    /// 選択する (`select_range`)。カーソルは `cursor` 側に置く。マウスでの選択、検索の一致の選択用。
    pub fn select_range(&mut self, anchor: usize, cursor: usize) {
        self.anchor = anchor.min(self.len());
        self.cursor = cursor.min(self.len());
        self.history.break_typing();
    }

    /// 検索の一致 `[s, e)` を選択する。前向きなら末尾、後ろ向きなら先頭にカーソルを置く。
    pub fn select_match(&mut self, s: usize, e: usize, backward: bool) {
        if backward {
            self.select_range(e, s);
        } else {
            self.select_range(s, e);
        }
    }

    /// カーソルを `pos` へ動かす。`extend` なら選択を広げる (`anchor` を残す)。
    pub fn move_to(&mut self, pos: usize, extend: bool) {
        self.cursor = pos.min(self.len());
        if !extend {
            self.anchor = self.cursor;
        }
        self.history.break_typing();
    }

    /// 選択を消す (カーソルはそのまま)。
    pub fn collapse_selection(&mut self) {
        self.anchor = self.cursor;
    }

    /// リージョンを解除する (元の `deactivate_region`)。選択も消す。
    pub fn deactivate_region(&mut self) {
        self.mark_active = false;
        self.anchor = self.cursor;
    }

    /// 左ボタンを押した。リージョンを解除する (選択はクリックで UI が動かす)。
    pub fn primary_press(&mut self) {
        self.mark_active = false;
    }

    // ---- 編集の下回り ----

    /// 本文を直接書き換える。履歴には記録しない。位置の補正とキャッシュの破棄だけ。
    fn replace_raw(&mut self, pos: usize, remove_len: usize, text: &str) -> history::Edit {
        let removed = if remove_len > 0 {
            let s = self.rope.slice(pos..pos + remove_len).to_string();
            self.rope.remove(pos..pos + remove_len);
            s
        } else {
            String::new()
        };
        let n = text.chars().count();
        if n > 0 {
            self.rope.insert(pos, text);
        }
        self.text_cache.take();
        self.change_counter += 1;
        self.cursor = adjust(self.cursor, pos, remove_len, n, true);
        self.anchor = adjust(self.anchor, pos, remove_len, n, false);
        self.mark = adjust(self.mark, pos, remove_len, n, false);
        self.history.touch_state();
        history::Edit {
            pos,
            removed,
            inserted: text.to_string(),
        }
    }

    /// まとまりの中で `[start, end)` を `text` に置き換える。カーソルは置き換えた文字列の後ろ。
    /// 必ず `begin_user_action` の中で呼ぶ。
    fn edit(&mut self, start: usize, end: usize, text: &str) {
        if !self.is_loaded() {
            return;
        }
        let text = normalize_newlines(text);
        let end = end.min(self.len());
        let start = start.min(end);
        let e = self.replace_raw(start, end - start, &text);
        self.history.record(e);
        self.cursor = start + text.chars().count();
        self.anchor = self.cursor;
    }

    /// `[start, end)` を 1 つのまとまりとして置き換える。カーソルは置き換えた文字列の後ろ。
    /// リージョンの状態は変えない。
    pub fn replace_range(&mut self, start: usize, end: usize, text: &str) {
        if !self.is_loaded() {
            return;
        }
        self.begin_user_action();
        self.edit(start, end, text);
        self.end_user_action();
    }

    /// 選択範囲を消す。消したら true。リージョンは解除する。
    /// (Windows 風の Delete キーなど、選択があるときの素の動き用。)
    pub fn delete_selection(&mut self) -> bool {
        if !self.is_loaded() {
            return false;
        }
        let Some((s, e)) = self.selection() else {
            return false;
        };
        self.replace_range(s, e, "");
        self.deactivate_region();
        true
    }

    /// 文字の入力 (キー入力や IME の確定)。選択があれば置き換える (1 つのまとまり)。
    /// リージョンを解除する。選択が無く 1 文字なら、直前の入力と同じまとまりにまとめる。
    pub fn type_text(&mut self, text: &str) {
        if !self.is_loaded() {
            return;
        }
        let text = normalize_newlines(text);
        if text.is_empty() {
            return;
        }
        let single = text.chars().count() == 1;
        let sel = self.selection();
        if sel.is_none() && single && self.history.can_extend_typing(self.cursor) {
            let e = self.replace_raw(self.cursor, 0, &text);
            self.anchor = self.cursor;
            self.history.extend_typing(e, self.cursor);
        } else {
            self.begin_user_action();
            let (s, e) = sel.unwrap_or((self.cursor, self.cursor));
            self.edit(s, e, &text);
            if sel.is_none() && single {
                self.history.mark_open_as_typing();
            }
            self.end_user_action();
            if sel.is_none() && single {
                self.history.set_typing_end(self.cursor);
            }
        }
        self.mark_active = false;
        self.anchor = self.cursor;
    }
}
