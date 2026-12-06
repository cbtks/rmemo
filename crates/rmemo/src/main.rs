mod app;
mod clipboard;
mod keys;
mod metrics;
mod mouse;
mod tabs;
mod view;
mod winit_hook;

#[cfg(test)]
mod tests;

use app::{App, Settings};
use clipboard::Clipboard;

slint::include_modules!();

fn main() -> Result<(), slint::PlatformError> {
    let ui = MainWindow::new()?;
    slint::set_xdg_app_id("io.github.cbtks.Rmemo")?;
    // Wayland / X11 では、クリップボードのインスタンスをアプリが終わるまで持ち続ける (App が持つ)。
    let app = App::install(&ui, Clipboard::system(), Settings::default());
    winit_hook::install(&ui, &app);
    ui.run()
}
