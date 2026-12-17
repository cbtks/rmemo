//! ファイルのダイアログ (`filedialog.rs`、`ui/filedialog.slint`) の結合テスト。
//! 元の版の `tests/test_tk_filedialog.py` の移植 (規則そのものの表は memo-core の `filedialog` と
//! `localfs` のテスト)。画面なしで、本物の `SlintDialogs` にキーと callback を送る。
//! データの場所とホームは一時ディレクトリで、実際の `~/.xmemo` と `~` には触れない。
//!
//! 後半 (`RT`) は、リモートのタブのテスト。テスト用の SFTP サーバー (`memo_core::remote::testkit`) と、
//! 一時の home だけを使い、実際の `~/.ssh` と `SSH_AUTH_SOCK` には触れない。リモートの操作は
//! 本物の実行器 (ワーカー) で動き、結果は `settle` が `remote_poll` で受け取る。
//!
//! 画面なしでは確かめられないもの (一覧のクリックで得るフォーカスと Return、ドロップダウン、
//! 実際の見た目) は、手で確かめる。

use std::cell::RefCell;
use std::fs;
use std::path::PathBuf;
use std::rc::Rc;

use memo_core::filedialog::{CANCELLED_STATUS, OVERWRITE_BUTTONS};
use memo_core::location::DocPath;
use memo_core::osdep::{Env, Os};
use memo_core::storage::{PlaceTab, RemoteLast};
use slint::Model;
use slint::platform::Key;

use crate::dialogs::{Dialogs, FileReq, SlintDialogs};
use crate::tests::{Fixture, setup_with};

type Got = Rc<RefCell<Vec<(Option<DocPath>, Option<RemoteLast>)>>>;

struct T {
    f: Fixture,
    /// 一覧を出す作業用のディレクトリ。
    work: PathBuf,
    home: PathBuf,
    got: Got,
    _tmp: tempfile::TempDir,
}

fn t() -> T {
    let tmp = tempfile::tempdir().unwrap();
    let base = tmp.path().canonicalize().unwrap();
    let data = base.join("data");
    let home = data.join("home");
    let work = base.join("work");
    fs::create_dir_all(&home).unwrap();
    fs::create_dir_all(&work).unwrap();
    let h = home.clone();
    let f = setup_with(&data, move |ui| {
        Some(SlintDialogs::with_env(ui, Os::current(), Env::new(h)) as Rc<dyn Dialogs>)
    });
    T {
        f,
        work,
        home,
        got: Rc::default(),
        _tmp: tmp,
    }
}

fn key(k: Key) -> String {
    char::from(k).to_string()
}

impl T {
    fn dialogs(&self) -> Rc<dyn Dialogs> {
        self.f.app.borrow().dialogs.clone()
    }

    fn cb(&self) -> crate::dialogs::FileCb {
        let g = self.got.clone();
        let link = self.f.app.borrow().link.clone();
        // `find_file` と同じく、閉じたときに App が最後の場所を覚える (App を借りている間に閉じることもある)
        Box::new(move |p, l| {
            let l2 = l.clone();
            link.post(Box::new(move |a| a.file_dialog_closed(l2)));
            g.borrow_mut().push((p, l));
        })
    }

    fn open(&self) {
        let req = FileReq {
            start_dir: Some(self.work.clone()),
            ..FileReq::default()
        };
        self.dialogs().open_file(req, self.cb());
    }

    fn save(&self, name: &str) {
        let req = FileReq {
            name: name.into(),
            start_dir: Some(self.work.clone()),
            ..FileReq::default()
        };
        self.dialogs().save_file(req, self.cb());
    }

    fn file(&self, rel: &str) {
        let p = self.work.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, "x").unwrap();
    }

    fn rows(&self) -> Vec<String> {
        self.f
            .ui
            .get_fd_rows()
            .iter()
            .map(|r| r.text.to_string())
            .collect()
    }

    /// 一覧の各行の `is-dir`。
    fn is_dirs(&self) -> Vec<bool> {
        self.f.ui.get_fd_rows().iter().map(|r| r.is_dir).collect()
    }

    fn visible(&self) -> bool {
        self.f.ui.get_fd_visible()
    }

    fn name(&self) -> String {
        self.f.ui.get_fd_name().to_string()
    }

    fn status(&self) -> String {
        self.f.ui.get_fd_status().to_string()
    }

    fn results(&self) -> Vec<Option<DocPath>> {
        self.got.borrow().iter().map(|(p, _)| p.clone()).collect()
    }

    fn local(&self, rel: &str) -> Option<DocPath> {
        Some(DocPath::Local(self.work.join(rel)))
    }

    /// ファイル名の欄に入れて決定 (Return)。
    fn enter(&self, name: &str) {
        self.f.ui.set_fd_name(name.into());
        self.f.ui.invoke_fd_name_edited();
        self.f.key("\n");
    }

    fn last(&self) -> Option<RemoteLast> {
        self.f.app.borrow().remote_last.clone()
    }
}

#[test]
fn open_shows_dialog_with_original_labels() {
    let t = t();
    t.file("b.txt");
    t.file("A.md");
    fs::create_dir(t.work.join("sub")).unwrap();
    t.open();
    let ui = &t.f.ui;
    assert!(t.visible() && t.f.app.borrow().modal_open());
    assert_eq!(ui.get_fd_title(), "開く");
    assert_eq!(ui.get_fd_action(), "開く");
    assert_eq!(ui.get_fd_tab(), 0);
    assert!(ui.get_fd_type_visible());
    assert_eq!(
        ui.get_fd_types()
            .iter()
            .map(|s| s.to_string())
            .collect::<Vec<_>>(),
        ["テキスト ファイル (*.txt)", "すべてのファイル (*.*)"]
    );
    assert_eq!(ui.get_fd_type_index(), 1); // 開くは「すべてのファイル」
    assert_eq!(
        t.rows(),
        [
            "..".to_string(),
            format!("sub{}", std::path::MAIN_SEPARATOR),
            "A.md".into(),
            "b.txt".into()
        ]
    );
    assert_eq!(ui.get_fd_dir(), t.work.to_str().unwrap());
    assert_eq!(t.status(), t.work.to_str().unwrap());
    assert!(!ui.get_fd_drive_visible() || cfg!(windows));
    // 文字は本文に入らず、ファイル名の欄に入る
    t.f.type_str("abc");
    assert_eq!(t.f.text(), "");
    assert_eq!(t.name(), "abc");
    t.f.key(&key(Key::Escape));
}

#[test]
fn save_dialog_labels_and_default_type() {
    let t = t();
    t.save("無題.txt");
    assert_eq!(t.f.ui.get_fd_title(), "名前を付けて保存");
    assert_eq!(t.f.ui.get_fd_action(), "保存");
    assert_eq!(t.f.ui.get_fd_type_index(), 0); // 保存は「テキスト ファイル」
    assert_eq!(t.name(), "無題"); // .txt を外して出す
    t.f.ctrl("g");
}

#[test]
fn return_in_name_field_opens_the_file() {
    let t = t();
    t.file("a.txt");
    t.open();
    t.f.type_str("a.txt");
    t.f.key("\n");
    assert!(!t.visible());
    assert!(!t.f.app.borrow().modal_open());
    assert_eq!(t.results(), [t.local("a.txt")]);
}

#[test]
fn escape_and_c_g_cancel_and_remember_the_place() {
    let t = t();
    t.open();
    t.f.type_str("zz");
    t.f.key(&key(Key::Escape));
    assert!(!t.visible());
    assert_eq!(t.results(), [None]);
    // 取り消しでも最後の場所を覚える (元の版の `_close`)
    let last = t.last().expect("覚えている");
    assert_eq!(last.tab, PlaceTab::Local);
    assert_eq!(last.local_dir.as_deref(), t.work.to_str());
    t.save("x");
    t.f.ctrl("g");
    assert!(!t.visible());
    assert_eq!(t.results(), [None, None]);
    // 本文には何も入らない
    assert_eq!(t.f.text(), "");
}

#[test]
fn activate_moves_into_directory_and_up() {
    let t = t();
    t.file("sub/inner.txt");
    t.open();
    t.f.ui.invoke_fd_row_activated(1); // sub へ
    assert_eq!(t.rows(), ["..", "inner.txt"]);
    assert_eq!(t.f.ui.get_fd_dir(), t.work.join("sub").to_str().unwrap());
    t.f.ui.invoke_fd_row_activated(0); // ..
    assert_eq!(t.f.ui.get_fd_dir(), t.work.to_str().unwrap());
    t.f.ui.invoke_fd_row_activated(1);
    t.f.ui.invoke_fd_row_activated(1); // 開くではファイルで決定
    assert!(!t.visible());
    assert_eq!(t.results(), [t.local("sub/inner.txt")]);
}

#[test]
fn click_and_arrow_keys_fill_the_name_without_txt() {
    let t = t();
    t.file("a.txt");
    t.file("c.md");
    t.save("");
    assert_eq!(t.rows(), ["..", "a.txt"]); // 保存の既定はテキスト: .txt だけ
    t.f.ui.invoke_fd_row_clicked(1);
    assert_eq!(t.name(), "a"); // 一覧は .txt 付き、欄は外す
    assert_eq!(t.f.ui.get_fd_sel(), 1);
    // 上下キー
    t.f.key(&key(Key::UpArrow));
    assert_eq!(t.f.ui.get_fd_sel(), 0);
    t.f.key(&key(Key::DownArrow));
    t.f.key(&key(Key::DownArrow));
    assert_eq!(t.f.ui.get_fd_sel(), 1); // 末尾で止まる
    t.f.ui.invoke_fd_cancel();
}

#[test]
fn location_field_and_go_button() {
    let t = t();
    t.file("sub/x.txt");
    t.file("a.txt");
    t.open();
    t.f.ui.set_fd_dir("sub".into());
    t.f.ui.invoke_fd_dir_edited();
    t.f.ui.invoke_fd_go();
    assert_eq!(t.f.ui.get_fd_dir(), t.work.join("sub").to_str().unwrap());
    assert_eq!(t.rows(), ["..", "x.txt"]);
    t.f.ui.set_fd_dir("nope".into());
    t.f.ui.invoke_fd_go();
    assert!(t.status().contains("見つかりません"), "{}", t.status());
    assert_eq!(t.rows(), ["..", "x.txt"]); // 一覧は変えない
    t.f.ui.set_fd_dir("".into()); // 空ならホーム
    t.f.ui.invoke_fd_go();
    assert_eq!(t.f.ui.get_fd_dir(), t.home.to_str().unwrap());
    t.f.ui.invoke_fd_cancel();
}

#[test]
fn type_selection_filters_and_toggles_txt() {
    let t = t();
    for n in ["a.txt", "B.TXT", "c.md"] {
        t.file(n);
    }
    t.open();
    assert_eq!(t.rows(), ["..", "a.txt", "B.TXT", "c.md"]);
    t.f.ui
        .invoke_fd_type_selected("テキスト ファイル (*.txt)".into());
    assert_eq!(t.rows(), ["..", "a.txt", "B.TXT"]);
    t.f.ui.set_fd_type_index(0);
    t.f.ui
        .invoke_fd_type_selected("すべてのファイル (*.*)".into());
    assert_eq!(t.rows().len(), 4);
    assert_eq!(t.f.ui.get_fd_type_index(), 1);
    // 種類は覚えない: 次に開くと既定に戻る
    t.f.ui
        .invoke_fd_type_selected("テキスト ファイル (*.txt)".into());
    t.f.ui.invoke_fd_cancel();
    t.open();
    assert_eq!(t.f.ui.get_fd_type_index(), 1);
    t.f.ui.invoke_fd_cancel();
}

#[test]
fn text_type_open_can_omit_txt() {
    let t = t();
    t.file("notes.txt");
    t.open();
    t.f.ui
        .invoke_fd_type_selected("テキスト ファイル (*.txt)".into());
    t.enter("notes");
    assert_eq!(t.results(), [t.local("notes.txt")]);
}

#[test]
fn open_missing_file_shows_error_and_stays() {
    let t = t();
    t.open();
    t.enter("nope.txt");
    assert!(t.visible());
    assert_eq!(
        t.status(),
        format!("見つかりません: {}", t.work.join("nope.txt").display())
    );
    t.enter("");
    assert_eq!(t.status(), "ファイル名を入力してください");
    assert!(t.results().is_empty());
    t.f.key(&key(Key::Escape));
}

#[test]
fn save_adds_txt_only_for_text_type() {
    let t = t();
    t.save("");
    t.enter("foo");
    assert_eq!(t.results(), [t.local("foo.txt")]);
    t.save("");
    t.f.ui
        .invoke_fd_type_selected("すべてのファイル (*.*)".into());
    t.enter("bar");
    assert_eq!(t.results()[1], t.local("bar"));
}

#[test]
fn save_overwrite_asks_with_original_wording() {
    let t = t();
    t.file("a.txt");
    t.save("a.txt");
    t.f.key("\n");
    // 確認が重なる。ファイルのダイアログは開いたまま
    let ui = &t.f.ui;
    assert!(t.visible() && ui.get_dlg_visible());
    assert_eq!(ui.get_dlg_message(), "上書きしますか?");
    assert_eq!(ui.get_dlg_detail(), t.work.join("a.txt").to_str().unwrap());
    assert_eq!(
        ui.get_dlg_buttons()
            .iter()
            .map(|s| s.to_string())
            .collect::<Vec<_>>(),
        OVERWRITE_BUTTONS
    );
    assert_eq!(ui.get_dlg_cancel(), 1);
    // 確認の間は、キーは確認だけが受ける (ファイル名の欄には入らない)
    t.f.type_str("zz");
    assert_eq!(t.name(), "a");
    // ESC はキャンセル (確認だけが閉じ、ダイアログは残る)
    t.f.key(&key(Key::Escape));
    assert!(!ui.get_dlg_visible() && t.visible());
    assert!(t.results().is_empty());
    // もう一度: 上書き
    t.f.key("\n");
    assert!(ui.get_dlg_visible());
    t.f.key("\n"); // 既定のボタンは「上書き」
    assert!(!t.visible());
    assert_eq!(t.results(), [t.local("a.txt")]);
}

#[test]
fn save_directory_name_moves_into_it_and_missing_parent_is_an_error() {
    let t = t();
    fs::create_dir(t.work.join("sub")).unwrap();
    t.save("");
    t.enter("sub");
    assert!(t.visible());
    assert_eq!(t.f.ui.get_fd_dir(), t.work.join("sub").to_str().unwrap());
    assert_eq!(t.name(), "");
    t.enter("nope/x.txt");
    assert!(
        t.status().starts_with("フォルダーがありません: "),
        "{}",
        t.status()
    );
    t.f.key(&key(Key::Escape));
}

#[test]
fn ctrl_tab_switches_tabs_and_remote_needs_a_host() {
    let t = t();
    t.open();
    t.f.type_str("a");
    assert_eq!(t.f.ui.get_fd_tab(), 0);
    t.f.with_mod(Key::Control, &key(Key::Tab));
    assert_eq!(t.f.ui.get_fd_tab(), 1);
    assert!(!t.f.ui.get_fd_type_visible()); // 種類はローカルのタブだけ
    assert_eq!(t.name(), "a"); // ファイル名は共通
    assert_eq!(t.status(), "");
    // 接続先が空なら決まらない
    t.f.key("\n");
    assert!(t.visible());
    assert_eq!(t.status(), "接続先を入力してください");
    t.f.with_mod(Key::Control, &key(Key::Tab));
    assert_eq!(t.f.ui.get_fd_tab(), 0);
    assert!(t.f.ui.get_fd_type_visible());
    t.f.with_mod(Key::Control, &key(Key::Backtab)); // 逆向き
    assert_eq!(t.f.ui.get_fd_tab(), 1);
    t.f.ui.invoke_fd_tab_clicked(0); // タブのクリック
    assert_eq!(t.f.ui.get_fd_tab(), 0);
    t.f.key(&key(Key::Escape));
}

#[test]
fn status_is_kept_per_tab() {
    let t = t();
    t.open();
    let local = t.status();
    t.f.ui.invoke_fd_tab_clicked(1);
    let remote = t.status();
    assert_ne!(local, remote);
    t.f.ui.invoke_fd_tab_clicked(0);
    assert_eq!(t.status(), local);
    t.f.ui.invoke_fd_cancel();
}

#[test]
fn last_place_is_saved_to_session_and_restored() {
    let t = t();
    fs::create_dir(t.work.join("sub")).unwrap();
    t.file("sub/a.txt");
    t.f.app.borrow_mut().restore_session(); // 起動の復元の後でないと、セッションは書かない
    t.open();
    t.enter("sub/a.txt");
    assert_eq!(t.results(), [t.local("sub/a.txt")]);
    // 決めたファイルのある場所を覚える
    let want = t.work.join("sub");
    assert_eq!(t.last().unwrap().local_dir.as_deref(), want.to_str());
    // session.json に書かれる
    let s = t.f.app.borrow().storage.load_session().unwrap();
    assert_eq!(s.remote_last.unwrap().local_dir.as_deref(), want.to_str());
    // 次のダイアログはその場所から (FileReq の last に App の記憶を渡す)
    let req = FileReq {
        last: t.last(),
        ..FileReq::default()
    };
    t.dialogs().open_file(req, t.cb());
    assert_eq!(t.f.ui.get_fd_dir(), want.to_str().unwrap());
    t.f.ui.invoke_fd_cancel();
}

#[test]
fn find_file_and_write_file_use_and_update_the_last_place() {
    let t = t();
    t.file("o.txt");
    t.f.app.borrow_mut().remote_last = Some(RemoteLast {
        local_dir: Some(t.work.to_string_lossy().into_owned()),
        ..RemoteLast::default()
    });
    // 「開く」(C-x C-f) は最後の場所から始める
    t.f.ctrl("x");
    t.f.ctrl("f");
    assert!(t.visible());
    assert_eq!(t.f.ui.get_fd_dir(), t.work.to_str().unwrap());
    t.enter("o.txt");
    assert!(!t.visible());
    assert_eq!(
        t.f.app.borrow().ed().path,
        Some(DocPath::Local(t.work.join("o.txt")))
    );
    // 「名前を付けて保存」(C-x C-w): 名前のあるタブは、そのファイルのある場所から
    t.f.ctrl("x");
    t.f.ctrl("w");
    assert_eq!(t.name(), "o");
    assert_eq!(t.f.ui.get_fd_dir(), t.work.to_str().unwrap());
    t.enter("copy");
    assert!(!t.visible());
    assert_eq!(fs::read_to_string(t.work.join("copy.txt")).unwrap(), "x");
}

#[test]
fn unnamed_save_flows_through_the_real_dialog() {
    let t = t();
    t.f.app.borrow_mut().remote_last = Some(RemoteLast {
        local_dir: Some(t.work.to_string_lossy().into_owned()),
        ..RemoteLast::default()
    });
    t.f.type_str("hello");
    t.f.ctrl("x");
    t.f.ctrl("s");
    assert!(t.visible());
    assert_eq!(t.name(), "hello"); // 無名タブの名前 (先頭の行) の .txt を外した形
    t.f.key("\n");
    assert!(!t.visible());
    assert_eq!(
        fs::read_to_string(t.work.join("hello.txt")).unwrap(),
        "hello"
    );
    assert_eq!(
        t.f.app.borrow().ed().path,
        Some(DocPath::Local(t.work.join("hello.txt")))
    );
}

/// 別の OS が書いた場所 (`C:\...`) は、存在しなければ無視する (PLANS.md 未決事項 4)。
#[test]
fn last_place_written_by_another_os_is_ignored() {
    let t = t();
    let req = FileReq {
        last: Some(RemoteLast {
            local_dir: Some("C:\\Users\\someone\\Documents".into()),
            ..RemoteLast::default()
        }),
        ..FileReq::default()
    };
    t.dialogs().open_file(req, t.cb());
    assert_eq!(t.f.ui.get_fd_dir(), t.home.to_str().unwrap());
    t.f.ui.invoke_fd_cancel();
}

#[test]
fn start_tab_local_wins_over_remembered_remote_tab() {
    let t = t();
    let last = RemoteLast {
        tab: PlaceTab::Remote,
        ..RemoteLast::default()
    };
    let req = FileReq {
        last: Some(last.clone()),
        ..FileReq::default()
    };
    t.dialogs().open_file(req, t.cb());
    assert_eq!(t.f.ui.get_fd_tab(), 1); // 覚えているタブ
    t.f.ui.invoke_fd_cancel();
    let req = FileReq {
        last: Some(last),
        start_tab: Some(PlaceTab::Local),
        ..FileReq::default()
    };
    t.dialogs().save_file(req, t.cb());
    assert_eq!(t.f.ui.get_fd_tab(), 0);
    t.f.ui.invoke_fd_cancel();
    // 閉じるときに、今のタブを覚える
    assert_eq!(t.got.borrow()[1].1.as_ref().unwrap().tab, PlaceTab::Local);
}

#[test]
fn second_open_while_open_is_cancelled_not_stacked() {
    let t = t();
    t.open();
    t.open();
    assert_eq!(t.results(), [None]); // 2 つ目は取り消し
    assert!(t.visible());
    t.f.ui.invoke_fd_cancel();
    assert_eq!(t.results(), [None, None]);
}

#[test]
fn keys_do_not_reach_the_editor_while_open() {
    let t = t();
    t.open();
    t.f.ctrl("x");
    t.f.ctrl("f"); // C-x C-f はダイアログの外へは届かない
    assert!(t.visible());
    assert_eq!(t.got.borrow().len(), 0);
    t.f.ui.invoke_fd_cancel();
}

#[cfg(windows)]
#[test]
fn drive_box_is_shown_on_windows() {
    let t = t();
    t.open();
    assert!(t.f.ui.get_fd_drive_visible());
    assert!(t.f.ui.get_fd_drives().row_count() > 0);
    assert!(t.f.ui.get_fd_drive_index() >= 0);
    t.f.ui.invoke_fd_cancel();
}

// ====================================================================================
// リモートのタブ (元の版の test_tk_filedialog.py のリモートの部分と、test_tk_remote.py のうち
// ファイルのダイアログを通るもの)
// ====================================================================================

use std::time::{Duration, Instant};

use memo_core::location::RemoteLocation;
use memo_core::remote::testkit::SftpEnv;
use memo_core::remote::worker::{BUSY_MSG, CANCELLED_MSG, Job, JobCtx};
use memo_core::remote::{self, RemoteOptions};

const WAIT: Duration = Duration::from_secs(15);

/// リモートのタブのテスト。サーバーの home は `/home/user`、接続先の別名は `test`。
struct RT {
    t: T,
    env: SftpEnv,
}

impl RT {
    fn new() -> RT {
        RT::with(false, true)
    }

    /// `password_only`: クライアントの鍵を消す (パスワードで入る)。`trusted`: ホスト鍵を信頼済みにする。
    fn with(password_only: bool, trusted: bool) -> RT {
        let t = t();
        let env = SftpEnv::new();
        env.write_config(&env.default_config()); // Host test
        if password_only {
            fs::remove_file(env.client_key_path()).unwrap();
        }
        if trusted {
            env.trust();
        }
        let mut o = RemoteOptions::new(Os::current(), env.env().with("USER", "user"));
        o.use_agent = false;
        o.connect_timeout = Duration::from_secs(5);
        t.f.app.borrow_mut().remote.set_options(o);
        RT { t, env }
    }

    /// サーバー側のファイル (ローカルのパス)。
    fn rfile(&self, name: &str) -> PathBuf {
        self.env.local_path(&format!("/home/user/{name}"))
    }

    fn rwrite(&self, name: &str, text: &str) {
        let p = self.rfile(name);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, text).unwrap();
    }

    /// `test` (別名) の `/home/user/<name>`。
    fn loc(&self, name: &str) -> RemoteLocation {
        RemoteLocation::new(None, "test", None, &format!("/home/user/{name}")).unwrap()
    }

    fn remote(&self, name: &str) -> Option<DocPath> {
        Some(DocPath::Remote(self.loc(name)))
    }

    /// 接続先の欄に書く、ポートまで書いた形 (別名を使わない)。
    fn spec(&self) -> String {
        format!("user@127.0.0.1#{}", self.env.port())
    }

    fn link(&self) -> crate::app::Link {
        self.t.f.app.borrow().link.clone()
    }

    fn busy(&self) -> bool {
        self.t.f.app.borrow().remote_busy()
    }

    fn poll(&self) {
        self.link().post(Box::new(|a| a.remote_poll()));
    }

    /// 操作が終わるまで、ワーカーのイベントを処理する。
    fn settle(&self) {
        let end = Instant::now() + WAIT;
        while self.busy() {
            assert!(Instant::now() < end, "リモートの操作が終わらない");
            self.poll();
            std::thread::sleep(Duration::from_millis(5));
        }
        self.link().pump();
    }

    /// `cond` が成り立つまで、イベントを処理する。
    fn wait(&self, what: &str, cond: impl Fn() -> bool) {
        let end = Instant::now() + WAIT;
        while !cond() {
            assert!(Instant::now() < end, "待ちきれない: {what}");
            self.poll();
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn set_delay(&self, d: Duration) {
        self.env.knobs().lock().unwrap().delay = d;
    }

    /// 最後の状態を覚えさせる (ダイアログを開くときに `FileReq` に入る)。
    fn remember(&self, tab: PlaceTab, host: Option<&str>, dir: Option<&str>) {
        self.t.f.app.borrow_mut().remote_last = Some(RemoteLast {
            host: host.map(str::to_string),
            dir: dir.map(str::to_string),
            tab,
            local_dir: Some(self.t.work.to_string_lossy().into_owned()),
        });
    }

    fn req(&self, tab: Option<PlaceTab>) -> FileReq {
        FileReq {
            start_dir: Some(self.t.work.clone()),
            start_tab: tab,
            ..self.t.f.app.borrow().file_req()
        }
    }

    /// 「開く」のダイアログ。
    fn open(&self, tab: Option<PlaceTab>) {
        self.t.dialogs().open_file(self.req(tab), self.t.cb());
    }

    /// 「名前を付けて保存」のダイアログ。
    fn save(&self, name: &str, tab: Option<PlaceTab>) {
        let req = FileReq {
            name: name.into(),
            ..self.req(tab)
        };
        self.t.dialogs().save_file(req, self.t.cb());
    }

    fn ui(&self) -> &crate::MainWindow {
        &self.t.f.ui
    }

    fn set_host(&self, s: &str) {
        self.ui().set_fd_host(s.into());
        self.ui().invoke_fd_host_edited();
    }

    fn set_dir(&self, s: &str) {
        self.ui().set_fd_dir(s.into());
        self.ui().invoke_fd_dir_edited();
    }

    fn set_name(&self, s: &str) {
        self.ui().set_fd_name(s.into());
        self.ui().invoke_fd_name_edited();
    }

    /// 「接続」。
    fn connect(&self) {
        self.ui().invoke_fd_connect();
    }

    /// 「移動」。
    fn go(&self) {
        self.ui().invoke_fd_go();
    }

    /// ボタンの「開く」「保存」(フォーカスに依らない)。
    fn accept(&self) {
        self.ui().invoke_fd_accept();
    }

    fn cancel(&self) {
        self.ui().invoke_fd_cancel();
    }

    /// 一覧の `i` 行目の中の点 (窓の座標)。
    fn row_point(&self, i: usize) -> slint::LogicalPosition {
        let ui = self.ui();
        slint::LogicalPosition::new(
            ui.get_fd_list_x() + 40.0,
            ui.get_fd_list_y() + i as f32 * 24.0 + 12.0,
        )
    }

    /// 一覧の行を実際にダブルクリックする (ポインタの押す、離すを 2 回)。
    fn double_click(&self, i: usize) {
        use slint::platform::{PointerEventButton, WindowEvent};
        // 条件で作る要素 (Windows のドライブの欄) は、イベントを配るときに作られて、一覧の位置をずらす。
        // 先にポインタを動かして作らせてから、行の位置を読む
        self.t.f.dispatch(WindowEvent::PointerMoved {
            position: slint::LogicalPosition::new(0.0, 0.0),
        });
        let position = self.row_point(i);
        for _ in 0..2 {
            self.t.f.dispatch(WindowEvent::PointerMoved { position });
            self.t.f.dispatch(WindowEvent::PointerPressed {
                position,
                button: PointerEventButton::Left,
            });
            self.t.f.dispatch(WindowEvent::PointerReleased {
                position,
                button: PointerEventButton::Left,
            });
        }
    }

    /// 一覧の行 (`activate`)。
    fn activate(&self, i: i32) {
        self.ui().invoke_fd_row_activated(i);
    }

    fn rows(&self) -> Vec<String> {
        self.t.rows()
    }

    fn is_dirs(&self) -> Vec<bool> {
        self.t.is_dirs()
    }

    fn status(&self) -> String {
        self.t.status()
    }

    fn dir(&self) -> String {
        self.ui().get_fd_dir().to_string()
    }

    fn tab(&self) -> i32 {
        self.ui().get_fd_tab()
    }

    fn visible(&self) -> bool {
        self.t.visible()
    }

    fn results(&self) -> Vec<Option<DocPath>> {
        self.t.results()
    }

    /// 接続して一覧を取るまで待つ (`host` を入れ、「接続」)。
    fn connected(&self, host: &str) {
        self.set_host(host);
        self.connect();
        self.settle();
        assert_eq!(
            self.status(),
            format!("{host}: /home/user"),
            "{}",
            self.status()
        );
    }

    /// ほかの操作 (保存など) が動いていることにする。`delay` の間、動く。
    fn foreign(&self, delay: Duration) -> Rc<RefCell<Vec<bool>>> {
        self.env.knobs().lock().unwrap().delay_once = Some(delay);
        let loc = RemoteLocation::new(
            Some("user".into()),
            "127.0.0.1",
            Some(self.env.port()),
            "/home/user",
        )
        .unwrap();
        let l2 = loc.clone();
        let job = Job::new(move |c: JobCtx| async move { remote::fs::home(&c.manager, &l2).await });
        let done: Rc<RefCell<Vec<bool>>> = Rc::default();
        let d = done.clone();
        let started = self.t.f.run(|a| {
            a.remote_start(
                "保存しています...",
                Some(loc),
                job,
                Box::new(move |_, r| d.borrow_mut().push(r.is_ok())),
                None,
            )
        });
        assert!(started && self.busy());
        done
    }

    fn doc_path(&self) -> Option<DocPath> {
        self.t.f.app.borrow().ed().path.clone()
    }
}

#[test]
fn remote_tab_connect_lists_home_and_navigates() {
    let rt = RT::new();
    rt.rwrite("sub/inner.txt", "i\n");
    rt.rwrite("top.txt", "t\n");
    rt.rwrite(".hidden", "h\n");
    rt.open(Some(PlaceTab::Remote));
    assert_eq!(rt.tab(), 1);
    assert!(!rt.ui().get_fd_type_visible()); // 種類はローカルのタブだけ
    // 接続先の候補は ~/.ssh/config の Host
    let hosts: Vec<String> = rt
        .ui()
        .get_fd_hosts()
        .iter()
        .map(|s| s.to_string())
        .collect();
    assert_eq!(hosts, ["test"]);
    assert!(!rt.busy()); // 接続先を覚えていなければ、開いただけでは接続しない
    rt.set_host("test");
    rt.connect();
    assert!(rt.busy());
    assert_eq!(rt.status(), "test に接続しています...");
    rt.settle();
    assert_eq!(rt.status(), "test: /home/user");
    assert_eq!(rt.dir(), "/home/user");
    // ディレクトリが先、小文字の順、ドットのファイルも出す
    assert_eq!(rt.rows(), ["..", "sub/", ".hidden", "top.txt"]);
    rt.activate(1); // sub へ
    rt.settle();
    assert_eq!(rt.dir(), "/home/user/sub");
    assert_eq!(rt.rows(), ["..", "inner.txt"]);
    assert_eq!(rt.status(), "test: /home/user/sub");
    rt.activate(0); // ..
    rt.settle();
    assert_eq!(rt.dir(), "/home/user");
    rt.activate(3); // 開くではファイルの選択で決定
    assert!(!rt.visible());
    assert_eq!(rt.results(), [rt.remote("top.txt")]);
    let last = rt.t.last().unwrap();
    assert_eq!(
        (last.tab, last.host.as_deref(), last.dir.as_deref()),
        (PlaceTab::Remote, Some("test"), Some("/home/user"))
    );
    assert!(!rt.busy());
}

#[test]
fn remote_root_has_no_parent_row() {
    let rt = RT::new();
    rt.rwrite("a.txt", "a\n"); // サーバーの / の下に home ができる
    rt.open(Some(PlaceTab::Remote));
    rt.set_host("test");
    rt.set_dir("/");
    rt.go();
    rt.settle();
    assert_eq!(rt.status(), "test: /");
    assert_eq!(rt.rows()[0], "home/"); // 根には .. が無い
    assert!(!rt.rows().contains(&"..".to_string()));
    // 下へ移ると先頭に .. が出て、開くと / に戻る
    rt.activate(0);
    rt.settle();
    assert_eq!(rt.dir(), "/home");
    assert_eq!(rt.rows()[0], "..");
    rt.activate(0);
    rt.settle();
    assert_eq!(rt.dir(), "/");
    assert_eq!(rt.status(), "test: /");
    assert_eq!(rt.rows()[0], "home/");
    rt.cancel();
}

#[test]
fn remote_location_and_host_validation_messages() {
    let rt = RT::new();
    rt.rwrite("a.txt", "a\n");
    rt.open(Some(PlaceTab::Remote));
    rt.connect();
    assert_eq!(rt.status(), "接続先を入力してください");
    rt.set_host("a b");
    rt.connect();
    assert!(
        rt.status().contains("ホスト名が不正です"),
        "{}",
        rt.status()
    );
    rt.set_host("test");
    rt.set_dir("relative");
    rt.go();
    assert_eq!(rt.status(), "場所は / で始まる絶対パスにしてください");
    assert!(!rt.busy());
    // 空と ~ はホーム
    for text in ["", "~"] {
        rt.set_dir(text);
        rt.go();
        rt.settle();
        assert_eq!(rt.status(), "test: /home/user");
        assert_eq!(rt.dir(), "/home/user");
    }
    // 「接続」は場所の欄を見ずにホーム
    rt.set_dir("/");
    rt.connect();
    rt.settle();
    assert_eq!(rt.dir(), "/home/user");
    // 無い場所は理由を出し、一覧は変えない
    rt.set_dir("/nonexistent");
    rt.go();
    rt.settle();
    assert!(rt.status().contains("/nonexistent"), "{}", rt.status());
    assert_eq!(rt.rows(), ["..", "a.txt"]);
    // 接続先が空・場所が不正のまま決定
    rt.set_name("");
    rt.accept();
    assert_eq!(rt.status(), "ファイル名を入力してください");
    rt.set_host("");
    rt.set_name("x");
    rt.accept();
    assert_eq!(rt.status(), "接続先を入力してください");
    assert!(rt.visible());
    rt.cancel();
}

#[test]
fn remote_status_is_kept_per_tab_and_shows_progress() {
    let rt = RT::new();
    rt.open(Some(PlaceTab::Local));
    let local = rt.status();
    assert_eq!(local, rt.t.work.to_str().unwrap());
    rt.t.f.with_mod(Key::Control, &key(Key::Tab));
    assert_eq!(rt.tab(), 1);
    rt.connect();
    assert_eq!(rt.status(), "接続先を入力してください");
    rt.t.f.with_mod(Key::Control, &key(Key::Tab));
    assert_eq!(rt.status(), local);
    rt.t.f.with_mod(Key::Control, &key(Key::Tab));
    assert_eq!(rt.status(), "接続先を入力してください");
    // 進捗: 接続 → 一覧の取得 → 場所
    rt.set_delay(Duration::from_millis(300));
    rt.set_host("test");
    rt.connect();
    assert_eq!(rt.status(), "test に接続しています...");
    rt.wait("一覧の取得", || {
        rt.status() == "test: 一覧を取得しています..."
    });
    rt.settle();
    assert_eq!(rt.status(), "test: /home/user");
    // 状態の表示はダイアログのもので、本文の下のエコーには出さない
    assert_eq!(rt.t.f.echo(), "");
    rt.set_delay(Duration::ZERO);
    rt.cancel();
}

#[test]
fn remote_return_keys_and_combo_pick_connect() {
    let rt = RT::new();
    rt.rwrite("a.txt", "a\n");
    rt.open(Some(PlaceTab::Remote));
    // 接続先が空なら、フォーカスは接続先の欄。Return で接続
    rt.t.f.type_str("test");
    assert_eq!(rt.ui().get_fd_host(), "test");
    assert_eq!(rt.t.f.text(), "");
    rt.t.f.key("\n");
    assert!(rt.busy());
    rt.settle();
    assert_eq!(rt.rows(), ["..", "a.txt"]);
    rt.cancel();
    // 候補から選ぶと接続する
    rt.open(Some(PlaceTab::Remote));
    rt.set_host("");
    rt.ui().invoke_fd_host_picked("test".into());
    assert_eq!(rt.ui().get_fd_host(), "test");
    rt.settle();
    assert_eq!(rt.status(), "test: /home/user");
    rt.cancel();
}

#[test]
fn remote_tab_lists_remembered_host_when_first_shown() {
    let rt = RT::new();
    rt.rwrite("top.txt", "t\n");
    rt.remember(PlaceTab::Local, Some("test"), Some("/home/user"));
    rt.open(None);
    assert_eq!(rt.tab(), 0);
    assert!(!rt.busy()); // ローカルのタブでは接続しない
    assert!(rt.t.f.app.borrow().remote.worker_if_spawned().is_none());
    rt.t.f.with_mod(Key::Control, &key(Key::Tab)); // 初めて表示したとき、覚えた接続先の一覧を取る
    assert!(rt.busy());
    rt.settle();
    assert_eq!(rt.rows(), ["..", "top.txt"]);
    assert_eq!(rt.status(), "test: /home/user");
    assert_eq!(rt.ui().get_fd_host(), "test");
    assert_eq!(rt.dir(), "/home/user");
    rt.t.f.with_mod(Key::Control, &key(Key::Tab));
    rt.t.f.with_mod(Key::Control, &key(Key::Tab)); // 2 度目は取り直さない
    assert!(!rt.busy());
    rt.cancel();
}

#[test]
fn remote_tab_at_open_lists_remembered_host() {
    let rt = RT::new();
    rt.rwrite("top.txt", "t\n");
    rt.remember(PlaceTab::Remote, Some("test"), Some("/home/user"));
    rt.open(None);
    assert_eq!(rt.tab(), 1);
    assert_eq!(
        (rt.ui().get_fd_host().as_str(), rt.dir().as_str()),
        ("test", "/home/user")
    );
    assert!(rt.busy());
    rt.settle();
    assert_eq!(rt.rows(), ["..", "top.txt"]);
    rt.cancel();
}

#[test]
fn closing_on_the_local_tab_does_not_connect() {
    let rt = RT::new();
    rt.remember(PlaceTab::Local, Some("test"), Some("/home/user"));
    rt.open(None);
    rt.t.f.key(&key(Key::Escape));
    assert!(!rt.visible() && !rt.busy());
    assert!(rt.t.f.app.borrow().remote.worker_if_spawned().is_none());
    assert_eq!(rt.results(), [None]);
}

#[test]
fn remote_auto_list_is_retried_after_busy() {
    let rt = RT::new();
    rt.rwrite("top.txt", "t\n");
    rt.remember(PlaceTab::Local, Some("test"), Some("/home/user"));
    let foreign = rt.foreign(Duration::from_millis(800));
    rt.open(None);
    rt.t.f.with_mod(Key::Control, &key(Key::Tab));
    assert_eq!(rt.status(), BUSY_MSG);
    assert_eq!(rt.rows(), [] as [String; 0]);
    rt.settle();
    assert_eq!(*foreign.borrow(), [true]);
    rt.t.f.with_mod(Key::Control, &key(Key::Tab)); // local
    rt.t.f.with_mod(Key::Control, &key(Key::Tab)); // 次に表示したとき、もう一度試す
    assert!(rt.busy());
    rt.settle();
    assert_eq!(rt.rows(), ["..", "top.txt"]);
    rt.cancel();
}

#[test]
fn remote_stays_usable_when_remembered_connect_fails() {
    let rt = RT::new();
    rt.rwrite("top.txt", "t\n");
    // 接続できないポート
    rt.remember(
        PlaceTab::Remote,
        Some("user@127.0.0.1#1"),
        Some("/home/user"),
    );
    rt.open(None);
    rt.settle();
    assert!(rt.visible()); // 開いたまま
    assert_eq!(rt.ui().get_fd_host(), "user@127.0.0.1#1");
    assert!(rt.status().contains("接続"), "{}", rt.status());
    rt.set_host("test");
    rt.go();
    rt.settle();
    assert_eq!(rt.status(), "test: /home/user");
    assert_eq!(rt.rows(), ["..", "top.txt"]);
    rt.cancel();
}

#[test]
fn remote_open_end_to_end_opens_the_tab_with_content() {
    let rt = RT::new();
    rt.rwrite("a.txt", "\u{feff}hello\r\nworld\r\n");
    rt.t.f.app.borrow_mut().restore_session(); // 起動の復元の後でないと、セッションは書かない
    rt.remember(PlaceTab::Remote, Some("test"), Some("/home/user"));
    // C-x C-f
    rt.t.f.ctrl("x");
    rt.t.f.ctrl("f");
    assert!(rt.visible() && rt.tab() == 1);
    rt.settle();
    assert_eq!(rt.rows(), ["..", "a.txt"]);
    rt.activate(1);
    assert!(!rt.visible());
    rt.settle(); // 開く操作 (ダイアログの外)
    assert_eq!(rt.t.f.app.borrow().tab_count(), 1); // 空のタブを置き換える
    assert_eq!(rt.doc_path(), rt.remote("a.txt"));
    assert_eq!(rt.t.f.text(), "hello\nworld\n");
    assert_eq!(rt.t.f.echo(), "開きました: test:/home/user/a.txt");
    // 閉じたとき、最後の状態を保存した
    let s = rt.t.f.app.borrow().storage.load_session().unwrap();
    let l = s.remote_last.unwrap();
    assert_eq!(
        (l.tab, l.host.as_deref(), l.dir.as_deref()),
        (PlaceTab::Remote, Some("test"), Some("/home/user"))
    );
}

#[test]
fn remote_save_as_to_a_new_file_does_not_add_txt() {
    let rt = RT::new();
    rt.remember(PlaceTab::Remote, Some("test"), Some("/home/user"));
    rt.t.f.type_str("body");
    rt.t.f.ctrl("x");
    rt.t.f.ctrl("w");
    assert!(rt.visible());
    assert_eq!(rt.tab(), 1);
    assert!(rt.t.name().ends_with(".txt"));
    rt.settle();
    rt.set_name("noext");
    rt.accept(); // 一覧で無いと分かる名前は、そのまま決める
    assert!(!rt.visible());
    rt.settle(); // 保存の操作
    assert_eq!(fs::read_to_string(rt.rfile("noext")).unwrap(), "body");
    assert_eq!(rt.doc_path(), rt.remote("noext"));
    assert!(!rt.t.f.app.borrow().ed().modified());
}

#[test]
fn remote_save_overwrite_confirm_for_listed_file() {
    let rt = RT::new();
    rt.rwrite("exists.txt", "old\n");
    rt.rwrite("sub/x.txt", "x\n");
    rt.save("exists.txt", Some(PlaceTab::Remote));
    rt.connected_in_save();
    rt.set_name("exists.txt");
    rt.accept();
    assert!(rt.visible());
    assert!(rt.ui().get_dlg_visible());
    assert_eq!(rt.ui().get_dlg_message(), "上書きしますか?");
    assert_eq!(rt.ui().get_dlg_detail(), "test:/home/user/exists.txt");
    assert_eq!(
        rt.ui()
            .get_dlg_buttons()
            .iter()
            .map(|s| s.to_string())
            .collect::<Vec<_>>(),
        OVERWRITE_BUTTONS
    );
    rt.t.f.key(&key(Key::Escape)); // キャンセル
    assert!(rt.visible() && !rt.ui().get_dlg_visible());
    assert!(rt.results().is_empty());
    // 確認を閉じると、フォーカスはダイアログに戻る (文字は本文に入らない)
    rt.t.f.type_str("z");
    assert!(rt.ui().get_fd_name().contains('z'));
    assert_eq!(rt.t.f.text(), "");
    rt.set_name("exists.txt");
    rt.accept();
    rt.t.f.key("\n"); // 上書き
    assert!(!rt.visible());
    assert_eq!(rt.results(), [rt.remote("exists.txt")]);
    // 一覧にあるディレクトリは、その中へ (欄は空になる)
    rt.save("sub", Some(PlaceTab::Remote));
    rt.connected_in_save();
    rt.set_name("sub");
    rt.accept();
    assert!(rt.visible());
    rt.settle();
    assert_eq!(rt.dir(), "/home/user/sub");
    assert_eq!(rt.ui().get_fd_name(), "");
    assert_eq!(rt.rows(), ["..", "x.txt"]);
    rt.cancel();
}

impl RT {
    /// 保存のダイアログで、覚えた接続先 (なければ `test`) の一覧を取る。
    fn connected_in_save(&self) {
        if self.ui().get_fd_host().is_empty() {
            self.set_host("test");
            self.connect();
        }
        self.settle();
        assert_eq!(self.status(), "test: /home/user", "{}", self.status());
    }
}

#[test]
fn remote_save_checks_what_the_listing_cannot_tell() {
    let rt = RT::new();
    rt.rwrite("sub/a.txt", "old\n");
    // 絶対パス、サブディレクトリ、「場所」の欄だけを書き換えた、一覧を取った接続先と違う、の 4 通り
    for how in ["absolute", "subpath", "dir_field", "other_spec"] {
        let results_before = rt.results().len();
        rt.remember(PlaceTab::Remote, None, None);
        rt.save("x", Some(PlaceTab::Remote));
        rt.connected_in_save();
        match how {
            "absolute" => rt.set_name("/home/user/sub/a.txt"),
            "subpath" => rt.set_name("sub/a.txt"),
            "dir_field" => {
                rt.set_name("a.txt");
                rt.set_dir("/home/user/sub"); // 一覧は取り直していない
            }
            _ => {
                rt.set_name("a.txt");
                rt.rwrite("a.txt", "top\n");
                rt.set_host("user@test"); // 一覧を取ったあとで接続先の欄を変えた
            }
        }
        rt.accept();
        assert!(rt.busy(), "{how}"); // サーバーで調べる
        assert!(rt.status().contains("を調べています") || rt.status().contains("接続"));
        rt.settle();
        assert!(rt.ui().get_dlg_visible(), "{how}");
        assert_eq!(rt.ui().get_dlg_message(), "上書きしますか?");
        rt.t.f.key(&key(Key::Escape)); // キャンセル
        assert!(
            rt.visible() && rt.results().len() == results_before,
            "{how}"
        );
        assert_eq!(fs::read_to_string(rt.rfile("sub/a.txt")).unwrap(), "old\n");
        rt.accept();
        rt.settle();
        rt.t.f.key("\n"); // 上書き
        assert!(!rt.visible(), "{how}");
        assert_eq!(rt.results().len(), results_before + 1);
        let want = if how == "other_spec" {
            RemoteLocation::new(Some("user".into()), "test", None, "/home/user/a.txt").unwrap()
        } else {
            rt.loc("sub/a.txt")
        };
        assert_eq!(
            rt.results().last().unwrap(),
            &Some(DocPath::Remote(want)),
            "{how}"
        );
    }
}

#[test]
fn remote_save_unlisted_new_file_is_accepted_without_prompt() {
    let rt = RT::new();
    rt.rwrite("sub/x.txt", "x\n");
    rt.save("sub/new.txt", Some(PlaceTab::Remote));
    rt.connected_in_save();
    rt.accept();
    assert!(rt.busy()); // 調べる操作の途中
    rt.settle();
    assert!(!rt.visible());
    assert!(!rt.ui().get_dlg_visible());
    assert_eq!(rt.results(), [rt.remote("sub/new.txt")]);
}

#[test]
fn remote_save_unlisted_directory_navigates_into_it() {
    let rt = RT::new();
    rt.rwrite("sub/in.txt", "i\n");
    rt.save("/home/user/sub", Some(PlaceTab::Remote));
    rt.connected_in_save();
    rt.accept();
    rt.settle();
    assert!(rt.visible());
    assert_eq!(rt.dir(), "/home/user/sub");
    assert_eq!(rt.ui().get_fd_name(), "");
    assert_eq!(rt.rows(), ["..", "in.txt"]);
    assert!(rt.results().is_empty());
    rt.cancel();
}

#[test]
fn remote_save_check_error_is_shown_and_dialog_stays() {
    let rt = RT::new();
    rt.save("x.txt", Some(PlaceTab::Remote));
    rt.connected_in_save();
    // 接続できない接続先に変えて、絶対パスで決める
    rt.set_host("user@127.0.0.1#1");
    rt.set_name("/tmp/z/x.txt");
    rt.accept();
    rt.settle();
    assert!(rt.status().starts_with("/tmp/z/x.txt: "), "{}", rt.status());
    assert!(rt.visible() && rt.results().is_empty());
    assert!(!rt.ui().get_dlg_visible());
    rt.cancel();
}

#[test]
fn remote_save_check_cancels_with_the_dialog_and_cannot_be_doubled() {
    let rt = RT::new();
    rt.rwrite("sub/e.txt", "e\n");
    rt.save("sub/e.txt", Some(PlaceTab::Remote));
    rt.connected_in_save();
    rt.set_delay(Duration::from_millis(1500));
    rt.accept();
    assert!(rt.busy());
    rt.wait("調べる", || rt.status().contains("を調べています"));
    assert_eq!(rt.status(), "test: /home/user/sub/e.txt を調べています...");
    // 調べている間も、決定を二重には始めない
    rt.accept();
    assert_eq!(rt.status(), BUSY_MSG);
    assert!(rt.busy());
    // Esc / C-g: このダイアログが始めた操作だけを取り消す。ダイアログは開いたまま
    rt.t.f.ctrl("g");
    assert!(rt.visible() && !rt.busy());
    assert!(rt.results().is_empty());
    assert_eq!(rt.status(), CANCELLED_STATUS);
    rt.set_delay(Duration::ZERO);
    std::thread::sleep(Duration::from_millis(100));
    rt.poll();
    assert!(!rt.ui().get_dlg_visible()); // 取り消したあとの結果は無視される
    assert_eq!(rt.status(), CANCELLED_STATUS);
    // 動いている操作が無ければ、閉じる
    rt.t.f.ctrl("g");
    assert!(!rt.visible());
    assert_eq!(rt.results(), [None]);
}

#[test]
fn c_g_cancels_the_listing_started_by_the_dialog() {
    let rt = RT::new();
    rt.set_delay(Duration::from_millis(1500));
    rt.open(Some(PlaceTab::Remote));
    rt.set_host("test");
    rt.connect();
    assert!(rt.busy());
    rt.t.f.ctrl("g");
    // 1 回目: 始めた操作だけ取り消す (開いたまま)
    assert!(rt.visible() && !rt.busy());
    assert!(rt.results().is_empty());
    assert_eq!(rt.t.f.echo(), CANCELLED_MSG);
    assert_eq!(rt.status(), CANCELLED_STATUS);
    // 取り消した操作の結果は捨てられる
    rt.set_delay(Duration::ZERO);
    std::thread::sleep(Duration::from_millis(50));
    rt.poll();
    assert!(rt.visible() && !rt.busy());
    assert_eq!(rt.status(), CANCELLED_STATUS);
    assert!(rt.rows().is_empty());
    // 2 回目: 閉じる
    rt.t.f.ctrl("g");
    assert!(!rt.visible());
    assert_eq!(rt.results(), [None]);
}

#[test]
fn escape_cancels_only_the_own_operation_and_the_cancel_button_closes_with_it() {
    let rt = RT::new();
    rt.set_delay(Duration::from_millis(1500));
    rt.open(Some(PlaceTab::Remote));
    rt.set_host("test");
    rt.connect();
    assert!(rt.busy());
    rt.t.f.key(&key(Key::Escape));
    assert!(rt.visible() && !rt.busy());
    assert_eq!(rt.status(), CANCELLED_STATUS);
    // 続けて別の操作を始められる
    rt.set_delay(Duration::ZERO);
    rt.connect();
    rt.settle();
    assert_eq!(rt.status(), "test: /home/user");
    // 「キャンセル」のボタン (窓の ×) は、動いている操作も取り消して閉じる
    rt.set_delay(Duration::from_millis(1500));
    rt.go();
    assert!(rt.busy());
    rt.ui().invoke_fd_close();
    assert!(!rt.visible() && !rt.busy());
    assert_eq!(rt.results(), [None]);
    assert_eq!(rt.t.f.echo(), CANCELLED_MSG);
}

#[test]
fn escape_does_not_cancel_an_operation_started_before_the_dialog() {
    let rt = RT::new();
    let foreign = rt.foreign(Duration::from_millis(800));
    rt.open(Some(PlaceTab::Local));
    rt.t.f.key(&key(Key::Escape));
    assert!(!rt.visible());
    assert!(rt.busy()); // 裏の操作は動いたまま
    rt.settle();
    assert_eq!(*foreign.borrow(), [true]);
    // リモートのタブで一覧を取ろうとしても、別の操作の実行中なら BUSY_MSG。閉じても取り消さない
    let foreign = rt.foreign(Duration::from_millis(800));
    rt.open(Some(PlaceTab::Remote));
    rt.set_host("test");
    rt.connect();
    assert_eq!(rt.status(), BUSY_MSG);
    rt.cancel();
    assert!(rt.busy());
    rt.settle();
    assert_eq!(*foreign.borrow(), [true]);
}

#[test]
fn remote_accept_with_foreign_op_stays_open_but_local_accept_does_not_care() {
    for mode_open in [true, false] {
        let rt = RT::new();
        rt.t.file("a.txt");
        let foreign = rt.foreign(Duration::from_millis(800));
        if mode_open {
            rt.open(Some(PlaceTab::Remote));
        } else {
            rt.save("x", Some(PlaceTab::Remote));
        }
        rt.set_host("test");
        rt.set_name("/home/user/a.txt");
        rt.accept();
        assert_eq!(rt.status(), BUSY_MSG);
        assert!(rt.visible() && rt.results().is_empty());
        assert!(rt.busy());
        // ローカルのタブの決定は、リモートの操作に左右されない
        rt.t.f.ui.invoke_fd_tab_clicked(0);
        rt.set_name("a.txt");
        if mode_open {
            rt.accept();
            assert!(!rt.visible());
            assert_eq!(rt.results(), [rt.t.local("a.txt")]);
            assert!(rt.busy()); // 裏の操作は取り消さない
        } else {
            rt.cancel();
        }
        rt.settle();
        assert_eq!(*foreign.borrow(), [true]);
    }
}

#[test]
fn remote_accept_cancels_own_listing_and_decides() {
    let rt = RT::new();
    rt.set_delay(Duration::from_millis(1500));
    rt.open(Some(PlaceTab::Remote));
    rt.set_host("test");
    rt.set_dir("/home/user");
    rt.connect();
    assert!(rt.busy());
    rt.set_name("a.txt");
    rt.accept(); // 自分の一覧の取得中に決定したら、その操作を取り消して閉じる
    assert!(!rt.visible() && !rt.busy());
    assert_eq!(rt.results(), [rt.remote("a.txt")]);
    rt.set_delay(Duration::ZERO);
}

#[test]
fn remote_save_accept_during_own_listing_starts_the_check() {
    let rt = RT::new();
    rt.rwrite("sub/x.txt", "x\n");
    rt.save("sub/new.txt", Some(PlaceTab::Remote));
    rt.set_host("test");
    rt.set_dir("/home/user");
    rt.set_delay(Duration::from_millis(400));
    rt.connect();
    assert!(rt.busy());
    rt.accept(); // 一覧はまだ取れていない: 自分の一覧を取り消してから、確認を始める
    assert!(rt.busy() && rt.visible());
    rt.set_delay(Duration::ZERO);
    rt.settle();
    assert!(!rt.visible());
    assert_eq!(rt.results(), [rt.remote("sub/new.txt")]);
}

#[test]
fn local_accept_cancels_own_remote_listing() {
    let rt = RT::new();
    rt.t.file("a.txt");
    rt.set_delay(Duration::from_millis(1500));
    rt.open(Some(PlaceTab::Remote));
    rt.set_host("test");
    rt.connect();
    assert!(rt.busy());
    rt.t.f.ui.invoke_fd_tab_clicked(0);
    rt.set_name("a.txt");
    rt.accept();
    assert!(!rt.visible() && !rt.busy());
    assert_eq!(rt.results(), [rt.t.local("a.txt")]);
    rt.set_delay(Duration::ZERO);
}

#[test]
fn password_prompt_appears_over_the_dialog_and_focus_returns() {
    let rt = RT::with(true, true);
    rt.rwrite("a.txt", "a\n");
    rt.open(Some(PlaceTab::Remote));
    rt.set_host("test");
    rt.connect();
    rt.wait("パスワードの入力", || rt.ui().get_secret_visible());
    assert!(rt.visible()); // ダイアログの上に重なる
    assert_eq!(rt.ui().get_secret_title(), "パスワード");
    let pw = rt.env.password().to_string();
    rt.t.f.type_str(&pw);
    assert_eq!(rt.t.f.text(), "");
    rt.t.f.key("\n");
    rt.settle();
    assert!(!rt.ui().get_secret_visible() && rt.visible());
    assert_eq!(rt.status(), "test: /home/user");
    // フォーカスはダイアログに戻っている (文字は本文に入らない)
    rt.t.f.type_str("zz");
    assert_eq!(rt.ui().get_fd_name(), "zz");
    assert_eq!(rt.t.f.text(), "");
    rt.cancel();
}

#[test]
fn password_prompt_cancelled_keeps_the_dialog_open() {
    let rt = RT::with(true, true);
    rt.open(Some(PlaceTab::Remote));
    rt.set_host("test");
    rt.connect();
    rt.wait("パスワードの入力", || rt.ui().get_secret_visible());
    rt.t.f.key(&key(Key::Escape));
    rt.settle();
    assert!(rt.visible() && !rt.ui().get_secret_visible());
    assert_eq!(rt.status(), "認証を取り消しました");
    rt.t.f.type_str("q");
    assert_eq!(rt.ui().get_fd_name(), "q");
    rt.cancel();
}

#[test]
fn unknown_host_key_prompt_appears_over_the_dialog() {
    let rt = RT::with(false, false);
    rt.rwrite("a.txt", "a\n");
    rt.open(Some(PlaceTab::Remote));
    rt.set_host("test");
    rt.connect();
    rt.wait("ホスト鍵の確認", || rt.ui().get_dlg_visible());
    assert!(rt.visible());
    assert!(
        rt.ui().get_dlg_message().starts_with("未知のホストです"),
        "{}",
        rt.ui().get_dlg_message()
    );
    rt.t.f.key("\n"); // 接続して記録
    rt.settle();
    assert_eq!(rt.status(), "test: /home/user");
    assert_eq!(rt.rows(), ["..", "a.txt"]);
    rt.t.f.type_str("k");
    assert_eq!(rt.ui().get_fd_name(), "k");
    rt.cancel();
}

#[test]
fn remote_last_is_saved_on_close_and_restored() {
    let rt = RT::new();
    rt.rwrite("a.txt", "a\n");
    rt.t.f.app.borrow_mut().restore_session();
    rt.open(None);
    rt.t.f.ui.invoke_fd_tab_clicked(1);
    rt.connected("test");
    rt.cancel(); // 取り消しでも覚える
    let s = rt.t.f.app.borrow().storage.load_session().unwrap();
    let l = s.remote_last.unwrap();
    assert_eq!(
        (l.host.as_deref(), l.dir.as_deref(), l.tab),
        (Some("test"), Some("/home/user"), PlaceTab::Remote)
    );
    assert_eq!(l.local_dir.as_deref(), rt.t.work.to_str());
    // 同じタブと場所で開く
    rt.open(None);
    assert_eq!(rt.tab(), 1);
    assert_eq!(rt.ui().get_fd_host(), "test");
    assert_eq!(rt.dir(), "/home/user");
    rt.settle();
    assert_eq!(rt.rows(), ["..", "a.txt"]);
    rt.cancel();
}

#[test]
fn save_as_initial_state_for_a_named_remote_tab() {
    let rt = RT::new();
    rt.rwrite("sub/a.txt", "a\n");
    // 最後の状態は別の場所
    rt.remember(PlaceTab::Local, Some("other"), Some("/x"));
    let loc = RemoteLocation::new(
        Some("user".into()),
        "127.0.0.1",
        Some(rt.env.port()),
        "/home/user/sub/a.txt",
    )
    .unwrap();
    rt.t.f.run(|a| a.open_remote(loc, None));
    rt.settle();
    rt.t.f.ctrl("x");
    rt.t.f.ctrl("w");
    assert!(rt.visible());
    assert_eq!(rt.tab(), 1); // リモートのタブで、そのファイルの親から
    assert_eq!(rt.ui().get_fd_host(), rt.spec());
    assert_eq!(rt.dir(), "/home/user/sub");
    assert_eq!(rt.t.name(), "a.txt"); // リモートのタブなので .txt を外さない
    rt.settle(); // 表示したので、その場所の一覧を取る
    assert_eq!(rt.rows(), ["..", "a.txt"]);
    assert_eq!(rt.status(), "127.0.0.1: /home/user/sub");
    rt.cancel();
}

#[test]
fn save_as_to_the_remote_location_of_another_tab_is_refused() {
    let rt = RT::new();
    rt.rwrite("a.txt", "x\n");
    let loc = rt.loc("a.txt");
    rt.t.f.run(|a| a.open_remote(loc, None));
    rt.settle();
    rt.t.f.ctrl("x");
    rt.t.f.ctrl("b"); // 2 つ目 (無名) のタブに
    rt.t.f.app.borrow_mut().new_tab();
    rt.t.f.type_str("mine");
    rt.remember(PlaceTab::Remote, Some("test"), Some("/home/user"));
    rt.t.f.ctrl("x");
    rt.t.f.ctrl("w");
    rt.settle();
    rt.set_name("a.txt");
    rt.accept(); // 一覧にある: 上書きの確認
    rt.t.f.key("\n");
    assert!(!rt.visible());
    rt.settle();
    assert!(rt.ui().get_dlg_visible());
    assert_eq!(
        rt.ui().get_dlg_message(),
        "既に別のタブで開いています: test:/home/user/a.txt"
    );
    assert_eq!(fs::read_to_string(rt.rfile("a.txt")).unwrap(), "x\n");
}

#[test]
fn remote_tab_without_a_link_is_unavailable_but_local_works() {
    let t = t();
    t.file("a.txt");
    t.open(); // `FileReq` に link が無い
    t.f.ui.invoke_fd_tab_clicked(1);
    t.f.ui.set_fd_host("test".into());
    t.f.ui.invoke_fd_connect();
    assert_eq!(t.status(), "リモートの操作はできません");
    t.f.ui.invoke_fd_tab_clicked(0);
    t.enter("a.txt");
    assert_eq!(t.results(), [t.local("a.txt")]);
}

#[test]
fn double_click_on_a_local_row_enters_directory_and_opens_file() {
    let rt = RT::new();
    rt.t.file("sub/inner.txt");
    rt.t.file("top.txt");
    rt.open(Some(PlaceTab::Local));
    // ローカルの一覧のディレクトリの区切りは、Windows では `\`
    let sub = if cfg!(windows) { "sub\\" } else { "sub/" };
    assert_eq!(rt.rows(), ["..", sub, "top.txt"]);
    rt.double_click(1);
    assert_eq!(rt.dir(), rt.t.work.join("sub").to_string_lossy());
    assert_eq!(rt.rows(), ["..", "inner.txt"]);
    rt.double_click(0);
    assert_eq!(rt.rows(), ["..", sub, "top.txt"]);
    rt.double_click(2);
    assert!(!rt.visible());
    assert_eq!(rt.results(), [rt.t.local("top.txt")]);
}

#[test]
fn double_click_on_a_remote_row_enters_directory_and_opens_file() {
    let rt = RT::new();
    rt.rwrite("sub/inner.txt", "i\n");
    rt.rwrite("top.txt", "t\n");
    rt.open(Some(PlaceTab::Remote));
    rt.set_host("test");
    rt.connect();
    rt.settle();
    assert_eq!(rt.rows(), ["..", "sub/", "top.txt"]);
    rt.double_click(1);
    rt.settle();
    assert_eq!(rt.dir(), "/home/user/sub");
    assert_eq!(rt.rows(), ["..", "inner.txt"]);
    rt.double_click(0);
    rt.settle();
    assert_eq!(rt.rows(), ["..", "sub/", "top.txt"]);
    rt.double_click(2);
    assert!(!rt.visible());
    assert_eq!(rt.results(), [rt.remote("top.txt")]);
}

#[test]
fn local_rows_mark_directories_for_icons() {
    let rt = RT::new();
    rt.t.file("sub/inner.txt");
    rt.t.file("top.txt");
    rt.open(Some(PlaceTab::Local));
    // .. とフォルダーは true、ファイルは false
    assert_eq!(rt.rows().len(), 3);
    assert_eq!(rt.is_dirs(), [true, true, false]);
}

#[test]
fn remote_rows_mark_directories_for_icons() {
    let rt = RT::new();
    rt.rwrite("sub/inner.txt", "i\n");
    rt.rwrite("top.txt", "t\n");
    rt.open(Some(PlaceTab::Remote));
    rt.set_host("test");
    rt.connect();
    rt.settle();
    assert_eq!(rt.rows(), ["..", "sub/", "top.txt"]);
    assert_eq!(rt.is_dirs(), [true, true, false]);
}
