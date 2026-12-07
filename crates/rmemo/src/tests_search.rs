//! インクリメンタルサーチと置換の結合テスト。
//!
//! 元の版 (Python) の `tests/test_search_ui.py` を移したもの。GTK の `Gtk.Entry` への
//! `set_text` は、Slint の入力欄へのキー入力 (`type_str`、複数文字のキーイベントは IME の確定に当たる)
//! に置き換えた。ウィンドウは開かず、データの場所は一時ディレクトリ。

use memo_core::editor::Editor;
use memo_core::keymap::Scheme;
use slint::Model;
use slint::platform::{Key, WindowEvent};

use crate::tests::{Fixture, setup};

const TEXT: &str = "foo bar foo baz\nline two foo\n";

fn named(k: Key) -> String {
    char::from(k).to_string()
}

impl Fixture {
    /// 本文を `text` にし、カーソルを先頭に置く (undo の履歴は空)。
    fn doc(&self, text: &str) {
        self.run(|a| {
            a.tab_mut().ed = Editor::with_text(text);
            a.refresh(true);
        });
    }

    fn doc_at(&self, text: &str, cursor: usize) {
        self.doc(text);
        self.run(|a| a.tab_mut().ed.set_cursor(cursor));
    }

    fn sel(&self) -> Option<(usize, usize)> {
        self.app.borrow().ed().selection()
    }

    fn label(&self) -> String {
        self.ui.get_mb_label().to_string()
    }

    fn entry(&self) -> String {
        self.ui.get_mb_text().to_string()
    }

    fn mb_visible(&self) -> bool {
        self.ui.get_mb_visible()
    }

    fn active(&self) -> bool {
        self.app.borrow().search.active()
    }

    /// Ctrl + Alt + 文字 (`C-M-r`)。
    fn ctrl_alt(&self, text: &str) {
        let c: slint::SharedString = char::from(Key::Control).to_string().into();
        let m: slint::SharedString = char::from(Key::Alt).to_string().into();
        self.dispatch(WindowEvent::KeyPressed { text: c.clone() });
        self.dispatch(WindowEvent::KeyPressed { text: m.clone() });
        self.key(text);
        self.dispatch(WindowEvent::KeyReleased { text: m });
        self.dispatch(WindowEvent::KeyReleased { text: c });
    }

    fn set_preedit(&self, text: &str) {
        let sel = (!text.is_empty()).then_some((0, 0));
        self.app.borrow_mut().set_preedit(text.to_string(), sel);
    }

    /// 検索語の入力 (入力欄にフォーカスがあるので、`type_str` がそのまま入力欄へ入る)。
    fn type_q(&self, s: &str) {
        self.type_str(s);
    }

    /// 本文の編集領域のクリック (入力欄からフォーカスが外れる)。
    fn click_editor(&self) {
        self.run(|a| a.on_left_pressed(100.0, 5.0, false));
    }

    fn line_of_cursor(&self) -> usize {
        let a = self.app.borrow();
        a.ed().line_of(a.ed().cursor())
    }

    fn windows(&self) {
        self.app.borrow_mut().set_scheme(Scheme::Windows);
    }

    /// query-replace を始めて、2 つの文字列を入れる。
    fn qr(&self, needle: &str, repl: &str) {
        self.ctrl_alt("r");
        assert_eq!(self.label(), "置換する文字列: ");
        self.type_q(needle);
        self.key("\n");
        assert_eq!(self.label(), "置換後の文字列: ");
        self.type_q(repl);
        self.key("\n");
    }
}

// ---- 基本 (test_forward_then_next_then_enter ほか) ----

#[test]
fn forward_then_next_then_enter() {
    let f = setup();
    f.doc(TEXT);
    f.ctrl("s");
    assert!(f.mb_visible());
    assert_eq!(f.label(), "I-search: ");
    f.type_q("foo");
    assert_eq!(f.sel(), Some((0, 3)));
    assert_eq!(f.cursor(), 3, "前向きはカーソルが一致の末尾");
    f.ctrl("s");
    assert_eq!(f.sel(), Some((8, 11)));
    f.key("\n");
    assert!(!f.mb_visible());
    assert_eq!(f.cursor(), 11);
    assert_eq!(f.sel(), None);
    assert_eq!(f.app.borrow().search.last_query, "foo");
}

#[test]
fn backward_search() {
    let f = setup();
    f.doc_at(TEXT, TEXT.chars().count());
    f.ctrl("r");
    assert_eq!(f.label(), "I-search backward: ");
    f.type_q("foo");
    assert_eq!(f.sel(), Some((25, 28)));
    assert_eq!(f.cursor(), 25, "後ろ向きはカーソルが一致の先頭");
    f.key("\n");
    assert_eq!(f.cursor(), 25);
}

#[test]
fn cancel_restores_origin() {
    let f = setup();
    f.doc_at(TEXT, 4);
    f.ctrl("s");
    f.type_q("foo");
    assert_ne!(f.cursor(), 4);
    f.ctrl("g");
    assert_eq!(f.cursor(), 4);
    assert_eq!(f.sel(), None);
    assert!(!f.mb_visible());
    assert_eq!(f.echo(), "中断");
    // 入力欄からフォーカスが戻り、通常のキー入力に戻る
    f.type_str("X");
    assert_eq!(&f.text()[..6], "foo Xb");
}

#[test]
fn failing_then_wrapped() {
    let f = setup();
    f.doc_at(TEXT, 9);
    f.ctrl("s");
    f.type_q("foo");
    f.ctrl("s"); // もう無い
    assert_eq!(f.label(), "Failing I-search: ");
    assert_eq!(f.sel(), Some((25, 28)), "直前の選択を保つ");
    f.ctrl("s");
    assert_eq!(f.label(), "Wrapped I-search: ");
    assert_eq!(f.sel(), Some((0, 3)));
}

#[test]
fn backspace_returns_to_previous_match() {
    let f = setup();
    f.doc(TEXT);
    f.ctrl("s");
    f.type_q("foo");
    f.ctrl("s");
    assert_eq!(f.sel(), Some((8, 11)));
    f.key(&named(Key::Backspace));
    assert_eq!(f.sel(), Some((0, 3)));
    assert_eq!(f.entry(), "foo");
    f.key(&named(Key::Backspace));
    assert_eq!(f.entry(), "fo");
    // 入力欄側の削除 (edited 経由) も反映される
    f.ui.set_mb_text("f".into());
    f.ui.invoke_mb_edited();
    assert_eq!(f.app.borrow().search.isearch_query(), "f");
    assert!(f.active());
}

#[test]
fn typing_after_backspace_keeps_cursor_at_end() {
    // 入力欄の表示を検索語に合わせ直した後も、カーソルは末尾にあり、続けて打てる
    let f = setup();
    f.doc(TEXT);
    f.ctrl("s");
    f.type_q("foo");
    f.key(&named(Key::Backspace));
    assert_eq!(f.entry(), "fo");
    f.type_q("o");
    assert_eq!(f.entry(), "foo");
    assert_eq!(f.sel(), Some((0, 3)));
}

#[test]
fn ch_acts_as_backspace_in_isearch() {
    let f = setup();
    f.doc(TEXT);
    f.ctrl("s");
    f.type_q("foo");
    f.ctrl("s");
    assert_eq!(f.sel(), Some((8, 11)));
    f.ctrl("h");
    assert_eq!(f.sel(), Some((0, 3)));
    assert_eq!(f.entry(), "foo");
    assert!(f.mb_visible());
    f.ctrl("h");
    assert_eq!(f.entry(), "fo");
    assert!(f.mb_visible());
}

#[test]
fn empty_query_reuses_last() {
    let f = setup();
    f.doc(TEXT);
    f.ctrl("s");
    f.type_q("bar");
    f.key("\n");
    assert_eq!(f.cursor(), 7);
    f.run(|a| a.tab_mut().ed.set_cursor(0));
    f.ctrl("s");
    f.ctrl("s");
    assert_eq!(f.entry(), "bar");
    assert_eq!(f.sel(), Some((4, 7)));
    f.key("\n");
    assert_eq!(f.cursor(), 7);
}

#[test]
fn last_query_is_shared_between_tabs() {
    let f = setup();
    f.doc(TEXT);
    f.ctrl("s");
    f.type_q("baz");
    f.key("\n");
    f.run(|a| a.new_tab());
    f.doc("xx baz yy\n");
    f.ctrl("s");
    f.ctrl("s");
    assert_eq!(f.entry(), "baz");
    assert_eq!(f.sel(), Some((3, 6)));
}

#[test]
fn control_key_exits_and_moves() {
    let f = setup();
    f.doc(TEXT);
    f.ctrl("s");
    f.type_q("bar");
    f.ctrl("n");
    assert!(!f.mb_visible());
    assert_eq!(f.line_of_cursor(), 1);
    assert_eq!(f.sel(), None);
}

#[test]
fn unmodified_named_key_finishes_and_moves() {
    let f = setup();
    f.doc(TEXT);
    f.ctrl("s");
    f.type_q("bar");
    f.key(&named(Key::DownArrow));
    assert!(!f.active() && !f.mb_visible());
    assert_eq!(f.line_of_cursor(), 1);
    assert_eq!(f.text(), TEXT, "文字は入らない");
}

#[test]
fn unassigned_ctrl_key_finishes_without_inserting() {
    let f = setup();
    f.doc(TEXT);
    f.ctrl("s");
    f.type_q("bar");
    f.ctrl("o");
    assert!(!f.active());
    assert_eq!(f.cursor(), 7);
    assert_eq!(f.text(), TEXT);
}

#[test]
fn focus_loss_finishes_isearch() {
    let f = setup();
    f.doc(TEXT);
    f.ctrl("s");
    f.type_q("bar");
    f.click_editor();
    assert!(!f.mb_visible());
    assert!(!f.active());
    // マウスのクリックで置いた位置になるので、検索の確定 (7) ではなく本文の中のどこか
    assert!(f.cursor() <= TEXT.chars().count());
    assert_eq!(f.app.borrow().search.last_query, "bar");
}

#[test]
fn focus_loss_aborts_replace() {
    let f = setup();
    f.doc("a1 a2\n");
    f.qr("a", "b");
    f.key("y");
    f.click_editor();
    assert!(!f.mb_visible() && !f.active());
    assert_eq!(f.text(), "b1 a2\n");
    assert_eq!(f.echo(), "1 箇所を置換しました");
    f.doc("a1\n");
    f.ctrl_alt("r");
    f.click_editor();
    assert!(!f.active());
    assert_eq!(f.text(), "a1\n");
}

#[test]
fn other_command_from_menu_ends_search() {
    let f = setup();
    f.doc(TEXT);
    f.ctrl("s");
    f.type_q("bar");
    f.cmd("select-all");
    assert!(!f.active() && !f.mb_visible());
    assert_eq!(f.app.borrow().search.last_query, "bar");
}

// ---- query-replace ----

#[test]
fn query_replace_y_n_bang() {
    let f = setup();
    f.doc("a1 a2 a3 a4 a5\n");
    f.qr("a", "b");
    assert_eq!(f.sel(), Some((0, 1)));
    assert!(f.ui.get_mb_read_only());
    assert_eq!(f.label(), "a を b に置換しますか? (y/n/!/q)");
    f.key("y");
    f.key("n");
    f.key("y");
    f.key("!");
    assert_eq!(f.text(), "b1 a2 b3 b4 b5\n");
    assert!(!f.mb_visible());
    assert!(!f.ui.get_mb_read_only());
    assert_eq!(f.echo(), "4 箇所を置換しました");
    assert_eq!(f.sel(), None);
}

#[test]
fn query_replace_undo_once() {
    let f = setup();
    f.doc("a1 a2 a3\n");
    f.qr("a", "bb");
    f.key("y");
    f.key(" ");
    f.key("q");
    assert_eq!(f.text(), "bb1 bb2 a3\n");
    assert_eq!(f.echo(), "2 箇所を置換しました");
    f.ctrl("/");
    assert_eq!(f.text(), "a1 a2 a3\n");
    f.run(|a| a.run_command("redo"));
    assert_eq!(f.text(), "bb1 bb2 a3\n");
}

#[test]
fn query_replace_bang_is_one_undo() {
    let f = setup();
    f.doc("a a a a\n");
    f.qr("a", "xyz");
    f.key("!");
    assert_eq!(f.text(), "xyz xyz xyz xyz\n");
    f.ctrl("/");
    assert_eq!(f.text(), "a a a a\n");
}

#[test]
fn query_replace_starts_at_cursor_without_wrap() {
    let f = setup();
    f.doc_at("a1 a2 a3\n", 3);
    f.qr("a", "b");
    f.key("!");
    assert_eq!(f.text(), "a1 b2 b3\n");
    assert_eq!(f.echo(), "2 箇所を置換しました");
}

#[test]
fn query_replace_no_match_reports_zero() {
    let f = setup();
    f.doc("abc\n");
    f.qr("zzz", "y");
    assert!(!f.mb_visible() && !f.active());
    assert_eq!(f.echo(), "0 箇所を置換しました");
    assert_eq!(f.text(), "abc\n");
}

#[test]
fn query_replace_empty_replacement_deletes() {
    let f = setup();
    f.doc("a1 a2\n");
    f.ctrl_alt("r");
    f.type_q("a");
    f.key("\n");
    f.key("\n"); // 置換後が空
    f.key("!");
    assert_eq!(f.text(), "1 2\n");
}

#[test]
fn query_replace_cancel_at_second_prompt() {
    let f = setup();
    f.doc("a1 a2\n");
    f.ctrl_alt("r");
    f.type_q("a");
    f.key("\n");
    assert_eq!(f.label(), "置換後の文字列: ");
    f.ctrl("g");
    assert!(!f.mb_visible());
    assert_eq!(f.text(), "a1 a2\n");
    assert_eq!(f.echo(), "中断");
}

#[test]
fn query_replace_empty_needle_aborts() {
    let f = setup();
    f.doc("a1\n");
    f.ctrl_alt("r");
    f.key("\n");
    assert!(!f.mb_visible());
    assert_eq!(f.echo(), "中断");
}

#[test]
fn query_replace_c_m() {
    let f = setup();
    f.doc("a1\n");
    f.ctrl_alt("r");
    f.type_q("a");
    f.ctrl("m");
    assert_eq!(f.label(), "置換後の文字列: ");
}

#[test]
fn confirm_keys() {
    // y / SPC / n / DEL / C-h / q / RET / C-g と、大文字、そのほかのキー
    let f = setup();
    f.doc("a a a a a a a a\n");
    f.qr("a", "b");
    f.key("Y"); // 大文字も同じ
    assert_eq!(f.text(), "b a a a a a a a\n");
    f.key("N");
    f.key("x"); // ほかのキーは受けるだけ
    f.key("\u{1}");
    f.ctrl("y"); // C-y は y ではない
    assert_eq!(f.text(), "b a a a a a a a\n");
    assert!(f.active());
    f.key(&named(Key::Backspace)); // DEL = スキップ
    f.ctrl("h"); // C-h = スキップ
    f.key(" ");
    assert_eq!(f.text(), "b a a a b a a a\n");
    assert_eq!(f.sel(), Some((10, 11)));
    f.key("Q");
    assert!(!f.active());
    assert_eq!(f.echo(), "2 箇所を置換しました");
    assert_eq!(f.cursor(), 11, "選択の末尾に置く");
    assert_eq!(f.sel(), None);
}

#[test]
fn confirm_quit_with_return_and_ctrl_g() {
    let f = setup();
    f.doc("a1 a2 a3\n");
    f.qr("a", "b");
    f.key("y");
    f.key("\n");
    assert!(!f.active());
    assert_eq!(f.text(), "b1 a2 a3\n");
    assert_eq!(f.echo(), "1 箇所を置換しました");
    f.qr("a", "c");
    f.ctrl("g");
    assert!(!f.active());
    assert_eq!(f.text(), "b1 a2 a3\n");
    assert_eq!(f.echo(), "0 箇所を置換しました");
}

#[test]
fn ch_skips_in_confirm() {
    let f = setup();
    f.doc("a1 a2 a3\n");
    f.qr("a", "b");
    assert_eq!(f.sel(), Some((0, 1)));
    f.ctrl("h");
    assert_eq!(f.sel(), Some((3, 4)));
    f.key("y");
    assert_eq!(f.text(), "a1 b2 a3\n");
}

#[test]
fn ch_deletes_char_in_replace_input() {
    let f = setup();
    f.doc("abc\n");
    f.ctrl_alt("r");
    f.type_q("abc");
    f.ctrl("h");
    assert_eq!(f.entry(), "ab");
    f.key("\n");
    assert_eq!(f.label(), "置換後の文字列: ");
    f.type_q("x");
    f.ctrl("h");
    assert_eq!(f.entry(), "");
    f.ctrl("h"); // 先頭では何もしない
    assert_eq!(f.entry(), "");
    assert!(f.mb_visible());
    // 日本語も 1 文字ずつ
    f.type_q("あい");
    f.ctrl("h");
    assert_eq!(f.entry(), "あ");
}

#[test]
fn restart_during_confirm_ends_cleanly() {
    let f = setup();
    f.doc("a1 a2 a3\n");
    f.qr("a", "bb");
    f.key("y");
    f.cmd("isearch-forward");
    assert!(f.active());
    assert_eq!(f.label(), "I-search: ");
    assert!(!f.ui.get_mb_read_only());
    f.ctrl("g");
    f.ctrl("/");
    assert_eq!(
        f.text(),
        "a1 a2 a3\n",
        "確認の途中までの置換は 1 回の undo で戻る"
    );
    // query-replace の確認中にもう一度 query-replace
    f.qr("a", "c");
    f.cmd("query-replace");
    assert_eq!(f.label(), "置換する文字列: ");
    f.ctrl("g");
    assert!(!f.active());
    // isearch 中に query-replace
    f.cmd("isearch-forward");
    f.cmd("query-replace");
    assert_eq!(f.label(), "置換する文字列: ");
    f.ctrl("g");
    assert!(!f.mb_visible());
}

// ---- 日本語 / IME ----

#[test]
fn preedit_passes_keys_through_then_commit() {
    let f = setup();
    f.doc("あ日本語いろは\nabc\n");
    f.ctrl("s");
    f.set_preedit("にほん"); // 変換中
    // RET / BackSpace / C-g / C-s も、IME に任せて検索には効かない
    f.key("\n");
    f.key(&named(Key::Backspace));
    f.ctrl("g");
    f.ctrl("s");
    assert!(f.active() && f.mb_visible());
    assert_eq!(f.entry(), "", "preedit は検索語ではない");
    // 確定 (複数文字を一度に)
    f.set_preedit("");
    f.key("日本");
    assert_eq!(f.app.borrow().search.isearch_query(), "日本");
    assert_eq!(f.sel(), Some((1, 3)));
    f.key("語");
    assert_eq!(f.sel(), Some((1, 4)));
    f.key("\n");
    assert!(!f.active() && !f.mb_visible());
    assert_eq!(f.cursor(), 4);
    // ミニバッファの変換中の文字は、本文の行には差し込まない
    f.ctrl("s");
    f.set_preedit("にほん");
    let row0 = f.ui.get_rows().iter().next().unwrap();
    assert_eq!(row0.pre_w, 0.0);
    f.set_preedit("");
}

#[test]
fn ime_keys_do_not_finish_isearch() {
    // 変換・無変換などのキーは、key_input が扱わないキーとして入力欄 (IME) に通る
    let f = setup();
    f.doc("abc\n");
    f.ctrl("s");
    f.key("\u{f8ff}");
    assert!(f.active() && f.mb_visible());
}

#[test]
fn c_m_finishes_isearch() {
    let f = setup();
    f.doc(TEXT);
    f.ctrl("s");
    f.type_q("foo");
    f.ctrl("m");
    assert!(!f.active());
    assert_eq!(f.cursor(), 3);
}

#[test]
fn query_replace_japanese() {
    let f = setup();
    f.doc("日本語と日本\n");
    f.ctrl_alt("r");
    f.set_preedit("にほん");
    f.key("\n");
    assert_eq!(f.label(), "置換する文字列: ", "変換中の RET は IME へ");
    f.set_preedit("");
    f.key("日本");
    f.key("\n");
    assert_eq!(f.label(), "置換後の文字列: ");
    f.key("ニッポン");
    f.key("\n");
    f.key("y");
    f.key("y");
    assert_eq!(f.text(), "ニッポン語とニッポン\n");
}

// ---- Windows 風の割り当て ----

#[test]
fn windows_f3_next_and_prev() {
    let f = setup();
    f.windows();
    f.doc(TEXT);
    f.ctrl("f");
    assert!(f.mb_visible());
    f.type_q("foo");
    assert_eq!(f.sel(), Some((0, 3)));
    f.key(&named(Key::F3));
    assert_eq!(f.sel(), Some((8, 11)));
    f.key(&named(Key::F3));
    assert_eq!(f.sel(), Some((25, 28)));
    f.with_mod(Key::Shift, &named(Key::F3));
    assert_eq!(f.sel(), Some((8, 11)));
    f.key("\n");
    assert!(!f.mb_visible());
    assert_eq!(f.cursor(), 8, "S-F3 で後ろ向きになったので一致の先頭");
}

#[test]
fn windows_ctrl_f_is_next_in_isearch() {
    let f = setup();
    f.windows();
    f.doc(TEXT);
    f.ctrl("f");
    f.type_q("foo");
    f.ctrl("f");
    assert_eq!(f.sel(), Some((8, 11)));
}

#[test]
fn windows_f3_opens_search() {
    let f = setup();
    f.windows();
    f.doc(TEXT);
    f.key(&named(Key::F3));
    assert!(f.mb_visible());
    assert_eq!(f.label(), "I-search: ");
}

#[test]
fn windows_escape_cancels_isearch() {
    let f = setup();
    f.windows();
    f.doc_at(TEXT, 4);
    f.ctrl("f");
    f.type_q("foo");
    assert_ne!(f.cursor(), 4);
    f.key(&named(Key::Escape));
    assert_eq!(f.cursor(), 4);
    assert_eq!(f.sel(), None);
    assert!(!f.mb_visible());
    assert_eq!(f.echo(), "中断");
}

#[test]
fn windows_escape_cancels_replace_input() {
    let f = setup();
    f.windows();
    f.doc("a1 a2\n");
    f.ctrl("h");
    assert!(f.mb_visible());
    f.type_q("a");
    f.key("\n");
    assert_eq!(f.label(), "置換後の文字列: ");
    f.key(&named(Key::Escape));
    assert!(!f.mb_visible());
    assert_eq!(f.text(), "a1 a2\n");
    assert_eq!(f.echo(), "中断");
}

#[test]
fn windows_escape_quits_replace_confirm() {
    let f = setup();
    f.windows();
    f.doc("a1 a2 a3\n");
    f.ctrl("h");
    f.type_q("a");
    f.key("\n");
    f.type_q("b");
    f.key("\n");
    f.key("y");
    f.key(&named(Key::Escape));
    assert!(!f.mb_visible());
    assert_eq!(f.text(), "b1 a2 a3\n");
}

#[test]
fn windows_backspace_edits_via_history() {
    let f = setup();
    f.windows();
    f.doc(TEXT);
    f.ctrl("f");
    f.type_q("foo");
    f.key(&named(Key::Backspace));
    assert_eq!(f.entry(), "fo");
    assert_eq!(f.app.borrow().search.isearch_query(), "fo");
}

#[test]
fn windows_edit_keys_stay_in_isearch() {
    let f = setup();
    f.windows();
    f.doc(TEXT);
    f.ctrl("f");
    f.type_q("foo");
    for k in ["v", "c", "x", "a", "z", "y"] {
        f.ctrl(k);
        assert!(f.active(), "C-{k} で検索が終わった");
    }
    assert_eq!(f.text(), TEXT);
}

#[test]
fn emacs_shift_cg_cancels_isearch() {
    let f = setup();
    f.doc_at(TEXT, 4);
    f.ctrl("s");
    f.type_q("foo");
    // Shift が付いた C-S-g も、S- を除いて C-g に照合される
    let c: slint::SharedString = char::from(Key::Control).to_string().into();
    f.dispatch(WindowEvent::KeyPressed { text: c.clone() });
    f.with_mod(Key::Shift, "G");
    f.dispatch(WindowEvent::KeyReleased { text: c });
    assert!(!f.active());
    assert_eq!(f.cursor(), 4);
}

// ---- 追加 (Rust 版の仕組みに関するもの) ----

#[test]
fn keyboard_quit_command_aborts_search_first() {
    let f = setup();
    f.doc_at(TEXT, 4);
    f.ctrl("s");
    f.type_q("foo");
    f.cmd("keyboard-quit");
    assert!(!f.active() && !f.mb_visible());
    assert_eq!(f.cursor(), 4);
    assert_eq!(f.echo(), "中断");
}

#[test]
fn changing_scheme_aborts_search() {
    let f = setup();
    f.doc_at(TEXT, 4);
    f.ctrl("s");
    f.type_q("foo");
    f.windows();
    assert!(!f.active() && !f.mb_visible());
    assert_eq!(f.cursor(), 4);
}

#[test]
fn switching_tab_ends_search() {
    let f = setup();
    f.doc(TEXT);
    f.ctrl("s");
    f.type_q("bar");
    f.run(|a| a.new_tab());
    assert!(!f.active() && !f.mb_visible());
    assert_eq!(
        f.app.borrow().tabs[0].ed.cursor(),
        7,
        "検索を始めたタブで確定する"
    );
}

#[test]
fn match_is_scrolled_into_view() {
    let f = setup();
    let mut s = "x\n".repeat(500);
    s.push_str("needle\n");
    f.doc(&s);
    f.ctrl("s");
    f.type_q("needle");
    let top = f.app.borrow().tab().top;
    assert!(
        top.line > 400,
        "一致の行が見える位置までスクロールする: {top:?}"
    );
    let rows: Vec<_> = f.ui.get_rows().iter().collect();
    assert!(rows.iter().any(|r| r.text == "needle" && r.sel_w > 0.0));
}

#[test]
fn large_document_isearch_is_responsive() {
    let f = setup();
    f.doc(&"lorem ipsum dolor sit amet\n".repeat(40_000)); // 約 1 MB
    f.ctrl("s");
    let t = std::time::Instant::now();
    f.type_q("amet");
    f.ctrl("s");
    assert!(t.elapsed().as_secs() < 20, "{:?}", t.elapsed());
    assert_eq!(f.sel().map(|(s, e)| e - s), Some(4));
}

#[test]
fn multi_char_delete_after_next_keeps_query_in_sync() {
    // C-s で次へ進んだ後 (履歴に next の分が入る) に、入力欄で 2 文字まとめて消しても、検索語が食い違わない
    let f = setup();
    f.doc(TEXT);
    f.ctrl("s");
    f.type_q("foo");
    f.ctrl("s");
    f.ui.set_mb_text("f".into());
    f.ui.invoke_mb_edited();
    assert_eq!(f.app.borrow().search.isearch_query(), "f");
    assert_eq!(f.entry(), "f");
    f.ui.set_mb_text("".into());
    f.ui.invoke_mb_edited();
    assert_eq!(f.app.borrow().search.isearch_query(), "");
}

impl Fixture {
    /// 入力欄の [a, b) (バイト位置) を選択する。
    fn select_entry(&self, a: i32, b: i32) {
        self.ui.invoke_mb_select(a, b);
    }
}

#[test]
fn isearch_backspace_deletes_entry_selection() {
    let f = setup();
    f.doc(TEXT);
    f.ctrl("s");
    f.type_q("foo ba");
    f.select_entry(1, 4); // "oo "
    f.key(&named(Key::Backspace));
    assert_eq!(f.entry(), "fba");
    assert_eq!(f.app.borrow().search.isearch_query(), "fba");
    assert!(f.active());
}

#[test]
fn isearch_delete_key_and_ctrl_h_delete_entry_selection() {
    let f = setup();
    f.doc(TEXT);
    f.ctrl("s");
    f.type_q("foo ba");
    f.select_entry(0, 4);
    f.key(&named(Key::Delete));
    assert_eq!(f.entry(), "ba");
    assert_eq!(f.app.borrow().search.isearch_query(), "ba");
    assert!(f.active());
    // C-h (Emacs): 選択があれば選択を消す
    f.type_q("z"); // "zba" (カーソルは 1 の位置)
    f.select_entry(0, 2);
    f.ctrl("h");
    assert_eq!(f.entry(), "a");
    assert_eq!(f.app.borrow().search.isearch_query(), "a");
    assert!(f.active());
}

#[test]
fn isearch_typing_over_entry_selection_replaces_it() {
    let f = setup();
    f.doc(TEXT);
    f.ctrl("s");
    f.type_q("foo ba");
    f.select_entry(4, 6); // "ba"
    f.type_q("l");
    assert_eq!(f.entry(), "foo l");
    assert_eq!(f.app.borrow().search.isearch_query(), "foo l");
    assert!(f.active());
}

#[test]
fn isearch_backspace_without_selection_still_uses_history() {
    let f = setup();
    f.doc(TEXT);
    f.ctrl("s");
    f.type_q("foo");
    f.ctrl("s");
    f.select_entry(3, 3);
    f.key(&named(Key::Backspace));
    assert_eq!(f.sel(), Some((0, 3)));
    assert_eq!(f.entry(), "foo");
}

#[test]
fn query_replace_input_backspace_deletes_entry_selection() {
    let f = setup();
    f.doc(TEXT);
    f.ctrl_alt("r");
    f.type_q("foo bar");
    f.select_entry(3, 7);
    f.key(&named(Key::Backspace));
    assert_eq!(f.entry(), "foo");
    f.key("\n");
    f.type_q("xyz!");
    f.select_entry(1, 4);
    f.key(&named(Key::Backspace));
    assert_eq!(f.entry(), "x");
    f.type_q("q");
    assert_eq!(f.entry(), "xq");
}
