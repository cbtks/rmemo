//! 起動と二重起動の防止の受け口。
//!
//! 起動の順 (元の `tkui/app.py` の `main` と同じ): 動いている rmemo があればファイルを渡して終わる
//! (ウィンドウを作らない、`main.rs`) → セッションの復元 → コマンドラインのファイルを開く
//! (空の無名タブがあれば置き換える) → ウィンドウを出す。自分が本体なら、100ms ごとに
//! 他の起動から届いた要求を取り、ファイルを開いてウィンドウを前面に出す。
//!
//! リモートの場所 (`/ssh:...`) は未読み込みのタブにして、最後に表示したタブだけを読み込む。ほかの
//! タブは、表示したときに読み込む。既に開いている場所を指定したときは、そのタブへ移る。
//! 表記の誤った場所はエラーを出して、残りを開く。

use std::time::Duration;

use memo_core::instance::{Request, Server};
use memo_core::location::OpenTarget;

use crate::app::App;

/// 他の起動から届いた要求を取る間隔。
pub const POLL_MS: u64 = 100;

impl App {
    /// 復元してから、コマンドラインのファイルを開く。
    pub fn startup(&mut self, files: &[OpenTarget]) {
        self.restore_session();
        self.open_targets(files);
    }

    /// ファイルと場所を順に開く。
    pub fn open_targets(&mut self, targets: &[OpenTarget]) {
        for t in targets {
            self.open_target(t);
        }
        // 表示するタブが決まったので、未読み込みのリモートなら読み込みを始める (起動時は、復元した
        // タブもここで始める)。タブの切り替えで頼んだ読み込みは、`App` を借りている間 (起動時) は
        // 次の pump まで動かないので、直接始める
        self.ensure_current_loaded();
        self.refresh(true);
    }

    fn open_target(&mut self, target: &OpenTarget) {
        match target {
            OpenTarget::Local(path) => {
                self.open_path(path);
            }
            OpenTarget::Remote(loc) => self.open_remote_tab(loc.clone()),
            OpenTarget::Invalid { text, reason } => {
                // 「場所が不正です」は変えない。rviewer (cbtks/rviewer) が、xmemo が引数の `/ssh:` に
                // 対応しているかを、実行ファイルの中にこの文言 (UTF-8) があるかで見分けている。変えると、
                // rviewer はエラーを出さずに、サーバーのファイルではなく手元の写しを開くようになる。
                // 変えるときは、rviewer の `crates/rviewer-core/src/xmemo.rs` の `MARKER` も直す
                self.dialogs
                    .error(&format!("場所が不正です: {text}: {reason}"));
            }
        }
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
            self.open_targets(&files);
        }
        self.raise_window();
    }

    /// ウィンドウを前面に出す (最小化を戻して、フォーカスを求める)。Wayland では前面に出せないことがある
    /// ので、できる範囲の努力。
    ///
    /// Windows では `show()` を呼ばず、`winos::raise` だけで前面に出す。表示している窓に `show()` を
    /// 呼び直すと、そのあと IME の変換モードが 0 のままになり、半角/全角で日本語入力に切り替えられなく
    /// なる (W4。実機で確かめた)。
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
    }
}
