//! Windows 専用の仕上げ (ウィンドウを前面に出す、タイトルバーとメニューの配色、大きさのずれの補正)。
//! どれも best effort で、失敗は `errlog` に記録するだけ。Windows 以外では何もしない。

/// ウィンドウの HWND。取れなければ None (ウィンドウがまだ無い、テストのバックエンドなど)。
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

/// ウィンドウを前面に出す (最小化を戻して、フォアグラウンドにする)。
///
/// winit の `focus_window` は使わない。あれは Alt キーの押下と解放を `SendInput` で偽装するので、
/// 窓がメニューバーを持つと Alt の解放でメニューの操作モードに入り、IME が切り替わらなくなる
/// (W4) 疑いがある。`SetForegroundWindow` は、送った側の `AllowSetForegroundWindow` で通るはず。
/// 通らなかったときは、最前面に出して戻すだけ (活性化しない) にして、タスクバーを点滅させる。
pub fn raise(window: &slint::Window) {
    #[cfg(windows)]
    {
        use slint::winit_030::WinitWindowAccessor;
        use slint::winit_030::winit::window::UserAttentionType;
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            HWND_NOTOPMOST, HWND_TOPMOST, IsIconic, SW_RESTORE, SWP_NOACTIVATE, SWP_NOMOVE,
            SWP_NOSIZE, SetForegroundWindow, SetWindowPos, ShowWindow,
        };
        let Some(h) = hwnd(window) else { return };
        let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
        // SAFETY: h は生きているウィンドウの HWND。UI スレッドから呼ぶ。
        let ok = unsafe {
            if IsIconic(h as _) != 0 {
                ShowWindow(h as _, SW_RESTORE);
            }
            SetForegroundWindow(h as _) != 0
        };
        if !ok {
            // SAFETY: 同上。
            unsafe {
                SetWindowPos(h as _, HWND_TOPMOST, 0, 0, 0, 0, flags);
                SetWindowPos(h as _, HWND_NOTOPMOST, 0, 0, 0, 0, flags);
            }
            window.with_winit_window(|w| {
                w.request_user_attention(Some(UserAttentionType::Informational));
            });
        }
    }
    #[cfg(not(windows))]
    let _ = window;
}

/// 前面に出したあとで、IME を許可し直す (W4 の保険)。窓が活性のときだけ。
pub fn reassert_ime(window: &slint::Window) {
    #[cfg(windows)]
    {
        use slint::winit_030::WinitWindowAccessor;
        window.with_winit_window(|w| {
            if w.has_focus() {
                w.set_ime_allowed(true);
            }
        });
    }
    #[cfg(not(windows))]
    let _ = window;
}

/// 窓の枠 (タイトルバー、メニューバー、ポップアップのメニュー) の配色を外観に合わせる。
///
/// `pref` は外観の選択 (None: システムに合わせる、Some(false): ライト、Some(true): ダーク)。
/// `dark` は今の外観が暗いか。
///
/// - タイトルバー: `DWMWA_USE_IMMERSIVE_DARK_MODE`。winit の `set_theme` も合わせて呼ぶ。
/// - ポップアップのメニュー: uxtheme の非公開の関数 (序数 135 `SetPreferredAppMode`、136
///   `FlushMenuThemes`) で、アプリの好みを強制する。
/// - メニューバー: Slint の winit バックエンドは、メニューバーの配色をシステムの配色に固定する
///   (`set_color_scheme`) ので、外観の選択が違うと合わない。muda が窓に付けるサブクラスの
///   非公開のメッセージ (`MENU_UPDATE_THEME` = 201、lparam は Dark=0 / Light=1 / Auto=2) を
///   直接送って上書きする。muda 0.21.2 の実装に依存する。
pub fn apply_chrome(window: &slint::Window, pref: Option<bool>, dark: bool) {
    #[cfg(windows)]
    win::apply_chrome(window, pref, dark);
    #[cfg(not(windows))]
    let _ = (window, pref, dark);
}

/// Windows の窓の枠の大きさと Slint が持つ大きさが違えば、本当の大きさの `WM_SIZE` を窓に送って合わせる
/// (W2 の補正)。補正したら true。
pub fn sync_client_size(window: &slint::Window) -> bool {
    #[cfg(windows)]
    {
        win::sync_client_size(window)
    }
    #[cfg(not(windows))]
    {
        let _ = window;
        false
    }
}

#[cfg(windows)]
mod win {
    use std::sync::atomic::{AtomicU32, Ordering};

    use windows_sys::Win32::Foundation::RECT;
    use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
    use windows_sys::Win32::Graphics::Gdi::{
        RDW_FRAME, RDW_INVALIDATE, RDW_UPDATENOW, RedrawWindow,
    };
    use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryA};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        DrawMenuBar, GetClientRect, IsIconic, IsZoomed, SIZE_MAXIMIZED, SIZE_RESTORED,
        SendMessageW, WM_SIZE,
    };

    use super::hwnd;

    /// muda の `MENU_UPDATE_THEME`。
    const MUDA_UPDATE_THEME: u32 = 201;

    /// uxtheme.dll の関数を序数で取る。無ければ None。
    fn uxtheme(ordinal: u16) -> Option<unsafe extern "system" fn() -> isize> {
        // SAFETY: 文字列は NUL で終わる。序数は GetProcAddress の仕様どおり下位 16 ビットに入れる。
        unsafe {
            let lib = LoadLibraryA(c"uxtheme.dll".as_ptr().cast());
            if lib.is_null() {
                return None;
            }
            GetProcAddress(lib, usize::from(ordinal) as *const u8)
        }
    }

    /// `SetPreferredAppMode` (135) と `FlushMenuThemes` (136)。
    /// 値: AllowDark=1 (システムに従う)、ForceDark=2、ForceLight=3。
    fn set_preferred_app_mode(pref: Option<bool>) {
        let mode: i32 = match pref {
            None => 1,
            Some(true) => 2,
            Some(false) => 3,
        };
        if let Some(f) = uxtheme(135) {
            // SAFETY: Windows 10 1903 以降の `int SetPreferredAppMode(int)`。
            let f: unsafe extern "system" fn(i32) -> i32 = unsafe { std::mem::transmute(f) };
            // SAFETY: 引数は整数だけ。
            unsafe { f(mode) };
        }
        if let Some(f) = uxtheme(136) {
            // SAFETY: `void FlushMenuThemes(void)`。
            unsafe { f() };
        }
    }

    /// `AllowDarkModeForWindow` (133)。
    fn allow_dark_for_window(h: isize, allow: bool) {
        if let Some(f) = uxtheme(133) {
            // SAFETY: `BOOL AllowDarkModeForWindow(HWND, BOOL)`。
            let f: unsafe extern "system" fn(isize, i32) -> i32 = unsafe { std::mem::transmute(f) };
            // SAFETY: h は生きているウィンドウの HWND。
            unsafe { f(h, i32::from(allow)) };
        }
    }

    pub fn apply_chrome(window: &slint::Window, pref: Option<bool>, dark: bool) {
        use slint::winit_030::WinitWindowAccessor;
        use slint::winit_030::winit::window::Theme;
        let Some(h) = hwnd(window) else { return };
        set_preferred_app_mode(pref);
        window.with_winit_window(|w| {
            w.set_theme(pref.map(|d| if d { Theme::Dark } else { Theme::Light }));
        });
        let value: i32 = i32::from(dark);
        let set = |attr: u32| -> i32 {
            // SAFETY: value はこの呼び出しの間生きている i32 で、サイズは 4 バイト。
            unsafe { DwmSetWindowAttribute(h as _, attr, (&raw const value).cast(), 4) }
        };
        // DWMWA_USE_IMMERSIVE_DARK_MODE は 20 (古い Windows 10 は 19)
        if set(20) != 0 && set(19) != 0 {
            crate::errlog::write("[rmemo] DwmSetWindowAttribute (ダークなタイトルバー) に失敗");
        }
        allow_dark_for_window(h, dark);
        // メニューバー: 0 = Dark、1 = Light (muda の MenuTheme)
        // SAFETY: h は生きているウィンドウの HWND。メッセージは muda のサブクラスだけが解釈する。
        unsafe {
            SendMessageW(h as _, MUDA_UPDATE_THEME, 0, isize::from(!dark));
            DrawMenuBar(h as _);
            RedrawWindow(
                h as _,
                std::ptr::null(),
                std::ptr::null_mut(),
                RDW_FRAME | RDW_INVALIDATE | RDW_UPDATENOW,
            );
        }
    }

    static LOGGED: AtomicU32 = AtomicU32::new(0);

    pub fn sync_client_size(window: &slint::Window) -> bool {
        let Some(h) = hwnd(window) else { return false };
        // SAFETY: h は生きているウィンドウの HWND。rc は書き込み先として有効。
        let (w, ht, zoomed) = unsafe {
            if IsIconic(h as _) != 0 {
                return false;
            }
            let mut rc: RECT = std::mem::zeroed();
            if GetClientRect(h as _, &mut rc) == 0 {
                return false;
            }
            (
                rc.right - rc.left,
                rc.bottom - rc.top,
                IsZoomed(h as _) != 0,
            )
        };
        if w <= 0 || ht <= 0 {
            return false;
        }
        let s = window.size();
        if s.width == w as u32 && s.height == ht as u32 {
            return false;
        }
        if LOGGED.fetch_add(1, Ordering::Relaxed) < 5 {
            crate::errlog::write(&format!(
                "[rmemo] 窓の大きさのずれを補正: Slint {}x{} / 実際 {w}x{ht}",
                s.width, s.height
            ));
        }
        let kind = if zoomed {
            SIZE_MAXIMIZED
        } else {
            SIZE_RESTORED
        };
        let lparam = (((ht as u32) << 16) | (w as u32 & 0xffff)) as isize;
        // SAFETY: winit の窓の手続きは WM_SIZE の lparam から大きさを読んで Resized を通知するだけ。
        unsafe { SendMessageW(h as _, WM_SIZE, kind as usize, lparam) };
        true
    }
}
