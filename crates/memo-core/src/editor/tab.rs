//! タブとしての状態: 見出し、読み込み・再読み込み、保存後の状態、無名タブの自動保存の判定。
//! (元の `memo/tab.py`。時計とファイルの入出力は持たず、時刻は引数で受け取る。)

use std::path::PathBuf;

use ropey::Rope;

use super::{Editor, normalize_newlines};
use crate::textio::{DiskStamp, Document, Newline, TextEncoding};

/// 自動保存のデバウンス (最後の変更からこれだけ待つ)。ミリ秒。
pub const AUTOSAVE_MS: u64 = 1000;
/// 無名タブの見出しに使う文字数。
pub const TITLE_LEN: usize = 20;
/// タブのラベルを省略せずに出せる文字数。
pub const TAB_LABEL_MAX: usize = 24;

/// 最後の変更から `AUTOSAVE_MS` 経ったか。時刻はミリ秒 (基準は呼び出し側で一貫していればよい)。
pub fn autosave_due(last_change_ms: Option<u64>, now_ms: u64) -> bool {
    last_change_ms.is_some_and(|t| now_ms.saturating_sub(t) >= AUTOSAVE_MS)
}

/// 自動保存で何をするか (元の `_autosave`)。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AutosavePlan {
    /// 何もしない (名前付きタブ、または中身が空でまだ保存先が無い無名タブ)。
    Nothing,
    /// 保存先を決めて (`storage` の無名メモの名前) 書く。`untitled_path` に入れてから書くこと。
    CreateAndWrite,
    /// `untitled_path` に書く (LF、BOM 無し、UTF-8)。
    Write,
}

/// 自動保存のデバウンスの状態。
#[derive(Debug, Clone, Default)]
pub struct AutosaveTimer {
    seen_counter: u64,
    last_change_ms: Option<u64>,
}

/// タブのラベルを `TAB_LABEL_MAX` 文字までにする。超えたら末尾を `…` にして 24 文字にする。
pub fn ellipsize_label(title: &str) -> String {
    if title.chars().count() <= TAB_LABEL_MAX {
        return title.to_string();
    }
    let mut s: String = title.chars().take(TAB_LABEL_MAX - 1).collect();
    s.push('…');
    s
}

/// ステータスバーの改行コード。
pub fn newline_label(newline: Newline) -> &'static str {
    match newline {
        Newline::Lf => "LF",
        Newline::Crlf => "CRLF",
    }
}

/// ステータスバーの文字コード。
pub fn encoding_label(encoding: TextEncoding) -> &'static str {
    match encoding {
        TextEncoding::Utf8 => "UTF-8",
        TextEncoding::Cp932 => "Shift_JIS",
    }
}

/// Python の `str.strip()` が空白とみなす文字 (Rust の `char::is_whitespace` に FS・GS・RS・US を足したもの)。
fn is_py_space(c: char) -> bool {
    c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c)
}

impl Editor {
    // ---- 見出し ----

    /// 見出し。名前付きならファイル名、無名なら本文の最初の空でない行 (前後の空白を除いた先頭 20 文字)。
    /// どちらも無ければ `無題`。
    pub fn title(&self) -> String {
        if let Some(p) = &self.path {
            return p
                .file_name()
                .map_or_else(|| p.to_string_lossy(), |n| n.to_string_lossy())
                .into_owned();
        }
        for i in 0..self.line_count() {
            let start = self.line_start(i);
            let end = self.line_end(i);
            let line = self.rope.slice(start..end);
            let n = line.len_chars();
            let Some(first) = line.chars().position(|c| !is_py_space(c)) else {
                continue;
            };
            // 後ろの空白を除く (末尾から数える)。
            let trailing = line
                .chars_at(n)
                .reversed()
                .take_while(|&c| is_py_space(c))
                .count();
            return line
                .slice(first..n - trailing)
                .chars()
                .take(TITLE_LEN)
                .collect();
        }
        "無題".to_string()
    }

    /// タブに出す見出し。名前付きで変更があれば先頭に `*` を付ける (無名には付けない)。
    pub fn display_title(&self) -> String {
        if self.path.is_some() && self.modified() {
            format!("*{}", self.title())
        } else {
            self.title()
        }
    }

    /// 開くファイルに使い回せる空の無名タブか (名前なし・保存先なし・本文が空・未変更)。
    pub fn is_reusable_blank(&self) -> bool {
        self.path.is_none() && self.untitled_path.is_none() && self.is_empty() && !self.modified()
    }

    // ---- 読み込み ----

    /// 本文を `text` に入れ替える (元に戻せない操作)。履歴を捨て、未変更にし、カーソルを先頭に置く。
    /// `text` の `\r\n` は `\n` にする。マークの状態 (`mark_active`) は変えない。
    pub fn load(&mut self, text: &str) {
        let text = normalize_newlines(text);
        self.rope = Rope::from_str(&text);
        self.text_cache.take();
        self.change_counter += 1;
        self.cursor = 0;
        self.anchor = 0;
        self.mark = 0;
        self.kill_append = None;
        self.reset_history();
        self.cancel_autosave();
    }

    /// 開いたファイルの文書。`doc` の改行・BOM・文字コードを引き継ぐ。
    /// `stamp` は読む前に取ったディスクの状態。
    pub fn from_file(path: PathBuf, doc: &Document, stamp: Option<DiskStamp>) -> Self {
        let mut e = Editor::new(doc.newline);
        e.path = Some(path);
        e.bom = doc.bom;
        e.encoding = doc.encoding;
        e.load(&doc.text);
        e.disk_stamp = stamp;
        e
    }

    /// 自動保存の無名ファイルから復元した文書。改行コードは `newline` (新しい文書の既定)。
    pub fn from_untitled(path: PathBuf, doc: &Document, newline: Newline) -> Self {
        let mut e = Editor::new(newline);
        e.untitled_path = Some(path);
        e.load(&doc.text);
        e
    }

    /// 読み直した文書で入れ直す。カーソルは元の行・桁 (行が無ければ末尾、桁は行末に丸める)。
    pub fn reload(&mut self, doc: &Document, stamp: Option<DiskStamp>) {
        let (line, col) = self.line_col(self.cursor);
        self.newline = doc.newline;
        self.bom = doc.bom;
        self.encoding = doc.encoding;
        self.load(&doc.text);
        let pos = self.pos_at(line, col);
        self.set_cursor(pos);
        self.disk_stamp = stamp;
    }

    // ---- 保存 ----

    /// 保存に成功した後の状態にする。`new_path` があれば名前を付けて保存 (または保存先の変更) で、
    /// 名前を付け替えて自動保存を止め、無名の保存先を外す。外した無名ファイルのパスを返す
    /// (呼び出し側が削除する)。未変更にして入力のまとめを切る。
    pub fn saved(
        &mut self,
        new_path: Option<PathBuf>,
        stamp: Option<DiskStamp>,
    ) -> Option<PathBuf> {
        let mut orphan = None;
        if let Some(p) = new_path {
            self.path = Some(p);
            self.cancel_autosave();
            orphan = self.untitled_path.take();
        }
        self.disk_stamp = stamp;
        self.mark_saved();
        orphan
    }

    /// 元のファイルが無くなったときなど、内容と履歴を残して無名タブにする。
    /// その後 `autosave_plan` に従ってすぐ無名タブのファイルに書く。
    pub fn to_untitled(&mut self, newline: Newline) {
        self.path = None;
        self.disk_stamp = None;
        self.newline = newline;
        self.bom = false;
        self.encoding = TextEncoding::Utf8;
        self.cancel_autosave();
    }

    /// 無名の保存先を外す (閉じるとき)。外したパスを返す (呼び出し側が削除する)。自動保存は止める。
    pub fn discard_untitled(&mut self) -> Option<PathBuf> {
        self.cancel_autosave();
        self.untitled_path.take()
    }

    // ---- 自動保存 ----

    /// 今の状態での自動保存の内容。
    pub fn autosave_plan(&self) -> AutosavePlan {
        if self.path.is_some() {
            AutosavePlan::Nothing
        } else if self.untitled_path.is_none() {
            if self.is_empty() {
                AutosavePlan::Nothing
            } else {
                AutosavePlan::CreateAndWrite
            }
        } else {
            AutosavePlan::Write
        }
    }

    /// 自動保存を待っているか (変更があって、まだ書いていない無名タブ)。
    pub fn has_pending_autosave(&self) -> bool {
        self.autosave.last_change_ms.is_some()
    }

    /// 自動保存を取りやめる。
    pub fn cancel_autosave(&mut self) {
        self.autosave.last_change_ms = None;
        self.autosave.seen_counter = self.change_counter;
    }

    /// 待たずに今すぐ書くための内容 (待ちは取りやめる)。
    pub fn flush_autosave(&mut self) -> AutosavePlan {
        self.cancel_autosave();
        self.autosave_plan()
    }

    /// 次に `autosave_poll` を呼ぶべき時刻 (ミリ秒)。待っていなければ None。
    pub fn autosave_deadline(&self) -> Option<u64> {
        self.autosave.last_change_ms.map(|t| t + AUTOSAVE_MS)
    }

    /// 時刻 `now_ms` に呼ぶ。本文が変わっていれば、その時刻を最後の変更として記録する (無名タブだけ)。
    /// 最後の変更から `AUTOSAVE_MS` 経っていれば、待ちを終えて自動保存の内容を返す。
    /// 編集のたびに呼べば、デバウンスの起点が変更の時刻になる。
    pub fn autosave_poll(&mut self, now_ms: u64) -> AutosavePlan {
        if self.path.is_some() {
            self.cancel_autosave();
            return AutosavePlan::Nothing;
        }
        if self.change_counter != self.autosave.seen_counter {
            self.autosave.seen_counter = self.change_counter;
            self.autosave.last_change_ms = Some(now_ms);
        }
        if autosave_due(self.autosave.last_change_ms, now_ms) {
            self.autosave.last_change_ms = None;
            return self.autosave_plan();
        }
        AutosavePlan::Nothing
    }
}
