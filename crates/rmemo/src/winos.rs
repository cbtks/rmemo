//! Windows 専用の仕上げ (ウィンドウを前面に出す、ダークなタイトルバー)。
//! どれも best effort で、失敗は `errlog` に記録するだけ。Windows 以外では何もしない。

/// ウィンドウの HWND。取れなければ None。
#[cfg(windows)]
fn hwnd(window: &slint::Window) -> Option<isize> {
    use slint::winit_030::WinitWindowAccessor;
    use slint::winit_030::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    window
        .with_winit_window(|w| match w.window_handle().ok()?.as_raw() {
            RawWindowHandle::Win32(h) => Some(h.hwnd.get()),
            _ => None,
        })
        .flatten()
}

/// 他の rmemo (2 つ目の起動) から前面に出す要求を受ける側が `SetForegroundWindow` を呼べるように、
/// 送る前に許可する (元の `instance.py` の `AllowSetForegroundWindow(-1)`)。
pub fn allow_set_foreground() {
    #[cfg(windows)]
    // SAFETY: 引数は ASFW_ANY (u32::MAX) で、ポインタは渡さない。
    unsafe {
        windows_sys::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(u32::MAX);
    }
}

/// ウィンドウを前面に出す (最小化を戻し、一瞬だけ最前面にして、フォアグラウンドにする)。
pub fn raise(window: &slint::Window) {
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            HWND_NOTOPMOST, HWND_TOPMOST, IsIconic, SW_RESTORE, SWP_NOACTIVATE, SWP_NOMOVE,
            SWP_NOSIZE, SetForegroundWindow, SetWindowPos, ShowWindow,
        };
        // winit のウィンドウが無い (テストのバックエンドなど) ときは何もしない
        let Some(h) = hwnd(window) else { return };
        let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
        // SAFETY: h は生きているウィンドウの HWND。UI スレッドから呼ぶ。
        unsafe {
            if IsIconic(h as _) != 0 {
                ShowWindow(h as _, SW_RESTORE);
            }
            SetWindowPos(h as _, HWND_TOPMOST, 0, 0, 0, 0, flags);
            SetForegroundWindow(h as _);
        }
        // 最前面のままにしない (元の版と同じく 200ms 後に戻す)
        slint::Timer::single_shot(std::time::Duration::from_millis(200), move || {
            // SAFETY: 同上。ウィンドウが無くなっていれば何も起きずに失敗するだけ。
            unsafe {
                SetWindowPos(h as _, HWND_NOTOPMOST, 0, 0, 0, 0, flags);
            }
        });
    }
    #[cfg(not(windows))]
    let _ = window;
}

/// タイトルバーをダークにする / 戻す (`DWMWA_USE_IMMERSIVE_DARK_MODE`。古い Windows 10 は 19)。
pub fn set_dark_title(window: &slint::Window, dark: bool) {
    #[cfg(windows)]
    {
        use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
        let Some(h) = hwnd(window) else { return };
        let value: i32 = i32::from(dark);
        let set = |attr: u32| -> i32 {
            // SAFETY: value はこの呼び出しの間生きている i32 で、サイズは 4 バイト。
            unsafe { DwmSetWindowAttribute(h as _, attr, (&raw const value).cast(), 4) }
        };
        if set(20) != 0 && set(19) != 0 {
            crate::errlog::write("[rmemo] DwmSetWindowAttribute (ダークなタイトルバー) に失敗");
        }
    }
    #[cfg(not(windows))]
    let _ = (window, dark);
}
