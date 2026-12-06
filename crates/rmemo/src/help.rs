//! ヘルプ (キー操作一覧) と About の窓。どちらも MainWindow とは別の窓で、モードレス。
//!
//! - ヘルプ: 読むだけの等幅の文面 (`keymap::help_text`)。開いていれば作り直さず、文面を更新して
//!   前面に出す。キーアサインを切り替えたら、開いている窓の文面も作り直す。ESC で閉じる。
//!   大きさは最初 520x600 (論理 px) で、固定しない。ホイール、スクロールバー、↑↓ PageUp/PageDown Home/End
//!   (C-n/C-p、C-v/M-v、空白も) でスクロールできる。
//! - About: アプリ名、版、ライセンス、`AboutSlint` (Slint の Royalty-free ライセンスの条件)。

use memo_core::keymap::help_text;
use slint::ComponentHandle;

use crate::app::{App, fill_pal};
use crate::{AboutWindow, HelpWindow, Pal};

impl App {
    /// ヘルプの窓を出す。開いていればそれを使い回す。
    pub fn show_help(&mut self) {
        let text = help_text(self.keymap.scheme());
        if self.help.is_none() {
            let Ok(w) = HelpWindow::new() else {
                self.set_echo("ヘルプを開けません");
                return;
            };
            let weak = w.as_weak();
            w.on_close_window(move || {
                if let Some(w) = weak.upgrade() {
                    let _ = w.hide();
                }
            });
            self.help = Some(w);
        }
        if let Some(w) = &self.help {
            w.set_body(text.into());
            self.fill_sub_window_pal();
            let _ = w.show();
            crate::winos::set_dark_title(w.window(), self.is_dark());
        }
    }

    /// 開いているヘルプの文面を、今のキーアサインで作り直す。
    pub(crate) fn refresh_help(&mut self) {
        if let Some(w) = &self.help {
            w.set_body(help_text(self.keymap.scheme()).into());
        }
    }

    /// About の窓を出す。
    pub fn show_about(&mut self) {
        if self.about.is_none() {
            let Ok(w) = AboutWindow::new() else {
                self.set_echo("About を開けません");
                return;
            };
            w.set_version(env!("CARGO_PKG_VERSION").into());
            let weak = w.as_weak();
            w.on_close_window(move || {
                if let Some(w) = weak.upgrade() {
                    let _ = w.hide();
                }
            });
            self.about = Some(w);
        }
        self.fill_sub_window_pal();
        if let Some(w) = &self.about {
            let _ = w.show();
            crate::winos::set_dark_title(w.window(), self.is_dark());
        }
    }

    /// ヘルプと About の配色を、今の外観に合わせる。
    fn fill_sub_window_pal(&self) {
        let dark = self.is_dark();
        let p = if dark {
            memo_core::theme::DARK
        } else {
            memo_core::theme::LIGHT
        };
        if let Some(h) = &self.help {
            fill_pal(&h.global::<Pal>(), &p);
            h.set_dark(dark);
        }
        if let Some(a) = &self.about {
            fill_pal(&a.global::<Pal>(), &p);
            a.set_dark(dark);
        }
    }
}
