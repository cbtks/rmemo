//! `i-slint-backend-testing` (ウィンドウを開かないバックエンド) で、キーとマウスの操作を確かめる。
//! クリップボードは実際のものに触れず、メモリ上のものを使う。

use std::cell::RefCell;
use std::rc::Rc;

use memo_core::osdep::Os;
use slint::platform::{Key, WindowEvent};
use slint::{ComponentHandle, LogicalPosition, LogicalSize, Model};

use crate::MainWindow;
use crate::app::{App, Settings};
use crate::clipboard::Clipboard;

struct Fixture {
    ui: MainWindow,
    app: Rc<RefCell<App>>,
}

fn setup() -> Fixture {
    i_slint_backend_testing::init_no_event_loop();
    let ui = MainWindow::new().unwrap();
    ui.window().set_size(LogicalSize::new(800.0, 600.0));
    let app = App::install(&ui, Clipboard::memory(Os::Linux), Settings::default());
    ui.show().unwrap();
    app.borrow_mut().refresh(true);
    Fixture { ui, app }
}

impl Fixture {
    fn dispatch(&self, ev: WindowEvent) {
        self.ui.window().dispatch_event(ev);
    }

    fn key(&self, text: &str) {
        self.dispatch(WindowEvent::KeyPressed { text: text.into() });
        self.dispatch(WindowEvent::KeyReleased { text: text.into() });
    }

    fn with_mod(&self, modifier: Key, text: &str) {
        let m: slint::SharedString = char::from(modifier).to_string().into();
        self.dispatch(WindowEvent::KeyPressed { text: m.clone() });
        self.key(text);
        self.dispatch(WindowEvent::KeyReleased { text: m });
    }

    /// Ctrl + 文字 (`C-x`)。
    fn ctrl(&self, text: &str) {
        self.with_mod(Key::Control, text);
    }

    /// Alt + 文字 (`M-x`)。
    fn alt(&self, text: &str) {
        self.with_mod(Key::Alt, text);
    }

    fn type_str(&self, s: &str) {
        for c in s.chars() {
            self.key(&c.to_string());
        }
    }

    fn text(&self) -> String {
        self.app.borrow().ed().text().to_string()
    }

    fn echo(&self) -> String {
        self.ui.get_echo().to_string()
    }

    fn cursor(&self) -> usize {
        self.app.borrow().ed().cursor()
    }
}

#[test]
fn typing_text_appears_in_document_and_status() {
    let f = setup();
    f.type_str("abc");
    assert_eq!(f.text(), "abc");
    assert_eq!(f.ui.get_pos_text(), "行 1, 列 4");
    f.key("\n");
    f.type_str("日本語");
    assert_eq!(f.text(), "abc\n日本語");
    assert_eq!(f.ui.get_pos_text(), "行 2, 列 4");
    assert_eq!(f.ui.get_newline_text(), "LF");
    assert_eq!(f.ui.get_encoding_text(), "UTF-8");
    // 表示用のモデルに、本文の行と行番号が入る
    let rows: Vec<_> = f.ui.get_rows().iter().collect();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].text, "abc");
    assert_eq!(rows[0].lineno, "1");
    assert_eq!(rows[1].text, "日本語");
    assert!(rows[1].current && !rows[0].current);
    // 窓の見出し
    assert_eq!(f.ui.get_window_title(), "rmemo — abc");
}

#[test]
fn prefix_key_shows_wait_state_then_message() {
    let f = setup();
    f.ctrl("x");
    assert_eq!(f.echo(), "C-x-");
    assert!(f.app.borrow().keymap.pending());
    // C-x C-s は後のステップで実装する。未実装のメッセージが出て、文字は入らない
    f.ctrl("s");
    assert!(f.echo().contains("未実装"), "{}", f.echo());
    assert_eq!(f.text(), "");
    assert!(!f.app.borrow().keymap.pending());
    // 未定義の C-x 系
    f.ctrl("x");
    f.key("z");
    assert_eq!(f.echo(), "C-x z は未定義です");
    // ESC の待ち (Emacs 風の Meta の代替)
    f.key(&char::from(Key::Escape).to_string());
    assert_eq!(f.echo(), "ESC-");
    f.ctrl("g");
    assert_eq!(f.echo(), "中断");
    assert!(!f.app.borrow().keymap.pending());
}

#[test]
fn region_copy_and_yank() {
    let f = setup();
    f.type_str("hello world");
    f.ctrl("a");
    assert_eq!(f.cursor(), 0);
    f.ctrl(" ");
    assert!(f.echo().contains("マーク"), "{}", f.echo());
    for _ in 0..5 {
        f.ctrl("f");
    }
    assert_eq!(f.app.borrow().ed().selection(), Some((0, 5)));
    f.alt("w");
    assert_eq!(f.echo(), "コピーしました");
    assert_eq!(f.app.borrow().clipboard.raw().as_deref(), Some("hello"));
    // C-e で行末へ、C-y で貼り付け
    f.ctrl("e");
    f.ctrl("y");
    assert_eq!(f.text(), "hello worldhello");
    // C-/ で元に戻す
    f.ctrl("/");
    assert_eq!(f.text(), "hello world");
}

#[test]
fn unassigned_ctrl_and_alt_chars_are_not_inserted() {
    let f = setup();
    f.type_str("a");
    f.ctrl("q");
    f.alt("q");
    f.ctrl("o");
    assert_eq!(f.text(), "a");
}

#[test]
fn new_tab_and_tab_switching() {
    let f = setup();
    f.type_str("one");
    assert_eq!(f.app.borrow().tab_count(), 1);
    f.ctrl("t");
    assert_eq!(f.app.borrow().tab_count(), 2);
    assert_eq!(f.app.borrow().current_index(), 1);
    assert_eq!(f.text(), "");
    f.type_str("two");
    assert_eq!(f.ui.get_tabs().row_count(), 2);
    assert_eq!(f.ui.get_tabs().row_data(0).unwrap().label, "one");
    assert_eq!(f.ui.get_tabs().row_data(1).unwrap().label, "two");
    assert!(f.ui.get_tabs().row_data(1).unwrap().selected);
    // C-TAB で次のタブ (2 つなので先頭へ戻る)、C-S-TAB で前のタブ
    f.ctrl(&char::from(Key::Tab).to_string());
    assert_eq!(f.app.borrow().current_index(), 0);
    f.dispatch(WindowEvent::KeyPressed {
        text: char::from(Key::Shift).to_string().into(),
    });
    f.ctrl(&char::from(Key::Backtab).to_string());
    f.dispatch(WindowEvent::KeyReleased {
        text: char::from(Key::Shift).to_string().into(),
    });
    assert_eq!(f.app.borrow().current_index(), 1);
    // C-x k でタブを閉じる
    f.ctrl("x");
    f.key("k");
    assert_eq!(f.app.borrow().tab_count(), 1);
    assert_eq!(f.text(), "one");
    // 最後のタブを閉じたら空のタブができる
    f.ctrl("x");
    f.key("k");
    assert_eq!(f.app.borrow().tab_count(), 1);
    assert_eq!(f.text(), "");
}

#[test]
fn status_position_follows_cursor_moves() {
    let f = setup();
    f.type_str("abc");
    f.key("\n");
    f.type_str("de");
    assert_eq!(f.ui.get_pos_text(), "行 2, 列 3");
    f.ctrl("p");
    // 表示行の移動は、目標の x を保つ (列 3 → 1 行目は 3 文字なので列 3)
    assert_eq!(f.ui.get_pos_text(), "行 1, 列 3");
    f.ctrl("a");
    assert_eq!(f.ui.get_pos_text(), "行 1, 列 1");
    f.ctrl("n");
    assert_eq!(f.ui.get_pos_text(), "行 2, 列 1");
    f.key(&char::from(Key::RightArrow).to_string());
    assert_eq!(f.ui.get_pos_text(), "行 2, 列 2");
    f.key(&char::from(Key::End).to_string());
    assert_eq!(f.ui.get_pos_text(), "行 2, 列 3");
    f.key(&char::from(Key::Backspace).to_string());
    assert_eq!(f.text(), "abc\nd");
}

#[test]
fn shift_arrow_extends_selection_and_typing_replaces() {
    let f = setup();
    f.type_str("abcd");
    f.key(&char::from(Key::Home).to_string());
    f.dispatch(WindowEvent::KeyPressed {
        text: char::from(Key::Shift).to_string().into(),
    });
    f.key(&char::from(Key::RightArrow).to_string());
    f.key(&char::from(Key::RightArrow).to_string());
    f.dispatch(WindowEvent::KeyReleased {
        text: char::from(Key::Shift).to_string().into(),
    });
    assert_eq!(f.app.borrow().ed().selection(), Some((0, 2)));
    f.key("X");
    assert_eq!(f.text(), "Xcd");
}

#[test]
fn zoom_commands_clamp() {
    let f = setup();
    let px0 = f.ui.get_font_px();
    f.ctrl("=");
    assert_eq!(f.app.borrow().zoom(), 1);
    assert!(f.ui.get_font_px() > px0);
    f.ctrl("0");
    assert_eq!(f.app.borrow().zoom(), 0);
    for _ in 0..30 {
        f.ctrl("-");
    }
    assert_eq!(f.app.borrow().zoom(), -5);
    assert_eq!(f.text(), "");
}

#[test]
fn keyboard_quit_hides_minibuffer() {
    let f = setup();
    f.app.borrow_mut().show_minibuffer("検索: ", "");
    assert!(f.ui.get_mb_visible());
    f.ctrl("g");
    assert!(!f.ui.get_mb_visible());
    assert!(!f.app.borrow().minibuffer_visible());
}

#[test]
fn preedit_passes_keys_through() {
    let f = setup();
    f.app
        .borrow_mut()
        .set_preedit("にほん".to_string(), Some((0, 0)));
    // 変換中は、キーマップに渡さない (Slint の既定の処理 = IME に任せる)
    f.ctrl("x");
    assert_eq!(f.echo(), "");
    assert!(!f.app.borrow().keymap.pending());
    // 変換中の文字は、本文に差し込んだ表示行として描く (本文は変わらない)
    assert_eq!(f.text(), "");
    assert_eq!(f.ui.get_rows().row_data(0).unwrap().text, "にほん");
    assert!(f.ui.get_rows().row_data(0).unwrap().pre_w > 0.0);
    f.app.borrow_mut().set_preedit(String::new(), None);
    f.app.borrow_mut().on_typed("日本");
    assert_eq!(f.text(), "日本");
}

#[test]
fn wrap_splits_rows_and_page_scroll() {
    let f = setup();
    f.app.borrow_mut().set_wrap(true);
    let long = "word ".repeat(400);
    f.app.borrow_mut().on_typed(&long);
    let rows = f.ui.get_rows().row_count();
    assert!(rows > 1);
    // 折り返しなし: 1 行
    f.app.borrow_mut().set_wrap(false);
    assert_eq!(f.ui.get_rows().row_count(), 1);
    // 100 行の本文で C-v / M-v
    f.app.borrow_mut().on_typed(&"x\n".repeat(100));
    f.alt("<");
    assert_eq!(f.cursor(), 0);
    f.ctrl("v");
    assert!(f.app.borrow().ed().line_of(f.cursor()) > 10);
    assert!(f.app.borrow().tab().top.line > 0);
    f.alt("v");
    assert_eq!(f.app.borrow().ed().line_of(f.cursor()), 0);
}

#[test]
fn mouse_click_select_copy_and_paste() {
    let f = setup();
    f.type_str("hello world");
    f.app.borrow_mut().set_echo("");
    let (gutter, lh) = (f.ui.get_gutter_w(), f.ui.get_lh());
    // 左ボタンを押して離す (行の途中で)。文字の幅はバックエンドの固定値なので、位置は厳密には見ない
    let x0 = gutter + f.ui.get_pad() + 1.0;
    f.dispatch(WindowEvent::PointerMoved {
        position: LogicalPosition::new(x0, 60.0 + lh / 2.0),
    });
    // 編集領域は、タブの帯とメニューの下。座標は実際の配置から求める
    let y = f.ui.get_caret_y() + lh / 2.0;
    assert!(y >= 0.0);
    // ダブルクリックで単語を選択し、離したときにコピーされる
    {
        let mut a = f.app.borrow_mut();
        a.on_left_pressed(x0, lh / 2.0, false);
        a.on_left_released();
        a.on_left_pressed(x0, lh / 2.0, false);
        a.on_left_released();
    }
    assert_eq!(f.app.borrow().ed().selection(), Some((0, 5)));
    assert_eq!(f.app.borrow().clipboard.raw().as_deref(), Some("hello"));
    // 右クリックで貼り付け (選択を置き換える)
    f.app.borrow_mut().on_right_pressed();
    assert_eq!(f.text(), "hello world");
    // 左クリックでリージョンが解除され、選択が消える
    f.app
        .borrow_mut()
        .on_left_pressed(x0 + 200.0, lh / 2.0, false);
    f.app.borrow_mut().on_left_released();
    assert_eq!(f.app.borrow().ed().selection(), None);
    assert!(!f.app.borrow().ed().mark_active());
    // キーボードの選択は、コピーしない
    f.app.borrow_mut().set_echo("");
    f.app.borrow_mut().tab_mut().ed.select_range(0, 3);
    f.app.borrow_mut().on_left_released();
    assert_eq!(f.app.borrow().clipboard.raw().as_deref(), Some("hello"));
}

#[test]
fn appearance_switches_palette() {
    use crate::Pal;
    use memo_core::theme::Appearance;
    let f = setup();
    f.app.borrow_mut().set_appearance(Appearance::Dark);
    let dark_bg = f.ui.global::<Pal>().get_bg();
    f.app.borrow_mut().set_appearance(Appearance::Light);
    let light_bg = f.ui.global::<Pal>().get_bg();
    assert_ne!(dark_bg, light_bg);
    assert!(!f.app.borrow().is_dark());
    f.app.borrow_mut().set_appearance(Appearance::Dark);
    assert!(f.app.borrow().is_dark());
}

/// 10 MB の文書での操作の速さ (`cargo test --release -p rmemo -- --ignored --nocapture`)。
/// 通常のテストでは実行しない。
#[test]
#[ignore]
fn perf_10mb_document() {
    use std::time::Instant;
    let f = setup();
    let line = "The quick brown fox jumps over the lazy dog. 日本語の文章も混ぜておきます。\n";
    let text = line.repeat(10_000_000 / line.len());
    let t = Instant::now();
    f.app.borrow_mut().tab_mut().ed.load(&text);
    f.app.borrow_mut().refresh(true);
    println!(
        "読み込みと最初の描画: {:?} ({} 行)",
        t.elapsed(),
        f.app.borrow().ed().line_count()
    );
    let bench = |name: &str, n: usize, mut op: Box<dyn FnMut(&Fixture)>| {
        let t = Instant::now();
        for _ in 0..n {
            op(&f);
        }
        println!(
            "{name}: 1 回 {:.3} ms",
            t.elapsed().as_secs_f64() * 1e3 / n as f64
        );
    };
    for wrap in [false, true] {
        f.app.borrow_mut().set_wrap(wrap);
        println!("--- 折り返し {}", if wrap { "あり" } else { "なし" });
        f.alt("<");
        // 文書の真ん中へ
        let mid = f.app.borrow().ed().line_start(60_000);
        f.app.borrow_mut().tab_mut().ed.set_cursor(mid);
        f.app.borrow_mut().refresh(true);
        bench("1 文字の入力", 200, Box::new(|f| f.key("a")));
        bench("C-n", 200, Box::new(|f| f.ctrl("n")));
        bench("C-p", 200, Box::new(|f| f.ctrl("p")));
        bench("C-v (1 ページ)", 100, Box::new(|f| f.ctrl("v")));
        bench(
            "ホイール 3 行",
            200,
            Box::new(|f| f.app.borrow_mut().on_wheel(0.0, f.ui.get_lh() * 3.0)),
        );
        let t = Instant::now();
        f.alt(">");
        println!("M-> (末尾へ): {:?}", t.elapsed());
        let t = Instant::now();
        f.alt("<");
        println!("M-< (先頭へ): {:?}", t.elapsed());
    }
    // 非常に長い 1 行
    let long = "あいうえお ".repeat(200_000);
    let t = Instant::now();
    f.app.borrow_mut().tab_mut().ed.load(&long);
    f.app.borrow_mut().refresh(true);
    println!("120 万字の 1 行 (折り返しあり) の描画: {:?}", t.elapsed());
    bench("  1 文字の入力", 20, Box::new(|f| f.key("a")));
    f.app.borrow_mut().set_wrap(false);
    println!("折り返しなしに切り替え: {:?}", Instant::now().elapsed());
    bench(
        "  1 文字の入力 (折り返しなし)",
        20,
        Box::new(|f| f.key("a")),
    );
}

#[test]
fn typing_after_scrolling_away_returns_to_cursor() {
    // ホイールでカーソルが画面の外へ出た後も、キーが届いて、カーソルの位置へ戻る
    let f = setup();
    let line = "The quick brown fox\n";
    f.app.borrow_mut().tab_mut().ed.load(&line.repeat(1000));
    f.app.borrow_mut().refresh(true);
    f.app.borrow_mut().on_wheel(0.0, -60.0);
    assert!(f.app.borrow().tab().top.line > 0);
    assert!(!f.ui.get_caret_visible());
    f.key("a");
    assert_eq!(f.text().chars().next(), Some('a'));
    assert_eq!(f.app.borrow().tab().top.line, 0);
    assert!(f.ui.get_caret_visible());
}
