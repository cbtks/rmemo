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

pub fn install(ui: &MainWindow, app: &Rc<RefCell<App>>) {
    let app = app.clone();
    let last_ctrl = Cell::new(false);
    ui.window().on_winit_window_event(move |win, ev| {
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
