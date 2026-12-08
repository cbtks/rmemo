//! winit のイベントを Slint より先に見る。
//!
//! 1. `ModifiersChanged`: xkb の Control の状態 (CapsLock を Ctrl にする `caps:ctrl_modifier` を含む) を、
//!    Slint に Control キーの押下として教える。Slint は Ctrl が押されているかを Ctrl キーそのものの
//!    押下だけで判断するので、これが無いと CapsLock を Ctrl として使えない。
//!    離したときは、Slint が次のイベントで保持していない修飾キーを自分で下ろす。
//! 2. `Ime::Preedit(text, Some((begin, end)))`: 変換中の文字と今の文節の位置 (バイト位置) を受けて、
//!    `App` に渡す。fcitx5 は範囲ではなく今の文節の先頭の 1 点 (`begin == end`) を届ける。
//!    `Commit` / `Disabled` で変換中の文字を消す (確定した文字は見えない `TextInput` から `typed` で届く)。

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use slint::ComponentHandle;
use slint::platform::{Key, WindowEvent};
use slint::winit_030::{EventResult, WinitWindowAccessor, winit};
use winit::event::{Ime, WindowEvent as WE};

use crate::MainWindow;
use crate::app::App;

/// 窓の IME を許す、または止める。窓がまだ無い、または winit でないとき (テスト) は何もしない。
pub fn set_ime_allowed(ui: &MainWindow, allowed: bool) {
    ui.window()
        .with_winit_window(|w| w.set_ime_allowed(allowed));
}

/// 認証の入力が開いている間は、IME のイベント (変換中の文字、確定した文字) を捨てる。
/// `set_ime_allowed(false)` が効かない IME への備え。捨てないと、確定した文字が入力欄に入る。
fn drop_ime_event(secret_open: bool, ev: &WE) -> bool {
    secret_open && matches!(ev, WE::Ime(Ime::Preedit(..) | Ime::Commit(_)))
}

pub fn install(ui: &MainWindow, app: &Rc<RefCell<App>>) {
    let app = app.clone();
    let weak = ui.as_weak();
    let last_ctrl = Cell::new(false);
    ui.window().on_winit_window_event(move |win, ev| {
        let secret = weak.upgrade().is_some_and(|u| u.get_secret_visible());
        if drop_ime_event(secret, ev) {
            if let Ok(mut a) = app.try_borrow_mut() {
                a.set_preedit(String::new(), None);
            }
            return EventResult::PreventDefault;
        }
        match ev {
            WE::ModifiersChanged(m) => {
                let c = m.state().control_key();
                if c && !last_ctrl.get() {
                    win.dispatch_event(WindowEvent::KeyPressed {
                        text: char::from(Key::Control).to_string().into(),
                    });
                }
                last_ctrl.set(c);
            }
            WE::Ime(Ime::Preedit(t, sel)) => {
                if let Ok(mut a) = app.try_borrow_mut() {
                    a.set_preedit(t.clone(), *sel);
                }
            }
            WE::Ime(Ime::Commit(_)) | WE::Ime(Ime::Disabled) => {
                if let Ok(mut a) = app.try_borrow_mut() {
                    a.set_preedit(String::new(), None);
                }
            }
            _ => {}
        }
        EventResult::Propagate
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ime_text_is_dropped_only_while_the_secret_dialog_is_open() {
        let preedit = WE::Ime(Ime::Preedit("にほ".into(), Some((0, 0))));
        let commit = WE::Ime(Ime::Commit("日本".into()));
        let other = WE::Ime(Ime::Disabled);
        for ev in [&preedit, &commit] {
            assert!(drop_ime_event(true, ev));
            assert!(!drop_ime_event(false, ev));
        }
        assert!(!drop_ime_event(true, &other));
        assert!(!drop_ime_event(true, &WE::Focused(true)));
    }
}
