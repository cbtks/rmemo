mod app;
mod clipboard;
mod dialogs;
mod fileops;
mod fontdlg;
mod help;
mod isearch_ui;
mod keys;
mod menu;
mod metrics;
mod mouse;
mod preview_ui;
mod session;
mod startup;
mod tabs;
mod view;
mod winit_hook;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_files;
#[cfg(test)]
mod tests_menu;
#[cfg(test)]
mod tests_search;

use std::path::PathBuf;

use app::{App, Services, Settings};
use clipboard::Clipboard;
use dialogs::SlintDialogs;
use memo_core::instance::{self, Negotiation};
use memo_core::osdep::{Env, Os};
use memo_core::storage::Storage;

slint::include_modules!();

fn main() -> Result<(), slint::PlatformError> {
    let files: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();

    // 動いている rmemo があれば、ファイル (無ければ「前面に出す」) を渡して終わる。
    // RMEMO_SINGLE_INSTANCE=0 で単一インスタンスにしない。
    let config = instance::Config::from_process();
    let mut server = None;
    if config.enabled() {
        let cwd = std::env::current_dir().ok();
        let msg = instance::build_message(&files, cwd.as_deref());
        match instance::negotiate(&config, &msg, instance::NEGOTIATE_ATTEMPTS) {
            Negotiation::Sent => return Ok(()),
            Negotiation::Server(s) => server = Some(s),
            Negotiation::None => {}
        }
    }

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
        fonts: std::rc::Rc::new(fontdlg::system_fonts),
    };
    let app = App::install(&ui, services, Settings::default());
    winit_hook::install(&ui, &app);
    {
        let mut a = app.borrow_mut();
        a.startup(&files);
        if let Some(s) = server {
            a.start_instance_server(s);
        }
    }
    ui.run()
}
