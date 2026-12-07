//! リモートの操作の UI (元の `tkui/remote_ui.py` の `RemoteUI` の移植)。
//!
//! 操作は `memo_core::remote::worker::RemoteWorker` のスレッドで動く。ここは次のことをする。
//! - 操作を始める (`App::remote_start`)。同時に動くのは 1 つだけで、動いている間は `BUSY_MSG` を出す。
//! - `slint::Timer` で、操作が動いている間だけ結果とプロンプトを受け取る (`App::remote_poll`)。
//!   結果の続きの処理 (`on_done`) は、取り消されていなければ `App` に対して呼ぶ。
//! - 認証の入力は `Dialogs::ask_secret`、ホスト鍵の確認は `Dialogs::choose` で出す。
//! - C-g (`keyboard-quit`) は `App::remote_cancel` で操作を捨て、「リモートの操作を取り消しました」を出す。
//!
//! 進捗の文言 (`{host} に接続しています...` など) はエコーに出す。元の版と同じく、キーを打てばエコーは
//! 消える (`App::on_key` が最初に消す。PLANS.md の未決事項 3 の確認の結果)。
//!
//! ワーカーのスレッドは、初めてリモートの操作をするときに作る (使わなければ作らない)。

#![allow(dead_code)] // S11 以降の開く・保存が使う

use std::time::Duration;

use memo_core::location::RemoteLocation;
use memo_core::remote::worker::{
    BUSY_MSG, CANCELLED_MSG, Job, JobResult, RemoteWorker, WorkerEvent,
};
use memo_core::remote::{Logger, RemoteOptions};

use crate::app::App;
use crate::dialogs::Choice;

/// 結果とプロンプトを受け取る間隔。
pub const POLL_MS: u64 = 30;

/// 操作が終わったときの続きの処理。
pub type OnDone = Box<dyn FnOnce(&mut App, JobResult)>;
/// 取り消したときの続きの処理。
pub type OnCancel = Box<dyn FnOnce(&mut App)>;

/// 動いている操作の続きの処理。
struct Pending {
    op: memo_core::remote::worker::OpId,
    on_done: OnDone,
    on_cancel: Option<OnCancel>,
}

/// `App` が持つ、リモートの操作の状態。
pub struct RemoteUi {
    opts: RemoteOptions,
    worker: Option<RemoteWorker>,
    pending: Option<Pending>,
    timer: slint::Timer,
}

impl RemoteUi {
    pub fn new(opts: RemoteOptions) -> RemoteUi {
        RemoteUi {
            opts,
            worker: None,
            pending: None,
            timer: slint::Timer::default(),
        }
    }

    /// 接続の設定を差し替える (テスト用。作ってあるワーカーは捨てる)。
    #[cfg(test)]
    pub fn set_options(&mut self, opts: RemoteOptions) {
        self.timer.stop();
        self.pending = None;
        self.worker = None;
        self.opts = opts;
    }

    /// 操作が動いているか。
    pub fn busy(&self) -> bool {
        self.pending.is_some()
    }

    /// ワーカー (初めて使うときに作る)。ログは `errlog` へ (秘密は渡ってこない)。
    pub fn worker(&mut self) -> &mut RemoteWorker {
        let opts = &self.opts;
        self.worker.get_or_insert_with(|| {
            let logger: Logger = std::sync::Arc::new(|s: &str| {
                // テストでは実際のデータの場所に書かない
                #[cfg(not(test))]
                crate::errlog::write(s);
                #[cfg(test)]
                let _ = s;
            });
            RemoteWorker::spawn(opts.clone(), Some(logger), None)
        })
    }

    /// 作ってあるワーカー (テスト用。使うまでは作らないことの確認)。
    #[cfg(test)]
    pub fn worker_if_spawned(&self) -> Option<&RemoteWorker> {
        self.worker.as_ref()
    }

    /// 終了のとき: 操作を捨て、接続を閉じる。
    pub fn close(&mut self) {
        self.timer.stop();
        self.pending = None;
        if let Some(mut w) = self.worker.take() {
            w.shutdown();
        }
    }
}

impl App {
    /// リモートの操作が動いているか。
    pub fn remote_busy(&self) -> bool {
        self.remote.busy()
    }

    /// 操作を始める。`label` (「{host} に接続しています...」など) をエコーに出す。実行中なら
    /// `BUSY_MSG` を出して false を返す。取り消された操作の `on_done` は呼ばない。
    pub fn remote_start(
        &mut self,
        label: &str,
        loc: Option<RemoteLocation>,
        job: Job,
        on_done: OnDone,
        on_cancel: Option<OnCancel>,
    ) -> bool {
        if self.remote.busy() {
            self.set_echo(BUSY_MSG);
            return false;
        }
        let op = match self.remote.worker().start(label, loc, job) {
            Ok(op) => op,
            Err(_) => {
                self.set_echo(BUSY_MSG);
                return false;
            }
        };
        self.remote.pending = Some(Pending {
            op,
            on_done,
            on_cancel,
        });
        self.set_echo(label);
        let link = self.link.clone();
        self.remote.timer.start(
            slint::TimerMode::Repeated,
            Duration::from_millis(POLL_MS),
            move || link.post(Box::new(|a| a.remote_poll())),
        );
        true
    }

    /// ワーカーのイベントを受け取って処理する (タイマーが呼ぶ)。
    pub fn remote_poll(&mut self) {
        loop {
            let ev = match self.remote.worker.as_mut().and_then(|w| w.try_recv()) {
                Some(ev) => ev,
                None => break,
            };
            self.remote_event(ev);
        }
        if !self.remote.busy() {
            self.remote.timer.stop();
        }
    }

    fn remote_event(&mut self, ev: WorkerEvent) {
        match ev {
            WorkerEvent::Say { text, .. } => self.set_echo(text),
            WorkerEvent::NeedSecret {
                kind,
                prompt,
                reply,
                ..
            } => {
                // 答えは、そのままワーカーへ返す (`App` は要らない)
                self.dialogs
                    .clone()
                    .ask_secret(kind, &prompt, Box::new(move |s| reply.answer(s)));
            }
            WorkerEvent::NeedHostKey {
                name,
                key_type,
                fingerprint,
                reply,
                ..
            } => {
                self.dialogs.clone().choose(
                    Choice {
                        message: format!("未知のホストです: {name}"),
                        detail: format!(
                            "このホストの鍵 ({key_type}) は known_hosts にありません。\n\
                             指紋 (SHA256): {fingerprint}\n\
                             確かなホストなら接続して記録します。接続しない場合は何も記録しません。"
                        ),
                        buttons: vec!["接続して記録".to_string(), "接続しない".to_string()],
                        cancel: 1,
                    },
                    Box::new(move |i| reply.answer(i == 0)),
                );
            }
            WorkerEvent::Done { op, result } => {
                if let Some(p) = self.remote.pending.take_if(|p| p.op == op) {
                    (p.on_done)(self, result);
                }
            }
        }
    }

    /// 実行中のリモートの操作を取り消す (C-g)。取り消したら true。
    /// 操作を捨て (結果は無視する)、接続を張っている最中なら中断させ、エコーに出して `on_cancel` を呼ぶ。
    pub fn remote_cancel(&mut self) -> bool {
        let Some(p) = self.remote.pending.take() else {
            return false;
        };
        if let Some(w) = self.remote.worker.as_mut() {
            w.cancel();
        }
        self.remote.timer.stop();
        self.set_echo(CANCELLED_MSG);
        if let Some(k) = p.on_cancel {
            k(self);
        }
        true
    }
}
