//! xmemo が使う環境変数の値が正しくないときに、ダイアログで示して終わる (#44)。
//!
//! データの場所が決まらないので、記録は標準エラー出力にだけ書き、`error.log` には書かない。

use memo_core::osdep::{self, Os};
use slint::ComponentHandle;

use crate::{StartupErrorWindow, errlog};

/// 表示する値の長さの上限 (文字数)。`PATHEXT` などの長い値で、窓が画面より大きくならないようにする。
const MAX_VALUE_CHARS: usize = 200;

/// 環境変数を調べる。正しくないものがあれば、ダイアログを出し、閉じられるのを待って true を返す。
/// ダイアログを出せないときも、標準エラー出力に理由を書いて true を返す。
pub fn report_invalid_env() -> bool {
    let vars = osdep::invalid_vars(Os::current(), std::env::vars_os());
    if vars.is_empty() {
        return false;
    }
    let text = message(&vars);
    errlog::write_stderr(&text);
    if let Err(e) = show(&text) {
        errlog::write_stderr(&format!("[rmemo] ダイアログを表示できません: {e}"));
    }
    true
}

/// ダイアログの文面。`vars` は名前と表示用の値の組。
fn message(vars: &[(String, String)]) -> String {
    let lines: String = vars
        .iter()
        .map(|(name, value)| format!("{name} = {}\n", shorten(value)))
        .collect();
    format!(
        "環境変数の値が正しくないため、起動できません。\n\n{lines}\n値を直してから、もう一度起動してください。"
    )
}

/// `MAX_VALUE_CHARS` 文字を超える値は、末尾を `…` にして、その長さに収める。
fn shorten(value: &str) -> String {
    if value.chars().count() <= MAX_VALUE_CHARS {
        return value.to_owned();
    }
    let head: String = value.chars().take(MAX_VALUE_CHARS - 1).collect();
    format!("{head}…")
}

/// ダイアログを出し、閉じられるまで待つ。
fn show(text: &str) -> Result<(), slint::PlatformError> {
    let w = window(text)?;
    slint::set_xdg_app_id("io.github.cbtks.Rmemo")?;
    w.run()
}

/// ダイアログの窓を作る。[OK]、Enter、Esc で隠れる (× は Slint の既定の動きで隠れる)。
fn window(text: &str) -> Result<StartupErrorWindow, slint::PlatformError> {
    let w = StartupErrorWindow::new()?;
    w.set_message(text.into());
    let weak = w.as_weak();
    w.on_close_window(move || {
        if let Some(w) = weak.upgrade() {
            let _ = w.hide();
        }
    });
    Ok(w)
}

#[cfg(test)]
mod tests {
    use super::*;
    use slint::platform::{Key, PointerEventButton, WindowEvent};
    use slint::{LogicalPosition, LogicalSize};

    fn vars(list: &[(&str, &str)]) -> Vec<(String, String)> {
        list.iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    #[test]
    fn message_shows_one_variable() {
        assert_eq!(
            message(&vars(&[("RMEMO_DIR", "C:\\memo\\\u{FFFD}")])),
            "環境変数の値が正しくないため、起動できません。\n\
             \n\
             RMEMO_DIR = C:\\memo\\\u{FFFD}\n\
             \n\
             値を直してから、もう一度起動してください。"
        );
    }

    #[test]
    fn message_shows_all_variables_in_order() {
        assert_eq!(
            message(&vars(&[("RMEMO_DIR", "a\u{FFFD}"), ("USER", "\u{FFFD}")])),
            "環境変数の値が正しくないため、起動できません。\n\
             \n\
             RMEMO_DIR = a\u{FFFD}\n\
             USER = \u{FFFD}\n\
             \n\
             値を直してから、もう一度起動してください。"
        );
    }

    /// 文字の数で切るので、日本語の途中でも壊れない。
    #[test]
    fn long_value_is_shortened() {
        for c in ["a", "あ", "𠮷"] {
            let just = c.repeat(MAX_VALUE_CHARS);
            assert_eq!(shorten(&just), just);
            let short = shorten(&c.repeat(MAX_VALUE_CHARS + 1));
            assert_eq!(short, c.repeat(MAX_VALUE_CHARS - 1) + "…");
            assert!(message(&vars(&[("PATHEXT", &(just + "x"))])).contains(&short));
        }
    }

    /// 画面なしで窓を出す。大きさは、実際の画面と同じく文面に合わせる。
    fn shown(text: &str) -> StartupErrorWindow {
        let w = window(text).unwrap();
        w.show().unwrap();
        w.window()
            .set_size(LogicalSize::new(480.0, w.get_content_height()));
        assert!(w.window().is_visible());
        w
    }

    fn press(w: &StartupErrorWindow, key: Key) {
        let text: slint::SharedString = char::from(key).to_string().into();
        w.window()
            .dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
        w.window().dispatch_event(WindowEvent::KeyReleased { text });
    }

    #[test]
    fn window_closes_by_ok_enter_escape_and_close_button() {
        i_slint_backend_testing::init_no_event_loop();
        let w = shown("a");
        press(&w, Key::Tab);
        assert!(w.window().is_visible(), "ほかのキーでは閉じない");

        let position = LogicalPosition::new(w.get_ok_x(), w.get_ok_y());
        let button = PointerEventButton::Left;
        w.window()
            .dispatch_event(WindowEvent::PointerPressed { position, button });
        w.window()
            .dispatch_event(WindowEvent::PointerReleased { position, button });
        assert!(!w.window().is_visible(), "[OK]");

        for key in [Key::Return, Key::Escape] {
            let w = shown("a");
            press(&w, key);
            assert!(!w.window().is_visible(), "{key:?}");
        }

        let w = shown("a");
        w.window().dispatch_event(WindowEvent::CloseRequested);
        assert!(!w.window().is_visible(), "×");
    }

    /// 空白の無い長い値でも折り返し、窓の高さに [OK] まで収まる。
    #[test]
    fn window_height_fits_long_message() {
        i_slint_backend_testing::init_no_event_loop();
        let short = shown(&message(&vars(&[("PATHEXT", "a")])));
        let long = shown(&message(&vars(&[("PATHEXT", &"a".repeat(200))])));
        let (h1, h2) = (short.get_content_height(), long.get_content_height());
        assert!(h2 > h1, "{h1} {h2}");
        for w in [&short, &long] {
            // ボタンの高さの半分 (14) と余白 (16)
            assert_eq!(w.get_ok_y() + 14.0 + 16.0, w.get_content_height());
        }
    }
}
