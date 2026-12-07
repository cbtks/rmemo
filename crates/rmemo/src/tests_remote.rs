//! リモートの操作の UI (`remote_ui.rs`、認証の入力のダイアログ、C-g) の結合テスト。
//! テスト用の SFTP サーバー (`memo_core::remote::testkit`) とメモリ上の一時の home だけを使い、
//! 実際の `~/.ssh` と `SSH_AUTH_SOCK` には触れない。S11 より前なので、操作は接続と `fs::home` だけ。

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use memo_core::keymap::Scheme;
use memo_core::location::RemoteLocation;
use memo_core::remote::testkit::{PASSWORD, SftpEnv};
use memo_core::remote::worker::{BUSY_MSG, CANCELLED_MSG, Job, JobCtx, JobResult};
use memo_core::remote::{self, RemoteError, RemoteOptions, SecretKind};
use slint::platform::Key;

use crate::dialogs::SlintDialogs;
use crate::tests::{Fixture, setup, setup_with};

const WAIT: Duration = Duration::from_secs(15);

/// 結果の記録 (`home` の答え、またはエラーの文言)。
type Results = Rc<RefCell<Vec<Result<String, String>>>>;

struct R {
    f: Fixture,
    env: SftpEnv,
    results: Results,
}

impl R {
    /// `password_only`: クライアントの鍵を消す (パスワードで入る)。`trusted`: ホスト鍵を信頼済みにする。
    fn new(password_only: bool, trusted: bool) -> R {
        let f = setup();
        R::with_fixture(f, password_only, trusted)
    }

    fn with_fixture(f: Fixture, password_only: bool, trusted: bool) -> R {
        let env = SftpEnv::new();
        if password_only {
            std::fs::remove_file(env.client_key_path()).unwrap();
        }
        if trusted {
            env.trust();
        }
        let mut o = RemoteOptions::new(osdep_os(), env.env().with("USER", "user"));
        o.use_agent = false;
        o.connect_timeout = Duration::from_secs(5);
        f.app.borrow_mut().remote.set_options(o);
        R {
            f,
            env,
            results: Rc::default(),
        }
    }

    fn loc(&self) -> RemoteLocation {
        RemoteLocation::new(
            Some("user".into()),
            "127.0.0.1",
            Some(self.env.port()),
            "/home/user",
        )
        .unwrap()
    }

    fn label(&self) -> String {
        format!("user@127.0.0.1:{}", self.env.port())
    }

    /// 接続して `home` を尋ねる操作を始める。続きは `results` に記録する。
    fn start(&self) -> bool {
        let loc = self.loc();
        let l2 = loc.clone();
        let job = Job::new(move |c: JobCtx| async move {
            c.progress.say("手順 1");
            remote::fs::home(&c.manager, &l2).await
        });
        let results = self.results.clone();
        self.f.app.borrow_mut().remote_start(
            &format!("{} に接続しています...", loc.host),
            Some(loc),
            job,
            Box::new(move |a, r| {
                results.borrow_mut().push(describe(r));
                a.set_echo("完了しました");
            }),
            None,
        )
    }

    /// 操作が終わるまで、ワーカーのイベントを処理する (タイマーの代わり)。
    fn pump(&self) {
        let end = Instant::now() + WAIT;
        let link = self.f.app.borrow().link.clone();
        while self.f.app.borrow().remote_busy() {
            assert!(Instant::now() < end, "リモートの操作が終わらない");
            link.post(Box::new(|a| a.remote_poll()));
            std::thread::sleep(Duration::from_millis(5));
        }
        link.pump();
    }

    /// 1 回だけイベントを処理する。
    fn poll_once(&self) {
        let link = self.f.app.borrow().link.clone();
        link.post(Box::new(|a| a.remote_poll()));
    }

    /// エコー (画面に反映してから読む。直に呼んだ `remote_start` は反映しない)。
    fn echo(&self) -> String {
        self.f.app.borrow_mut().refresh(false);
        self.f.echo()
    }

    fn busy(&self) -> bool {
        self.f.app.borrow().remote_busy()
    }
}

fn osdep_os() -> memo_core::osdep::Os {
    memo_core::osdep::Os::current()
}

fn describe(r: JobResult) -> Result<String, String> {
    match r {
        Ok(b) => match b.downcast::<Result<String, RemoteError>>() {
            Ok(r) => (*r).map_err(|e| e.to_string()),
            Err(_) => Err("型が違う".into()),
        },
        Err(e) => Err(e),
    }
}

fn esc() -> String {
    char::from(Key::Escape).to_string()
}

#[test]
fn password_prompt_round_trip() {
    let r = R::new(true, true);
    r.f.dialogs.answer_secret(&[Some(PASSWORD)]);
    assert!(r.start());
    // 始めると、ラベルがエコーに出る
    assert_eq!(r.echo(), "127.0.0.1 に接続しています...");
    r.pump();
    assert_eq!(*r.results.borrow(), vec![Ok(r.env.remote_home())]);
    assert_eq!(
        r.f.dialogs.secret_prompts(),
        vec![(SecretKind::Password, format!("{} のパスワード", r.label()))]
    );
    assert_eq!(r.echo(), "完了しました");
    assert!(!r.busy());
    assert_eq!(r.env.knobs().lock().unwrap().password_attempts, 1);
}

#[test]
fn secret_cancelled_reports_auth_cancelled() {
    let r = R::new(true, true);
    r.f.dialogs.answer_secret(&[None]);
    assert!(r.start());
    r.pump();
    assert_eq!(
        *r.results.borrow(),
        vec![Err("認証を取り消しました".to_string())]
    );
    assert_eq!(r.env.knobs().lock().unwrap().password_attempts, 0);
}

#[test]
fn unknown_host_key_declined_and_accepted() {
    let r = R::new(true, false);
    // 「接続しない」(1): 何も記録しない
    r.f.dialogs.answer_choose(&[1]);
    assert!(r.start());
    r.pump();
    let msg = format!("[127.0.0.1]:{}", r.env.port());
    let errs = r.results.borrow().clone();
    assert_eq!(errs.len(), 1);
    assert!(
        errs[0]
            .as_ref()
            .unwrap_err()
            .starts_with("ホスト鍵を承認しなかったため接続しません: "),
        "{errs:?}"
    );
    assert_eq!(
        std::fs::read_to_string(r.env.known_hosts_path()).unwrap(),
        ""
    );
    // 出した確認は元の版と同じ文言
    {
        let chooses = r.f.dialogs.chooses.borrow();
        assert_eq!(chooses.len(), 1);
        assert_eq!(chooses[0].0, format!("未知のホストです: {msg}"));
        let lines: Vec<&str> = chooses[0].1.split('\n').collect();
        assert_eq!(lines.len(), 3);
        assert_eq!(
            lines[0],
            "このホストの鍵 (ssh-ed25519) は known_hosts にありません。"
        );
        assert!(lines[1].starts_with("指紋 (SHA256): SHA256:"));
        assert_eq!(
            lines[2],
            "確かなホストなら接続して記録します。接続しない場合は何も記録しません。"
        );
        assert_eq!(chooses[0].2, vec!["接続して記録", "接続しない"]);
    }
    // 「接続して記録」(0) とパスワード: 接続でき、known_hosts に 1 行足される
    r.f.dialogs.answer_choose(&[0]);
    r.f.dialogs.answer_secret(&[Some(PASSWORD)]);
    assert!(r.start());
    r.pump();
    assert_eq!(r.results.borrow()[1], Ok(r.env.remote_home()));
    assert_eq!(
        std::fs::read_to_string(r.env.known_hosts_path()).unwrap(),
        format!("{}\n", r.env.known_hosts_line(&r.env.host_public_key()))
    );
}

/// 接続を張って、遅い操作 (サーバーが 1.5 秒遅らせる) を始めた状態。
fn slow(r: &R) {
    r.start();
    r.pump();
    assert_eq!(r.results.borrow().len(), 1);
    r.env.knobs().lock().unwrap().delay_once = Some(Duration::from_millis(1500));
    assert!(r.start());
    assert!(r.busy());
}

fn cancel_then_next_op_works(r: &R, cancel: impl FnOnce(&Fixture)) {
    slow(r);
    cancel(&r.f);
    assert_eq!(r.echo(), CANCELLED_MSG);
    assert!(!r.busy());
    // 取り消した操作の続きは呼ばれない (結果が届く時間を待っても増えない)
    std::thread::sleep(Duration::from_millis(100));
    r.poll_once();
    assert_eq!(r.results.borrow().len(), 1);
    // 次の操作は使える
    assert!(r.start());
    r.pump();
    assert_eq!(r.results.borrow().len(), 2);
    assert_eq!(r.results.borrow()[1], Ok(r.env.remote_home()));
}

#[test]
fn ctrl_g_cancels_running_op_emacs() {
    let r = R::new(false, true);
    cancel_then_next_op_works(&r, |f| f.ctrl("g"));
}

#[test]
fn escape_cancels_running_op_windows_scheme() {
    let r = R::new(false, true);
    r.f.app.borrow_mut().set_scheme(Scheme::Windows);
    cancel_then_next_op_works(&r, |f| f.key(&esc()));
}

#[test]
fn ctrl_g_cancels_running_op_windows_scheme() {
    // Windows 風の表に C-g は無いが、実行中のリモートの操作は C-g でも取り消せる (元の版と同じ)
    let r = R::new(false, true);
    r.f.app.borrow_mut().set_scheme(Scheme::Windows);
    cancel_then_next_op_works(&r, |f| f.ctrl("g"));
}

#[test]
fn cancel_runs_on_cancel_and_comes_before_other_quit_actions() {
    let r = R::new(false, true);
    r.start();
    r.pump();
    r.env.knobs().lock().unwrap().delay_once = Some(Duration::from_millis(1500));
    let flag = Rc::new(RefCell::new(0));
    let fl = flag.clone();
    let loc = r.loc();
    let l2 = loc.clone();
    assert!(r.f.app.borrow_mut().remote_start(
        "x",
        Some(loc),
        Job::new(move |c: JobCtx| async move { remote::fs::home(&c.manager, &l2).await }),
        Box::new(|_, _| panic!("取り消したので呼ばれない")),
        Some(Box::new(move |_| *fl.borrow_mut() += 1)),
    ));
    // 先にマークを付けておく: 取り消しが先なら、マークは解除されない
    r.f.app.borrow_mut().tab_mut().ed.set_mark();
    r.f.ctrl("g");
    assert_eq!(*flag.borrow(), 1);
    assert!(r.f.app.borrow().ed().mark_active());
    // 2 回目の C-g は、いつもどおりマークを解除する
    r.f.ctrl("g");
    assert!(!r.f.app.borrow().ed().mark_active());
}

#[test]
fn second_op_is_refused_while_busy() {
    let r = R::new(false, true);
    slow(&r);
    r.f.key("a"); // エコーを消す (キー入力のあとでも BUSY は出る)
    assert!(!r.start());
    assert_eq!(r.echo(), BUSY_MSG);
    assert!(r.busy());
    r.pump();
    assert_eq!(r.results.borrow().len(), 2);
}

/// 元の版 (tkui/window.py) は、キーを打つたびにエコーを消す。進捗の文言もそうで、操作が進んで
/// 次の進捗が来れば、また出る。終わったら完了の文言に置き換わる。
#[test]
fn progress_echo_follows_the_original() {
    let r = R::new(false, true);
    r.start();
    r.pump();
    r.env.knobs().lock().unwrap().delay_once = Some(Duration::from_millis(600));
    assert!(r.start());
    assert_eq!(r.echo(), "127.0.0.1 に接続しています...");
    // 進捗 (Say) が来るまで待つ
    let end = Instant::now() + WAIT;
    while r.echo() != "手順 1" {
        assert!(Instant::now() < end);
        r.poll_once();
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(r.busy());
    // キーを打つとエコーは消える (元の版と同じ)
    r.f.key("x");
    assert_eq!(r.echo(), "");
    r.pump();
    assert_eq!(r.echo(), "完了しました");
}

#[test]
fn worker_is_not_spawned_until_used() {
    let f = setup();
    assert!(f.app.borrow().remote.worker_if_spawned().is_none());
    let r = R::with_fixture(f, false, true);
    assert!(r.f.app.borrow().remote.worker_if_spawned().is_none());
    r.start();
    assert!(r.f.app.borrow().remote.worker_if_spawned().is_some());
    r.pump();
}

// ---- 本物のダイアログ (SlintDialogs) ----

fn real_dialogs() -> Fixture {
    let tmp = tempfile::tempdir().unwrap();
    let mut f = setup_with(&tmp.path().join("data"), |ui| {
        Some(SlintDialogs::new(ui) as Rc<dyn crate::dialogs::Dialogs>)
    });
    f.keep(tmp);
    f
}

fn ask(f: &Fixture, kind: SecretKind, prompt: &str) -> Rc<RefCell<Vec<Option<String>>>> {
    let got: Rc<RefCell<Vec<Option<String>>>> = Rc::default();
    let g = got.clone();
    let d = f.app.borrow().dialogs.clone();
    d.ask_secret(
        kind,
        prompt,
        Box::new(move |s| g.borrow_mut().push(s.map(|s| s.to_string()))),
    );
    got
}

#[test]
fn secret_dialog_ok_returns_typed_text_and_clears_input() {
    let f = real_dialogs();
    let got = ask(&f, SecretKind::Password, "host のパスワード");
    assert!(f.ui.get_secret_visible());
    assert_eq!(f.ui.get_secret_title(), "パスワード");
    assert_eq!(f.ui.get_secret_prompt(), "host のパスワード");
    assert!(f.app.borrow().modal_open());
    assert!(f.app.borrow().secret_open());
    // 日本語 (IME の確定した文字) も入る。ダイアログの外 (本文) には入らない
    f.type_str("pw日本");
    assert_eq!(f.ui.get_secret_text(), "pw日本");
    assert_eq!(f.text(), "");
    f.key("\n");
    assert_eq!(*got.borrow(), vec![Some("pw日本".to_string())]);
    assert!(!f.ui.get_secret_visible());
    assert_eq!(f.ui.get_secret_text(), "");
    assert!(!f.app.borrow().modal_open());
}

#[test]
fn secret_dialog_cancel_keys_return_none() {
    let f = real_dialogs();
    let got = ask(&f, SecretKind::Passphrase, "/k/id のパスフレーズ");
    assert_eq!(f.ui.get_secret_title(), "パスフレーズ");
    f.type_str("abc");
    f.key(&esc());
    assert_eq!(*got.borrow(), vec![None]);
    assert_eq!(f.ui.get_secret_text(), "");
    // C-g も取り消し
    let got = ask(&f, SecretKind::Password, "p");
    f.type_str("zz");
    f.ctrl("g");
    assert_eq!(*got.borrow(), vec![None]);
    assert_eq!(f.ui.get_secret_text(), "");
    assert!(!f.ui.get_secret_visible());
}

#[test]
fn secret_dialogs_queue_with_other_dialogs() {
    let f = real_dialogs();
    let a = ask(&f, SecretKind::Password, "1");
    let b = ask(&f, SecretKind::Password, "2");
    assert_eq!(f.ui.get_secret_prompt(), "1");
    f.type_str("one");
    f.key("\n");
    assert_eq!(*a.borrow(), vec![Some("one".to_string())]);
    // 続けて 2 つ目が出る (入力欄は空から)
    assert!(f.ui.get_secret_visible());
    assert_eq!(f.ui.get_secret_prompt(), "2");
    assert_eq!(f.ui.get_secret_text(), "");
    f.key(&esc());
    assert_eq!(*b.borrow(), vec![None]);
}

/// `RMEMO_DEBUG=1` でも、認証の入力のダイアログが開いている間は、打った文字を記録しない。
#[test]
fn debug_key_log_skips_secret_dialog() {
    let f = real_dialogs();
    assert!(!f.app.borrow().secret_open());
    let _got = ask(&f, SecretKind::Password, "p");
    assert!(f.app.borrow().secret_open());
    let secret = f.app.borrow().secret_open();
    let line = crate::errlog::key_desc(secret, || "text=\"s3cret\"".to_string());
    assert_eq!(line, "<secret>");
    assert!(!line.contains("s3cret"));
    // ダイアログを閉じれば、通常どおり
    f.key(&esc());
    assert!(!f.app.borrow().secret_open());
    assert_ne!(
        crate::errlog::key_desc(false, || "text=\"a\"".to_string()),
        "<secret>"
    );
}
