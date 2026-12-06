use memo_core as _;

slint::include_modules!();

fn main() -> Result<(), slint::PlatformError> {
    let window = MainWindow::new()?;
    slint::set_xdg_app_id("io.github.cbtks.Rmemo")?;
    window.run()
}
