//! 起動と二重起動の防止の受け口。
//!
//! 起動の順 (元の `tkui/app.py` の `main` と同じ): 動いている rmemo があればファイルを渡して終わる
//! (ウィンドウを作らない、`main.rs`) → セッションの復元 → コマンドラインのファイルを開く
//! (空の無名タブがあれば置き換える) → ウィンドウを出す。自分が本体なら、100ms ごとに
//! 他の起動から届いた要求を取り、ファイルを開いてウィンドウを前面に出す。

use std::path::PathBuf;
use std::time::Duration;

use memo_core::instance::{Request, Server};
use memo_core::preview::abspath;

use crate::app::App;

/// 他の起動から届いた要求を取る間隔。
pub const POLL_MS: u64 = 100;

impl App {
    /// 復元してから、コマンドラインのファイル (相対パスは作業ディレクトリから) を開く。
    pub fn startup(&mut self, files: &[PathBuf]) {
        self.restore_session();
        self.open_files(files);
    }

    /// ファイルを順に開く。相対パスは絶対にする。
    pub fn open_files(&mut self, files: &[PathBuf]) {
        for f in files {
            self.open_path(&abspath(f));
        }
        self.refresh(true);
    }

    /// 二重起動の防止の待ち受けを持ち、timer で要求を取り始める。
    pub fn start_instance_server(&mut self, server: Server) {
        self.server = Some(server);
        let link = self.link.clone();
        self.poll_timer.start(
            slint::TimerMode::Repeated,
            Duration::from_millis(POLL_MS),
            move || {
                link.post(Box::new(|a| {
                    a.poll_instance();
                }))
            },
        );
    }

    /// 届いている要求をすべて処理する。処理したら true。
    pub fn poll_instance(&mut self) -> bool {
        let reqs = self.server.as_ref().map(Server::drain).unwrap_or_default();
        let any = !reqs.is_empty();
        for r in reqs {
            self.handle_request(r);
        }
        any
    }

    /// 1 つの要求を処理する。どちらもウィンドウを前面に出す。
    pub fn handle_request(&mut self, req: Request) {
        if let Request::Open(files) = req {
            for f in files {
                self.open_path(&f);
            }
            self.refresh(true);
        }
        self.raise_window();
    }

    /// ウィンドウを前面に出す (最小化を戻して、フォーカスを求める)。Wayland では前面に出せないことがある
    /// ので、できる範囲の努力。Windows は winit の `focus_window` (Alt キーを偽装する) を使わず、
    /// `winos::raise` だけで前面に出す。
    pub fn raise_window(&self) {
        use slint::ComponentHandle;
        let Some(ui) = self.ui.upgrade() else { return };
        ui.window().set_minimized(false);
        #[cfg(not(windows))]
        {
            use slint::winit_030::WinitWindowAccessor;
            let _ = ui.show();
            ui.window().with_winit_window(|w| {
                w.focus_window();
            });
        }
        crate::winos::raise(ui.window());
        ui.invoke_focus_editor();
        // 活性化のメッセージが処理されたあとで、IME と窓の大きさを確かめる
        let weak = ui.as_weak();
        slint::Timer::single_shot(Duration::from_millis(100), move || {
            if let Some(ui) = weak.upgrade() {
                crate::winos::reassert_ime(ui.window());
                crate::winos::sync_client_size(ui.window());
            }
        });
    }
}
