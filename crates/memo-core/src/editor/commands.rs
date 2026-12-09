//! 表示行に依存しない編集のコマンド (元の `memo/commands.py` と `window.run_command`)。
//!
//! 次のコマンドは表示行 (折り返し後の行) に依存するので、ここには無い。UI が `move_to` などで作る。
//! `next-line`, `previous-line`, `scroll-up`, `scroll-down` (`run_command` は `None` を返す)。

use super::{
    Editor, KillAppend, MSG_BUFFER_END, MSG_BUFFER_START, MSG_CANNOT_REDO, MSG_CANNOT_UNDO,
    MSG_CLIPBOARD_EMPTY, MSG_COPIED, MSG_MARK_SET, MSG_NO_MARK, MSG_QUIT, Outcome,
};
use crate::keymap::Scheme;

/// コマンドを実行する文脈 (元の `Context`)。
#[derive(Debug, Clone, Copy)]
pub struct CommandCtx<'a> {
    pub scheme: Scheme,
    /// クリップボードの文字列。`yank` を実行するときだけ UI が読んで渡す。無い・空なら空のメッセージ。
    pub clipboard: Option<&'a str>,
}

impl<'a> CommandCtx<'a> {
    pub fn new(scheme: Scheme) -> Self {
        CommandCtx {
            scheme,
            clipboard: None,
        }
    }

    pub fn with_clipboard(mut self, text: Option<&'a str>) -> Self {
        self.clipboard = text;
        self
    }
}

impl Editor {
    /// C-k の追記をやめる。
    pub fn reset_kill_append(&mut self) {
        self.kill_append = None;
    }

    /// コマンド名で実行する。`kill-line` 以外のコマンドを実行する (ウィンドウのコマンドも含む) たびに、
    /// UI はこれを呼ぶこと (C-k の追記をやめるため。元の `run_command` の規則)。
    /// このモデルで扱わないコマンド (表示行の移動、スクロール、ファイル操作など) は `None`。
    pub fn run_command(&mut self, name: &str, ctx: &CommandCtx) -> Option<Outcome> {
        if name != "kill-line" {
            self.kill_append = None;
        }
        Some(match name {
            "forward-char" => self.forward_char(),
            "backward-char" => self.backward_char(),
            "beginning-of-line" => self.beginning_of_line(),
            "end-of-line" => self.end_of_line(),
            "beginning-of-buffer" => self.beginning_of_buffer(),
            "end-of-buffer" => self.end_of_buffer(),
            "set-mark" => self.set_mark(),
            "select-all" => self.select_all(ctx.scheme),
            "keyboard-quit" => self.keyboard_quit(ctx.scheme),
            "kill-region" => self.kill_region(ctx.scheme),
            "copy-region" => self.copy_region(ctx.scheme),
            "newline" => self.newline_command(),
            "kill-line" => self.kill_line(),
            "delete-char" => self.delete_char(),
            "delete-backward-char" => self.delete_backward_char(),
            "insert-tab" => self.insert_tab(),
            "yank" => self.yank(ctx),
            "undo" => self.undo_command(),
            "redo" => self.redo_command(),
            _ => return None,
        })
    }

    // ---- 移動 ----

    /// マークが有効なあいだは選択を広げる。
    fn move_cmd(&mut self, pos: usize) -> Outcome {
        self.move_to(pos, self.mark_active);
        Outcome::scrolled()
    }

    /// 1 書記素進む。
    pub fn forward_char(&mut self) -> Outcome {
        let p = self.next_boundary(self.cursor);
        self.move_cmd(p)
    }

    /// 1 書記素戻る。
    pub fn backward_char(&mut self) -> Outcome {
        let p = self.prev_boundary(self.cursor);
        self.move_cmd(p)
    }

    /// 論理行の先頭へ。
    pub fn beginning_of_line(&mut self) -> Outcome {
        let p = self.line_start(self.line_of(self.cursor));
        self.move_cmd(p)
    }

    /// 論理行の末尾 (改行の手前) へ。
    pub fn end_of_line(&mut self) -> Outcome {
        let p = self.line_end(self.line_of(self.cursor));
        self.move_cmd(p)
    }

    pub fn beginning_of_buffer(&mut self) -> Outcome {
        self.move_cmd(0)
    }

    pub fn end_of_buffer(&mut self) -> Outcome {
        let p = self.len();
        self.move_cmd(p)
    }

    // ---- マーク・リージョン ----

    pub fn set_mark(&mut self) -> Outcome {
        self.mark = self.cursor;
        self.mark_ever_set = true;
        self.mark_active = true;
        self.anchor = self.cursor;
        Outcome::message(MSG_MARK_SET)
    }

    /// Emacs 風はマークを最後、カーソルを先頭に置いて全体を選択する (mark-whole-buffer)。
    /// Windows 風はマークを使わず、全体を選択するだけ (カーソルは先頭)。
    pub fn select_all(&mut self, scheme: Scheme) -> Outcome {
        let end = self.len();
        if scheme == Scheme::Windows {
            self.mark_active = false;
        } else {
            self.mark = end;
            self.mark_ever_set = true;
            self.mark_active = true;
        }
        self.anchor = end;
        self.cursor = 0;
        self.history.break_typing();
        Outcome::scrolled()
    }

    /// C-g のうちリージョンの部分。ミニバッファや検索を閉じるのは UI が先にやる。
    /// Windows 風の ESC は押すたびに「中断」と出さない。
    pub fn keyboard_quit(&mut self, scheme: Scheme) -> Outcome {
        self.deactivate_region();
        if scheme == Scheme::Windows {
            Outcome::default()
        } else {
            Outcome::message(MSG_QUIT)
        }
    }

    pub fn kill_region(&mut self, scheme: Scheme) -> Outcome {
        if !self.is_loaded() {
            return Outcome::default();
        }
        let (s, e) = if scheme == Scheme::Windows {
            match self.selection() {
                Some(r) => r,
                None => return Outcome::default(),
            }
        } else {
            match self.region_bounds() {
                Some(r) => r,
                None => return Outcome::message(MSG_NO_MARK),
            }
        };
        let text = self.slice_string(s, e);
        self.replace_range(s, e, "");
        self.deactivate_region();
        Outcome {
            clipboard: Some(text),
            scroll: true,
            ..Outcome::default()
        }
    }

    pub fn copy_region(&mut self, scheme: Scheme) -> Outcome {
        let (s, e) = if scheme == Scheme::Windows {
            match self.selection() {
                Some(r) => r,
                None => return Outcome::default(),
            }
        } else {
            match self.region_bounds() {
                Some(r) => r,
                None => {
                    self.deactivate_region(); // 空のリージョンでもマークを解除する
                    return Outcome::message(MSG_NO_MARK);
                }
            }
        };
        let text = self.slice_string(s, e);
        self.deactivate_region();
        Outcome {
            message: Some(MSG_COPIED),
            clipboard: Some(text),
            scroll: false,
        }
    }

    // ---- 編集 ----

    /// カーソル位置に改行を入れる (選択は置き換えない。元の `newline`)。
    pub fn newline_command(&mut self) -> Outcome {
        if !self.is_loaded() {
            return Outcome::default();
        }
        self.begin_user_action();
        self.edit(self.cursor, self.cursor, "\n");
        self.end_user_action();
        self.deactivate_region();
        Outcome::scrolled()
    }

    /// カーソルから行末まで (行末なら改行) を kill する。直前も C-k で、そのあと何も変わっていなければ
    /// 前の kill に追記する (クリップボードには累積した文字列を書く)。
    pub fn kill_line(&mut self) -> Outcome {
        if !self.is_loaded() {
            return Outcome::default();
        }
        let start = self.cursor;
        if start >= self.len() {
            return Outcome::message(MSG_BUFFER_END);
        }
        let end = if self.rope.char(start) == '\n' {
            start + 1
        } else {
            self.line_end(self.line_of(start))
        };
        let mut text = self.slice_string(start, end);
        if let Some(st) = &self.kill_append
            && st.pos == start
            && st.counter == self.change_counter
        {
            text.insert_str(0, &st.text);
        }
        self.replace_range(start, end, "");
        self.deactivate_region();
        self.kill_append = Some(KillAppend {
            pos: start,
            counter: self.change_counter,
            text: text.clone(),
        });
        Outcome {
            clipboard: Some(text),
            scroll: true,
            ..Outcome::default()
        }
    }

    /// カーソルの位置の 1 書記素を消す (選択があっても、その 1 書記素だけ)。
    pub fn delete_char(&mut self) -> Outcome {
        if !self.is_loaded() {
            return Outcome::default();
        }
        if self.cursor >= self.len() {
            return Outcome::message(MSG_BUFFER_END);
        }
        let end = self.next_boundary(self.cursor);
        self.replace_range(self.cursor, end, "");
        self.deactivate_region();
        Outcome::scrolled()
    }

    /// 選択があればそれを消し、無ければ直前の 1 書記素を消す。
    pub fn delete_backward_char(&mut self) -> Outcome {
        if !self.is_loaded() {
            return Outcome::default();
        }
        if let Some((s, e)) = self.selection() {
            self.replace_range(s, e, "");
        } else {
            if self.cursor == 0 {
                return Outcome::message(MSG_BUFFER_START);
            }
            let start = self.prev_boundary(self.cursor);
            self.replace_range(start, self.cursor, "");
        }
        self.deactivate_region();
        Outcome::scrolled()
    }

    /// 行頭から `pos` までの表示桁 (TAB は次のタブ位置まで進む)。
    fn visual_column(&self, pos: usize) -> usize {
        let start = self.line_start(self.line_of(pos));
        let w = self.tab_width.max(1);
        self.rope.slice(start..pos).chars().fold(0, |col, c| {
            if c == '\t' {
                col + w - col % w
            } else {
                col + 1
            }
        })
    }

    /// TAB キー (GtkSourceView 5) と同じ。複数行の選択は字下げ、そうでなければ TAB を入れる
    /// (選択は置き換える)。`insert_spaces` なら次のタブ位置まで空白を入れる。
    /// どちらも最後にリージョンを解除して選択を畳む (元の版も字下げのあとに `deactivate_region` を呼ぶ)。
    pub fn insert_tab(&mut self) -> Outcome {
        if !self.is_loaded() {
            return Outcome::default();
        }
        let w = self.tab_width.max(1);
        if let Some((s, e)) = self.selection()
            && self.indent_on_tab
        {
            let first = self.line_of(s);
            let mut last = self.line_of(e);
            if e == self.line_start(last) && last > first {
                last -= 1; // 終端が行頭ならその行は数えない
            }
            if last > first {
                let unit = if self.insert_spaces {
                    " ".repeat(w)
                } else {
                    "\t".to_string()
                };
                self.begin_user_action();
                for line in (first..=last).rev() {
                    let ls = self.line_start(line);
                    if ls == self.line_end(line) {
                        continue; // 空行には字下げしない
                    }
                    let ed = self.replace_raw(ls, 0, &unit);
                    self.history.record(ed);
                }
                self.end_user_action();
                self.deactivate_region();
                return Outcome::scrolled();
            }
        }
        self.begin_user_action();
        let (s, e) = self.selection().unwrap_or((self.cursor, self.cursor));
        let text = if self.insert_spaces {
            // 選択を消した後の位置で数える
            let col = self.visual_column(s);
            " ".repeat(w - col % w)
        } else {
            "\t".to_string()
        };
        self.edit(s, e, &text);
        self.end_user_action();
        self.deactivate_region();
        Outcome::scrolled()
    }

    /// 文字列を貼り付ける。`replace_selection` なら選択を置き換える (1 回の undo)。
    /// 空ならクリップボードが空のメッセージだけ。リージョンを解除する。
    pub fn paste(&mut self, text: &str, replace_selection: bool) -> Outcome {
        if !self.is_loaded() {
            return Outcome::default();
        }
        if text.is_empty() {
            return Outcome::message(MSG_CLIPBOARD_EMPTY);
        }
        self.begin_user_action();
        let (s, e) = match self.selection() {
            Some(r) if replace_selection => r,
            _ => (self.cursor, self.cursor),
        };
        self.edit(s, e, text);
        self.end_user_action();
        self.deactivate_region();
        Outcome::scrolled()
    }

    /// 右クリックの貼り付け。選択があれば置き換える (両方の OS で同じ)。
    pub fn paste_at_click(&mut self, text: &str) -> Outcome {
        self.paste(text, true)
    }

    /// C-y / C-v。Emacs 風は選択を置き換えず、Windows 風は置き換える。
    pub fn yank(&mut self, ctx: &CommandCtx) -> Outcome {
        self.paste(ctx.clipboard.unwrap_or(""), ctx.scheme == Scheme::Windows)
    }

    pub fn undo_command(&mut self) -> Outcome {
        if !self.is_loaded() {
            return Outcome::default();
        }
        if self.undo() {
            Outcome::scrolled()
        } else {
            Outcome::message(MSG_CANNOT_UNDO)
        }
    }

    pub fn redo_command(&mut self) -> Outcome {
        if !self.is_loaded() {
            return Outcome::default();
        }
        if self.redo() {
            Outcome::scrolled()
        } else {
            Outcome::message(MSG_CANNOT_REDO)
        }
    }

    // ---- 置換の適用 ----

    /// `QueryReplace` が返した `(s, e, 置換後)` を順に適用する。各編集の位置は、前の編集を適用した後の
    /// 文書での位置 (`replace` は 1 件、`replace_all` は全件)。1 件ごとにカーソルを置換後の末尾に置く。
    /// 全体を 1 つのまとまりにしたいときは、前後を `begin_user_action` / `end_user_action` で囲む
    /// (囲まなくても、この呼び出し全体が 1 つのまとまりになる)。リージョンの状態は変えない。
    pub fn apply_replacements(&mut self, edits: &[(usize, usize, String)]) {
        if !self.is_loaded() {
            return;
        }
        self.begin_user_action();
        for (s, e, r) in edits {
            self.edit(*s, *e, r);
        }
        self.end_user_action();
    }

    // ---- マウス ----

    /// 左ボタンを離したときにクリップボードへ入れる文字列 (選択が空なら None)。
    pub fn selection_release_text(&self) -> Option<String> {
        self.selected_text().filter(|t| !t.is_empty())
    }
}
