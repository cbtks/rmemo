//! ウィンドウの位置を、窓から取って返すことと、次の起動で戻すこと (#16)。戻してよいかの判定は
//! `memo_core::placement`。rviewer (cbtks/rviewer#19) の `placement.rs` と同じ設計。
//!
//! 窓はイベント ループが回り出してから作られる。winit の `resumed` は、その直前にディスプレイの一覧を
//! 調べられる形で呼ばれるので、そこで位置を渡す。窓は見えないまま位置が決まるので、違う位置に出てから
//! 動くことがない。Wayland では、アプリから位置を取ることも決めることもできないので、何もしない。

use std::cell::RefCell;
use std::rc::Rc;

use memo_core::placement::{Discard, Display, WindowPosition, restore};
use slint::winit_030::{CustomApplicationHandler, EventResult, WinitWindowAccessor, winit};
use slint::{ComponentHandle, PhysicalPosition};
use winit::event_loop::ActiveEventLoop;
use winit::monitor::MonitorHandle;

use crate::{MainWindow, errlog};

/// 終了するときの窓の状態。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EndState {
    /// ふつうの窓。位置が取れないとき (Wayland、窓がまだ無いとき、ディスプレイの一覧が空のとき) は `None`。
    Normal(Option<WindowPosition>),
    /// 最大化、最小化、全画面のどれか。大きさも位置も、ふつうの窓のものではない。
    NotNormal,
}

/// 終了するときの窓の状態を取る部品 (テストで差し替える。本物は `end_state`)。
pub type EndStateProbe = Rc<dyn Fn(&slint::Window) -> EndState>;

/// 実際の窓から取る。`slint::Window::position` は、取れないときに (0, 0) を返すので使わない。
pub fn end_state(window: &slint::Window) -> EndState {
    window
        .with_winit_window(|w| {
            if w.is_minimized() == Some(true) || w.is_maximized() {
                return EndState::NotNormal;
            }
            let displays: Vec<Display> =
                w.available_monitors().filter_map(|m| display(&m)).collect();
            // 全画面にする機能は無いが、Linux ではウィンドウ マネージャーの操作で全画面になる。X11 の
            // `fullscreen()` は、アプリが自分でしたときしか分からないので、大きさでも見る。
            let inner_origin = w.inner_position().ok().map(|p| (p.x, p.y));
            if w.fullscreen().is_some()
                || fills_display(inner_origin, w.inner_size().into(), &displays)
            {
                return EndState::NotNormal;
            }
            // 一覧が空のものを保存すると、次の起動で読めない
            let position = w
                .outer_position()
                .ok()
                .filter(|_| !displays.is_empty())
                .map(|p| WindowPosition::new(p.x, p.y, displays));
            EndState::Normal(position)
        })
        .unwrap_or(EndState::Normal(None))
}

/// 窓を作る直前に、保存した位置を渡す部品。窓を作る前に登録し、中身 (`set`) は session.json を
/// 読んでから入れる。
pub struct Restorer(Rc<RefCell<Option<Pending>>>);

struct Pending {
    ui: slint::Weak<MainWindow>,
    saved: Option<WindowPosition>,
    /// 窓の幅 (論理 px。session.json の `window` の `width`)。
    width: u32,
}

impl Restorer {
    /// バックエンドを選んで登録する。`MainWindow::new` より前に呼ぶ。失敗したとき (`SLINT_BACKEND` が
    /// 使えない名前のときなど) は、記録だけして続ける。位置は戻らず、`MainWindow::new` がバックエンドを選ぶ。
    pub fn register() -> Self {
        let pending = Rc::default();
        if let Err(e) = slint::BackendSelector::new()
            .with_winit_custom_application_handler(Handler(Rc::clone(&pending)))
            .select()
        {
            errlog::write(&format!(
                "[rmemo] ウィンドウの位置を復元せずに起動します: {e}"
            ));
        }
        Restorer(pending)
    }

    /// 窓と、保存した位置と、窓の幅 (論理 px) を渡す。イベント ループを回す前に呼ぶ。
    pub fn set(&self, ui: &MainWindow, saved: Option<WindowPosition>, width: u32) {
        *self.0.borrow_mut() = Some(Pending {
            ui: ui.as_weak(),
            saved,
            width,
        });
    }
}

struct Handler(Rc<RefCell<Option<Pending>>>);

impl CustomApplicationHandler for Handler {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) -> EventResult {
        // 最初の 1 回だけ動く
        let pending = self.0.borrow_mut().take();
        if let Some(pending) = pending {
            let result = pending.apply(event_loop);
            if errlog::debug_enabled() {
                errlog::write(&format!("[rmemo] ウィンドウの位置: {result}"));
            }
        }
        EventResult::Propagate
    }
}

impl Pending {
    /// 位置を戻せるなら窓に渡す。返すのは記録に書く結果。
    fn apply(self, event_loop: &ActiveEventLoop) -> String {
        if is_wayland(event_loop) {
            return "復元しない (Wayland)".into();
        }
        let Some(saved) = self.saved else {
            return "復元しない (保存なし)".into();
        };
        let monitors: Vec<MonitorHandle> = event_loop.available_monitors().collect();
        let now: Vec<Display> = monitors.iter().filter_map(display).collect();
        let min_scale = monitors
            .iter()
            .map(|m| m.scale_factor())
            .reduce(f64::min)
            .unwrap_or(1.0);
        match restore(&saved, &now, self.width, min_scale) {
            Ok((x, y)) => {
                let Some(ui) = self.ui.upgrade() else {
                    return "復元しない (窓が無い)".into();
                };
                ui.window().set_position(PhysicalPosition::new(x, y));
                format!("復元した ({x}, {y})")
            }
            Err(reason) => {
                let reason = match reason {
                    Discard::NoDisplays => "ディスプレイの一覧が取れない",
                    Discard::DisplaysChanged => "ディスプレイの構成が違う",
                    Discard::OffScreen => "画面の外",
                };
                format!("破棄した ({reason})。保存: {saved:?}、今のディスプレイ: {now:?}")
            }
        }
    }
}

/// Wayland で動いているか。
fn is_wayland(event_loop: &ActiveEventLoop) -> bool {
    #[cfg(target_os = "linux")]
    {
        use winit::platform::wayland::ActiveEventLoopExtWayland;
        event_loop.is_wayland()
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = event_loop;
        false
    }
}

/// winit のモニターを `Display` にする。大きさが 0 のものは `None`。
fn display(m: &MonitorHandle) -> Option<Display> {
    let (pos, size) = (m.position(), m.size());
    (size.width > 0 && size.height > 0).then_some(Display {
        x: pos.x,
        y: pos.y,
        width: size.width,
        height: size.height,
    })
}

/// 窓の中身が、どれかのディスプレイとちょうど重なるか (全画面とみなす)。大きさに加えて、中身の左上が
/// そのディスプレイの左上と同じかも見る (別のディスプレイの解像度とたまたま同じ大きさのふつうの窓を、
/// 全画面とみなさないため)。中身の左上が取れなければ、大きさだけで判断する。
fn fills_display(origin: Option<(i32, i32)>, inner: (u32, u32), displays: &[Display]) -> bool {
    displays
        .iter()
        .any(|d| (d.width, d.height) == inner && origin.is_none_or(|o| o == (d.x, d.y)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fullscreen_is_told_by_size() {
        let display = |x, width, height| Display {
            x,
            y: 0,
            width,
            height,
        };
        let displays = [display(0, 1920, 1080), display(1920, 2560, 1440)];
        // 中身の左上が取れないときは、大きさだけで判断する
        assert!(fills_display(None, (1920, 1080), &displays));
        assert!(fills_display(None, (2560, 1440), &displays));
        assert!(!fills_display(None, (1920, 1032), &displays));
        assert!(!fills_display(None, (2560, 1080), &displays));
        assert!(!fills_display(None, (1920, 1080), &[]));
        // 左上もそのディスプレイと同じなら全画面
        assert!(fills_display(Some((0, 0)), (1920, 1080), &displays));
        assert!(fills_display(Some((1920, 0)), (2560, 1440), &displays));
        // 別のディスプレイの解像度とたまたま同じ大きさの、ふつうの窓
        assert!(!fills_display(Some((100, 50)), (1920, 1080), &displays));
        assert!(!fills_display(Some((0, 0)), (2560, 1440), &displays));
    }
}
