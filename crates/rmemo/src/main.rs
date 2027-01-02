#![cfg_attr(windows, windows_subsystem = "windows")]

mod app;
mod clipboard;
mod dialogs;
mod errlog;
mod filedialog;
mod fileops;
mod fontdlg;
mod help;
mod isearch_ui;
mod keys;
mod menu;
mod metrics;
mod mouse;
mod placement;
mod preview_ui;
mod remote_ui;
mod session;
mod startup;
mod startup_error;
mod tabs;
mod view;
mod winit_hook;
mod winos;

#[cfg(test)]
mod icon_file;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_filedialog;
#[cfg(test)]
mod tests_files;
#[cfg(test)]
mod tests_menu;
#[cfg(test)]
mod tests_perf;
#[cfg(test)]
mod tests_preview;
#[cfg(test)]
mod tests_remote;
#[cfg(test)]
mod tests_search;

use std::path::Path;

use app::{App, Services, Settings};
use clipboard::Clipboard;
use dialogs::SlintDialogs;
use memo_core::instance::{self, Negotiation};
use memo_core::location::OpenTarget;
use memo_core::osdep::{Env, Os};
use memo_core::storage::Storage;

slint::include_modules!();

fn main() -> Result<(), slint::PlatformError> {
    // 二重起動の確認とデータの読み書きの前に調べる。パニックの記録も error.log に書くので、その前に置く。
    if startup_error::report_invalid_env() {
        std::process::exit(1);
    }
    errlog::install_panic_hook();
    let result = run();
    if let Err(e) = &result {
        errlog::write(&format!("[rmemo] 起動に失敗: {e}"));
    }
    result
}

fn run() -> Result<(), slint::PlatformError> {
    let files: Vec<OpenTarget> = std::env::args_os()
        .skip(1)
        .map(|a| OpenTarget::from_arg(Path::new(&a)))
        .collect();

    // 動いている rmemo があれば、ファイル (無ければ「前面に出す」) を渡して終わる。
    // RMEMO_SINGLE_INSTANCE=0 で単一インスタンスにしない。
    let config = instance::Config::from_process();
    let mut server = None;
    if config.enabled() {
        let cwd = std::env::current_dir().ok();
        // Windows: 受け取る側がウィンドウを前面に出せるように許可する
        winos::allow_set_foreground();
        let msg = instance::build_message(&files, cwd.as_deref());
        match instance::negotiate(&config, &msg, instance::NEGOTIATE_ATTEMPTS) {
            Negotiation::Sent => return Ok(()),
            Negotiation::Server(s) => server = Some(s),
            Negotiation::None => {}
        }
    }

    // 保存した位置は、窓を作る直前に渡す (#16)。バックエンドを選ぶので、MainWindow::new の前に登録する。
    let restorer = placement::Restorer::register();
    let ui = MainWindow::new()?;
    slint::set_xdg_app_id("io.github.cbtks.Rmemo")?;
    // Wayland / X11 では、クリップボードのインスタンスをアプリが終わるまで持ち続ける (App が持つ)。
    let services = Services {
        clipboard: Clipboard::system(),
        storage: Storage::from_process(),
        dialogs: SlintDialogs::new(&ui),
        os: Os::current(),
        env: Env::from_process(),
        open_url: std::rc::Rc::new(memo_core::osdep::open_url),
        association: std::rc::Rc::new(memo_core::osdep::association),
        open_associated: std::rc::Rc::new(memo_core::osdep::open_associated),
        fonts: std::rc::Rc::new(fontdlg::system_fonts),
        remote: memo_core::remote::RemoteOptions::from_process(),
        end_state: std::rc::Rc::new(placement::end_state),
    };
    let app = App::install(&ui, services, Settings::default());
    winit_hook::install(&ui, &app);
    {
        let mut a = app.borrow_mut();
        a.startup(&files);
        // startup が session.json を読んだ後、イベントループを回す前に渡す
        restorer.set(&ui, a.last_position.clone(), a.last_size.0);
        if let Some(s) = server {
            a.start_instance_server(s);
        }
    }
    #[cfg(windows)]
    {
        // 窓 (HWND) はイベントループが回り出してから作られる。作られたら、メニューバーの分だけ窓を
        // 高くし (W2)、枠の配色を外観に合わせる (起動前に呼んでも HWND が無く、強制したライトでも
        // タイトルバーが暗いままになる)。メニューバーが遅れて付いたときのために、もう一度行う。
        let weak = ui.as_weak();
        let app2 = app.clone();
        let _ = slint::spawn_local(async move {
            use slint::winit_030::WinitWindowAccessor;
            let Some(ui) = weak.upgrade() else { return };
            if ui.window().winit_window().await.is_err() {
                return;
            }
            let fitted = winos::fit_frame_to_menu(ui.window());
            app2.borrow().apply_title_bars();
            let app3 = app2.clone();
            let weak = ui.as_weak();
            slint::Timer::single_shot(std::time::Duration::from_millis(300), move || {
                if !fitted && let Some(ui) = weak.upgrade() {
                    winos::fit_frame_to_menu(ui.window());
                }
                app3.borrow().apply_title_bars();
            });
        });
    }
    ui.run()
}
