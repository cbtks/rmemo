//! 元の `tests/test_commands.py` を中心に、GUI (表示行) に依存しない動きを移したテスト。
//! 各テストの上に、元のテスト名を書いた。

use std::path::PathBuf;

use super::*;
use crate::keymap::Scheme;
use crate::location::DocPath;
use crate::search::QueryReplace;
use crate::textio::Document;

fn dp(p: &str) -> DocPath {
    DocPath::Local(PathBuf::from(p))
}

fn remote(p: &str) -> RemoteLocation {
    match DocPath::parse(p).unwrap() {
        DocPath::Remote(r) => r,
        DocPath::Local(_) => panic!("not remote"),
    }
}

/// 元の `make` / `run` / `read_clip` に当たる道具。メッセージとクリップボードを記録する。
struct T {
    ed: Editor,
    scheme: Scheme,
    msgs: Vec<String>,
    clip: Option<String>,
}

impl T {
    fn new(text: &str) -> T {
        T {
            ed: Editor::with_text(text),
            scheme: Scheme::Emacs,
            msgs: vec![],
            clip: None,
        }
    }

    fn win(text: &str) -> T {
        let mut t = T::new(text);
        t.scheme = Scheme::Windows;
        t
    }

    fn run(&mut self, names: &[&str]) {
        for n in names {
            let ctx = CommandCtx::new(self.scheme).with_clipboard(self.clip.as_deref());
            let o = self
                .ed
                .run_command(n, &ctx)
                .unwrap_or_else(|| panic!("not a model command: {n}"));
            if let Some(m) = o.message {
                self.msgs.push(m.to_string());
            }
            if let Some(c) = o.clipboard {
                self.clip = Some(c);
            }
        }
    }

    fn text(&self) -> String {
        self.ed.text().to_string()
    }

    fn cur(&self) -> usize {
        self.ed.cursor()
    }

    fn sel(&self) -> Option<(usize, usize)> {
        self.ed.selection()
    }

    fn undo(&mut self) {
        assert!(self.ed.undo());
    }
}

// ---- 位置・ropey の行の数え方 ----

// 追加: ropey が `\n` だけを行の区切りにすること (方式の前提)。
#[test]
fn ropey_splits_lines_only_at_lf() {
    let rope = ropey::Rope::from_str("a\rb\u{b}c\u{c}d\u{85}e\u{2028}f\u{2029}g\nh\r\ni");
    assert_eq!(rope.len_lines(), 3);
    assert_eq!(
        rope.line(0).to_string(),
        "a\rb\u{b}c\u{c}d\u{85}e\u{2028}f\u{2029}g\n"
    );
    assert_eq!(rope.line(1).to_string(), "h\r\n");
    let e = Editor::with_text("a\rb\nc");
    assert_eq!(e.line_count(), 2);
    assert_eq!(e.line_string(0), "a\rb");
    assert_eq!(e.len(), 5);
}

// 追加: 本文の CRLF は LF にそろえ、単独の CR は残す。
#[test]
fn crlf_is_normalized_but_lone_cr_kept() {
    let mut e = Editor::with_text("a\r\nb\rc");
    assert_eq!(e.text(), "a\nb\rc");
    e.type_text("x\r\ny");
    assert_eq!(e.text(), "x\nya\nb\rc");
    e.paste("1\r\n2", false);
    assert!(!e.text().contains("\r\n"));
}

// 追加: 行・桁と UTF-8 のバイト位置。
#[test]
fn line_col_and_byte_offsets() {
    let e = Editor::with_text("abc\nあいう\n😀x");
    assert_eq!(e.line_count(), 3);
    assert_eq!(e.line_col(0), (0, 0));
    assert_eq!(e.line_col(3), (0, 3));
    assert_eq!(e.line_col(5), (1, 1));
    assert_eq!(e.line_col(e.len()), (2, 2));
    assert_eq!(e.char_to_byte(5), 4 + 3);
    assert_eq!(e.byte_to_char(7), 5);
    assert_eq!(e.char_to_byte(9), 4 + 9 + 1 + 4);
    assert_eq!(e.pos_at(1, 99), 7);
    assert_eq!(e.pos_at(9, 0), e.len());
    assert_eq!(e.line_start(2), 8);
    assert_eq!(e.line_end(1), 7);
    let mut t = T::new("abc\nあいう\n");
    t.ed.set_cursor(5);
    assert_eq!(t.ed.status_pos(), (2, 2));
    t.ed.set_cursor(0);
    assert_eq!(t.ed.status_pos(), (1, 1));
    t.ed.set_cursor(t.ed.len());
    assert_eq!(t.ed.status_pos(), (3, 1));
}

// 追加: 全文の String は編集まで使い回し、編集で作り直す。
#[test]
fn text_cache_is_reused_until_edit() {
    let mut e = Editor::with_text("hello");
    let a = e.text().as_ptr();
    let b = e.text().as_ptr();
    assert_eq!(a, b);
    e.type_text("x");
    assert_eq!(e.text(), "xhello");
    e.undo();
    assert_eq!(e.text(), "hello");
}

// ---- 移動 ----

// test_movement (next-line / previous-line は表示行なので、論理行の移動に置き換えた)
#[test]
fn movement() {
    let mut t = T::new("abc\ndefg\nhi\n");
    t.run(&["forward-char", "forward-char"]);
    assert_eq!(t.cur(), 2);
    t.run(&["backward-char"]);
    assert_eq!(t.cur(), 1);
    t.run(&["end-of-line"]);
    assert_eq!(t.cur(), 3);
    t.run(&["beginning-of-line"]);
    assert_eq!(t.cur(), 0);
    t.ed.set_cursor(4);
    t.run(&["end-of-line"]);
    assert_eq!(t.cur(), 8);
    t.run(&["forward-char", "forward-char"]);
    assert_eq!(t.cur(), 10);
    t.run(&["beginning-of-line"]);
    assert_eq!(t.cur(), 9);
    // 端では動かず、メッセージも出ない
    t.ed.set_cursor(0);
    t.run(&["backward-char"]);
    assert_eq!(t.cur(), 0);
    t.run(&["end-of-buffer", "forward-char"]);
    assert_eq!(t.cur(), 12);
    assert!(t.msgs.is_empty());
}

// 追加: forward-char / backward-char は書記素単位 (結合文字、ZWJ の絵文字、CRLF 以外の複数文字の書記素)。
#[test]
fn char_movement_is_per_grapheme() {
    let mut t = T::new("e\u{301}x👨‍👩‍👧y");
    t.run(&["forward-char"]);
    assert_eq!(t.cur(), 2);
    t.run(&["forward-char", "forward-char"]);
    assert_eq!(t.cur(), 2 + 1 + 5);
    t.run(&["backward-char"]);
    assert_eq!(t.cur(), 3);
    t.run(&["backward-char", "backward-char"]);
    assert_eq!(t.cur(), 0);
}

// test_mark_extends_selection
#[test]
fn mark_extends_selection() {
    let mut t = T::new("abcdef");
    t.run(&["forward-char", "set-mark"]);
    assert!(t.msgs.contains(&"マークを設定しました".to_string()));
    t.run(&["forward-char", "forward-char", "forward-char"]);
    assert_eq!(t.sel(), Some((1, 4)));
}

// test_beginning_and_end_of_buffer
#[test]
fn beginning_and_end_of_buffer() {
    let mut t = T::new("abc\ndefg\nhi\n");
    t.ed.set_cursor(6);
    t.run(&["beginning-of-buffer"]);
    assert_eq!(t.cur(), 0);
    t.run(&["end-of-buffer"]);
    assert_eq!(t.cur(), 12);
    assert_eq!(t.sel(), None);
    t.run(&["beginning-of-buffer"]);
    assert_eq!(t.cur(), 0);
}

// test_end_of_buffer_extends_selection
#[test]
fn end_of_buffer_extends_selection() {
    let mut t = T::new("abc\ndefg\nhi\n");
    t.run(&["forward-char", "set-mark", "end-of-buffer"]);
    assert_eq!(t.cur(), 12);
    assert_eq!(t.sel(), Some((1, 12)));
    assert!(t.ed.mark_active());
}

// test_beginning_of_buffer_extends_selection
#[test]
fn beginning_of_buffer_extends_selection() {
    let mut t = T::new("abc\ndefg\nhi\n");
    t.ed.set_cursor(6);
    t.run(&["set-mark", "beginning-of-buffer"]);
    assert_eq!(t.cur(), 0);
    assert_eq!(t.sel(), Some((0, 6)));
    assert!(t.ed.mark_active());
    t.run(&["end-of-buffer"]); // マークを挟んで反対側へ
    assert_eq!(t.sel(), Some((6, 12)));
}

// ---- kill / copy / yank ----

// test_kill_region_and_undo
#[test]
fn kill_region_and_undo() {
    let mut t = T::new("hello world");
    t.run(&["set-mark"]);
    t.run(&["forward-char"; 5]);
    t.run(&["kill-region"]);
    assert_eq!(t.text(), " world");
    assert_eq!(t.clip.as_deref(), Some("hello"));
    assert!(!t.ed.mark_active());
    t.undo();
    assert_eq!(t.text(), "hello world");
}

// test_copy_region
#[test]
fn copy_region() {
    let mut t = T::new("hello world");
    t.run(&["set-mark", "forward-char", "forward-char", "copy-region"]);
    assert_eq!(t.text(), "hello world");
    assert_eq!(t.clip.as_deref(), Some("he"));
    assert!(!t.ed.mark_active());
    assert_eq!(t.sel(), None);
    assert_eq!(t.msgs.last().unwrap(), "コピーしました");
}

// test_yank (+ test_window.test_kill_and_yank)
#[test]
fn yank() {
    let mut t = T::new("abc");
    t.clip = Some("XY".into());
    t.run(&["forward-char", "yank"]);
    assert_eq!(t.text(), "aXYbc");
    assert_eq!(t.cur(), 3);
    let mut t = T::new("abcdef");
    t.run(&["set-mark", "forward-char", "forward-char", "kill-region"]);
    assert_eq!(t.text(), "cdef");
    assert_eq!(t.clip.as_deref(), Some("ab"));
    t.run(&["end-of-line", "yank"]);
    assert_eq!(t.text(), "cdefab");
}

// test_mouse.test_right_click_empty_clipboard + yank のメッセージ
#[test]
fn yank_with_empty_clipboard() {
    let mut t = T::new("abc");
    t.run(&["yank"]);
    assert_eq!(t.msgs, ["クリップボードが空です"]);
    assert_eq!(t.text(), "abc");
    t.clip = Some(String::new());
    t.run(&["yank"]);
    assert_eq!(t.msgs.len(), 2);
    let o = t.ed.paste_at_click("");
    assert_eq!(o.message, Some("クリップボードが空です"));
    assert_eq!(t.text(), "abc");
}

// test_kill_without_mark
#[test]
fn kill_without_mark() {
    let mut t = T::new("abc");
    t.run(&["kill-region"]);
    assert_eq!(t.msgs, ["マークが設定されていません"]);
    assert_eq!(t.text(), "abc");
}

// test_copy_region_empty_region_deactivates
#[test]
fn copy_region_empty_region_deactivates() {
    let mut t = T::new("hello");
    t.run(&["set-mark", "copy-region"]);
    assert!(!t.ed.mark_active());
    assert_eq!(t.sel(), None);
    assert_eq!(t.msgs.last().unwrap(), "マークが設定されていません");
}

// test_copy_region_backward_selection_clears
#[test]
fn copy_region_backward_selection_clears() {
    let mut t = T::new("hello world");
    t.run(&[
        "end-of-line",
        "set-mark",
        "backward-char",
        "backward-char",
        "copy-region",
    ]);
    assert_eq!(t.clip.as_deref(), Some("ld"));
    assert!(!t.ed.mark_active());
    assert_eq!(t.ed.cursor(), t.ed.anchor());
}

// test_keyboard_quit (+ Windows 風は「中断」を出さない)
#[test]
fn keyboard_quit() {
    let mut t = T::new("abc");
    t.run(&["set-mark", "forward-char", "keyboard-quit"]);
    assert!(!t.ed.mark_active());
    assert!(t.msgs.contains(&"中断".to_string()));
    assert_eq!(t.sel(), None);
    // test_window.test_windows_escape_clears_selection_no_pending / does_not_echo
    let mut w = T::win("hello world");
    w.ed.select_range(0, 5);
    w.run(&["keyboard-quit"]);
    assert_eq!(w.sel(), None);
    assert!(w.msgs.is_empty());
}

// test_typing_deactivates_region
#[test]
fn typing_deactivates_region() {
    let mut t = T::new("abc");
    t.run(&["set-mark"]);
    assert!(t.ed.mark_active());
    t.ed.type_text("z");
    assert!(!t.ed.mark_active());
    assert_eq!(t.text(), "zabc");
}

// test_mouse.test_primary_press_deactivates_region
#[test]
fn primary_press_deactivates_region() {
    let mut t = T::new("abc\ndef");
    t.run(&["select-all"]);
    assert!(t.ed.mark_active());
    t.ed.primary_press();
    t.ed.set_cursor(1); // クリックでカーソルが動いたことにする
    assert!(!t.ed.mark_active());
    t.run(&["forward-char"]);
    assert_eq!(t.cur(), 2);
    assert_eq!(t.sel(), None);
}

// test_mouse.test_selection_release_copies / test_no_selection_keeps_clipboard
#[test]
fn selection_release_text() {
    let mut t = T::new("hello world");
    t.ed.select_range(0, 5);
    assert_eq!(t.ed.selection_release_text().as_deref(), Some("hello"));
    t.ed.set_cursor(3);
    assert_eq!(t.ed.selection_release_text(), None);
}

// test_mouse.test_right_click_pastes_at_cursor (+ 計画: 右クリックは両方の OS で選択を置き換える)
#[test]
fn right_click_pastes_and_replaces_selection() {
    let mut t = T::new("abcdef");
    t.ed.set_cursor(2);
    let o = t.ed.paste_at_click("XY");
    assert_eq!(t.text(), "abXYcdef");
    assert_eq!(t.cur(), 4);
    assert!(o.message.is_none());
    t.ed.select_range(0, 2);
    t.ed.paste_at_click("_");
    assert_eq!(t.text(), "_XYcdef");
    t.undo();
    assert_eq!(t.text(), "abXYcdef"); // 置き換えは 1 回の undo
}

// ---- undo / redo ----

// test_undo_redo_messages (+ test_window.test_undo_redo)
#[test]
fn undo_redo_messages() {
    let mut t = T::new("abc");
    t.run(&["undo"]);
    assert_eq!(t.msgs.last().unwrap(), "これ以上元に戻せません");
    t.run(&["redo"]);
    assert_eq!(t.msgs.last().unwrap(), "これ以上やり直せません");
    t.ed.type_text("x");
    t.run(&["undo"]);
    assert_eq!(t.text(), "abc");
    t.run(&["redo"]);
    assert_eq!(t.text(), "xabc");
    let mut t = T::new("");
    t.ed.type_text("xyz");
    t.run(&["undo"]);
    assert_eq!(t.text(), "");
    t.run(&["redo"]);
    assert_eq!(t.text(), "xyz");
}

// 追加: undo / redo はリージョンを解除しない。
#[test]
fn undo_redo_keep_region_active() {
    let mut t = T::new("abc");
    t.ed.type_text("x");
    t.run(&["set-mark", "undo"]);
    assert!(t.ed.mark_active());
    t.run(&["redo"]);
    assert!(t.ed.mark_active());
}

// 追加: 1 文字ずつの入力は 1 つのまとまりにまとまり、カーソルの移動などで切れる。
#[test]
fn typing_coalesces_until_interrupted() {
    let mut t = T::new("");
    for c in "hello".chars() {
        t.ed.type_text(&c.to_string());
    }
    t.undo();
    assert_eq!(t.text(), "");
    assert_eq!(t.cur(), 0);
    assert!(t.ed.redo());
    assert_eq!(t.text(), "hello");
    assert_eq!(t.cur(), 5);
    // カーソルを動かすと切れる
    t.run(&["backward-char"]);
    t.ed.type_text("X");
    t.ed.type_text("Y");
    assert_eq!(t.text(), "hellXYo");
    t.undo();
    assert_eq!(t.text(), "hello");
    // 複数文字 (IME の確定) は 1 つのまとまりで、続く 1 文字とはまとめない
    t.ed.type_text("あい");
    t.ed.type_text("u");
    t.undo();
    assert_eq!(t.text(), "hellあいo");
    t.undo();
    assert_eq!(t.text(), "hello");
    // ほかのコマンドが挟まると切れる
    t.run(&["end-of-line"]);
    t.ed.type_text("1");
    t.run(&["newline"]);
    t.ed.type_text("2");
    t.undo();
    assert_eq!(t.text(), "hello1\n");
    t.undo();
    t.undo();
    assert_eq!(t.text(), "hello");
}

// 追加: 選択があるときの入力は選択を置き換え、1 回の undo で戻る。
#[test]
fn typing_over_selection_is_one_undo() {
    let mut t = T::new("hello world");
    t.ed.select_range(0, 5);
    t.ed.type_text("J");
    assert_eq!(t.text(), "J world");
    t.ed.type_text("K");
    assert_eq!(t.text(), "JK world");
    t.undo();
    assert_eq!(t.text(), "J world");
    t.undo();
    assert_eq!(t.text(), "hello world");
}

// 追加: 保存した状態まで undo で戻ると未変更に戻る (GtkSourceBuffer のように)。
#[test]
fn modified_returns_to_clean_when_undone_to_saved_state() {
    let mut t = T::new("abc");
    assert!(!t.ed.modified());
    t.ed.type_text("x");
    assert!(t.ed.modified());
    t.undo();
    assert!(!t.ed.modified());
    assert!(t.ed.redo());
    assert!(t.ed.modified());
    // 保存すると、その状態が基準になる
    t.ed.mark_saved();
    assert!(!t.ed.modified());
    t.ed.type_text("y"); // 保存したあとの入力は、直前の入力とはまとめない
    assert!(t.ed.modified());
    t.undo();
    assert_eq!(t.text(), "xabc");
    assert!(!t.ed.modified());
    t.undo();
    assert!(t.ed.modified());
    // 保存より前に戻って新しい編集をすると、保存した状態には戻れない
    t.ed.type_text("z");
    t.undo();
    assert!(t.ed.modified());
}

// 追加: load は履歴を捨て、未変更にする。
#[test]
fn load_clears_history() {
    let mut t = T::new("abc");
    t.ed.type_text("x");
    t.ed.load("new\ntext");
    assert!(!t.ed.can_undo() && !t.ed.can_redo());
    assert!(!t.ed.modified());
    assert_eq!(t.cur(), 0);
    assert_eq!(t.text(), "new\ntext");
}

// 追加: 入れ子の begin / end は最も外側で 1 つのまとまりになる。
#[test]
fn nested_user_actions_form_one_group() {
    let mut e = Editor::with_text("abc");
    e.begin_user_action();
    e.replace_range(0, 1, "X");
    e.begin_user_action();
    e.replace_range(1, 2, "Y");
    e.end_user_action();
    assert!(!e.can_undo() || e.text() == "XYc");
    e.replace_range(2, 3, "Z");
    e.end_user_action();
    assert_eq!(e.text(), "XYZ");
    assert!(e.undo());
    assert_eq!(e.text(), "abc");
    assert!(!e.undo());
}

// ---- newline / kill-line ----

// test_newline
#[test]
fn newline() {
    let mut t = T::new("abcd");
    t.run(&["forward-char", "forward-char", "set-mark", "newline"]);
    assert_eq!(t.text(), "ab\ncd");
    assert_eq!(t.cur(), 3);
    assert!(!t.ed.mark_active());
    t.undo();
    assert_eq!(t.text(), "abcd");
}

// test_kill_line_mid_line
#[test]
fn kill_line_mid_line() {
    let mut t = T::new("abcdef\nxyz\n");
    t.run(&["forward-char", "forward-char", "kill-line"]);
    assert_eq!(t.text(), "ab\nxyz\n");
    assert_eq!(t.clip.as_deref(), Some("cdef"));
    t.undo();
    assert_eq!(t.text(), "abcdef\nxyz\n");
}

// test_kill_line_at_eol_joins
#[test]
fn kill_line_at_eol_joins() {
    let mut t = T::new("abc\ndef");
    t.run(&["end-of-line", "kill-line"]);
    assert_eq!(t.text(), "abcdef");
    assert_eq!(t.clip.as_deref(), Some("\n"));
}

// test_kill_line_at_buffer_end
#[test]
fn kill_line_at_buffer_end() {
    let mut t = T::new("abc");
    t.run(&["end-of-line", "kill-line"]);
    assert_eq!(t.text(), "abc");
    assert!(t.msgs.contains(&"バッファの末尾です".to_string()));
}

// test_kill_line_consecutive_appends_and_undo
#[test]
fn kill_line_consecutive_appends_and_undo() {
    let mut t = T::new("abc\ndef");
    t.run(&["kill-line", "kill-line"]);
    assert_eq!(t.text(), "def");
    assert_eq!(t.clip.as_deref(), Some("abc\n"));
    t.undo();
    assert_eq!(t.text(), "\ndef");
    t.undo();
    assert_eq!(t.text(), "abc\ndef");
}

// test_kill_line_not_appended_after_edit
#[test]
fn kill_line_not_appended_after_edit() {
    let mut t = T::new("abc\ndef\nghi");
    t.run(&["kill-line"]); // "abc"
    t.ed.type_text("X");
    t.run(&["kill-line"]);
    assert_eq!(t.clip.as_deref(), Some("\n"));
}

// test_window.test_kill_line_append_reset_by_other_command
#[test]
fn kill_line_append_reset_by_other_command() {
    let mut t = T::new("abc\ndef\n");
    t.run(&["kill-line", "forward-char", "backward-char"]); // 元の位置へ戻る (本文は無変更)
    t.run(&["kill-line"]);
    assert_eq!(t.clip.as_deref(), Some("\n"));
    assert_eq!(t.text(), "def\n");
    // 連続した C-k は追記する
    let mut t = T::new("a\nb\nc");
    t.run(&["kill-line", "kill-line", "kill-line"]);
    assert_eq!(t.clip.as_deref(), Some("a\nb"));
}

// ---- delete-char / delete-backward-char ----

// test_delete_char_mid_line
#[test]
fn delete_char_mid_line() {
    let mut t = T::new("abcdef\nxyz\n");
    t.run(&["forward-char", "forward-char", "delete-char"]);
    assert_eq!(t.text(), "abdef\nxyz\n");
}

// test_delete_char_at_eol_joins
#[test]
fn delete_char_at_eol_joins() {
    let mut t = T::new("abc\ndef");
    t.run(&["end-of-line", "delete-char"]);
    assert_eq!(t.text(), "abcdef");
}

// test_delete_char_at_buffer_end
#[test]
fn delete_char_at_buffer_end() {
    let mut t = T::new("abc");
    t.run(&["end-of-line", "delete-char"]);
    assert_eq!(t.text(), "abc");
    assert!(t.msgs.contains(&"バッファの末尾です".to_string()));
}

// test_delete_char_undo_once
#[test]
fn delete_char_undo_once() {
    let mut t = T::new("abc");
    t.run(&["delete-char"]);
    assert_eq!(t.text(), "bc");
    t.undo();
    assert_eq!(t.text(), "abc");
}

// test_delete_char_with_region_deletes_one_and_deactivates
#[test]
fn delete_char_with_region_deletes_one_and_deactivates() {
    let mut t = T::new("abcdef");
    t.run(&["set-mark", "forward-char", "forward-char", "delete-char"]);
    assert_eq!(t.text(), "abdef");
    assert!(!t.ed.mark_active());
    assert_eq!(t.sel(), None);
}

// test_delete_char_emoji_at_once (+ 結合文字、ZWJ の並び)
#[test]
fn delete_char_is_per_grapheme() {
    let mut t = T::new("a😀b");
    t.run(&["forward-char", "delete-char"]);
    assert_eq!(t.text(), "ab");
    let mut t = T::new("e\u{301}x");
    t.run(&["delete-char"]);
    assert_eq!(t.text(), "x");
    let mut t = T::new("👨‍👩‍👧y");
    t.run(&["delete-char"]);
    assert_eq!(t.text(), "y");
    t.undo();
    assert_eq!(t.text(), "👨‍👩‍👧y");
}

// test_delete_backward_char_mid_line
#[test]
fn delete_backward_char_mid_line() {
    let mut t = T::new("abcdef\nxyz\n");
    t.run(&["forward-char", "forward-char", "delete-backward-char"]);
    assert_eq!(t.text(), "acdef\nxyz\n");
    assert_eq!(t.cur(), 1);
}

// test_delete_backward_char_at_bol_joins (next-line は set_cursor に置き換えた)
#[test]
fn delete_backward_char_at_bol_joins() {
    let mut t = T::new("abc\ndef");
    t.ed.set_cursor(4);
    t.run(&["beginning-of-line", "delete-backward-char"]);
    assert_eq!(t.text(), "abcdef");
    assert_eq!(t.cur(), 3);
}

// test_delete_backward_char_at_buffer_start
#[test]
fn delete_backward_char_at_buffer_start() {
    let mut t = T::new("abc");
    t.run(&["delete-backward-char"]);
    assert_eq!(t.text(), "abc");
    assert!(t.msgs.contains(&"バッファの先頭です".to_string()));
}

// test_delete_backward_char_undo_once
#[test]
fn delete_backward_char_undo_once() {
    let mut t = T::new("abc");
    t.run(&["end-of-line", "delete-backward-char"]);
    assert_eq!(t.text(), "ab");
    t.undo();
    assert_eq!(t.text(), "abc");
}

// test_delete_backward_char_with_region_deletes_region
#[test]
fn delete_backward_char_with_region_deletes_region() {
    let mut t = T::new("abcdef");
    t.run(&[
        "set-mark",
        "forward-char",
        "forward-char",
        "delete-backward-char",
    ]);
    assert_eq!(t.text(), "cdef");
    assert!(!t.ed.mark_active());
    assert_eq!(t.sel(), None);
}

// test_delete_backward_char_emoji_at_once (+ 結合文字)
#[test]
fn delete_backward_char_is_per_grapheme() {
    let mut t = T::new("a😀b");
    t.run(&["forward-char", "forward-char", "delete-backward-char"]);
    assert_eq!(t.text(), "ab");
    let mut t = T::new("xe\u{301}");
    t.run(&["end-of-buffer", "delete-backward-char"]);
    assert_eq!(t.text(), "x");
}

// ---- insert-tab ----

// test_insert_tab_mid_line
#[test]
fn insert_tab_mid_line() {
    let mut t = T::new("abcd");
    t.run(&["forward-char", "forward-char", "insert-tab"]);
    assert_eq!(t.text(), "ab\tcd");
    assert_eq!(t.cur(), 3);
}

// test_insert_tab_replaces_single_line_selection
#[test]
fn insert_tab_replaces_single_line_selection() {
    let mut t = T::new("abcdef");
    t.run(&["set-mark", "forward-char", "forward-char", "insert-tab"]);
    assert_eq!(t.text(), "\tcdef");
    assert!(!t.ed.mark_active());
    assert_eq!(t.sel(), None);
}

// test_insert_tab_indents_multiline_selection (next-line 2 回は位置の指定に置き換えた)
#[test]
fn insert_tab_indents_multiline_selection() {
    let mut t = T::new("a\nb\nc\n");
    t.run(&["set-mark"]);
    t.ed.move_to(4, true); // 3 行目の行頭
    t.run(&["insert-tab"]);
    assert_eq!(t.text(), "\ta\n\tb\nc\n"); // 終端 (3 行目の行頭) の行は字下げしない
    assert!(!t.ed.mark_active());
    t.undo();
    assert_eq!(t.text(), "a\nb\nc\n");
}

// test_insert_tab_multiline_selection_end_mid_line
#[test]
fn insert_tab_multiline_selection_end_mid_line() {
    let mut t = T::new("a\nb\nc\n");
    t.run(&["set-mark"]);
    t.ed.move_to(5, true);
    t.run(&["insert-tab"]);
    assert_eq!(t.text(), "\ta\n\tb\n\tc\n");
}

// 追加: 空行には字下げしない。選択を逆向きに作っても同じ。空白で字下げする設定。
#[test]
fn insert_tab_skips_empty_lines_and_respects_direction() {
    let mut t = T::new("a\n\nb\n");
    t.ed.select_range(5, 0);
    t.run(&["insert-tab"]);
    assert_eq!(t.text(), "\ta\n\n\tb\n");
    let mut t = T::new("a\nb");
    t.ed.insert_spaces = true;
    t.ed.tab_width = 4;
    t.ed.select_range(0, 3);
    t.run(&["insert-tab"]);
    assert_eq!(t.text(), "    a\n    b");
}

// test_insert_tab_undo_once
#[test]
fn insert_tab_undo_once() {
    let mut t = T::new("abc");
    t.run(&["insert-tab"]);
    assert_eq!(t.text(), "\tabc");
    t.undo();
    assert_eq!(t.text(), "abc");
}

// test_insert_tab_spaces_to_next_tab_stop
#[test]
fn insert_tab_spaces_to_next_tab_stop() {
    let mut t = T::new("abcdef");
    t.ed.insert_spaces = true;
    t.ed.tab_width = 4;
    t.run(&["forward-char", "forward-char", "insert-tab"]);
    assert_eq!(t.text(), "ab  cdef");
    t.run(&["insert-tab"]); // 桁 4 から次の桁 8 まで
    assert_eq!(t.text(), "ab      cdef");
}

// ---- select-all ----

// test_select_all_state_and_next_line (next-line は move_to に置き換えた)
#[test]
fn select_all_state_and_extend() {
    let mut t = T::new("abc\ndefg\nhi\n");
    t.ed.set_cursor(6);
    t.run(&["select-all"]);
    assert_eq!(t.sel(), Some((0, 12)));
    assert_eq!(t.cur(), 0);
    assert_eq!(t.ed.anchor(), 12);
    assert_eq!(t.ed.mark(), 12);
    assert!(t.ed.mark_active() && t.ed.mark_ever_set());
    t.ed.move_to(4, t.ed.mark_active()); // マークは最後に残り、選択は 2 行目の頭から最後まで
    assert_eq!(t.cur(), 4);
    assert_eq!(t.sel(), Some((4, 12)));
    assert_eq!(t.ed.mark(), 12);
}

// test_select_all_then_copy_region
#[test]
fn select_all_then_copy_region() {
    let mut t = T::new("abc\ndefg\nhi\n");
    t.run(&["select-all", "copy-region"]);
    assert_eq!(t.clip.as_deref(), Some("abc\ndefg\nhi\n"));
    assert_eq!(t.text(), "abc\ndefg\nhi\n");
    assert!(!t.ed.mark_active());
    assert_eq!(t.sel(), None);
}

// test_select_all_then_kill_region_and_undo
#[test]
fn select_all_then_kill_region_and_undo() {
    let mut t = T::new("abc\ndefg\nhi\n");
    t.run(&["select-all", "kill-region"]);
    assert_eq!(t.text(), "");
    assert_eq!(t.clip.as_deref(), Some("abc\ndefg\nhi\n"));
    assert!(!t.ed.mark_active());
    t.undo();
    assert_eq!(t.text(), "abc\ndefg\nhi\n");
}

// test_select_all_empty_buffer_copy_region
#[test]
fn select_all_empty_buffer_copy_region() {
    let mut t = T::new("");
    t.run(&["select-all"]);
    assert_eq!(t.sel(), None);
    t.run(&["copy-region"]);
    assert_eq!(t.msgs.last().unwrap(), "マークが設定されていません");
    assert!(!t.ed.mark_active());
}

// ---- Windows 風のキーアサインでの違い ----

// test_windows_select_all_no_mark
#[test]
fn windows_select_all_no_mark() {
    let mut t = T::win("abc\ndef");
    t.run(&["select-all"]);
    assert_eq!(t.sel(), Some((0, 7)));
    assert!(!t.ed.mark_active());
    // 以降の移動は選択を広げず、カーソルから動く
    t.run(&["forward-char"]);
    assert_eq!(t.cur(), 1);
    assert_eq!(t.sel(), None);
}

// test_windows_kill_and_copy_without_selection_do_nothing
#[test]
fn windows_kill_and_copy_without_selection_do_nothing() {
    let mut t = T::win("hello world");
    t.clip = Some("KEEP".into());
    t.run(&["kill-region", "copy-region"]);
    assert_eq!(t.text(), "hello world");
    assert!(t.msgs.is_empty());
    assert_eq!(t.clip.as_deref(), Some("KEEP"));
    // マークを置いていても選択範囲が無ければ何もしない
    t.run(&["set-mark", "forward-char"]);
    t.msgs.clear();
    t.ed.set_cursor(1);
    t.run(&["kill-region", "copy-region"]);
    assert_eq!(t.text(), "hello world");
    assert!(t.msgs.is_empty());
    assert_eq!(t.clip.as_deref(), Some("KEEP"));
}

// test_windows_kill_region_with_selection (+ test_window の C-x)
#[test]
fn windows_kill_region_with_selection() {
    let mut t = T::win("hello world");
    t.ed.select_range(0, 5);
    t.run(&["kill-region"]);
    assert_eq!(t.text(), " world");
    assert_eq!(t.clip.as_deref(), Some("hello"));
    t.undo();
    assert_eq!(t.text(), "hello world");
}

// test_windows_copy_region_with_selection (Windows 風でも「コピーしました」を出す)
#[test]
fn windows_copy_region_with_selection() {
    let mut t = T::win("hello world");
    t.ed.select_range(6, 11);
    t.run(&["copy-region"]);
    assert_eq!(t.text(), "hello world");
    assert_eq!(t.clip.as_deref(), Some("world"));
    assert_eq!(t.msgs, ["コピーしました"]);
    assert_eq!(t.sel(), None);
}

// test_windows_yank_replaces_selection_undo_once
#[test]
fn windows_yank_replaces_selection_undo_once() {
    let mut t = T::win("hello world");
    t.clip = Some("XY".into());
    t.ed.select_range(0, 5);
    t.run(&["yank"]);
    assert_eq!(t.text(), "XY world");
    t.undo();
    assert_eq!(t.text(), "hello world");
}

// test_emacs_yank_does_not_replace_selection (選択の先頭にカーソルがあるので、先頭に入る)
#[test]
fn emacs_yank_does_not_replace_selection() {
    let mut t = T::new("hello world");
    t.clip = Some("XY".into());
    t.ed.select_range(5, 0);
    t.run(&["yank"]);
    assert_eq!(t.text(), "XYhello world");
    assert!(!t.ed.mark_active());
    assert_eq!(t.sel(), None);
}

// ---- query-replace と検索の一致の選択 ----

// 追加: QueryReplace が返す編集を 1 つの undo にまとめて適用する。
#[test]
fn query_replace_applies_as_one_undo() {
    let mut e = Editor::with_text("foo bar foo baz foo");
    e.set_cursor(0);
    let mut q = QueryReplace::new(e.text(), e.cursor(), "foo", "XX");
    e.begin_user_action();
    let first = q.current.unwrap();
    e.select_match(first.0, first.1, false);
    assert_eq!(e.selection(), Some((0, 3)));
    assert_eq!(e.cursor(), 3);
    let one = q.replace().unwrap();
    e.apply_replacements(&[one]);
    assert_eq!(e.text(), "XX bar foo baz foo");
    assert_eq!(e.cursor(), 2);
    q.skip();
    let rest = q.replace_all();
    e.apply_replacements(&rest);
    e.end_user_action();
    e.set_cursor(0);
    assert_eq!(e.text(), q.text());
    assert_eq!(e.text(), "XX bar foo baz XX");
    assert!(e.modified());
    assert!(e.undo());
    assert_eq!(e.text(), "foo bar foo baz foo");
    assert!(!e.undo());
    assert!(!e.modified());
}

// 追加: 全置換 (`!`) の編集は位置がずれても正しく適用される。
#[test]
fn query_replace_all_changes_length() {
    let mut e = Editor::with_text("a-b-c-d");
    let mut q = QueryReplace::new(e.text(), 0, "-", "<>");
    let edits = q.replace_all();
    e.apply_replacements(&edits);
    assert_eq!(e.text(), "a<>b<>c<>d");
    assert_eq!(q.count, 3);
    e.undo();
    assert_eq!(e.text(), "a-b-c-d");
}

// 追加: 検索の一致の選択 (後ろ向きは先頭にカーソル)。mark_active は変えない。
#[test]
fn select_match_direction() {
    let mut e = Editor::with_text("foo bar");
    e.select_match(4, 7, true);
    assert_eq!((e.cursor(), e.anchor()), (4, 7));
    e.select_match(4, 7, false);
    assert_eq!((e.cursor(), e.anchor()), (7, 4));
    assert!(!e.mark_active());
}

// 追加: マークは前の編集に追従する。
#[test]
fn mark_follows_edits() {
    let mut t = T::new("abcdef");
    t.ed.set_cursor(4);
    t.run(&["set-mark"]);
    t.ed.set_cursor(0);
    t.ed.type_text("XX");
    assert_eq!(t.ed.mark(), 6);
    t.run(&["end-of-buffer"]);
    assert_eq!(t.ed.region_bounds(), Some((6, 8)));
}

// ---- タブの状態 ----

fn doc(text: &str, newline: Newline, bom: bool) -> Document {
    Document {
        text: text.to_string(),
        newline,
        bom,
        encoding: TextEncoding::Utf8,
    }
}

// test_from_file_save_roundtrip (状態の部分)
#[test]
fn from_file_state() {
    let d = doc("one\ntwo\n", Newline::Crlf, true);
    let mut e = Editor::from_file(dp("/tmp/a.txt"), &d, None);
    assert_eq!((e.newline, e.bom), (Newline::Crlf, true));
    assert_eq!(e.text(), "one\ntwo\n");
    assert!(!e.modified());
    assert!(!e.can_undo());
    assert_eq!(e.cursor(), 0);
    e.type_text("X");
    assert_eq!(e.display_title(), "*a.txt");
    let orphan = e.saved(None, None);
    assert_eq!(orphan, None);
    assert_eq!(e.display_title(), "a.txt");
    assert_eq!(newline_label(e.newline), "CRLF");
    assert_eq!(encoding_label(e.encoding), "UTF-8");
    assert_eq!(encoding_label(TextEncoding::Cp932), "Shift_JIS");
    assert_eq!(newline_label(Newline::Lf), "LF");
}

// test_save_as_deletes_untitled
#[test]
fn save_as_returns_untitled_file_to_delete() {
    let mut e = Editor::with_text("memo");
    e.untitled_path = Some(PathBuf::from("/d/memo-20260101-000000.txt"));
    e.type_text("!");
    let orphan = e.saved(Some(dp("/x/out.txt")), None);
    assert_eq!(orphan, Some(PathBuf::from("/d/memo-20260101-000000.txt")));
    assert_eq!(e.untitled_path, None);
    assert_eq!(e.path, Some(dp("/x/out.txt")));
    assert!(!e.modified());
    assert_eq!(e.autosave_plan(), AutosavePlan::Nothing);
    assert!(!e.has_pending_autosave());
}

// test_from_untitled
#[test]
fn from_untitled_state() {
    let p = PathBuf::from("/d/memo-20260101-000000.txt");
    let e = Editor::from_untitled(
        p.clone(),
        &doc("restored", Newline::Lf, false),
        Newline::Crlf,
    );
    assert_eq!(e.text(), "restored");
    assert_eq!(e.untitled_path, Some(p));
    assert!(!e.modified());
    assert_eq!(e.newline, Newline::Crlf);
}

// test_title_and_signal, test_files.test_title_lines_and_label_cache
#[test]
fn untitled_title() {
    let mut e = Editor::default();
    assert_eq!(e.title(), "無題");
    e.load(&format!("\n  \n   {}\nzzz", "a".repeat(30)));
    assert_eq!(e.title(), "a".repeat(20));
    e.load("\n  \n   abc def  \nxyz");
    assert_eq!(e.title(), "abc def");
    e.load(&"x".repeat(30));
    assert_eq!(e.title(), "x".repeat(20));
    e.load(" \n\t");
    assert_eq!(e.title(), "無題");
    e.load("");
    assert_eq!(e.title(), "無題");
    // 先頭 20 文字に収まる後ろの空白は残る (Python の s.strip()[:20] と同じ)
    e.load(&format!("{}{}y", "x".repeat(5), " ".repeat(30)));
    assert_eq!(e.title(), format!("{}{}", "x".repeat(5), " ".repeat(15)));
    // 全角の空白も空白
    e.load("\u{3000}日本語のメモ\u{3000}\n2 行目");
    assert_eq!(e.title(), "日本語のメモ");
    // 入力で見出しが変わる
    e.load("");
    e.type_text("a");
    e.type_text("b");
    assert_eq!(e.title(), "ab");
    // 無名には * を付けない
    assert_eq!(e.display_title(), "ab");
    assert!(e.modified());
}

// 追加: 名前付きの見出しはファイル名。変更があれば先頭に * を付ける。
#[test]
fn named_title() {
    let mut e = Editor::with_text("x");
    e.path = Some(dp("/some/dir/a.txt"));
    assert_eq!(e.title(), "a.txt");
    assert_eq!(e.display_title(), "a.txt");
    e.type_text("y");
    assert_eq!(e.display_title(), "*a.txt");
}

// 追加: タブのラベルは 24 文字まで。超えたら末尾を … にして 24 文字にする。
#[test]
fn tab_label_ellipsis() {
    assert_eq!(ellipsize_label("abc"), "abc");
    let s24 = "あ".repeat(24);
    assert_eq!(ellipsize_label(&s24), s24);
    let s25 = "あ".repeat(25);
    assert_eq!(ellipsize_label(&s25), format!("{}…", "あ".repeat(23)));
    assert_eq!(ellipsize_label(&s25).chars().count(), 24);
}

// test_files.test_reuse_empty_untitled
#[test]
fn reusable_blank() {
    let mut e = Editor::default();
    assert!(e.is_reusable_blank());
    e.type_text("memo");
    assert!(!e.is_reusable_blank());
    e.undo();
    assert!(e.is_reusable_blank()); // 戻せば未変更の空
    let e = Editor {
        untitled_path: Some(PathBuf::from("/d/m.txt")),
        ..Editor::default()
    };
    assert!(!e.is_reusable_blank());
    let e = Editor {
        path: Some(dp("/d/a.txt")),
        ..Editor::default()
    };
    assert!(!e.is_reusable_blank());
    let e = Editor::with_text("x");
    assert!(!e.is_reusable_blank());
}

// test_files.test_reload_cursor_to_end_when_lines_shrink
#[test]
fn reload_cursor_to_end_when_lines_shrink() {
    let mut e = Editor::from_file(
        dp("/x/a.txt"),
        &doc("a\nb\nc\nd\n", Newline::Lf, false),
        None,
    );
    e.set_cursor("a\nb\nc\n".len());
    e.reload(&doc("x\ny", Newline::Lf, false), None);
    assert_eq!(e.cursor(), e.len());
}

// 追加: 再読み込みのカーソルは元の行・桁。桁は行末に丸める。履歴と変更は捨てる。
#[test]
fn reload_keeps_line_and_column() {
    let mut e = Editor::from_file(
        dp("/x/a.txt"),
        &doc("abcdef\nghijkl\n", Newline::Lf, false),
        None,
    );
    e.set_cursor(10); // 2 行目の桁 3
    e.type_text("Z");
    e.reload(&doc("1\n2\n3456789\n", Newline::Crlf, true), None);
    assert_eq!(e.line_col(e.cursor()), (1, 1));
    assert_eq!(e.cursor(), 3);
    assert!(!e.modified() && !e.can_undo());
    assert_eq!((e.newline, e.bom), (Newline::Crlf, true));
    e.set_cursor(7); // 3 行目の桁 3
    e.reload(&doc("1234\n12\n3\n", Newline::Lf, false), None);
    assert_eq!(e.line_col(e.cursor()), (2, 1));
    e.set_cursor(0);
    e.reload(&doc("", Newline::Lf, false), None);
    assert_eq!(e.cursor(), 0);
}

// 追加: to_untitled は内容と履歴を残す。
#[test]
fn to_untitled_keeps_content_and_history() {
    let mut e = Editor::from_file(dp("/x/a.txt"), &doc("a", Newline::Crlf, true), None);
    e.type_text("b");
    e.to_untitled(Newline::Lf);
    assert_eq!(e.path, None);
    assert_eq!((e.newline, e.bom), (Newline::Lf, false));
    assert_eq!(e.text(), "ba");
    assert!(e.can_undo() && e.modified());
    assert_eq!(e.autosave_plan(), AutosavePlan::CreateAndWrite);
}

// ---- 自動保存の判定 ----

// 追加: 純粋な判定関数。
#[test]
fn autosave_due_is_pure() {
    assert!(!autosave_due(None, 5000));
    assert!(!autosave_due(Some(100), 1099));
    assert!(autosave_due(Some(100), 1100));
    assert!(autosave_due(Some(100), 99999));
    assert!(!autosave_due(Some(500), 100)); // 時計が戻っても落ちない
    assert_eq!(AUTOSAVE_MS, 1000);
}

// test_autosave_untitled の判定の部分: 空の無名タブは書かない。
#[test]
fn autosave_plan_for_untitled() {
    let mut e = Editor::default();
    assert_eq!(e.autosave_plan(), AutosavePlan::Nothing);
    e.load("");
    assert_eq!(e.autosave_plan(), AutosavePlan::Nothing);
    e.type_text("こんにちは\nworld");
    assert_eq!(e.autosave_plan(), AutosavePlan::CreateAndWrite);
    e.untitled_path = Some(PathBuf::from("/d/m.txt"));
    assert_eq!(e.autosave_plan(), AutosavePlan::Write);
    // 全部消しても、保存先があれば空で書く
    e.replace_range(0, e.len(), "");
    assert_eq!(e.autosave_plan(), AutosavePlan::Write);
    e.path = Some(dp("/d/a.txt"));
    assert_eq!(e.autosave_plan(), AutosavePlan::Nothing);
}

// 追加: デバウンス。変更のたびに起点が動き、最後の変更から 1 秒で 1 回だけ返る。
#[test]
fn autosave_poll_debounce() {
    let mut e = Editor::default();
    assert_eq!(e.autosave_poll(0), AutosavePlan::Nothing);
    assert!(!e.has_pending_autosave());
    e.type_text("a");
    assert_eq!(e.autosave_poll(1000), AutosavePlan::Nothing);
    assert!(e.has_pending_autosave());
    assert_eq!(e.autosave_deadline(), Some(2000));
    e.type_text("b");
    assert_eq!(e.autosave_poll(1500), AutosavePlan::Nothing);
    assert_eq!(e.autosave_deadline(), Some(2500));
    assert_eq!(e.autosave_poll(2499), AutosavePlan::Nothing);
    assert_eq!(e.autosave_poll(2500), AutosavePlan::CreateAndWrite);
    assert!(!e.has_pending_autosave());
    assert_eq!(e.autosave_poll(9000), AutosavePlan::Nothing);
    // 保存先ができた後は Write。flush は待たずに返し、待ちを取りやめる
    e.untitled_path = Some(PathBuf::from("/d/m.txt"));
    e.type_text("c");
    assert_eq!(e.autosave_poll(10_000), AutosavePlan::Nothing);
    assert_eq!(e.flush_autosave(), AutosavePlan::Write);
    assert!(!e.has_pending_autosave());
    assert_eq!(e.autosave_poll(20_000), AutosavePlan::Nothing);
    // 名前付きは何もしない
    e.path = Some(dp("/d/a.txt"));
    e.type_text("d");
    assert_eq!(e.autosave_poll(30_000), AutosavePlan::Nothing);
    assert!(!e.has_pending_autosave());
    // 読み込みは待ちを取りやめる
    let mut e = Editor::default();
    e.type_text("a");
    e.autosave_poll(0);
    e.load("zzz");
    assert!(!e.has_pending_autosave());
    assert_eq!(e.autosave_poll(5000), AutosavePlan::Nothing);
    assert_eq!(e.discard_untitled(), None);
}

// 追加: 新しい文書の改行は引数で決まる。
#[test]
fn new_document_newline() {
    assert_eq!(Editor::new(Newline::Crlf).newline, Newline::Crlf);
    assert_eq!(Editor::default().newline, Newline::Lf);
    assert_eq!(
        Editor::new_blank().newline,
        crate::osdep::default_newline_here()
    );
}

// 追加: ほかのコマンド名は None を返す (表示行の移動など)。
#[test]
fn unknown_commands_return_none() {
    let mut e = Editor::with_text("a");
    let ctx = CommandCtx::new(Scheme::Emacs);
    assert!(e.run_command("next-line", &ctx).is_none());
    assert!(e.run_command("scroll-up", &ctx).is_none());
    assert!(e.run_command("save", &ctx).is_none());
}

// 追加: Windows 風の Delete キーなど、選択を消すだけの操作。
#[test]
fn delete_selection_only() {
    let mut e = Editor::with_text("hello");
    assert!(!e.delete_selection());
    e.select_range(1, 3);
    assert!(e.delete_selection());
    assert_eq!(e.text(), "hlo");
    assert_eq!(e.cursor(), 1);
    assert!(e.undo());
    assert_eq!(e.text(), "hello");
}

// ---- remote-ssh: DocPath と未読み込みのタブ ----

#[test]
fn remote_title_and_display_title() {
    let doc = Document {
        text: "x".into(),
        newline: Newline::Lf,
        bom: false,
        encoding: TextEncoding::Utf8,
    };
    let mut e = Editor::from_file(DocPath::parse("/ssh:h:/home/u/a.txt").unwrap(), &doc, None);
    assert_eq!(e.title(), "a.txt");
    assert_eq!(e.display_title(), "a.txt");
    e.type_text("y");
    assert_eq!(e.display_title(), "*a.txt");
    // リモートの名前付きタブは自動保存しない
    assert_eq!(e.autosave_plan(), AutosavePlan::Nothing);
    assert_eq!(e.autosave_poll(0), AutosavePlan::Nothing);
    assert!(!e.has_pending_autosave());
    // 名前を付け替えると remote_real は捨てる。無名にしても同じ
    e.remote_real = Some(remote("/ssh:h:/real/a.txt"));
    e.saved(Some(dp("/tmp/b.txt")), None);
    assert!(e.remote_real.is_none());
    e.remote_real = Some(remote("/ssh:h:/real/a.txt"));
    e.to_untitled(Newline::Lf);
    assert!(e.remote_real.is_none() && e.path.is_none());
}

#[test]
fn new_file_newline_by_place() {
    use crate::osdep::Os;
    let r = DocPath::parse("/ssh:h:/a").unwrap();
    assert_eq!(new_file_newline(Os::Windows, &r), Newline::Lf);
    assert_eq!(new_file_newline(Os::Windows, &dp("/a")), Newline::Crlf);
    assert_eq!(new_file_newline(Os::Linux, &dp("/a")), Newline::Lf);
}

#[test]
fn unloaded_remote_placeholder() {
    let mut e = Editor::unloaded_remote(remote("/ssh:me@h#2:/home/me/a.txt"));
    assert_eq!(e.load_state(), &LoadState::Unloaded);
    assert!(!e.is_loaded());
    assert_eq!(
        e.text(),
        "未読み込み: me@h#2:/home/me/a.txt\n\nこのタブを表示すると、接続して読み込みます。"
    );
    assert!(!e.modified());
    assert_eq!(e.display_title(), "a.txt");
    assert_eq!(e.autosave_plan(), AutosavePlan::Nothing);
    assert_eq!(e.newline, Newline::Lf);
    // カーソルは取っておく
    e.set_cursor_offset(7);
    assert_eq!(e.pending_cursor(), 7);
    assert_eq!(e.session_cursor(), 7);
    assert_eq!(e.cursor(), 0);
    // 読み込み中・待ちでも同じ本文
    let t = e.text().to_owned();
    e.begin_loading();
    assert_eq!(e.load_state(), &LoadState::Loading);
    assert_eq!(e.text(), t);
    e.begin_waiting();
    assert_eq!(e.load_state(), &LoadState::Waiting);
    assert_eq!(e.text(), t);
    // 失敗
    e.fail_load("接続できません");
    assert_eq!(e.load_error(), Some("接続できません"));
    assert_eq!(
        e.text(),
        "読み込めませんでした: me@h#2:/home/me/a.txt\n\n接続できません\n\n\
         「再試行」で読み込み直します。閉じるにはタブの × か C-x k を使います。"
    );
    assert!(!e.modified());
    e.reset_unloaded();
    assert_eq!(e.text(), t);
    assert_eq!(e.load_error(), None);
}

#[test]
fn unloaded_tab_is_read_only() {
    let mut e = Editor::unloaded_remote(remote("/ssh:h:/a.txt"));
    let text = e.text().to_owned();
    let ctx = CommandCtx::new(Scheme::Windows).with_clipboard(Some("zz"));
    e.type_text("abc");
    e.replace_range(0, 2, "q");
    e.select_range(0, 3);
    assert!(!e.delete_selection());
    for cmd in [
        "kill-region",
        "kill-line",
        "delete-char",
        "delete-backward-char",
        "newline",
        "insert-tab",
        "yank",
        "undo",
        "redo",
    ] {
        let _ = e.run_command(cmd, &ctx);
    }
    e.paste("x", true);
    e.apply_replacements(&[(0, 1, "z".into())]);
    assert!(!e.undo() && !e.redo());
    assert_eq!(e.text(), text);
    assert!(!e.modified());
    // 移動と選択とコピーはできる
    e.set_cursor(0);
    e.move_to(2, true);
    assert_eq!(e.cursor(), 2);
    let out = e.copy_region(Scheme::Windows);
    assert_eq!(out.clipboard.as_deref().map(|t| t.chars().count()), Some(2));
    // 失敗の状態でも同じ
    e.fail_load("x");
    e.type_text("abc");
    assert!(e.text().starts_with("読み込めませんでした"));
}

#[test]
fn fill_loaded_restores_pending_cursor() {
    let doc = Document {
        text: "hello\r\nworld".into(),
        newline: Newline::Crlf,
        bom: true,
        encoding: TextEncoding::Cp932,
    };
    let mut e = Editor::unloaded_remote(remote("/ssh:h:/a.txt"));
    e.set_cursor_offset(8);
    e.fill_loaded(&doc, None);
    assert!(e.is_loaded());
    assert_eq!(e.text(), "hello\nworld");
    assert_eq!(e.cursor(), 8);
    assert_eq!(e.session_cursor(), 8);
    assert_eq!(
        (e.newline, e.bom, e.encoding),
        (Newline::Crlf, true, TextEncoding::Cp932)
    );
    assert!(!e.modified());
    e.type_text("!");
    assert!(e.modified());
    // 本文より先なら末尾に丸める
    let mut e = Editor::unloaded_remote(remote("/ssh:h:/a.txt"));
    e.set_cursor_offset(999);
    e.fill_loaded(&doc, None);
    assert_eq!(e.cursor(), e.len());
    // 読み込み済みのタブには状態遷移が効かない
    e.fail_load("x");
    e.begin_loading();
    assert!(e.is_loaded());
}
