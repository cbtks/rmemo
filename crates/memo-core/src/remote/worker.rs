//! リモートの操作を 1 本のワーカースレッドで実行する (元の版の `tkui/remote_ui.py` の RemoteUI)。
//!
//! - UI はスレッドを持たず、async も使わない。tokio のランタイムはワーカースレッドの中に閉じ込める。
//! - 同時に動かす操作は 1 つだけ。[`RemoteWorker::start`] で始め、[`RemoteWorker::cancel`] (C-g) で取り消す。
//! - 結果、進捗、認証とホスト鍵の問い合わせは、イベント ([`WorkerEvent`]) として
//!   [`RemoteWorker::try_recv`] で受け取る (UI の Timer で取り出す。`wake` で起こすこともできる)。
//! - 取り消した操作は、実行中の future を捨て、待っている問い合わせには None / false を返す。
//!   その操作のイベントと結果は UI 側で捨てる。確立済みの接続は閉じない。
//! - 保護した操作 ([`Job::new_shielded`]。保存) は、取り消しても future を捨てず、裏で最後まで動かす
//!   (一時ファイルの掃除と退避の巻き戻しを済ませるため。元の版も、取り消してもスレッドは止まらず、
//!   保存は最後まで行って結果だけを捨てていた)。結果とイベントは UI 側で捨てる。終わるまでは、
//!   次の操作を始められない (`start` は `Busy`)。終了 (`shutdown`) は、終わるのを `CLOSE_WAIT` まで待つ。
//! - パスワードとパスフレーズは保存せず、記録しない (`Debug` にも出さない)。

use std::any::Any;
use std::fmt;
use std::future::Future;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc;
use std::task::{Context, Poll};
use std::time::Duration;

use tokio::sync::{mpsc as tmpsc, oneshot};

use super::{BoxFuture, Logger, Prompter, RemoteManager, RemoteOptions, Secret, SecretKind};
use crate::location::RemoteLocation;

/// 実行中に別の操作を始めようとしたときの表示 (元の版の BUSY_MSG)。
pub const BUSY_MSG: &str = "リモートの操作を実行中です (C-g で取り消せます)";
/// 実行中に保存しようとしたときの表示 (元の版の BUSY_SAVE_MSG)。
pub const BUSY_SAVE_MSG: &str = "別のリモートの操作を実行中のため保存できません。C-g で取り消してから、もう一度保存してください。";
/// 取り消したときの表示。
pub const CANCELLED_MSG: &str = "リモートの操作を取り消しました";
/// `shutdown` が接続を閉じるのを待つ時間。
const CLOSE_WAIT: Duration = Duration::from_secs(3);
/// `shutdown` がスレッドの終わりを待つ時間。
const JOIN_WAIT: Duration = Duration::from_secs(6);

/// 操作の番号。始めるたびに増える。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct OpId(pub u64);

/// 別の操作が実行中。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Busy;

impl fmt::Display for Busy {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(BUSY_MSG)
    }
}

impl std::error::Error for Busy {}

/// 操作の結果。型は操作ごとに決め、受け取り側が [`Job::output`] と同じ型で `downcast` する。
pub type JobOutput = Box<dyn Any + Send>;

/// 進捗の表示 (「{host} に接続しています...」など)。取り消された操作の表示は捨てられる。
#[derive(Clone)]
pub struct Progress {
    op: OpId,
    tx: Events,
}

impl Progress {
    pub fn say(&self, text: impl Into<String>) {
        self.tx.send(WorkerEvent::Say {
            op: self.op,
            text: text.into(),
        });
    }
}

/// 操作に渡すもの。
pub struct JobCtx {
    pub manager: Arc<RemoteManager>,
    pub progress: Progress,
}

/// future は `Send` でなくてよい (ランタイムは 1 スレッドで、future はそこから出ない)。
type LocalFuture = Pin<Box<dyn Future<Output = JobOutput>>>;

type JobFn = Box<dyn FnOnce(JobCtx) -> LocalFuture + Send>;

/// ワーカーで動かす操作。
pub struct Job {
    f: JobFn,
    shielded: bool,
}

impl Job {
    /// `f` が返す future の出力 `T` が、そのまま結果 ([`WorkerEvent::Done`]) になる。
    pub fn new<T, F, Fut>(f: F) -> Job
    where
        T: Send + 'static,
        F: FnOnce(JobCtx) -> Fut + Send + 'static,
        Fut: Future<Output = T> + 'static,
    {
        Job {
            f: Box::new(move |ctx| {
                let fut = f(ctx);
                Box::pin(async move { Box::new(fut.await) as JobOutput })
            }),
            shielded: false,
        }
    }

    /// `new` と同じだが、取り消しても future を捨てず、裏で最後まで動かす (結果は捨てる)。
    /// 途中で止めると後始末が走らない操作 (保存) 用。
    pub fn new_shielded<T, F, Fut>(f: F) -> Job
    where
        T: Send + 'static,
        F: FnOnce(JobCtx) -> Fut + Send + 'static,
        Fut: Future<Output = T> + 'static,
    {
        let mut j = Job::new(f);
        j.shielded = true;
        j
    }
}

/// 操作の終わり。`Err` は操作が panic したときの文言。
pub type JobResult = Result<JobOutput, String>;

/// 秘密 (パスワード、パスフレーズ) への返事の口。drop すると取り消し (None)。
pub struct SecretReply(Option<oneshot::Sender<Option<Secret>>>);

impl SecretReply {
    pub fn answer(mut self, secret: Option<Secret>) {
        if let Some(tx) = self.0.take() {
            let _ = tx.send(secret);
        }
    }
    pub fn cancel(self) {
        self.answer(None);
    }
}

/// ホスト鍵の承認への返事の口。drop すると不承認。
pub struct HostKeyReply(Option<oneshot::Sender<bool>>);

impl HostKeyReply {
    pub fn answer(mut self, accept: bool) {
        if let Some(tx) = self.0.take() {
            let _ = tx.send(accept);
        }
    }
    pub fn cancel(self) {
        self.answer(false);
    }
}

/// ワーカーから UI へ渡すイベント。
pub enum WorkerEvent {
    /// 操作が終わった。
    Done { op: OpId, result: JobResult },
    /// 進捗の表示。
    Say { op: OpId, text: String },
    /// 秘密を尋ねる。`reply` で答える (drop は取り消し)。
    NeedSecret {
        op: OpId,
        kind: SecretKind,
        prompt: String,
        reply: SecretReply,
    },
    /// 未知のホスト鍵を承認するか尋ねる。
    NeedHostKey {
        op: OpId,
        name: String,
        key_type: String,
        fingerprint: String,
        reply: HostKeyReply,
    },
}

impl WorkerEvent {
    pub fn op(&self) -> OpId {
        match self {
            WorkerEvent::Done { op, .. }
            | WorkerEvent::Say { op, .. }
            | WorkerEvent::NeedSecret { op, .. }
            | WorkerEvent::NeedHostKey { op, .. } => *op,
        }
    }
}

impl fmt::Debug for WorkerEvent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            WorkerEvent::Done { op, result } => f
                .debug_struct("Done")
                .field("op", op)
                .field("ok", &result.is_ok())
                .finish(),
            WorkerEvent::Say { op, text } => f
                .debug_struct("Say")
                .field("op", op)
                .field("text", text)
                .finish(),
            WorkerEvent::NeedSecret {
                op, kind, prompt, ..
            } => f
                .debug_struct("NeedSecret")
                .field("op", op)
                .field("kind", kind)
                .field("prompt", prompt)
                .finish(),
            WorkerEvent::NeedHostKey {
                op,
                name,
                key_type,
                fingerprint,
                ..
            } => f
                .debug_struct("NeedHostKey")
                .field("op", op)
                .field("name", name)
                .field("key_type", key_type)
                .field("fingerprint", fingerprint)
                .finish(),
        }
    }
}

/// イベントを積んだときに、ワーカースレッドから呼ばれる (UI を起こす)。
pub type Wake = Arc<dyn Fn() + Send + Sync>;

#[derive(Clone)]
struct Events {
    tx: mpsc::Sender<WorkerEvent>,
    wake: Option<Wake>,
}

impl Events {
    fn send(&self, ev: WorkerEvent) {
        if self.tx.send(ev).is_ok()
            && let Some(w) = &self.wake
        {
            w();
        }
    }
}

// ---- Prompter (ワーカーの中) ----

struct UiPrompter {
    events: Events,
    /// 今動いている操作の番号 (0 は無し)。UI 側が `start` と `cancel` で同期して書き換える。
    current: Arc<AtomicU64>,
}

impl UiPrompter {
    fn op(&self) -> OpId {
        OpId(self.current.load(Ordering::SeqCst))
    }
}

impl Prompter for UiPrompter {
    fn ask_secret<'a>(
        &'a self,
        kind: SecretKind,
        prompt: &'a str,
    ) -> BoxFuture<'a, Option<Secret>> {
        let (tx, rx) = oneshot::channel();
        let (op, cur) = (self.op(), self.current.clone());
        self.events.send(WorkerEvent::NeedSecret {
            op,
            kind,
            prompt: prompt.to_owned(),
            reply: SecretReply(Some(tx)),
        });
        Box::pin(async move {
            // 取り消し (UI が同期で番号を変える) の後に届いた返事は使わない。
            let a = wait_reply(rx, &cur, op).await.flatten();
            if cur.load(Ordering::SeqCst) == op.0 {
                a
            } else {
                None
            }
        })
    }

    fn confirm_host_key<'a>(
        &'a self,
        name: &'a str,
        key_type: &'a str,
        fingerprint: &'a str,
    ) -> BoxFuture<'a, bool> {
        let (tx, rx) = oneshot::channel();
        let (op, cur) = (self.op(), self.current.clone());
        self.events.send(WorkerEvent::NeedHostKey {
            op,
            name: name.to_owned(),
            key_type: key_type.to_owned(),
            fingerprint: fingerprint.to_owned(),
            reply: HostKeyReply(Some(tx)),
        });
        Box::pin(async move {
            let a = wait_reply(rx, &cur, op).await.unwrap_or(false);
            a && cur.load(Ordering::SeqCst) == op.0
        })
    }
}

/// 返事を待つ。操作が取り消された (番号が変わった) ら、返事を待たずに None を返す。
/// 保護した操作は取り消しのあとも動き続けるので、返事の口が落ちるのを当てにできない。
async fn wait_reply<T>(mut rx: oneshot::Receiver<T>, cur: &AtomicU64, op: OpId) -> Option<T> {
    loop {
        if cur.load(Ordering::SeqCst) != op.0 {
            return None;
        }
        tokio::select! {
            r = &mut rx => return r.ok(),
            () = tokio::time::sleep(Duration::from_millis(50)) => {}
        }
    }
}

// ---- ワーカースレッド ----

enum Cmd {
    Start {
        op: OpId,
        job: Job,
    },
    Cancel {
        op: OpId,
        loc: Option<RemoteLocation>,
        /// 保護した操作か (UI が `lingering` を立てている)。
        shielded: bool,
    },
    Shutdown,
}

/// panic を捕まえながら future を進める。
struct Catch(LocalFuture);

impl Future for Catch {
    type Output = JobResult;
    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<JobResult> {
        match catch_unwind(AssertUnwindSafe(|| self.0.as_mut().poll(cx))) {
            Ok(Poll::Pending) => Poll::Pending,
            Ok(Poll::Ready(v)) => Poll::Ready(Ok(v)),
            Err(p) => Poll::Ready(Err(panic_text(p))),
        }
    }
}

fn panic_text(p: Box<dyn Any + Send>) -> String {
    let s = p
        .downcast_ref::<&str>()
        .map(|s| (*s).to_owned())
        .or_else(|| p.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "不明".to_owned());
    format!("リモートの操作が異常終了しました: {s}")
}

fn start_job(job: Job, ctx: JobCtx) -> Catch {
    match catch_unwind(AssertUnwindSafe(|| (job.f)(ctx))) {
        Ok(f) => Catch(f),
        Err(p) => {
            let msg = panic_text(p);
            Catch(Box::pin(async move { Box::new(msg) as JobOutput }))
        }
    }
}

async fn run(
    mut rx: tmpsc::UnboundedReceiver<Cmd>,
    manager: Arc<RemoteManager>,
    events: Events,
    lingering: Arc<AtomicBool>,
) {
    // 動いている操作 (番号、future、保護しているか) と、取り消されたあとも最後まで動かす操作。
    let mut running: Option<(OpId, Catch, bool)> = None;
    let mut detached: Option<Catch> = None;
    loop {
        let cmd = tokio::select! {
            biased;
            c = rx.recv() => c,
            r = async { (&mut running.as_mut().unwrap().1).await }, if running.is_some() => {
                let op = running.take().map(|(o, _, _)| o).unwrap_or(OpId(0));
                events.send(WorkerEvent::Done { op, result: r });
                continue;
            }
            _ = async { (&mut detached.as_mut().unwrap()).await }, if detached.is_some() => {
                // 結果は捨てる。これで次の操作を始められる
                detached = None;
                lingering.store(false, Ordering::SeqCst);
                continue;
            }
        };
        match cmd {
            Some(Cmd::Start { op, job }) => {
                // 前の操作は、UI が取り消した (Cancel が先に届く) か、終わっている。
                let ctx = JobCtx {
                    manager: manager.clone(),
                    progress: Progress {
                        op,
                        tx: events.clone(),
                    },
                };
                let shielded = job.shielded;
                running = Some((op, start_job(job, ctx), shielded));
            }
            Some(Cmd::Cancel { op, loc, shielded }) => {
                if running.as_ref().is_some_and(|(o, _, _)| *o == op) {
                    // 接続を張っている最中なら閉じて中断させる (確立済みの接続には触らない)。
                    if let Some(l) = &loc {
                        manager.abort_connecting(l);
                    }
                    let (_, fut, keep) = running.take().expect("running");
                    if keep {
                        // 裏で最後まで動かす。待っている問い合わせは、番号が変わったので None / false になる。
                        detached = Some(fut);
                    }
                    // そうでなければ future を捨てる。問い合わせの返事の口も落ちる。
                } else if shielded {
                    // 取り消す前に終わっていた。待たせない
                    lingering.store(false, Ordering::SeqCst);
                }
            }
            Some(Cmd::Shutdown) | None => break,
        }
    }
    drop(running);
    if let Some(d) = detached {
        // 後始末 (一時ファイルの削除など) を、少しだけ待つ
        let _ = tokio::time::timeout(CLOSE_WAIT, d).await;
    }
    let _ = tokio::time::timeout(CLOSE_WAIT, manager.close_all()).await;
}

// ---- UI 側 ----

struct Current {
    op: OpId,
    loc: Option<RemoteLocation>,
    shielded: bool,
}

/// ワーカースレッドへの窓口。UI のスレッドだけで使う。
pub struct RemoteWorker {
    cmd: tmpsc::UnboundedSender<Cmd>,
    events: mpsc::Receiver<WorkerEvent>,
    manager: Arc<RemoteManager>,
    live: Arc<AtomicU64>,
    /// 取り消した保護操作が、まだ裏で動いている。ワーカーが落とす。
    lingering: Arc<AtomicBool>,
    current: Option<Current>,
    next: u64,
    label: Option<String>,
    finished: mpsc::Receiver<()>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl RemoteWorker {
    /// ワーカースレッドを作る。`wake` はイベントを積むたびに、ワーカースレッドから呼ばれる。
    pub fn spawn(opts: RemoteOptions, logger: Option<Logger>, wake: Option<Wake>) -> RemoteWorker {
        let (ev_tx, ev_rx) = mpsc::channel();
        let events = Events { tx: ev_tx, wake };
        let current = Arc::new(AtomicU64::new(0));
        let prompter: Arc<dyn Prompter> = Arc::new(UiPrompter {
            events: events.clone(),
            current: current.clone(),
        });
        let manager = Arc::new(RemoteManager::new(opts, Some(prompter), logger));
        let (cmd_tx, cmd_rx) = tmpsc::unbounded_channel();
        let (fin_tx, fin_rx) = mpsc::channel();
        let lingering = Arc::new(AtomicBool::new(false));
        let lg = lingering.clone();
        let m = manager.clone();
        let thread = std::thread::Builder::new()
            .name("rmemo-remote".into())
            .spawn(move || {
                let rt = tokio::runtime::Builder::new_current_thread()
                    .enable_time()
                    .enable_io()
                    .build();
                if let Ok(rt) = rt {
                    rt.block_on(run(cmd_rx, m, events, lg));
                }
                let _ = fin_tx.send(());
            })
            .ok();
        RemoteWorker {
            cmd: cmd_tx,
            events: ev_rx,
            manager,
            live: current,
            lingering,
            current: None,
            next: 0,
            label: None,
            finished: fin_rx,
            thread,
        }
    }

    /// 接続の管理 (`canonical` や `config_hosts` など、待たずに使えるもの用)。
    pub fn manager(&self) -> &Arc<RemoteManager> {
        &self.manager
    }

    /// 操作を始める。実行中なら `Busy` (UI は `BUSY_MSG` を出す)。`loc` は、取り消すときに
    /// 接続中なら中断させる接続先。`label` は `label()` で読める (進捗の最初の表示用)。
    pub fn start(
        &mut self,
        label: &str,
        loc: Option<RemoteLocation>,
        job: Job,
    ) -> Result<OpId, Busy> {
        // 取り消した保護操作が裏で動いている間も、別の操作は始められない
        if self.current.is_some() || self.lingering.load(Ordering::SeqCst) {
            return Err(Busy);
        }
        self.next += 1;
        let op = OpId(self.next);
        // 番号は、ワーカーが動かし始める前に見えるようにする (問い合わせが使う)。
        self.live.store(op.0, Ordering::SeqCst);
        let shielded = job.shielded;
        if self.cmd.send(Cmd::Start { op, job }).is_err() {
            // ワーカーが終わっている (shutdown 後)。操作は始められない。
            self.live.store(0, Ordering::SeqCst);
            return Err(Busy);
        }
        self.current = Some(Current { op, loc, shielded });
        self.label = Some(label.to_owned());
        Ok(op)
    }

    /// 実行中の操作を取り消す (C-g)。取り消したら true。その操作のイベントと結果は捨てる。
    pub fn cancel(&mut self) -> bool {
        let Some(cur) = self.current.take() else {
            return false;
        };
        self.label = None;
        self.live.store(0, Ordering::SeqCst);
        if cur.shielded {
            self.lingering.store(true, Ordering::SeqCst);
        }
        let _ = self.cmd.send(Cmd::Cancel {
            op: cur.op,
            loc: cur.loc,
            shielded: cur.shielded,
        });
        true
    }

    pub fn is_busy(&self) -> bool {
        self.current.is_some()
    }

    /// 取り消した保護操作が、まだ裏で動いているか (動いている間は `start` が `Busy`)。
    pub fn is_lingering(&self) -> bool {
        self.lingering.load(Ordering::SeqCst)
    }

    pub fn current_op(&self) -> Option<OpId> {
        self.current.as_ref().map(|c| c.op)
    }

    /// 実行中の操作の表示名 (`start` の label)。
    pub fn label(&self) -> Option<&str> {
        self.label.as_deref()
    }

    /// 取り出せるイベントを 1 つ返す。取り消した操作のイベントは捨てる (返事の口は落とす)。
    pub fn try_recv(&mut self) -> Option<WorkerEvent> {
        loop {
            let ev = self.events.try_recv().ok()?;
            if let Some(ev) = self.accept(ev) {
                return Some(ev);
            }
        }
    }

    /// `try_recv` を最長 `timeout` 待つ (テストと、UI を持たない利用者用)。UI のスレッドでは使わない。
    pub fn recv_timeout(&mut self, timeout: Duration) -> Option<WorkerEvent> {
        let end = std::time::Instant::now() + timeout;
        loop {
            let left = end.saturating_duration_since(std::time::Instant::now());
            let ev = self.events.recv_timeout(left).ok()?;
            if let Some(ev) = self.accept(ev) {
                return Some(ev);
            }
        }
    }

    fn accept(&mut self, ev: WorkerEvent) -> Option<WorkerEvent> {
        if self.current.as_ref().map(|c| c.op) != Some(ev.op()) {
            return None; // 取り消した操作、または終わった操作の遅れて来たイベント
        }
        if matches!(ev, WorkerEvent::Done { .. }) {
            self.current = None;
            self.label = None;
            self.live.store(0, Ordering::SeqCst);
        }
        Some(ev)
    }

    /// 操作を捨て、すべての接続を閉じて、スレッドの終わりを (最長で数秒) 待つ。
    pub fn shutdown(&mut self) {
        self.live.store(0, Ordering::SeqCst);
        self.current = None;
        self.label = None;
        let _ = self.cmd.send(Cmd::Shutdown);
        // 終わらなければ待たずに手放す (終了時なので、プロセスと一緒に消える)。
        if let Some(t) = self.thread.take()
            && self.finished.recv_timeout(JOIN_WAIT).is_ok()
        {
            let _ = t.join();
        }
    }
}

impl Drop for RemoteWorker {
    fn drop(&mut self) {
        self.shutdown();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::osdep::Os;
    use crate::remote::testkit::{PASSWORD, SftpEnv};
    use crate::remote::{CallError, RemoteError};
    use std::time::Instant;
    use zeroize::Zeroizing;

    const WAIT: Duration = Duration::from_secs(10);
    const QUIET: Duration = Duration::from_millis(500);

    struct T {
        env: SftpEnv,
        w: RemoteWorker,
        logs: Arc<std::sync::Mutex<Vec<String>>>,
    }

    impl T {
        /// 鍵で入れる config、ホスト鍵は信頼済み。
        fn new() -> T {
            let env = SftpEnv::new();
            env.write_config(&env.default_config());
            env.trust();
            T::with(env)
        }
        /// パスワードだけで入る (クライアントの鍵を消す)。
        fn password_only() -> T {
            let env = SftpEnv::new();
            env.write_config(&format!(
                "Host test\n  HostName 127.0.0.1\n  Port {}\n  User user\n",
                env.port()
            ));
            std::fs::remove_file(env.client_key_path()).unwrap();
            env.trust();
            T::with(env)
        }
        fn with(env: SftpEnv) -> T {
            let mut o = RemoteOptions::new(Os::current(), env.env().with("USER", "user"));
            o.use_agent = false;
            o.connect_timeout = Duration::from_secs(5);
            let logs = Arc::new(std::sync::Mutex::new(Vec::new()));
            let l = logs.clone();
            let logger: Logger = Arc::new(move |s: &str| l.lock().unwrap().push(s.to_owned()));
            let w = RemoteWorker::spawn(o, Some(logger), None);
            T { env, w, logs }
        }
        fn loc(&self) -> RemoteLocation {
            RemoteLocation::new(None, "test", None, "/home/user").unwrap()
        }
        fn connect_job(&self) -> Job {
            let loc = self.loc();
            Job::new(move |c: JobCtx| async move { c.manager.connect(&loc).await })
        }
        fn read_job(&self, path: &str) -> Job {
            let loc = self.loc();
            let path = path.to_owned();
            Job::new(move |c: JobCtx| async move {
                c.manager
                    .call(&loc, "read", move |conn| {
                        let p = path.clone();
                        async move { Ok::<_, CallError>(conn.sftp.read(p).await?) }
                    })
                    .await
            })
        }
        fn write_job(&self, path: &str, data: &str) -> Job {
            let loc = self.loc();
            let (path, data) = (path.to_owned(), data.as_bytes().to_vec());
            Job::new(move |c: JobCtx| async move {
                c.manager
                    .call(&loc, "write", move |conn| {
                        let (p, d) = (path.clone(), data.clone());
                        async move { Ok::<_, CallError>(conn.sftp.write(p, &d).await?) }
                    })
                    .await
            })
        }
        /// 次の Done を取り出す (他のイベントがあれば失敗)。
        fn done(&mut self) -> (OpId, JobResult) {
            match self.w.recv_timeout(WAIT) {
                Some(WorkerEvent::Done { op, result }) => (op, result),
                other => panic!("Done を期待: {other:?}"),
            }
        }
        fn run<R: 'static>(&mut self, job: Job) -> R {
            let op = self.w.start("t", Some(self.loc()), job).unwrap();
            let (o, r) = self.done();
            assert_eq!(o, op);
            *r.unwrap().downcast::<R>().expect("型")
        }
    }

    fn sleeper(ms: u64, v: u32) -> Job {
        Job::new(move |_c: JobCtx| async move {
            tokio::time::sleep(Duration::from_millis(ms)).await;
            v
        })
    }

    fn val(r: JobResult) -> u32 {
        *r.unwrap().downcast::<u32>().unwrap()
    }

    #[test]
    fn only_one_op_at_a_time() {
        let mut t = T::new();
        let a = t.w.start("a", None, sleeper(150, 1)).unwrap();
        assert_eq!(t.w.current_op(), Some(a));
        assert_eq!(t.w.label(), Some("a"));
        assert!(t.w.is_busy());
        assert_eq!(t.w.start("b", None, sleeper(0, 2)).err(), Some(Busy));
        assert_eq!(Busy.to_string(), BUSY_MSG);
        let (op, r) = t.done();
        assert_eq!((op, val(r)), (a, 1));
        assert!(!t.w.is_busy());
        let b = t.w.start("b", None, sleeper(0, 2)).unwrap();
        assert!(b > a);
        let (op, r) = t.done();
        assert_eq!((op, val(r)), (b, 2));
        assert!(!t.w.cancel());
    }

    #[test]
    fn progress_and_panic() {
        let mut t = T::new();
        let op =
            t.w.start(
                "p",
                None,
                Job::new(|c: JobCtx| async move {
                    c.progress.say("接続しています...");
                    1u32
                }),
            )
            .unwrap();
        match t.w.recv_timeout(WAIT) {
            Some(WorkerEvent::Say { op: o, text }) => {
                assert_eq!((o, text.as_str()), (op, "接続しています..."))
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(val(t.done().1), 1);
        t.w.start(
            "x",
            None,
            Job::new(|_c: JobCtx| async move {
                if true {
                    panic!("boom");
                }
                0u32
            }),
        )
        .unwrap();
        let (_, r) = t.done();
        assert!(r.unwrap_err().contains("boom"));
        // ワーカーは生きている
        t.w.start("y", None, sleeper(0, 7)).unwrap();
        assert_eq!(val(t.done().1), 7);
    }

    #[test]
    fn cancel_while_waiting_for_password() {
        let mut t = T::password_only();
        let op = t.w.start("c", Some(t.loc()), t.connect_job()).unwrap();
        let reply = match t.w.recv_timeout(WAIT) {
            Some(WorkerEvent::NeedSecret {
                op: o,
                kind,
                prompt,
                reply,
            }) => {
                assert_eq!(o, op);
                assert_eq!(kind, SecretKind::Password);
                assert!(prompt.contains("パスワード"));
                reply
            }
            other => panic!("{other:?}"),
        };
        assert!(t.w.cancel());
        assert!(!t.w.is_busy());
        assert!(!t.w.cancel());
        // 結果もイベントも来ない。遅れた返事は無害
        reply.answer(Some(Zeroizing::new(PASSWORD.to_owned())));
        assert!(t.w.recv_timeout(QUIET).is_none());
        assert_eq!(t.env.knobs().lock().unwrap().password_attempts, 0);
        // 次の操作は、改めて尋ねる
        let op2 = t.w.start("c2", Some(t.loc()), t.connect_job()).unwrap();
        match t.w.recv_timeout(WAIT) {
            Some(WorkerEvent::NeedSecret { op: o, reply, .. }) => {
                assert_eq!(o, op2);
                reply.answer(Some(Zeroizing::new(PASSWORD.to_owned())));
            }
            other => panic!("{other:?}"),
        }
        let (o, r) = t.done();
        assert_eq!(o, op2);
        assert!(
            r.unwrap()
                .downcast::<Result<(), RemoteError>>()
                .unwrap()
                .is_ok()
        );
        assert_eq!(t.env.knobs().lock().unwrap().password_attempts, 1);
    }

    #[test]
    fn dropping_secret_reply_cancels_auth() {
        let mut t = T::password_only();
        t.w.start("c", Some(t.loc()), t.connect_job()).unwrap();
        match t.w.recv_timeout(WAIT) {
            Some(WorkerEvent::NeedSecret { reply, .. }) => drop(reply),
            other => panic!("{other:?}"),
        }
        let (_, r) = t.done();
        let r = r.unwrap().downcast::<Result<(), RemoteError>>().unwrap();
        assert_eq!(*r, Err(RemoteError::AuthCancelled));
    }

    #[test]
    fn cancel_during_slow_read_keeps_connection() {
        let mut t = T::new();
        t.run::<Result<(), RemoteError>>(t.connect_job()).unwrap();
        let w = t.write_job("/home/user/a", "hello");
        t.run::<Result<(), RemoteError>>(w).unwrap();
        let loc = t.loc();
        assert_eq!(t.w.manager().connects(&loc), 1);
        t.env.knobs().lock().unwrap().delay_once = Some(Duration::from_millis(800));
        let started = Instant::now();
        t.w.start("r", Some(loc.clone()), t.read_job("/home/user/a"))
            .unwrap();
        std::thread::sleep(Duration::from_millis(200));
        assert!(t.w.cancel());
        assert!(t.w.recv_timeout(QUIET).is_none(), "結果は捨てる");
        // 確立済みの接続は閉じない (再接続していない) ので、続けて使える
        let data = t.run::<Result<Vec<u8>, RemoteError>>(t.read_job("/home/user/a"));
        assert_eq!(data.unwrap(), b"hello");
        assert_eq!(t.w.manager().connects(&loc), 1);
        assert!(started.elapsed() < Duration::from_secs(8));
    }

    #[test]
    fn late_result_of_cancelled_op_is_discarded() {
        let mut t = T::new();
        let a = t.w.start("a", None, sleeper(0, 1)).unwrap();
        // A の結果が積まれてから取り消す
        std::thread::sleep(Duration::from_millis(200));
        assert!(t.w.cancel());
        let b = t.w.start("b", None, sleeper(100, 2)).unwrap();
        let (op, r) = t.done();
        assert_eq!((op, val(r)), (b, 2));
        assert_ne!(a, b);
        assert!(t.w.recv_timeout(QUIET).is_none());
        // 実行中に取り消した操作も、結果は来ない
        let c = t.w.start("c", None, sleeper(200, 3)).unwrap();
        assert!(t.w.cancel());
        let d = t.w.start("d", None, sleeper(300, 4)).unwrap();
        let (op, r) = t.done();
        assert_eq!((op, val(r)), (d, 4));
        assert_ne!(c, d);
        assert!(t.w.recv_timeout(QUIET).is_none());
    }

    #[test]
    fn prompt_round_trip_host_key_and_password() {
        let mut t = T::password_only();
        t.env.clear_known_hosts();
        let op = t.w.start("c", Some(t.loc()), t.connect_job()).unwrap();
        match t.w.recv_timeout(WAIT) {
            Some(WorkerEvent::NeedHostKey {
                op: o,
                name,
                key_type,
                fingerprint,
                reply,
            }) => {
                assert_eq!(o, op);
                assert_eq!(name, format!("[127.0.0.1]:{}", t.env.port()));
                assert_eq!(key_type, "ssh-ed25519");
                assert!(fingerprint.starts_with("SHA256:"));
                reply.answer(true);
            }
            other => panic!("{other:?}"),
        }
        match t.w.recv_timeout(WAIT) {
            Some(WorkerEvent::NeedSecret { reply, .. }) => {
                reply.answer(Some(Zeroizing::new(PASSWORD.to_owned())))
            }
            other => panic!("{other:?}"),
        }
        let (_, r) = t.done();
        assert!(
            r.unwrap()
                .downcast::<Result<(), RemoteError>>()
                .unwrap()
                .is_ok()
        );
        let kh = std::fs::read_to_string(t.env.known_hosts_path()).unwrap();
        assert_eq!(
            kh,
            format!("{}\n", t.env.known_hosts_line(&t.env.host_public_key()))
        );
        let logs = t.logs.lock().unwrap().join("\n");
        assert!(!logs.contains(PASSWORD));
    }

    #[test]
    fn host_key_refused_and_cancelled() {
        let mut t = T::new();
        t.env.clear_known_hosts();
        t.w.start("c", Some(t.loc()), t.connect_job()).unwrap();
        match t.w.recv_timeout(WAIT) {
            Some(WorkerEvent::NeedHostKey { reply, .. }) => reply.cancel(),
            other => panic!("{other:?}"),
        }
        let (_, r) = t.done();
        let r = r.unwrap().downcast::<Result<(), RemoteError>>().unwrap();
        assert!(matches!(*r, Err(RemoteError::HostKeyRefused(_))), "{r:?}");
        assert_eq!(
            std::fs::read_to_string(t.env.known_hosts_path()).unwrap(),
            ""
        );
        // 尋ねている間の取り消しでも、何も記録しない
        t.w.start("c", Some(t.loc()), t.connect_job()).unwrap();
        let reply = match t.w.recv_timeout(WAIT) {
            Some(WorkerEvent::NeedHostKey { reply, .. }) => reply,
            other => panic!("{other:?}"),
        };
        assert!(t.w.cancel());
        reply.answer(true);
        assert!(t.w.recv_timeout(QUIET).is_none());
        assert_eq!(
            std::fs::read_to_string(t.env.known_hosts_path()).unwrap(),
            ""
        );
    }

    #[test]
    fn wake_is_called_and_shutdown_is_quick() {
        let env = SftpEnv::new();
        env.write_config(&env.default_config());
        env.trust();
        let mut o = RemoteOptions::new(Os::current(), env.env().with("USER", "user"));
        o.use_agent = false;
        let n = Arc::new(std::sync::atomic::AtomicU32::new(0));
        let n2 = n.clone();
        let wake: Wake = Arc::new(move || {
            n2.fetch_add(1, Ordering::SeqCst);
        });
        let mut w = RemoteWorker::spawn(o, None, Some(wake));
        let loc = RemoteLocation::new(None, "test", None, "/home/user").unwrap();
        let l = loc.clone();
        w.start(
            "c",
            Some(loc.clone()),
            Job::new(move |c: JobCtx| async move { c.manager.connect(&l).await }),
        )
        .unwrap();
        assert!(matches!(
            w.recv_timeout(WAIT),
            Some(WorkerEvent::Done { .. })
        ));
        assert!(n.load(Ordering::SeqCst) >= 1);
        assert_eq!(w.manager().pool_len(), 1);
        // 実行中の操作があっても、すぐ終わる
        w.start("s", None, sleeper(60_000, 0)).unwrap();
        let t0 = Instant::now();
        let m = w.manager().clone();
        drop(w);
        assert!(t0.elapsed() < Duration::from_secs(5));
        assert_eq!(m.pool_len(), 0);
        assert_eq!(env.knobs().lock().unwrap().connections, 1);
    }

    // ---- 保護した操作 (保存) の取り消し ----

    fn names(dir: &std::path::Path) -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        v.sort();
        v
    }

    /// 書き込みの直前に知らせるようにして、保護した保存の操作を始める。
    fn start_shielded_save(t: &mut T, shielded: bool) -> mpsc::Receiver<()> {
        let (tx, rx) = mpsc::channel();
        let tx = std::sync::Mutex::new(tx);
        t.env.knobs().lock().unwrap().on_write = Some(Arc::new(move |_| {
            let _ = tx.lock().unwrap().send(());
        }));
        t.env.knobs().lock().unwrap().delay = Duration::from_millis(150);
        let loc = RemoteLocation::new(None, "test", None, "/home/user/a.txt").unwrap();
        let l = loc.clone();
        let f = move |c: JobCtx| async move { crate::remote::fs::write(&c.manager, &l, b"new\n").await };
        let job = if shielded {
            Job::new_shielded(f)
        } else {
            Job::new(f)
        };
        t.w.start("save", Some(loc), job).unwrap();
        rx
    }

    fn wait_until_not_lingering(t: &T) {
        let t0 = Instant::now();
        while t.w.is_lingering() {
            assert!(t0.elapsed() < WAIT, "終わらない");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn shielded_save_runs_to_completion_after_cancel() {
        let mut t = T::new();
        let a = t.env.local_path("/home/user/a.txt");
        std::fs::write(&a, "orig\n").unwrap();
        let rx = start_shielded_save(&mut t, true);
        rx.recv_timeout(WAIT).expect("書き込みが始まる");
        // 書いている途中で取り消す
        assert!(t.w.cancel());
        assert!(!t.w.is_busy());
        // 裏で動いている間は、次の操作を始められない
        assert!(t.w.is_lingering());
        assert_eq!(t.w.start("b", None, sleeper(0, 2)).err(), Some(Busy));
        wait_until_not_lingering(&t);
        // 結果は捨てる (Done は届かない)。保存は最後まで行い、一時ファイルも退避も残らない
        assert!(t.w.recv_timeout(QUIET).is_none());
        assert_eq!(std::fs::read_to_string(&a).unwrap(), "new\n");
        assert_eq!(names(a.parent().unwrap()), ["a.txt"]);
        // そのあとは、ふつうに操作できる
        t.env.knobs().lock().unwrap().delay = Duration::ZERO;
        let b = t.w.start("b", None, sleeper(0, 2)).unwrap();
        let (op, r) = t.done();
        assert_eq!((op, val(r)), (b, 2));
    }

    #[test]
    fn shielded_save_cleans_up_tmp_when_it_fails_after_cancel() {
        let mut t = T::new();
        let a = t.env.local_path("/home/user/a.txt");
        std::fs::write(&a, "orig\n").unwrap();
        // 一時ファイルから元の名前への rename を失敗させる (書いたあとの失敗)
        t.env.knobs().lock().unwrap().fail_rename = Some(Arc::new(|from: &str, _| {
            from.rsplit('/')
                .next()
                .is_some_and(|n| n.starts_with(".tmp-"))
        }));
        let rx = start_shielded_save(&mut t, true);
        rx.recv_timeout(WAIT).expect("書き込みが始まる");
        assert!(t.w.cancel());
        wait_until_not_lingering(&t);
        assert_eq!(std::fs::read_to_string(&a).unwrap(), "orig\n");
        assert_eq!(names(a.parent().unwrap()), ["a.txt"]); // 一時ファイルが残らない
    }

    #[test]
    fn unshielded_save_cancel_drops_the_future() {
        // 比較用: 保護しない操作は捨てられ、すぐに次を始められる (一時ファイルが残りうる)
        let mut t = T::new();
        let rx = start_shielded_save(&mut t, false);
        rx.recv_timeout(WAIT).expect("書き込みが始まる");
        assert!(t.w.cancel());
        assert!(!t.w.is_lingering());
        t.env.knobs().lock().unwrap().delay = Duration::ZERO;
        t.w.start("b", None, sleeper(0, 2)).unwrap();
        assert_eq!(val(t.done().1), 2);
    }

    #[test]
    fn shielded_op_finished_before_cancel_does_not_linger() {
        let mut t = T::new();
        let a = t.w.start(
            "s",
            None,
            Job::new_shielded(|_c: JobCtx| async move { 1u32 }),
        );
        // 結果を取り出す前に取り消す (すでに終わっていても、待たせない)
        std::thread::sleep(Duration::from_millis(100));
        assert!(a.is_ok());
        assert!(t.w.cancel());
        wait_until_not_lingering(&t);
        t.w.start("b", None, sleeper(0, 2)).unwrap();
        assert_eq!(val(t.done().1), 2);
    }
}
