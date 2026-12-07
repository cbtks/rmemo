//! ファイルのダイアログ (`filedialog.rs`、`ui/filedialog.slint`) の結合テスト。
//! 元の版の `tests/test_tk_filedialog.py` の、ローカルのタブに関わる部分の移植 (規則そのものの表は
//! memo-core の `filedialog` と `localfs` のテスト)。画面なしで、本物の `SlintDialogs` にキーと callback を送る。
//! データの場所とホームは一時ディレクトリで、実際の `~/.rmemo` と `~` には触れない。
//!
//! 画面なしでは確かめられないもの (一覧のクリックで得るフォーカスと Return、ドロップダウン、
//! 実際の見た目) は、手で確かめる。

use std::cell::RefCell;
use std::fs;
use std::path::PathBuf;
use std::rc::Rc;

use memo_core::filedialog::OVERWRITE_BUTTONS;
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
        let app = self.f.app.clone();
        // `find_file` と同じく、閉じたときに App が最後の場所を覚える
        Box::new(move |p, l| {
            app.borrow_mut().file_dialog_closed(l.clone());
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
            .map(|s| s.to_string())
            .collect()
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
fn ctrl_tab_switches_tabs_and_remote_is_a_placeholder() {
    let t = t();
    t.open();
    t.f.type_str("a");
    assert_eq!(t.f.ui.get_fd_tab(), 0);
    t.f.with_mod(Key::Control, &key(Key::Tab));
    assert_eq!(t.f.ui.get_fd_tab(), 1);
    assert!(!t.f.ui.get_fd_type_visible()); // 種類はローカルのタブだけ
    assert_eq!(t.name(), "a"); // ファイル名は共通
    assert!(t.status().contains("リモート"));
    // リモートのタブでは決まらない (S13b まで)
    t.f.key("\n");
    assert!(t.visible());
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
