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
//!
//! 開く (`open_remote`)、再読み込み (`remote_reload`)、終了時の確認 (`check_state`)、保存
//! (`remote_save`) もここにある。元の版 `RemoteUI.open_location` / `reload_tab` / `check_state` /
//! `save_tab` の移植で、続きの処理は `Done` などの callback で渡す。

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use memo_core::editor::{Editor, LoadState};
use memo_core::location::{DocPath, RemoteLocation};
use memo_core::remote::worker::{
    BUSY_MSG, BUSY_SAVE_MSG, CANCELLED_MSG, Job, JobCtx, JobResult, RemoteWorker, WorkerEvent,
};
use memo_core::remote::{self, Logger, RemoteError, RemoteOptions};
use memo_core::storage::PlaceTab;
use memo_core::textio::{self, DiskStamp, DiskState, Document, TextEncoding};

use crate::app::App;
use crate::dialogs::Choice;
use crate::fileops::{
    Done, RELOAD_CHANGED_MSG, SAVE_CHANGED_MSG, opened_as_cp932_text, saved_text,
};

/// 保存に失敗したときの選択肢 (元の `SAVE_FAIL_BUTTONS`)。
pub const SAVE_FAIL_BUTTONS: [&str; 3] = ["再試行", "ローカルに名前を付けて保存", "キャンセル"];
/// 保存に失敗したときの補足。
pub const SAVE_FAIL_DETAIL: &str = "変更は失われていません。";

/// 開いた結果 (開いた、または既に開いていたタブの番号。失敗は `None`)。
pub type OpenDone = Box<dyn FnOnce(&mut App, Option<u64>)>;

/// 状態の確認の結果 (`None` は判定しない)。
pub type StateDone = Box<dyn FnOnce(&mut App, Option<DiskState>)>;

/// 操作の失敗 (表示用の文言)。
pub(crate) struct OpErr {
    pub(crate) text: String,
    /// 文字コードの失敗 (`開けません:` を付けずに見せる)。
    pub(crate) decode: bool,
}

/// ジョブの結果を取り出す。`Err` は失敗、またはジョブが panic した。
pub(crate) fn unpack<T: 'static>(r: JobResult) -> Result<T, OpErr> {
    match r {
        Ok(b) => match b.downcast::<Result<T, RemoteError>>() {
            Ok(r) => (*r).map_err(|e| OpErr {
                decode: matches!(e, RemoteError::Decode(_)),
                text: e.to_string(),
            }),
            Err(_) => Err(OpErr {
                text: "内部エラー: 結果の型が違います".into(),
                decode: false,
            }),
        },
        Err(e) => Err(OpErr {
            text: e,
            decode: false,
        }),
    }
}

/// 記録 (`error.log`)。テストでは実際のデータの場所に書かない。
fn log(s: &str) {
    #[cfg(not(test))]
    crate::errlog::write(s);
    #[cfg(test)]
    let _ = s;
}

/// 同じ場所か (host の小文字、user、port、パスの字面)。
fn same_loc(a: &RemoteLocation, b: &RemoteLocation) -> bool {
    DocPath::Remote(a.clone()).same_place(&DocPath::Remote(b.clone()))
}

/// 1 回だけ呼ぶ callback を、完了と取り消しの両方から持てるようにする。
type Once<T> = Rc<RefCell<Option<T>>>;

fn once<T>(v: T) -> Once<T> {
    Rc::new(RefCell::new(Some(v)))
}

/// 保存の依頼 (やり直しと失敗の処理に渡す)。
struct SaveReq {
    id: u64,
    target: Option<RemoteLocation>,
    dest: RemoteLocation,
    quitting: bool,
    check: bool,
}

/// 保存の操作の結果。
enum SaveOut {
    /// 書かなかった (保存の直前の確認で、変更されていた、または無かった)。
    Skipped(DiskState),
    /// 書いた (実際に書いた場所、保存の後のディスクの状態)。
    Saved(RemoteLocation, Option<DiskStamp>),
}

/// 別の操作が動いているとき、未読み込みのタブの読み込みをやり直すまでの時間。
pub const LOAD_RETRY_MS: u64 = 200;
/// C-g で読み込みを取り消したときの理由 (元の版と同じ)。
pub const CANCELLED_LOAD_REASON: &str = "取り消しました";

/// 結果とプロンプトを受け取る間隔。
pub const POLL_MS: u64 = 30;

/// 操作が終わったときの続きの処理。
pub type OnDone = Box<dyn FnOnce(&mut App, JobResult)>;
/// 取り消したときの続きの処理。
pub type OnCancel = Box<dyn FnOnce(&mut App)>;

/// 進捗の出し先 (既定はエコー)。ファイルのダイアログは、自分の状態の表示に出す (元の `sink`)。
pub type Sink = Rc<dyn Fn(&str)>;

/// 動いている操作の続きの処理。
struct Pending {
    op: memo_core::remote::worker::OpId,
    on_done: OnDone,
    on_cancel: Option<OnCancel>,
    sink: Option<Sink>,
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

    /// 動いている操作の番号。
    pub fn current_op(&self) -> Option<memo_core::remote::worker::OpId> {
        self.pending.as_ref().map(|p| p.op)
    }

    /// 接続先の候補 (`~/.ssh/config` の Host)。ワーカーは作らない (`RemoteManager::config_hosts` と同じ読み方)。
    pub fn config_hosts(&self) -> Vec<String> {
        memo_core::sshconfig::SshConfig::config_hosts(self.opts.os, &self.opts.env)
            .unwrap_or_default()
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
        self.remote_start_with(label, loc, job, on_done, on_cancel, None)
    }

    /// `remote_start`。`sink` があれば、進捗 (`label` も) をエコーでなくそこへ出す。
    pub fn remote_start_with(
        &mut self,
        label: &str,
        loc: Option<RemoteLocation>,
        job: Job,
        on_done: OnDone,
        on_cancel: Option<OnCancel>,
        sink: Option<Sink>,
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
            sink: sink.clone(),
        });
        match sink {
            Some(k) => k(label),
            None => self.set_echo(label),
        }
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
            WorkerEvent::Say { op, text } => {
                let sink = self
                    .remote
                    .pending
                    .as_ref()
                    .filter(|p| p.op == op)
                    .and_then(|p| p.sink.clone());
                match sink {
                    Some(k) => k(&text),
                    None => self.set_echo(text),
                }
            }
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

// ---- 開く、再読み込み、終了時の確認、保存 ----
impl App {
    /// ワーカーの接続の管理で、接続先を正規にした場所 (接続はしない)。
    fn canon(&mut self, loc: &RemoteLocation) -> RemoteLocation {
        self.remote.worker().manager().canonical(loc)
    }

    /// リモートのタブの正規の場所。サーバーで解決済み (`remote_real`) ならそれ、未読み込みなら字面を正規にしたもの。
    fn real_of(&mut self, idx: usize) -> Option<RemoteLocation> {
        let ed = &self.tabs[idx].ed;
        if let Some(r) = &ed.remote_real {
            return Some(r.clone());
        }
        match ed.path.clone() {
            Some(DocPath::Remote(l)) => Some(self.canon(&l)),
            _ => None,
        }
    }

    /// `loc` (字面) か `real` (正規の場所。解決済み) が同じリモートのタブ (`exclude` のタブは除く)。
    /// 字面が違っても、別名と HostName、user の省略と config の User、host と host#22 は同じ場所とみなす。
    pub(crate) fn find_remote_tab(
        &mut self,
        loc: &RemoteLocation,
        real: Option<&RemoteLocation>,
        exclude: Option<u64>,
    ) -> Option<usize> {
        for i in 0..self.tabs.len() {
            if Some(self.tabs[i].id) == exclude {
                continue;
            }
            let Some(DocPath::Remote(p)) = self.tabs[i].ed.path.clone() else {
                continue;
            };
            if same_loc(&p, loc) {
                return Some(i);
            }
            if let Some(real) = real
                && self.real_of(i).is_some_and(|r| same_loc(&r, real))
            {
                return Some(i);
            }
        }
        None
    }

    fn open_failed(&mut self, loc: &RemoteLocation, e: &OpErr, what: &str) {
        log(&format!("[rmemo] remote {what} failed"));
        let msg = if e.decode {
            e.text.clone()
        } else {
            format!("開けません: {}: {}", loc.display_full(), e.text)
        };
        self.set_echo(msg.clone());
        self.dialogs.error(&msg);
    }

    /// `loc` を開く。開いたタブ (または既存のタブ) を `done` に渡す (失敗は `None`)。
    /// 始められなかった (別の操作が実行中) ときは false (`done` は呼ばない)。
    pub fn open_remote(&mut self, loc: RemoteLocation, done: Option<OpenDone>) -> bool {
        let done: OpenDone = done.unwrap_or_else(|| Box::new(|_, _| {}));
        // 字面が同じなら、接続せずに既存のタブへ (未読み込みなら読み込む)
        if let Some(i) = self.find_remote_tab(&loc, None, None) {
            self.select_tab(i);
            let id = self.tabs[i].id;
            self.ensure_loaded(id, true);
            done(self, Some(id));
            return true;
        }
        let l2 = loc.clone();
        let job = Job::new(move |c: JobCtx| async move {
            c.progress.say(format!("{} に接続しています...", l2.host));
            c.manager.connect(&l2).await?;
            let real = remote::fs::resolve(&c.manager, &l2).await?;
            Ok::<_, RemoteError>(c.manager.canonical(&real))
        });
        let l2 = loc.clone();
        let label = format!("{} に接続しています...", loc.host);
        self.remote_start(
            &label,
            Some(loc),
            job,
            Box::new(move |a, r| match unpack::<RemoteLocation>(r) {
                Err(e) => {
                    a.open_failed(&l2, &e, "open");
                    done(a, None);
                }
                Ok(real) => {
                    if let Some(i) = a.find_remote_tab(&l2, Some(&real), None) {
                        a.select_tab(i);
                        a.set_echo(format!("既に開いています: {}", real.display_full()));
                        let id = a.tabs[i].id;
                        a.ensure_loaded(id, true);
                        done(a, Some(id));
                    } else {
                        a.read_remote(l2, real, done);
                    }
                }
            }),
            None,
        )
    }

    /// `loc` を未読み込みのタブで開く (引数で指定した場所)。同じ場所のタブがあれば、そこへ移る。
    /// 読み込みに失敗したタブは、未読み込みに戻す。読み込みは、呼び出し側が始める。
    pub(crate) fn open_remote_tab(&mut self, loc: RemoteLocation) {
        let real = self.canon(&loc);
        if let Some(i) = self.find_remote_tab(&loc, Some(&real), None) {
            if matches!(self.tabs[i].ed.load_state(), LoadState::Failed(_)) {
                self.tabs[i].ed.reset_unloaded();
                self.tabs[i].layout.clear();
            }
            self.select_tab(i);
            return;
        }
        self.install_opened(Editor::unloaded_remote(loc));
        self.save_session_now();
    }

    fn read_remote(&mut self, loc: RemoteLocation, real: RemoteLocation, done: OpenDone) {
        let l2 = loc.clone();
        let job = Job::new(move |c: JobCtx| async move {
            c.progress
                .say(format!("読み込んでいます: {}", l2.display_full()));
            // stamp は読む前に取る
            remote::fs::read_with_stamp(&c.manager, &l2).await
        });
        let label = format!("読み込んでいます: {}", loc.display_full());
        let l2 = loc.clone();
        self.remote_start(
            &label,
            Some(loc),
            job,
            Box::new(
                move |a, r| match unpack::<(Document, Option<DiskStamp>)>(r) {
                    Err(e) => {
                        a.open_failed(&l2, &e, "read");
                        done(a, None);
                    }
                    Ok((doc, stamp)) => {
                        let mut ed = Editor::from_file(DocPath::Remote(l2.clone()), &doc, stamp);
                        ed.remote_real = Some(real);
                        let id = a.install_opened(ed);
                        if doc.encoding == TextEncoding::Cp932 {
                            a.set_echo(opened_as_cp932_text(&l2.display_full()));
                        } else {
                            a.set_echo(format!("開きました: {}", l2.display_full()));
                        }
                        a.save_session_now();
                        done(a, Some(id));
                    }
                },
            ),
            None,
        );
    }

    /// 現在のタブが未読み込みなら、読み込みを始める (復元のあとなど)。
    pub(crate) fn ensure_current_loaded(&mut self) {
        let id = self.tabs[self.cur].id;
        self.ensure_loaded(id, false);
    }

    /// 「再試行」のボタン: 表示中のタブを読み込み直す。
    pub(crate) fn retry_load(&mut self) {
        let id = self.tabs[self.cur].id;
        self.ensure_loaded(id, true);
    }

    /// 未読み込みのタブ `id` が表示されていれば、接続して読み込む (元の `ensure_loaded`)。
    /// 読み込みに失敗したタブは、`force` (再試行) のときだけ読み直す。別の操作が動いていれば、
    /// 200ms 後にやり直す。ダイアログを出している間と終了の確認の間も、その続きのリモートの操作
    /// (保存など) を妨げないように待つ (別の起動から、いつでも場所が届く)。
    pub fn ensure_loaded(&mut self, id: u64, force: bool) {
        let Some(idx) = self.index_of(id) else { return };
        if idx != self.cur {
            return;
        }
        let ed = &self.tabs[idx].ed;
        let Some(DocPath::Remote(loc)) = ed.path.clone() else {
            return;
        };
        match ed.load_state() {
            LoadState::Loaded | LoadState::Loading => return,
            LoadState::Failed(_) if !force => return,
            _ => {}
        }
        if self.remote.busy() || self.quitting || self.modal_open() {
            if *ed.load_state() != LoadState::Waiting {
                self.tabs[idx].ed.begin_waiting();
                self.tabs[idx].layout.clear();
                let link = self.link.clone();
                slint::Timer::single_shot(Duration::from_millis(LOAD_RETRY_MS), move || {
                    link.post(Box::new(move |a| a.load_again(id, force)));
                });
            }
            return;
        }
        self.tabs[idx].ed.begin_loading();
        self.tabs[idx].layout.clear();
        let l2 = loc.clone();
        let job = Job::new(move |c: JobCtx| async move {
            c.progress.say(format!("{} に接続しています...", l2.host));
            c.manager.connect(&l2).await?;
            let real = remote::fs::resolve(&c.manager, &l2).await?;
            let real = c.manager.canonical(&real);
            c.progress
                .say(format!("読み込んでいます: {}", l2.display_full()));
            // stamp は読む前に取る
            let (doc, stamp) = remote::fs::read_with_stamp(&c.manager, &l2).await?;
            Ok::<_, RemoteError>((real, doc, stamp))
        });
        let label = format!("{} に接続しています...", loc.host);
        let l2 = loc.clone();
        let started = self.remote_start(
            &label,
            Some(loc),
            job,
            Box::new(move |a, r| a.loaded(id, l2, r)),
            Some(Box::new(move |a| a.load_failed(id, CANCELLED_LOAD_REASON))),
        );
        if !started {
            self.tabs[idx].ed.reset_unloaded();
            self.tabs[idx].layout.clear();
        }
    }

    /// 待っていたタブを、200ms 後にもう一度試す。
    pub(crate) fn load_again(&mut self, id: u64, force: bool) {
        let Some(idx) = self.index_of(id) else { return };
        if *self.tabs[idx].ed.load_state() == LoadState::Waiting {
            self.tabs[idx].ed.reset_unloaded();
            self.tabs[idx].layout.clear();
            self.ensure_loaded(id, force);
        }
    }

    /// 読み込みの結果を、未読み込みのタブに入れる。
    fn loaded(&mut self, id: u64, loc: RemoteLocation, r: JobResult) {
        let Some(idx) = self.tab_at(id, &loc) else {
            return;
        };
        match unpack::<(RemoteLocation, Document, Option<DiskStamp>)>(r) {
            Err(e) => {
                log("[rmemo] remote restore failed");
                self.load_failed(id, &e.text);
            }
            Ok((real, doc, stamp)) => {
                // 検索・置換が、このタブの説明の本文に対して残っていれば終える (位置が合わなくなる)
                if self.search.active() && self.search.owner_tab() == id {
                    self.end_active();
                }
                let t = &mut self.tabs[idx];
                t.ed.remote_real = Some(real);
                t.ed.fill_loaded(&doc, stamp);
                t.layout.clear();
                t.top = Default::default();
                t.hscroll = 0.0;
                t.goal_x = None;
                if doc.encoding == TextEncoding::Cp932 {
                    // C-x C-f と同じ知らせ
                    self.set_echo(opened_as_cp932_text(&loc.display_full()));
                } else {
                    self.set_echo(format!("開きました: {}", loc.display_full()));
                }
                self.refresh(true);
            }
        }
    }

    /// 未読み込みのまま、理由を本文に出す (「再試行」のボタンは `update_status` が出す)。
    /// エントリはセッションに残る。
    pub(crate) fn load_failed(&mut self, id: u64, reason: &str) {
        let Some(idx) = self.index_of(id) else { return };
        let t = &mut self.tabs[idx];
        t.ed.fail_load(reason);
        t.layout.clear();
        t.top = Default::default();
        t.hscroll = 0.0;
        let full =
            t.ed.path
                .as_ref()
                .map(DocPath::display_full)
                .unwrap_or_default();
        self.set_echo(format!("読み込めません: {full}: {reason}"));
        self.refresh(false);
    }

    /// タブ `id` がまだあって、場所が `loc` のままか。
    fn tab_at(&self, id: u64, loc: &RemoteLocation) -> Option<usize> {
        let i = self.index_of(id)?;
        match &self.tabs[i].ed.path {
            Some(DocPath::Remote(p)) if p == loc => Some(i),
            _ => None,
        }
    }

    // ---- 外部の変更の検知・再読み込み ----

    /// 表示中のリモートのタブを、ファイルが変わっていれば読み直す (C-l / F5)。
    /// stat と読み込みはワーカーで、判定と確認とタブの更新はここで行う。
    pub(crate) fn remote_reload(&mut self, idx: usize) {
        let ed = &self.tabs[idx].ed;
        let Some(DocPath::Remote(loc)) = ed.path.clone() else {
            return;
        };
        // 未読み込みと、記録の無いタブは確かめない (ローカルと同じ)
        let Some(recorded) = ed.disk_stamp.filter(|_| ed.is_loaded()) else {
            return;
        };
        let id = self.tabs[idx].id;
        let l2 = loc.clone();
        let job = Job::new(move |c: JobCtx| async move {
            c.progress.say(format!("{} に接続しています...", l2.host));
            c.manager.connect(&l2).await?;
            c.progress
                .say(format!("確かめています: {}", l2.display_full()));
            let cur = remote::fs::disk_stamp(&c.manager, &l2).await?;
            Ok::<_, RemoteError>(textio::disk_state(recorded, cur))
        });
        let label = format!("{} に接続しています...", loc.host);
        let l2 = loc.clone();
        self.remote_start(
            &label,
            Some(loc),
            job,
            Box::new(move |a, r| {
                let state = match unpack::<DiskState>(r) {
                    Ok(s) => s,
                    Err(e) => return a.open_failed(&l2, &e, "reload"),
                };
                a.set_echo(""); // 進捗の表示を消す (同じなら何も表示しない)
                let Some(idx) = a.tab_at(id, &l2) else { return };
                match state {
                    DiskState::Same => {}
                    DiskState::Missing => a.vanished(idx, true),
                    DiskState::Changed => {
                        if !a.tabs[idx].ed.modified() {
                            a.reload_read(id, l2, false);
                        } else {
                            a.ask_reload(id, l2);
                        }
                    }
                }
            }),
            None,
        );
    }

    /// 「破棄・再読み込み」「無視」の確認。
    fn ask_reload(&mut self, id: u64, loc: RemoteLocation) {
        let Some(idx) = self.index_of(id) else { return };
        let detail = self.tabs[idx]
            .ed
            .path
            .as_ref()
            .map(DocPath::display_full)
            .unwrap_or_default();
        self.ask(
            RELOAD_CHANGED_MSG,
            &detail,
            &["破棄・再読み込み", "無視"],
            1,
            move |a, i| {
                if i == 0 && a.tab_at(id, &loc).is_some() {
                    a.reload_read(id, loc, true);
                }
                // 「無視」は何も記録しない (次の再読み込みと保存で再び確かめる)
            },
        );
    }

    /// ワーカーで読み直し、タブに入れる。確認せずに読み直す (未編集) 途中でタブが編集されたら、入れる前に確認する。
    fn reload_read(&mut self, id: u64, loc: RemoteLocation, confirmed: bool) {
        let l2 = loc.clone();
        let job = Job::new(move |c: JobCtx| async move {
            c.progress
                .say(format!("読み込んでいます: {}", l2.display_full()));
            remote::fs::read_with_stamp(&c.manager, &l2).await
        });
        let label = format!("読み込んでいます: {}", loc.display_full());
        let l2 = loc.clone();
        self.remote_start(
            &label,
            Some(loc),
            job,
            Box::new(move |a, r| {
                let (doc, stamp) = match unpack::<(Document, Option<DiskStamp>)>(r) {
                    Ok(x) => x,
                    Err(e) => return a.open_failed(&l2, &e, "reload"),
                };
                let Some(idx) = a.tab_at(id, &l2) else { return };
                if confirmed || !a.tabs[idx].ed.modified() {
                    a.tabs[idx].ed.reload(&doc, stamp);
                    a.tabs[idx].layout.clear();
                    a.set_echo("最新のファイルを読み込みました");
                    return;
                }
                // 読む間に編集された。入れる前に確認する (読んだ内容は捨てて、「破棄」で読み直す)
                a.set_echo("");
                a.ask_reload(id, l2);
            }),
            None,
        );
    }

    /// 終了時の確認用: リモートのタブのファイルの状態をワーカーで stat し、`cb` を呼ぶ。
    /// `None` は判定しない (記録が無い、別の操作が動いている、stat の失敗、C-g で取り消した) で、
    /// 呼ぶ側は「同じ」と扱う。
    pub(crate) fn check_state(&mut self, id: u64, cb: StateDone) {
        let Some(idx) = self.index_of(id) else {
            return cb(self, None);
        };
        let ed = &self.tabs[idx].ed;
        let (Some(DocPath::Remote(loc)), Some(recorded)) = (ed.path.clone(), ed.disk_stamp) else {
            return cb(self, None);
        };
        if !ed.is_loaded() || self.remote_busy() {
            return cb(self, None);
        }
        let l2 = loc.clone();
        let job = Job::new(move |c: JobCtx| async move {
            c.progress.say(format!("{} に接続しています...", l2.host));
            c.manager.connect(&l2).await?;
            c.progress
                .say(format!("確かめています: {}", l2.display_full()));
            let cur = remote::fs::disk_stamp(&c.manager, &l2).await?;
            Ok::<_, RemoteError>(textio::disk_state(recorded, cur))
        });
        let label = format!("{} に接続しています...", loc.host);
        let cb = once(cb);
        let cb2 = cb.clone();
        self.remote_start(
            &label,
            Some(loc),
            job,
            Box::new(move |a, r| {
                let state = match unpack::<DiskState>(r) {
                    Ok(s) => Some(s),
                    Err(_) => {
                        log("[rmemo] remote stat failed");
                        None
                    }
                };
                a.set_echo(""); // 進捗の表示を消す
                if let Some(cb) = cb.borrow_mut().take() {
                    cb(a, state);
                }
            }),
            Some(Box::new(move |a| {
                if let Some(cb) = cb2.borrow_mut().take() {
                    cb(a, None);
                }
            })),
        );
    }

    // ---- 保存 ----

    /// タブ `id` をリモートへ保存する。`target` があれば別の場所へ名前を付けて保存 (path を切り替える)、
    /// 無ければ今の場所へ上書きする。完了後 `done(成功したか)` を呼ぶ。
    ///
    /// 上書きで記録 (`disk_stamp`) があり `check` なら、書く前に stat を取る (保存の直前の確認。ローカルと
    /// 同じ動き)。変更されていれば書かずに上書きの確認 (「上書き保存」なら `check = false` でやり直す。
    /// 「キャンセル」は `done(false)`)。ファイルが無ければ書かずに無名タブに移し、`done(quitting)` (終了の
    /// 途中なら続け、タブを閉じる途中なら取り消す)。stat の失敗 (接続など) は「同じ」として書く処理へ進む。
    ///
    /// 改行は、最初に名前を付けるとき (無名タブ) は保存先で決まり (リモートは LF)、その後は今のまま。
    /// 失敗しても、タブは変更ありのまま残る。
    pub(crate) fn remote_save(
        &mut self,
        id: u64,
        target: Option<RemoteLocation>,
        done: Done,
        quitting: bool,
        check: bool,
    ) {
        let Some(idx) = self.index_of(id) else {
            return done(self, false);
        };
        let ed = &self.tabs[idx].ed;
        let dest = match (&target, &ed.path) {
            (Some(t), _) => t.clone(),
            (None, Some(DocPath::Remote(p))) => p.clone(),
            _ => return done(self, false),
        };
        if !ed.is_loaded() {
            return done(self, false);
        }
        if let Some(t) = &target {
            let canon = self.canon(t);
            let mut dup = false;
            for i in 0..self.tabs.len() {
                if i == idx || !matches!(self.tabs[i].ed.path, Some(DocPath::Remote(_))) {
                    continue;
                }
                // 字面が同じか、実際の接続先とパスが同じ (サーバーで解決済みのタブは実パスで)
                let literal =
                    matches!(&self.tabs[i].ed.path, Some(DocPath::Remote(p)) if same_loc(p, t));
                if literal || self.real_of(i).is_some_and(|r| same_loc(&r, &canon)) {
                    dup = true;
                    break;
                }
            }
            if dup {
                let msg = format!("既に別のタブで開いています: {}", t.display_full());
                self.set_echo(msg.clone());
                self.dialogs.error(&msg);
                return done(self, false);
            }
        }
        let ed = &self.tabs[idx].ed;
        let text = ed.text().to_string();
        let counter = ed.change_counter();
        let newline = if ed.path.is_none() {
            memo_core::editor::new_file_newline_here(&DocPath::Remote(dest.clone()))
        } else {
            ed.newline
        };
        let bom = ed.bom;
        // 上書きは今の文字コード、名前を付けて保存は UTF-8
        let encoding = if target.is_none() {
            ed.encoding
        } else {
            TextEncoding::Utf8
        };
        let to_utf8 = ed.encoding != TextEncoding::Utf8 && encoding == TextEncoding::Utf8;
        let replaced = textio::count_unencodable(&text, encoding);
        let recorded = if target.is_none() && check {
            ed.disk_stamp
        } else {
            None
        };
        let d2 = dest.clone();
        let job = Job::new_shielded(move |c: JobCtx| async move {
            c.progress.say(format!("{} に接続しています...", d2.host));
            c.manager.connect(&d2).await?;
            if let Some(rec) = recorded {
                // stat の失敗は「同じ」(書く側で失敗すれば保存の失敗の流れ)
                let state = match remote::fs::disk_stamp(&c.manager, &d2).await {
                    Ok(cur) => textio::disk_state(rec, cur),
                    Err(_) => DiskState::Same,
                };
                if state != DiskState::Same {
                    return Ok(SaveOut::Skipped(state)); // 書かない
                }
            }
            c.progress
                .say(format!("保存しています: {}", d2.display_full()));
            let (fin, stamp) = remote::fs::write_document_with_stamp(
                &c.manager, &d2, &text, newline, bom, encoding,
            )
            .await?;
            Ok::<_, RemoteError>(SaveOut::Saved(fin, stamp))
        });
        let label = format!("{} に接続しています...", dest.host);
        let req = SaveReq {
            id,
            target,
            dest: dest.clone(),
            quitting,
            check,
        };
        let done = once(done);
        let (done2, done3) = (done.clone(), done.clone());
        let started = self.remote_start(
            &label,
            Some(dest.clone()),
            job,
            Box::new(move |a, r| {
                let done: Done = Box::new(move |a, ok| {
                    if let Some(d) = done.borrow_mut().take() {
                        d(a, ok);
                    }
                });
                match unpack::<SaveOut>(r) {
                    Err(e) => a.save_failed(req, &e, done),
                    Ok(SaveOut::Skipped(DiskState::Missing)) => {
                        // 元の場所には書かずに無名タブに移す
                        match a.tab_at(req.id, &req.dest) {
                            Some(idx) => {
                                a.vanished(idx, true);
                                done(a, req.quitting);
                            }
                            None => done(a, false),
                        }
                    }
                    Ok(SaveOut::Skipped(_)) => {
                        if a.tab_at(req.id, &req.dest).is_none() {
                            return done(a, false);
                        }
                        let detail = req.dest.display_full();
                        a.ask(
                            SAVE_CHANGED_MSG,
                            &detail,
                            &["上書き保存", "キャンセル"],
                            1,
                            move |a, i| {
                                // 確認を待つ間にタブが閉じられた・無名タブに移ったなら書かない
                                if i == 0 && a.tab_at(req.id, &req.dest).is_some() {
                                    a.remote_save(req.id, None, done, req.quitting, false);
                                } else {
                                    done(a, false);
                                }
                            },
                        );
                    }
                    Ok(SaveOut::Saved(fin, stamp)) => {
                        if let Some(idx) = a.index_of(req.id) {
                            let canon = a.canon(&fin);
                            let ed = &mut a.tabs[idx].ed;
                            let orphan = ed.saved(req.target.clone().map(DocPath::Remote), stamp);
                            ed.newline = newline;
                            ed.encoding = encoding;
                            ed.remote_real = Some(canon);
                            if ed.change_counter() != counter {
                                // 非同期の保存の間に本文が変わっていたら、変更ありのまま
                                ed.mark_modified();
                            }
                            if let Some(p) = orphan {
                                let _ = std::fs::remove_file(p);
                            }
                        }
                        a.set_echo(saved_text(&req.dest.display_full(), replaced, to_utf8));
                        a.save_session_now();
                        done(a, true);
                    }
                }
            }),
            Some(Box::new(move |a| {
                if let Some(d) = done2.borrow_mut().take() {
                    d(a, false);
                }
            })),
        );
        if !started {
            // 別の操作が動いていて始められない。終了の途中でも黙って取りやめないよう、理由を見せる
            self.dialogs.error(BUSY_SAVE_MSG);
            if let Some(d) = done3.borrow_mut().take() {
                d(self, false);
            }
        }
    }

    /// 保存に失敗した。タブは変更ありのまま残し、再試行 / ローカルに名前を付けて保存 / キャンセルを尋ねる。
    fn save_failed(&mut self, req: SaveReq, e: &OpErr, done: Done) {
        log("[rmemo] remote save failed");
        let msg = format!("保存できません: {}: {}", req.dest.display_full(), e.text);
        self.set_echo(msg.clone());
        self.ask(
            &msg,
            SAVE_FAIL_DETAIL,
            &SAVE_FAIL_BUTTONS,
            2,
            move |a, i| {
                let alive = a.index_of(req.id).is_some();
                match i {
                    0 if alive => a.remote_save(req.id, req.target, done, req.quitting, req.check),
                    // ローカルに名前を付けて保存 (ファイルのダイアログはローカルのタブから始める)
                    1 if alive => a.write_file_at(req.id, Some(PlaceTab::Local), done),
                    _ => done(a, false),
                }
            },
        );
    }
}
