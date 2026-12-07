//! リモートの操作の UI (`remote_ui.rs`、認証の入力のダイアログ、C-g) の結合テスト。
//! テスト用の SFTP サーバー (`memo_core::remote::testkit`) とメモリ上の一時の home だけを使い、
//! 実際の `~/.ssh` と `SSH_AUTH_SOCK` には触れない。
//!
//! 後半は、元の版の `tests/test_tk_remote.py` の、開く、保存、再読み込み、終了、表示のテストの移植。
//! 元の版が monkeypatch で作った失敗は、サーバーのつまみ (`Knobs::fail_rename` など) で起こす。
//! 元の版の「ファイルのダイアログ」を通るもの (`find-file` の `open_answer`、`write-file` の
//! `save_answer` がリモートの場所を返す) は S13、セッションの復元と遅延読み込みは S12 で移す。

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use memo_core::editor::AutosavePlan;
use memo_core::keymap::Scheme;
use memo_core::location::{DocPath, RemoteLocation};
use memo_core::remote::testkit::{FileAttributes, PASSWORD, SftpEnv};
use memo_core::remote::worker::{BUSY_MSG, BUSY_SAVE_MSG, CANCELLED_MSG, Job, JobCtx, JobResult};
use memo_core::remote::{self, RemoteError, RemoteOptions, SecretKind};
use memo_core::textio::{DiskStamp, Newline, TextEncoding};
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

// ====================================================================================
// 開く、保存、再読み込み、終了、表示 (元の版の test_tk_remote.py の移植)
// ====================================================================================

const RELOAD_CHANGED: &str = "ディスク上のファイルが変更されています。";
const SAVE_CHANGED: &str =
    "ディスク上のファイルが、読み込んだ後に変更されています。上書きしますか?";
const SAVE_FAIL: [&str; 3] = ["再試行", "ローカルに名前を付けて保存", "キャンセル"];
const SJIS_BYTES: &[u8] = &[
    0x93, 0xfa, 0x96, 0x7b, 0x8c, 0xea, 0x0a, 0x93, 0xf1, 0x8d, 0x73, 0x96, 0xda, 0x0a,
];

type Flags = Rc<RefCell<Vec<bool>>>;

impl R {
    /// 鍵で入れて、ホスト鍵は信頼済みの環境。
    fn key() -> R {
        R::new(false, true)
    }

    /// `user@127.0.0.1#port:/home/user/<name>`。
    fn rloc(&self, name: &str) -> RemoteLocation {
        RemoteLocation::new(
            Some("user".into()),
            "127.0.0.1",
            Some(self.env.port()),
            &format!("/home/user/{name}"),
        )
        .unwrap()
    }

    /// サーバー側のファイル (ローカルのパス)。
    fn file(&self, name: &str) -> PathBuf {
        self.env.local_path(&format!("/home/user/{name}"))
    }

    fn shown(&self, name: &str) -> String {
        self.rloc(name).display_full()
    }

    fn run<T>(&self, op: impl FnOnce(&mut crate::app::App) -> T) -> T {
        self.f.run(op)
    }

    /// 操作 (と、その続きの確認から始まる操作) がすべて終わるまで、結果を処理する。
    fn settle(&self) {
        let end = Instant::now() + WAIT;
        let link = self.f.app.borrow().link.clone();
        loop {
            link.post(Box::new(|a| a.remote_poll()));
            if !self.busy() {
                break;
            }
            assert!(Instant::now() < end, "リモートの操作が終わらない");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// 場所を開き、終わるまで待つ。開いたタブ (または既存のタブ) の番号。失敗は `None`。
    fn open(&self, loc: RemoteLocation) -> Option<u64> {
        let got: Rc<RefCell<Option<Option<u64>>>> = Rc::default();
        let g = got.clone();
        let started = self
            .run(|a| a.open_remote(loc, Some(Box::new(move |_, id| *g.borrow_mut() = Some(id)))));
        assert!(started);
        self.settle();
        got.take().expect("開き終わらない")
    }

    /// `name` を開く。
    fn open_name(&self, name: &str) -> u64 {
        self.open(self.rloc(name)).expect("開けるはず")
    }

    /// サーバー側にファイルを作って開く。
    fn opened(&self, name: &str, text: &str) -> u64 {
        std::fs::write(self.file(name), text).unwrap();
        self.open_name(name)
    }

    fn idx(&self, id: u64) -> usize {
        self.f.app.borrow().index_of(id).expect("タブがある")
    }

    fn alive(&self, id: u64) -> bool {
        self.f.app.borrow().index_of(id).is_some()
    }

    fn select(&self, id: u64) {
        let i = self.idx(id);
        self.run(|a| a.select_tab(i));
    }

    fn set_text(&self, id: u64, text: &str) {
        let i = self.idx(id);
        self.run(|a| {
            let n = a.tabs[i].ed.len();
            a.tabs[i].ed.replace_range(0, n, text);
            a.refresh(false);
        });
    }

    fn text(&self, id: u64) -> String {
        let i = self.idx(id);
        self.f.app.borrow().tabs[i].ed.text().to_string()
    }

    fn with_ed<T>(&self, id: u64, f: impl FnOnce(&memo_core::editor::Editor) -> T) -> T {
        let i = self.idx(id);
        f(&self.f.app.borrow().tabs[i].ed)
    }

    fn modified(&self, id: u64) -> bool {
        self.with_ed(id, |e| e.modified())
    }

    fn path(&self, id: u64) -> Option<DocPath> {
        self.with_ed(id, |e| e.path.clone())
    }

    fn stamp(&self, id: u64) -> Option<DiskStamp> {
        self.with_ed(id, |e| e.disk_stamp)
    }

    /// 保存を始める (待たない)。結果は `res` に入る。
    fn save_start(&self, id: u64, quitting: bool, res: &Flags) {
        let r = res.clone();
        self.run(|a| a.save_tab(id, Box::new(move |_, ok| r.borrow_mut().push(ok)), quitting));
    }

    /// 保存して待つ。結果 (`done` の引数)。
    fn save(&self, id: u64) -> Vec<bool> {
        let res = Flags::default();
        self.save_start(id, false, &res);
        self.settle();
        res.take()
    }

    /// 名前を付けて保存 (`write_tab` に場所を渡す)。結果 (`done` の引数)。
    fn save_as(&self, id: u64, target: DocPath) -> Vec<bool> {
        let res = Flags::default();
        let r = res.clone();
        self.run(|a| {
            a.write_tab(
                id,
                Some(target),
                Box::new(move |_, ok| r.borrow_mut().push(ok)),
            )
        });
        self.settle();
        res.take()
    }

    /// 終了の確認 (`confirm_quit`)。結果は `res` に入る。
    fn quit_start(&self, res: &Flags) {
        let r = res.clone();
        self.run(|a| a.confirm_quit(Box::new(move |_, ok| r.borrow_mut().push(ok))));
    }

    fn errors(&self) -> Vec<String> {
        self.f.dialogs.error_list()
    }

    fn chooses(&self) -> Vec<(String, String, Vec<String>)> {
        self.f.dialogs.chooses.borrow().clone()
    }

    /// 保存の失敗 (権限エラー) を起こす / 止める。`n` 回目までは失敗し、それ以後は成功する。
    fn fail_rename_first(&self, n: u32) -> Arc<AtomicU32> {
        let calls = Arc::new(AtomicU32::new(0));
        let c = calls.clone();
        self.env.knobs().lock().unwrap().fail_rename =
            Some(Arc::new(move |_, _| c.fetch_add(1, Ordering::SeqCst) < n));
        calls
    }

    /// 読み取り専用のファイルに見せる (接続したユーザーが所有する 0444)。
    fn make_readonly(&self) {
        self.env.knobs().lock().unwrap().stat_hook =
            Some(Arc::new(|name: &str, a: &mut FileAttributes| {
                a.uid = Some(1000);
                a.gid = Some(1000);
                if !name.rsplit('/').next().unwrap_or("").starts_with(".tmp-") {
                    a.permissions = Some(0o100000 | 0o444);
                }
            }));
    }

    /// サーバー側のファイルを外で書き換えたことにする (SFTP の mtime は秒の粒度なので 10 秒進める)。
    fn bump(&self, name: &str, text: &str) {
        let p = self.file(name);
        let old = std::fs::metadata(&p).unwrap().modified().unwrap();
        std::fs::write(&p, text).unwrap();
        let f = std::fs::File::options().write(true).open(&p).unwrap();
        f.set_modified(old + Duration::from_secs(10)).unwrap();
    }

    /// 実ファイルの stat から、SFTP で見えるはずの記録。
    fn real_stamp(&self, name: &str) -> DiskStamp {
        let m = std::fs::metadata(self.file(name)).unwrap();
        let secs = m
            .modified()
            .unwrap()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs();
        DiskStamp::from_secs(secs as i64, m.len())
    }

    /// `~/.ssh/config` に別名 (test、alias) を書く。
    fn alias_config(&self) {
        let key = self.env.client_key_path().display().to_string();
        let port = self.env.port();
        self.env.write_config(&format!(
            "Host test\n  HostName 127.0.0.1\n  Port {port}\n  User user\n  IdentityFile {key}\n\
             Host alias\n  HostName 127.0.0.1\n  Port {port}\n  User user\n  IdentityFile {key}\n"
        ));
    }

    fn named(
        &self,
        user: Option<&str>,
        host: &str,
        port: Option<u16>,
        name: &str,
    ) -> RemoteLocation {
        RemoteLocation::new(
            user.map(str::to_string),
            host,
            port,
            &format!("/home/user/{name}"),
        )
        .unwrap()
    }

    fn remote_tabs(&self) -> usize {
        self.f
            .app
            .borrow()
            .tabs
            .iter()
            .filter(|t| t.ed.path.as_ref().is_some_and(DocPath::is_remote))
            .count()
    }
}

// ---- 開く、保存 ----

#[test]
fn open_edit_save_roundtrip() {
    let r = R::key();
    std::fs::write(r.file("a.txt"), b"\xef\xbb\xbfhello\r\nworld\r\n").unwrap();
    let loc = r.rloc("a.txt");
    let id = r.open(loc.clone()).unwrap();
    assert_eq!(r.f.app.borrow().tab_count(), 1); // 空のタブを置き換える
    assert_eq!(r.path(id), Some(DocPath::Remote(loc.clone())));
    assert_eq!(r.with_ed(id, |e| e.title()), "a.txt");
    assert_eq!(r.text(id), "hello\nworld\n");
    assert_eq!(
        r.with_ed(id, |e| (e.newline, e.bom, e.modified())),
        (Newline::Crlf, true, false)
    );
    assert_eq!(r.echo(), format!("開きました: {}", loc.display_full()));
    assert_eq!(r.f.ui.get_newline_text(), "CRLF");
    assert_eq!(r.f.ui.get_window_title(), "rmemo — a.txt");
    r.set_text(id, "hello\nthere\n");
    assert!(r.modified(id));
    // C-x C-s
    r.f.ctrl("x");
    r.f.ctrl("s");
    r.settle();
    assert_eq!(
        std::fs::read(r.file("a.txt")).unwrap(),
        b"\xef\xbb\xbfhello\r\nthere\r\n"
    );
    assert!(!r.modified(id));
    assert_eq!(r.echo(), format!("保存しました: {}", r.shown("a.txt")));
    assert!(r.errors().is_empty());
    // 保存したときに記録した場所の実体 (保存後)
    assert_eq!(r.stamp(id), Some(r.real_stamp("a.txt")));
}

#[test]
fn open_errors_are_reported() {
    let r = R::key();
    std::fs::write(r.file("bad.txt"), b"abc\x80def").unwrap(); // UTF-8 としても CP932 としても読めない
    let before = r.f.app.borrow().tab_count();
    assert_eq!(r.open(r.rloc("nope.txt")), None);
    let msg = r.errors().last().unwrap().clone();
    assert!(
        msg.starts_with(&format!("開けません: {}: ", r.shown("nope.txt"))),
        "{msg}"
    );
    assert_eq!(r.echo(), msg);
    assert_eq!(r.open(r.rloc("bad.txt")), None);
    assert_eq!(r.errors().len(), 2);
    let msg = r.errors().last().unwrap().clone();
    assert!(
        msg.contains("UTF-8 としても Shift_JIS (CP932) としても読めないため開けません"),
        "{msg}"
    );
    assert!(!msg.starts_with("開けません: "), "{msg}"); // Decode は接頭辞を付けない
    assert_eq!(r.f.app.borrow().tab_count(), before);
}

#[cfg(unix)]
#[test]
fn same_place_reuses_tab_including_symlink() {
    let r = R::key();
    std::fs::write(r.file("real.txt"), "x\n").unwrap();
    std::os::unix::fs::symlink(r.file("real.txt"), r.file("link.txt")).unwrap();
    let t1 = r.open_name("real.txt");
    assert_eq!(r.open(r.rloc("real.txt")), Some(t1)); // 字面が同じ: 接続しない
    // symlink は、サーバーで解決した実パスで同じとわかる
    assert_eq!(r.open(r.rloc("link.txt")), Some(t1));
    assert_eq!(
        r.echo(),
        format!("既に開いています: {}", r.shown("real.txt"))
    );
    assert_eq!(r.remote_tabs(), 1);
}

#[test]
fn open_location_dispatches_local_and_remote() {
    let d = tempfile::tempdir().unwrap();
    let r = R::key();
    let p = d.path().join("l.txt");
    std::fs::write(&p, "local\n").unwrap();
    std::fs::write(r.file("a.txt"), "remote\n").unwrap();
    let id = r.run(|a| a.open_location(&DocPath::Local(p.clone())));
    assert!(id.is_some_and(|id| r.text(id) == "local\n"));
    assert_eq!(
        r.run(|a| a.open_location(&DocPath::Remote(r.rloc("a.txt")))),
        None
    );
    r.settle();
    assert_eq!(r.remote_tabs(), 1);
    assert_eq!(r.f.app.borrow().tab_count(), 2);
    assert_eq!(r.f.app.borrow().ed().text(), "remote\n");
}

#[test]
fn literal_match_does_not_connect() {
    let r = R::key();
    let t1 = r.opened("a.txt", "x\n");
    let n =
        r.f.app
            .borrow()
            .remote
            .worker_if_spawned()
            .unwrap()
            .manager()
            .connects(&r.rloc("a.txt"));
    // 別のタブへ移ってから、同じ場所を開くと、そのタブへ戻る (操作を始めない)
    r.run(|a| a.new_tab());
    let got = r.open(r.rloc("a.txt"));
    assert_eq!(got, Some(t1));
    assert!(!r.busy());
    let m =
        r.f.app
            .borrow()
            .remote
            .worker_if_spawned()
            .unwrap()
            .manager()
            .connects(&r.rloc("a.txt"));
    assert_eq!(n, m);
    assert_eq!(
        r.f.app.borrow().ed().path,
        Some(DocPath::Remote(r.rloc("a.txt")))
    );
}

#[test]
fn remote_tab_does_not_break_session() {
    let r = R::key();
    r.run(|a| {
        a.restore_session();
    });
    let id = r.opened("a.txt", "x\n");
    let json = std::fs::read_to_string(r.f.data.join("session.json")).unwrap();
    let want = format!("/ssh:{}", r.shown("a.txt"));
    assert!(json.contains(&want), "{json}");
    // 閉じる確認 (変更なし) もそのまま閉じる
    let i = r.idx(id);
    r.run(|a| a.request_close_tab(i));
    assert!(!r.alive(id));
    assert!(r.chooses().is_empty());
}

#[test]
fn new_document_saved_to_remote_is_lf_and_local_keeps_newline() {
    let d = tempfile::tempdir().unwrap();
    let r = R::key();
    // 新規の文書の改行は、Windows なら CRLF (ここでは手で CRLF にして、その場合を確かめる)
    let t1 = r.f.app.borrow().tabs[0].id;
    r.run(|a| a.tabs[0].ed.newline = Newline::Crlf);
    r.set_text(t1, "a\nb\n");
    let target = r.rloc("new.txt");
    assert_eq!(r.save_as(t1, DocPath::Remote(target.clone())), vec![true]);
    assert_eq!(std::fs::read(r.file("new.txt")).unwrap(), b"a\nb\n");
    assert_eq!(
        r.with_ed(t1, |e| (e.newline, e.modified())),
        (Newline::Lf, false)
    );
    assert_eq!(r.path(t1), Some(DocPath::Remote(target)));
    assert_eq!(r.f.ui.get_newline_text(), "LF");
    // リモートからローカルへ移しても改行は変えない (LF のまま)
    let dest = d.path().join("moved.txt");
    assert_eq!(r.save_as(t1, DocPath::Local(dest.clone())), vec![true]);
    assert_eq!(std::fs::read(&dest).unwrap(), b"a\nb\n");
    assert_eq!(r.with_ed(t1, |e| e.newline), Newline::Lf);
    assert_eq!(r.path(t1), Some(DocPath::Local(dest)));
    // 新規のローカル (CRLF) は CRLF で保存され、リモートへ移しても CRLF のまま
    r.run(|a| a.new_tab());
    let t2 = r.f.app.borrow().tabs[r.f.app.borrow().current_index()].id;
    r.run(|a| {
        let i = a.current_index();
        a.tabs[i].ed.newline = Newline::Crlf;
    });
    r.set_text(t2, "x\ny\n");
    let dest2 = d.path().join("local.txt");
    assert_eq!(r.save_as(t2, DocPath::Local(dest2.clone())), vec![true]);
    assert_eq!(std::fs::read(&dest2).unwrap(), b"x\r\ny\r\n");
    assert_eq!(
        r.save_as(t2, DocPath::Remote(r.rloc("from-local.txt"))),
        vec![true]
    );
    assert_eq!(
        std::fs::read(r.file("from-local.txt")).unwrap(),
        b"x\r\ny\r\n"
    );
    assert_eq!(r.with_ed(t2, |e| e.newline), Newline::Crlf);
    assert!(r.path(t2).is_some_and(|p| p.is_remote()));
}

#[test]
fn edit_during_save_stays_modified() {
    let r = R::key();
    let id = r.opened("a.txt", "one\n");
    r.set_text(id, "two\n");
    let res = Flags::default();
    r.save_start(id, false, &res);
    r.set_text(id, "three\n"); // 保存の間に編集
    r.settle();
    assert_eq!(*res.borrow(), vec![true]);
    assert_eq!(std::fs::read_to_string(r.file("a.txt")).unwrap(), "two\n");
    assert!(r.modified(id)); // 後の編集は未保存のまま
}

#[test]
fn save_failure_keeps_tab_modified() {
    let r = R::key();
    let id = r.opened("a.txt", "one\n");
    r.set_text(id, "two\n");
    r.fail_rename_first(99);
    r.f.dialogs.answer_choose(&[2]); // キャンセル
    let res = r.save(id);
    assert_eq!(res, vec![false]);
    assert!(r.modified(id));
    let (msg, detail, buttons) = r.chooses().last().unwrap().clone();
    assert_eq!(buttons, SAVE_FAIL);
    assert_eq!(detail, "変更は失われていません。");
    assert!(
        msg.starts_with(&format!("保存できません: {}: ", r.shown("a.txt"))),
        "{msg}"
    );
    assert_eq!(r.echo(), msg);
    assert_eq!(std::fs::read_to_string(r.file("a.txt")).unwrap(), "one\n");
}

#[test]
fn save_readonly_remote_file_shows_failure_choice() {
    let r = R::key();
    let id = r.opened("a.txt", "one\n");
    r.set_text(id, "two\n");
    r.make_readonly();
    r.f.dialogs.answer_choose(&[2]);
    assert_eq!(r.save(id), vec![false]);
    assert!(r.modified(id));
    let (msg, _, buttons) = r.chooses().last().unwrap().clone();
    assert_eq!(buttons, SAVE_FAIL);
    assert!(
        msg.contains("保存できません") && msg.contains("権限がありません"),
        "{msg}"
    );
    assert_eq!(std::fs::read_to_string(r.file("a.txt")).unwrap(), "one\n");
    // 一時ファイルは残らない
    let names: Vec<_> = std::fs::read_dir(r.file(""))
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(names, vec![std::ffi::OsString::from("a.txt")]);
}

#[test]
fn save_failure_retry_then_success() {
    let r = R::key();
    let id = r.opened("a.txt", "one\n");
    r.set_text(id, "two\n");
    let calls = r.fail_rename_first(1);
    r.f.dialogs.answer_choose(&[0]); // 再試行
    assert_eq!(r.save(id), vec![true]);
    assert!(calls.load(Ordering::SeqCst) >= 2);
    assert!(!r.modified(id));
    assert_eq!(r.chooses().len(), 1);
    assert_eq!(std::fs::read_to_string(r.file("a.txt")).unwrap(), "two\n");
}

#[test]
fn save_failure_save_locally() {
    let d = tempfile::tempdir().unwrap();
    let r = R::key();
    let id = r.opened("a.txt", "one\n");
    r.set_text(id, "two\n");
    r.fail_rename_first(99);
    let dest = d.path().join("local.txt");
    r.f.dialogs.answer_save(Some(&dest));
    r.f.dialogs.answer_choose(&[1]); // ローカルに名前を付けて保存
    assert_eq!(r.save(id), vec![true]);
    assert_eq!(std::fs::read_to_string(&dest).unwrap(), "two\n");
    assert_eq!(r.path(id), Some(DocPath::Local(dest)));
    assert!(!r.modified(id));
    assert_eq!(std::fs::read_to_string(r.file("a.txt")).unwrap(), "one\n");
}

#[test]
fn quit_waits_for_remote_save() {
    let r = R::key();
    let id = r.opened("a.txt", "one\n");
    r.set_text(id, "two\n");
    r.f.dialogs.answer_choose(&[0]); // 保存
    let res = Flags::default();
    r.quit_start(&res);
    assert!(res.borrow().is_empty()); // 非同期の保存の結果を待つ
    r.settle();
    assert_eq!(*res.borrow(), vec![true]);
    assert_eq!(std::fs::read_to_string(r.file("a.txt")).unwrap(), "two\n");
}

#[test]
fn quit_is_cancelled_when_remote_save_fails_and_data_kept() {
    let r = R::key();
    let id = r.opened("a.txt", "one\n");
    r.set_text(id, "two\n");
    r.fail_rename_first(99);
    r.f.dialogs.answer_choose(&[0, 2]); // 保存 → (失敗) → キャンセル
    let res = Flags::default();
    r.quit_start(&res);
    r.settle();
    assert_eq!(*res.borrow(), vec![false]);
    assert!(r.modified(id) && r.alive(id));
}

#[test]
fn request_quit_keeps_quitting_flag_until_done() {
    let r = R::key();
    let id = r.opened("a.txt", "one\n");
    r.set_text(id, "two\n");
    r.f.dialogs.answer_choose(&[0]);
    r.run(|a| a.request_quit());
    // stat と保存の結果を待つ間は、二重の終了要求を受け付けない
    assert!(r.f.app.borrow().quitting);
    r.run(|a| a.request_quit());
    r.settle();
    assert_eq!(r.chooses().len(), 1); // 終了の確認は 1 回だけ
    assert!(r.f.app.borrow().quit_confirmed);
    assert_eq!(std::fs::read_to_string(r.file("a.txt")).unwrap(), "two\n");
}

#[test]
fn quit_failed_remote_save_then_local_save_continues() {
    let d = tempfile::tempdir().unwrap();
    let r = R::key();
    let id = r.opened("a.txt", "one\n");
    r.set_text(id, "two\n");
    r.fail_rename_first(99);
    let dest = d.path().join("saved.txt");
    r.f.dialogs.answer_save(Some(&dest));
    r.f.dialogs.answer_choose(&[0, 1]); // 保存 → (失敗) → ローカルに名前を付けて保存
    let res = Flags::default();
    r.quit_start(&res);
    r.settle();
    assert_eq!(*res.borrow(), vec![true]);
    assert_eq!(std::fs::read_to_string(&dest).unwrap(), "two\n");
    assert!(!r.modified(id));
}

#[test]
fn quit_failed_remote_save_local_dialog_cancelled_cancels_quit() {
    let r = R::key();
    let id = r.opened("a.txt", "one\n");
    r.set_text(id, "two\n");
    r.fail_rename_first(99);
    r.f.dialogs.answer_save(None); // 保存ダイアログを取り消す
    r.f.dialogs.answer_choose(&[0, 1]);
    let res = Flags::default();
    r.quit_start(&res);
    r.settle();
    assert_eq!(*res.borrow(), vec![false]);
    assert!(r.modified(id) && r.path(id).is_some_and(|p| p.is_remote()));
}

#[test]
fn remote_tab_is_never_autosaved() {
    let r = R::key();
    let id = r.opened("a.txt", "one\n");
    r.set_text(id, "edited\n");
    let i = r.idx(id);
    r.run(|a| {
        assert_eq!(a.tabs[i].ed.autosave_plan(), AutosavePlan::Nothing);
        assert!(!a.tabs[i].ed.has_pending_autosave());
        let plan = a.tabs[i].ed.flush_autosave();
        a.run_autosave_plan(i, plan);
        assert!(a.tabs[i].ed.untitled_path.is_none());
    });
    let memos: Vec<_> = std::fs::read_dir(&r.f.data)
        .into_iter()
        .flatten()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_name().to_string_lossy().starts_with("memo-"))
        .collect();
    assert!(memos.is_empty());
    // 保存するまでサーバーは変わらない
    assert_eq!(std::fs::read_to_string(r.file("a.txt")).unwrap(), "one\n");
}

// ---- 文字コード ----

#[test]
fn open_cp932_and_save_keeps_cp932() {
    let r = R::key();
    std::fs::write(r.file("sjis.txt"), SJIS_BYTES).unwrap();
    let id = r.open_name("sjis.txt");
    assert_eq!(r.text(id), "日本語\n二行目\n");
    assert_eq!(
        r.with_ed(id, |e| (e.encoding, e.newline, e.bom, e.modified())),
        (TextEncoding::Cp932, Newline::Lf, false, false)
    );
    assert_eq!(r.f.ui.get_encoding_text(), "Shift_JIS");
    assert_eq!(
        r.echo(),
        format!(
            "Shift_JIS (CP932) として開きました: {}",
            r.shown("sjis.txt")
        )
    );
    // 表せない文字を含めて上書き保存 → CP932 のまま、表せない文字は ＿
    r.set_text(id, "日本語\u{1F600}\n書き換え\n");
    assert_eq!(r.save(id), vec![true]);
    let want = [&SJIS_BYTES[..6], &[0x81, 0x51, 0x0a][..]].concat(); // 日本語 + ＿ + LF
    assert_eq!(&std::fs::read(r.file("sjis.txt")).unwrap()[..9], &want[..]);
    assert_eq!(r.text(id), "日本語\u{1F600}\n書き換え\n"); // タブの本文は変えない
    assert_eq!(
        r.with_ed(id, |e| (e.encoding, e.modified())),
        (TextEncoding::Cp932, false)
    );
    assert_eq!(r.f.ui.get_encoding_text(), "Shift_JIS");
    assert_eq!(
        r.echo(),
        format!(
            "Shift_JIS で表せない文字 1 個を ＿ に置き換えて保存しました: {}",
            r.shown("sjis.txt")
        )
    );
    // 表せる文字だけなら、いつもの知らせ
    r.set_text(id, "日本語\n");
    assert_eq!(r.save(id), vec![true]);
    assert_eq!(std::fs::read(r.file("sjis.txt")).unwrap(), &SJIS_BYTES[..7]);
    assert_eq!(r.echo(), format!("保存しました: {}", r.shown("sjis.txt")));
    assert!(r.errors().is_empty());
}

#[test]
fn save_as_remote_from_cp932_tab_writes_utf8() {
    let r = R::key();
    std::fs::write(r.file("sjis.txt"), SJIS_BYTES).unwrap();
    let id = r.open_name("sjis.txt");
    assert_eq!(r.with_ed(id, |e| e.encoding), TextEncoding::Cp932);
    r.set_text(id, "日本語\u{1F600}\n");
    let target = r.rloc("new.txt");
    assert_eq!(r.save_as(id, DocPath::Remote(target.clone())), vec![true]);
    assert_eq!(
        std::fs::read(r.file("new.txt")).unwrap(),
        "日本語\u{1F600}\n".as_bytes()
    );
    assert_eq!(std::fs::read(r.file("sjis.txt")).unwrap(), SJIS_BYTES); // 元のファイルは変えない
    assert_eq!(r.path(id), Some(DocPath::Remote(target)));
    assert_eq!(
        r.with_ed(id, |e| (e.encoding, e.modified())),
        (TextEncoding::Utf8, false)
    );
    assert_eq!(r.f.ui.get_encoding_text(), "UTF-8");
    assert_eq!(
        r.echo(),
        format!("UTF-8 で保存しました: {}", r.shown("new.txt"))
    );
}

#[test]
fn save_as_remote_failure_keeps_cp932() {
    let r = R::key();
    std::fs::write(r.file("sjis.txt"), SJIS_BYTES).unwrap();
    let id = r.open_name("sjis.txt");
    r.set_text(id, "変更\n");
    r.fail_rename_first(99);
    r.f.dialogs.answer_choose(&[2]); // キャンセル
    assert_eq!(
        r.save_as(id, DocPath::Remote(r.rloc("new.txt"))),
        vec![false]
    );
    assert!(r.chooses().last().unwrap().0.contains("保存できません"));
    assert_eq!(r.path(id), Some(DocPath::Remote(r.rloc("sjis.txt"))));
    assert_eq!(
        r.with_ed(id, |e| (e.encoding, e.modified())),
        (TextEncoding::Cp932, true)
    );
    assert_eq!(r.f.ui.get_encoding_text(), "Shift_JIS");
    assert!(!r.file("new.txt").exists());
    assert_eq!(std::fs::read(r.file("sjis.txt")).unwrap(), SJIS_BYTES);
}

#[test]
fn save_readonly_cp932_remote_file_keeps_encoding() {
    let r = R::key();
    std::fs::write(r.file("sjis.txt"), SJIS_BYTES).unwrap();
    let id = r.open_name("sjis.txt");
    r.set_text(id, "変更\n");
    r.make_readonly();
    r.f.dialogs.answer_choose(&[2]);
    assert_eq!(r.save(id), vec![false]);
    assert_eq!(
        r.with_ed(id, |e| (e.encoding, e.modified())),
        (TextEncoding::Cp932, true)
    );
    assert!(r.chooses().last().unwrap().0.contains("権限がありません"));
    assert_eq!(std::fs::read(r.file("sjis.txt")).unwrap(), SJIS_BYTES);
}

// ---- 忙しいとき ----

#[test]
fn busy_rejects_second_open() {
    let r = R::key();
    std::fs::write(r.file("a.txt"), "x\n").unwrap();
    assert!(r.run(|a| a.open_remote(r.rloc("a.txt"), None)));
    assert!(r.echo().contains("に接続しています"));
    assert!(!r.run(|a| a.open_remote(r.rloc("b.txt"), None)));
    assert_eq!(r.echo(), BUSY_MSG);
    r.settle();
    assert_eq!(r.remote_tabs(), 1);
}

#[test]
fn save_while_busy_shows_dialog_and_reports_failure() {
    let r = R::key();
    let id = r.opened("a.txt", "one\n");
    r.set_text(id, "two\n");
    assert!(r.run(|a| a.open_remote(r.rloc("other.txt"), None))); // 別の操作が実行中
    let res = Flags::default();
    r.save_start(id, false, &res);
    assert_eq!(*res.borrow(), vec![false]);
    assert_eq!(r.errors(), vec![BUSY_SAVE_MSG.to_string()]);
    assert!(r.modified(id));
    assert_eq!(std::fs::read_to_string(r.file("a.txt")).unwrap(), "one\n");
    r.run(|a| a.remote_cancel());
}

#[test]
fn quit_with_busy_remote_op_explains_why_it_was_cancelled() {
    let r = R::key();
    let id = r.opened("a.txt", "one\n");
    r.set_text(id, "two\n");
    assert!(r.run(|a| a.open_remote(r.rloc("other.txt"), None)));
    r.f.dialogs.answer_choose(&[0]); // 保存
    let res = Flags::default();
    r.quit_start(&res);
    r.f.app.borrow().link.clone().pump();
    assert_eq!(*res.borrow(), vec![false]);
    assert_eq!(r.errors(), vec![BUSY_SAVE_MSG.to_string()]);
    assert!(r.modified(id) && r.alive(id));
    r.run(|a| a.remote_cancel());
}

// ---- 場所の表示 ----

#[test]
fn tab_tooltip_and_status_bar_show_location() {
    let d = tempfile::tempdir().unwrap();
    let r = R::key();
    let p = d.path().join("loc.txt");
    std::fs::write(&p, "l\n").unwrap();
    let local = r.run(|a| a.open_path(&p)).unwrap();
    let remote = r.opened("a.txt", "a\n");
    r.run(|a| a.refresh(false));
    assert_eq!(r.f.ui.get_location_text(), r.shown("a.txt"));
    let tips = |r: &R| -> Vec<(String, String)> {
        use slint::Model;
        r.f.ui
            .get_tabs()
            .iter()
            .map(|t| (t.label.to_string(), t.tip.to_string()))
            .collect()
    };
    assert!(tips(&r).contains(&("a.txt".to_string(), r.shown("a.txt"))));
    assert!(tips(&r).contains(&("loc.txt".to_string(), p.display().to_string())));
    r.select(local);
    r.run(|a| a.refresh(false));
    assert_eq!(r.f.ui.get_location_text(), ""); // ローカルでは隠す
    r.select(remote);
    r.run(|a| a.refresh(false));
    assert_eq!(r.f.ui.get_location_text(), r.shown("a.txt"));
    // 無名のタブには出さない
    r.run(|a| a.new_tab());
    assert!(tips(&r).iter().any(|(_, t)| t.is_empty()));
}

#[test]
fn preview_of_remote_markdown_works() {
    let r = R::key();
    let id = r.opened("doc.md", "# hello\n");
    r.select(id);
    r.run(|a| a.cmd_preview());
    assert_eq!(r.echo(), "プレビューを開きました: doc.md");
    assert_eq!(r.f.opened.borrow().len(), 1);
    assert!(r.f.opened.borrow()[0].starts_with("file://"));
    r.run(|a| a.cleanup_preview());
}

// ---- 同じ場所の判定 (user の省略、host#22、別名) ----

#[test]
fn same_tab_for_equivalent_locations() {
    let r = R::key();
    r.alias_config();
    std::fs::write(r.file("a.txt"), "x\n").unwrap();
    let port = r.env.port();
    let t1 = r.open(r.named(None, "test", None, "a.txt")).unwrap();
    assert_eq!(
        r.with_ed(t1, |e| e.remote_real.clone()),
        Some(r.rloc("a.txt")) // user@127.0.0.1#port:/home/user/a.txt
    );
    for loc in [
        r.named(Some("user"), "test", None, "a.txt"), // user を明示
        r.named(None, "test", Some(port), "a.txt"),   // port を明示
        r.named(Some("user"), "alias", Some(port), "a.txt"), // 別名
        r.named(None, "alias", None, "a.txt"),
    ] {
        assert_eq!(r.open(loc.clone()), Some(t1), "{loc}");
    }
    assert_eq!(r.remote_tabs(), 1);
}

#[test]
fn save_as_to_equivalent_location_of_other_tab_is_refused() {
    let r = R::key();
    r.alias_config();
    std::fs::write(r.file("a.txt"), "x\n").unwrap();
    std::fs::write(r.file("b.txt"), "b\n").unwrap();
    let t1 = r.open(r.named(None, "test", None, "a.txt")).unwrap();
    let t2 = r.open(r.named(None, "test", None, "b.txt")).unwrap();
    r.set_text(t2, "changed\n");
    let target = r.named(Some("user"), "alias", Some(r.env.port()), "a.txt");
    assert_eq!(r.save_as(t2, DocPath::Remote(target.clone())), vec![false]);
    let msg = r.errors().last().unwrap().clone();
    assert_eq!(
        msg,
        format!("既に別のタブで開いています: {}", target.display_full())
    );
    assert_eq!(r.echo(), msg);
    assert_eq!(std::fs::read_to_string(r.file("a.txt")).unwrap(), "x\n");
    assert!(r.modified(t2) && r.alive(t1));
    assert!(!r.busy());
}

#[test]
fn save_as_sets_canonical_remote_real() {
    let r = R::key();
    r.alias_config();
    std::fs::write(r.file("a.txt"), "x\n").unwrap();
    let t = r.open(r.named(None, "test", None, "a.txt")).unwrap();
    r.set_text(t, "new\n");
    let target = r.named(None, "alias", None, "c.txt");
    assert_eq!(r.save_as(t, DocPath::Remote(target.clone())), vec![true]);
    assert_eq!(r.path(t), Some(DocPath::Remote(target)));
    assert_eq!(
        r.with_ed(t, |e| e.remote_real.clone()),
        Some(r.rloc("c.txt"))
    );
}

// ---- 外部の変更の検知・再読み込み ----

fn reload(r: &R) {
    r.f.cmd("reload-file");
    r.settle();
}

#[test]
fn disk_stamp_recorded_on_open_and_save() {
    let r = R::key();
    let t1 = r.opened("a.txt", "one\n");
    assert_eq!(r.stamp(t1), Some(r.real_stamp("a.txt")));
    let t2 = r.opened("b.txt", "one\n");
    r.set_text(t2, "edited text\n");
    assert_eq!(r.save(t2), vec![true]);
    assert_eq!(r.stamp(t2), Some(r.real_stamp("b.txt")));
    assert!(!r.modified(t2));
}

#[test]
fn disk_stamp_recorded_after_save_as_to_other_location() {
    // 別の場所への名前を付けて保存は、保存の直前の確認をしない (元のファイルが変わっていても)
    let r = R::key();
    let t = r.opened("a.txt", "one\n");
    r.set_text(t, "mine\n");
    r.bump("a.txt", "outside\n");
    assert_eq!(r.save_as(t, DocPath::Remote(r.rloc("c.txt"))), vec![true]);
    assert!(r.chooses().is_empty());
    assert_eq!(std::fs::read_to_string(r.file("c.txt")).unwrap(), "mine\n");
    assert_eq!(
        std::fs::read_to_string(r.file("a.txt")).unwrap(),
        "outside\n"
    );
    assert_eq!(r.path(t), Some(DocPath::Remote(r.rloc("c.txt"))));
    assert_eq!(r.stamp(t), Some(r.real_stamp("c.txt")));
}

#[test]
fn reload_remote_same_noop() {
    let r = R::key();
    let t = r.opened("a.txt", "one\n");
    r.set_text(t, "edited\n");
    reload(&r);
    assert_eq!(r.text(t), "edited\n");
    assert!(r.modified(t) && r.chooses().is_empty());
    assert_eq!(r.echo(), "");
}

#[test]
fn reload_remote_changed_clean_tab() {
    let r = R::key();
    let t = r.opened("a.txt", "abc\ndefg\n");
    let i = r.idx(t);
    r.run(|a| a.tabs[i].ed.set_cursor("abc\nde".chars().count()));
    r.bump("a.txt", "outside\n12345\n");
    reload(&r);
    assert_eq!(r.text(t), "outside\n12345\n");
    assert!(!r.modified(t) && r.chooses().is_empty());
    assert_eq!(r.with_ed(t, |e| e.line_col(e.cursor())), (1, 2)); // 元の行・桁
    assert_eq!(r.echo(), "最新のファイルを読み込みました");
    assert_eq!(r.stamp(t), Some(r.real_stamp("a.txt")));
    reload(&r); // 記録し直したので「同じ」
    assert_eq!(r.echo(), "");
    assert!(r.chooses().is_empty());
}

#[test]
fn reload_remote_changed_modified_discard_and_ignore() {
    let r = R::key();
    let t = r.opened("a.txt", "one\n");
    let old = r.stamp(t);
    r.set_text(t, "mine\n");
    r.bump("a.txt", "outside\n");
    let detail = r.shown("a.txt");
    r.f.dialogs.answer_choose(&[1]); // 無視
    reload(&r);
    assert_eq!(
        r.chooses(),
        vec![(
            RELOAD_CHANGED.to_string(),
            detail.clone(),
            vec!["破棄・再読み込み".to_string(), "無視".to_string()]
        )]
    );
    assert_eq!(r.text(t), "mine\n");
    assert!(r.modified(t));
    assert_eq!(r.stamp(t), old); // 「無視」は何も記録しない
    assert_eq!(r.echo(), "");
    // 保存の直前にも再び確かめる (キャンセル)
    r.f.dialogs.answer_choose(&[1]);
    assert_eq!(r.save(t), vec![false]);
    assert_eq!(
        r.chooses().last().unwrap(),
        &(
            SAVE_CHANGED.to_string(),
            detail,
            vec!["上書き保存".to_string(), "キャンセル".to_string()]
        )
    );
    assert_eq!(
        std::fs::read_to_string(r.file("a.txt")).unwrap(),
        "outside\n"
    );
    assert!(r.modified(t));
    // 次の再読み込みでも再び確認が出る。「破棄・再読み込み」で外の内容になる
    r.f.dialogs.answer_choose(&[0]);
    reload(&r);
    assert_eq!(r.chooses().len(), 3);
    assert_eq!(r.chooses()[2].0, RELOAD_CHANGED);
    assert_eq!(r.text(t), "outside\n");
    assert!(!r.modified(t));
    assert_eq!(r.echo(), "最新のファイルを読み込みました");
    assert_eq!(r.stamp(t), Some(r.real_stamp("a.txt")));
}

#[test]
fn reload_remote_missing_goes_untitled() {
    let r = R::key();
    r.run(|a| {
        a.restore_session();
    });
    let t = r.opened("a.txt", "one\n");
    r.set_text(t, "mine\n");
    std::fs::remove_file(r.file("a.txt")).unwrap();
    reload(&r);
    assert_eq!(r.echo(), "ファイルが削除されました");
    assert!(r.chooses().is_empty());
    assert_eq!(r.path(t), None);
    assert_eq!(r.stamp(t), None);
    assert_eq!(r.text(t), "mine\n");
    assert_eq!(r.with_ed(t, |e| e.encoding), TextEncoding::Utf8);
    let up = r.with_ed(t, |e| e.untitled_path.clone()).unwrap();
    assert_eq!(up.parent().unwrap(), r.f.data);
    assert_eq!(std::fs::read_to_string(&up).unwrap(), "mine\n");
    let json = std::fs::read_to_string(r.f.data.join("session.json")).unwrap();
    assert!(
        json.contains(&up.file_name().unwrap().to_string_lossy().to_string()),
        "{json}"
    );
}

#[test]
fn reload_remote_while_busy_only_shows_message() {
    let r = R::key();
    let t = r.opened("a.txt", "one\n");
    r.bump("a.txt", "outside\n");
    assert!(r.run(|a| a.open_remote(r.rloc("other.txt"), None))); // 別の操作が実行中
    r.f.cmd("reload-file");
    assert_eq!(r.echo(), BUSY_MSG);
    r.settle();
    assert_eq!(r.text(t), "one\n"); // 読み直していない
    assert!(r.chooses().is_empty());
}

#[test]
fn save_remote_changed_overwrite_or_cancel() {
    let r = R::key();
    let t = r.opened("a.txt", "one\n");
    r.set_text(t, "mine\n");
    r.bump("a.txt", "outside\n");
    r.f.dialogs.answer_choose(&[1]); // キャンセル
    assert_eq!(r.save(t), vec![false]);
    assert_eq!(
        r.chooses(),
        vec![(
            SAVE_CHANGED.to_string(),
            r.shown("a.txt"),
            vec!["上書き保存".to_string(), "キャンセル".to_string()]
        )]
    );
    assert_eq!(
        std::fs::read_to_string(r.file("a.txt")).unwrap(),
        "outside\n"
    );
    assert!(r.modified(t));
    r.f.dialogs.answer_choose(&[0]); // 上書き保存
    assert_eq!(r.save(t), vec![true]);
    assert_eq!(std::fs::read_to_string(r.file("a.txt")).unwrap(), "mine\n");
    assert!(!r.modified(t));
    assert_eq!(r.chooses().len(), 2);
    assert_eq!(r.stamp(t), Some(r.real_stamp("a.txt")));
    r.set_text(t, "again\n");
    assert_eq!(r.save(t), vec![true]); // 記録し直したので確認なし
    assert_eq!(std::fs::read_to_string(r.file("a.txt")).unwrap(), "again\n");
    assert_eq!(r.chooses().len(), 2);
}

#[test]
fn close_remote_save_missing_keeps_tab_as_untitled() {
    let r = R::key();
    let t = r.opened("a.txt", "one\n");
    r.set_text(t, "mine\n");
    std::fs::remove_file(r.file("a.txt")).unwrap();
    r.f.dialogs.answer_choose(&[0]); // 保存
    let i = r.idx(t);
    r.run(|a| a.request_close_tab(i));
    r.settle();
    assert!(r.alive(t)); // 閉じるのは取り消す (閉じると内容が消えうる)
    assert_eq!(r.path(t), None);
    assert!(!r.file("a.txt").exists()); // 元の場所には作らない
    assert_eq!(r.text(t), "mine\n");
    assert_eq!(r.chooses().len(), 1);
    assert_eq!(r.echo(), "ファイルが削除されました");
    let up = r.with_ed(t, |e| e.untitled_path.clone()).unwrap();
    assert_eq!(std::fs::read_to_string(up).unwrap(), "mine\n");
}

#[test]
fn save_remote_missing_while_quitting_continues() {
    let r = R::key();
    let t = r.opened("a.txt", "one\n");
    r.set_text(t, "mine\n");
    std::fs::remove_file(r.file("a.txt")).unwrap();
    let res = Flags::default();
    r.save_start(t, true, &res);
    r.settle();
    assert_eq!(*res.borrow(), vec![true]); // 終了の途中なら続ける
    assert_eq!(r.path(t), None);
    assert!(!r.file("a.txt").exists());
    assert!(r.chooses().is_empty());
}

#[test]
fn quit_remote_missing_modified_goes_untitled_without_asking() {
    let r = R::key();
    let t = r.opened("a.txt", "one\n");
    r.set_text(t, "mine\n");
    std::fs::remove_file(r.file("a.txt")).unwrap();
    let res = Flags::default();
    r.quit_start(&res);
    r.settle();
    assert_eq!(*res.borrow(), vec![true]);
    assert!(r.chooses().is_empty()); // 「変更を保存しますか?」を出さない
    assert_eq!(r.path(t), None);
    assert_eq!(r.text(t), "mine\n");
    assert_eq!(r.echo(), "");
    let up = r.with_ed(t, |e| e.untitled_path.clone()).unwrap();
    assert_eq!(std::fs::read_to_string(up).unwrap(), "mine\n");
}

#[test]
fn quit_remote_changed_modified_asks_overwrite() {
    let r = R::key();
    let t = r.opened("a.txt", "one\n");
    r.set_text(t, "mine\n");
    r.bump("a.txt", "outside\n");
    r.f.dialogs.answer_choose(&[0, 1]); // 保存 → キャンセル
    let res = Flags::default();
    r.quit_start(&res);
    r.settle();
    assert_eq!(*res.borrow(), vec![false]);
    let msgs: Vec<String> = r.chooses().iter().map(|c| c.0.clone()).collect();
    assert_eq!(
        msgs,
        vec!["変更を保存しますか?".to_string(), SAVE_CHANGED.to_string()]
    );
    assert_eq!(
        std::fs::read_to_string(r.file("a.txt")).unwrap(),
        "outside\n"
    );
    assert!(r.modified(t));
    r.f.dialogs.answer_choose(&[0, 0]); // 保存 → 上書き保存
    let res = Flags::default();
    r.quit_start(&res);
    r.settle();
    assert_eq!(*res.borrow(), vec![true]);
    assert_eq!(std::fs::read_to_string(r.file("a.txt")).unwrap(), "mine\n");
}

#[test]
fn quit_does_not_stat_unmodified_remote_tab() {
    let r = R::key();
    let t = r.opened("a.txt", "one\n");
    std::fs::remove_file(r.file("a.txt")).unwrap();
    let res = Flags::default();
    r.quit_start(&res);
    assert_eq!(*res.borrow(), vec![true]); // 問い合わせを待たずに、すぐ終われる
    assert!(!r.busy() && r.chooses().is_empty());
    assert_eq!(r.path(t), Some(DocPath::Remote(r.rloc("a.txt")))); // 編集中でないので無名タブに移さない
}

#[test]
fn quit_stat_failure_is_treated_as_same() {
    // 外部の確認 (stat) に失敗したら「同じ」として、保存の確認へ進む
    let r = R::key();
    let t = r.opened("a.txt", "one\n");
    r.set_text(t, "two\n");
    r.env.knobs().lock().unwrap().stat_hook = None;
    r.env.drop_connections();
    r.f.dialogs.answer_choose(&[1]); // 保存しない
    let res = Flags::default();
    r.quit_start(&res);
    r.settle();
    assert_eq!(*res.borrow(), vec![true]);
    assert_eq!(r.chooses().len(), 1);
    assert_eq!(r.chooses()[0].0, "変更を保存しますか?");
}

#[test]
fn unloaded_tab_cannot_be_saved() {
    let r = R::key();
    let loc = r.rloc("a.txt");
    let id = r.run(|a| a.add_tab(memo_core::editor::Editor::unloaded_remote(loc)));
    let res = Flags::default();
    r.save_start(id, false, &res);
    assert_eq!(*res.borrow(), vec![false]);
    assert_eq!(r.echo(), memo_core::editor::NOT_LOADED_MSG);
    assert!(!r.busy());
    // 閉じるのは確認なし、文字コードは出さない
    assert_eq!(r.f.ui.get_encoding_text(), "");
    r.run(|a| a.refresh(false));
    let i = r.idx(id);
    r.run(|a| a.request_close_tab(i));
    assert!(!r.alive(id));
    assert!(r.chooses().is_empty());
}
