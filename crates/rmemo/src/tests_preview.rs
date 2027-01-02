//! Markdown 以外のファイルを、関連付けられたアプリで開くプレビュー (M-p、#40) の結合テスト。
//!
//! 本物のアプリと関連付けは使わない (`Services::association` と `open_associated` を、記録する関数に
//! 差し替える)。Markdown は tests_menu.rs、リモートのファイルは tests_remote.rs。

use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use memo_core::location::DocPath;
use memo_core::osdep::{Association, Os};
use memo_core::preview::associated_file;

use crate::fileops::{SAVE_CHANGED_MSG, redirected_message};
use crate::tests::{Fixture, setup};

const NO_ASSOCIATION: &str = "関連付けられたアプリがありません";
const TEMP_SHOWN: &str = "一時ファイルを表示します";
const ASK: &str = "保存していない変更があります";

// 確認のボタンの番号
const SAVE: usize = 0;
const TEMP: usize = 1;
const CANCEL: usize = 2;

fn tmp() -> tempfile::TempDir {
    tempfile::tempdir().unwrap()
}

/// `dir` にファイルを作って開く。
fn open(f: &Fixture, dir: &Path, name: &str, body: impl AsRef<[u8]>) -> PathBuf {
    let p = dir.join(name);
    fs::write(&p, body).unwrap();
    f.run(|a| a.open_path(&p)).unwrap();
    p
}

/// 本文の末尾に足す (未保存の変更にする)。
fn append(f: &Fixture, text: &str) {
    f.run(|a| {
        let n = a.ed().len();
        a.tab_mut().ed.replace_range(n, n, text);
    });
}

fn launched(f: &Fixture) -> Vec<PathBuf> {
    f.launched.borrow().clone()
}

/// `p` の一時ファイルの場所 (プレビューのディレクトリができた後)。
fn temp_of(f: &Fixture, p: &Path) -> PathBuf {
    let dir = f.app.borrow().preview_dir.clone().unwrap();
    associated_file(&dir, &DocPath::Local(p.to_path_buf()))
}

fn modified(f: &Fixture) -> bool {
    f.app.borrow().ed().modified()
}

// ---- 変更なし ----

#[test]
fn unmodified_file_is_opened_in_place() {
    let d = tmp();
    let f = setup();
    for name in ["a.html", "b.eml", "c.ics", "d.csv", "e.tsv", "f.txt"] {
        let p = open(&f, d.path(), name, "x\n");
        f.alt("p");
        assert_eq!(launched(&f).last(), Some(&p));
        assert_eq!(f.probed.borrow().last(), Some(&p));
        assert_eq!(f.echo(), format!("プレビューを開きました: {name}"));
    }
    assert_eq!(launched(&f).len(), 6);
    // 分からないときも開く
    f.assoc.set(Association::Unknown);
    f.alt("p");
    assert_eq!(launched(&f).len(), 7);
    // 確認も一時ファイルも無く、ブラウザも使わない
    assert_eq!(f.dialogs.choose_count(), 0);
    assert!(f.app.borrow().preview_dir.is_none());
    assert!(f.opened.borrow().is_empty());
}

#[test]
fn missing_file_is_not_opened() {
    let d = tmp();
    let f = setup();
    let p = open(&f, d.path(), "a.csv", "x\n");
    fs::remove_file(&p).unwrap();
    f.alt("p");
    let head = format!("開けません: {}: ", p.display());
    assert!(f.echo().starts_with(&head), "{}", f.echo());
    assert!(!f.echo().contains("os error"), "{}", f.echo());
    assert!(launched(&f).is_empty());
}

#[test]
fn launch_failure_is_reported() {
    let d = tmp();
    let f = setup();
    f.app.borrow_mut().open_associated = Rc::new(|_| Err(std::io::Error::other("no app")));
    open(&f, d.path(), "a.csv", "x\n");
    f.cmd("preview-markdown");
    assert_eq!(f.echo(), "アプリを起動できません: no app");
    // 保存した後と、一時ファイルでも同じ
    for answer in [TEMP, SAVE] {
        append(&f, "y\n");
        f.dialogs.answer_choose(&[answer]);
        f.cmd("preview-markdown");
        assert_eq!(f.echo(), "アプリを起動できません: no app");
    }
    assert!(!modified(&f));
}

// ---- 開かないもの ----

// 開けないと分かっているときは、未保存の変更があっても確認を出さない
#[test]
fn no_app_and_own_app() {
    let d = tmp();
    let f = setup();
    open(&f, d.path(), "a.csv", "x\n");
    for dirty in [false, true] {
        if dirty {
            append(&f, "y\n");
        }
        f.assoc.set(Association::None);
        f.run(|a| a.set_echo(""));
        f.cmd("preview-markdown");
        assert_eq!(f.app.borrow().echo, NO_ASSOCIATION);
        f.assoc.set(Association::Own);
        f.run(|a| a.set_echo("前の表示"));
        f.cmd("preview-markdown");
        assert_eq!(f.app.borrow().echo, "前の表示");
    }
    assert!(launched(&f).is_empty());
    assert_eq!(f.dialogs.choose_count(), 0);
    assert!(f.app.borrow().preview_dir.is_none());
}

#[test]
fn blocked_and_extensionless_files() {
    let d = tmp();
    let f = setup();
    // 一覧に無くても、PATHEXT の拡張子は開かない
    f.run(|a| {
        a.os = Os::Windows;
        a.env = a.env.clone().with("PATHEXT", ".EXE;.XYZ");
    });
    for (name, echo) in [
        ("a.BAT", "この種類のファイルは開けません: .bat"),
        ("a.html.js", "この種類のファイルは開けません: .js"),
        ("a.Xyz", "この種類のファイルは開けません: .xyz"),
        ("README", NO_ASSOCIATION),
        (".bashrc", NO_ASSOCIATION),
    ] {
        open(&f, d.path(), name, "x\n");
        append(&f, "y\n");
        f.alt("p");
        assert_eq!(f.echo(), echo, "{name}");
    }
    // 無題
    f.run(|a| a.new_tab());
    f.type_str("x");
    f.alt("p");
    assert_eq!(f.echo(), NO_ASSOCIATION);
    assert!(f.probed.borrow().is_empty() && launched(&f).is_empty());
    assert_eq!(f.dialogs.choose_count(), 0);
}

#[cfg(unix)]
#[test]
fn executable_file_is_blocked() {
    use std::os::unix::fs::PermissionsExt;
    let d = tmp();
    let f = setup();
    let p = open(&f, d.path(), "a.csv", "x\n");
    fs::set_permissions(&p, fs::Permissions::from_mode(0o755)).unwrap();
    f.alt("p");
    assert_eq!(f.echo(), "実行の権限が付いているファイルは開けません");
    assert!(launched(&f).is_empty());
}

// ---- 未保存の変更 ----

#[test]
fn unsaved_save_and_show() {
    let d = tmp();
    let f = setup();
    let p = open(&f, d.path(), "a.csv", "x\n");
    append(&f, "y\n");
    f.dialogs.answer_choose(&[SAVE]);
    f.alt("p");
    {
        let c = f.dialogs.chooses.borrow();
        assert_eq!(c.len(), 1);
        assert_eq!((c[0].0.as_str(), &c[0].1), (ASK, &p.display().to_string()));
        assert_eq!(c[0].2, ["保存して表示", "一時ファイルを表示", "キャンセル"]);
    }
    assert_eq!(fs::read(&p).unwrap(), b"x\ny\n");
    assert!(!modified(&f));
    assert_eq!(launched(&f), std::slice::from_ref(&p));
    // 保存の結果の表示を残す
    assert_eq!(f.echo(), format!("保存しました: {}", p.display()));
    assert!(f.app.borrow().preview_dir.is_none());
}

#[test]
fn save_notice_of_replaced_chars_is_kept() {
    let d = tmp();
    let f = setup();
    let p = open(&f, d.path(), "a.csv", b"\x93\xfa\x96\x7b\n"); // Shift_JIS の「日本」
    append(&f, "😀\n");
    f.dialogs.answer_choose(&[SAVE]);
    f.alt("p");
    assert_eq!(launched(&f), [p]);
    assert!(
        f.echo().starts_with("Shift_JIS で表せない文字 1 個を"),
        "{}",
        f.echo()
    );
}

#[test]
fn unsaved_show_temp_file() {
    let d = tmp();
    let f = setup();
    let p = open(&f, d.path(), "a.csv", "x\n");
    append(&f, "y\n");
    f.dialogs.answer_choose(&[TEMP, TEMP]);
    f.alt("p");
    let t = temp_of(&f, &p);
    assert_eq!(launched(&f), std::slice::from_ref(&t));
    assert_eq!(fs::read(&t).unwrap(), b"x\ny\n");
    assert_eq!(f.echo(), TEMP_SHOWN);
    assert!(modified(&f));
    assert_eq!(fs::read(&p).unwrap(), b"x\n");
    // もう一度: 同じ一時ファイルを、いまの本文で書き直す
    append(&f, "z\n");
    f.alt("p");
    assert_eq!(launched(&f), [t.clone(), t.clone()]);
    assert_eq!(fs::read(&t).unwrap(), b"x\ny\nz\n");
    assert_eq!(f.echo(), TEMP_SHOWN);
    // 終了で消す
    let dir = t.parent().unwrap().to_path_buf();
    f.dialogs.answer_choose(&[1]); // 保存しない
    f.cmd("quit");
    assert!(!dir.exists());
}

#[test]
fn unsaved_cancel_does_nothing() {
    let d = tmp();
    let f = setup();
    let p = open(&f, d.path(), "a.csv", "x\n");
    append(&f, "y\n");
    f.dialogs.answer_choose(&[CANCEL]);
    f.alt("p");
    assert!(launched(&f).is_empty() && modified(&f));
    assert_eq!(f.echo(), "");
    assert_eq!(fs::read(&p).unwrap(), b"x\n");
    assert!(f.app.borrow().preview_dir.is_none());
}

// 外部での変更の確認は今までどおり出る。やめたら開かない
#[test]
fn save_conflict_cancel_and_overwrite() {
    let d = tmp();
    let f = setup();
    let p = open(&f, d.path(), "a.csv", "x\n");
    append(&f, "y\n");
    fs::write(&p, "changed outside\n").unwrap();
    f.dialogs.answer_choose(&[SAVE, 1]);
    f.alt("p");
    assert_eq!(f.dialogs.choose_messages(), [ASK, SAVE_CHANGED_MSG]);
    assert!(launched(&f).is_empty() && modified(&f));
    assert_eq!(fs::read(&p).unwrap(), b"changed outside\n");
    f.dialogs.answer_choose(&[SAVE, 0]);
    f.alt("p");
    assert_eq!(launched(&f), std::slice::from_ref(&p));
    assert_eq!(fs::read(&p).unwrap(), b"x\ny\n");
}

#[test]
fn save_failure_does_not_open() {
    let d = tmp();
    let f = setup();
    let dir = d.path().join("sub");
    fs::create_dir(&dir).unwrap();
    let p = open(&f, &dir, "a.csv", "x\n");
    append(&f, "y\n");
    // 保存先をディレクトリにして、書けないようにする (外部の変更の確認は上書きにする)
    fs::remove_file(&p).unwrap();
    fs::create_dir(&p).unwrap();
    fs::write(p.join("x"), "x").unwrap();
    f.dialogs.answer_choose(&[SAVE, 0]);
    f.alt("p");
    let errors = f.dialogs.error_list();
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(errors[0].starts_with("保存できません: "), "{errors:?}");
    assert!(launched(&f).is_empty() && modified(&f));
}

// ファイルが消えていたら、保存は無名タブに移すだけで、開かない。一時ファイルなら表示できる
#[test]
fn unsaved_and_file_vanished() {
    let d = tmp();
    let f = setup();
    let p = open(&f, d.path(), "a.csv", "x\n");
    append(&f, "y\n");
    fs::remove_file(&p).unwrap();
    f.dialogs.answer_choose(&[TEMP]);
    f.alt("p");
    assert_eq!(launched(&f), [temp_of(&f, &p)]);
    f.dialogs.answer_choose(&[SAVE]);
    f.alt("p");
    assert_eq!(f.echo(), "ファイルが削除されました");
    assert_eq!(launched(&f).len(), 1);
    assert!(f.app.borrow().ed().path.is_none());
    assert!(!p.exists());
}

// 答えを待つ間にタブが閉じられた、または無名タブに移ったら、保存も表示もしない
#[test]
fn tab_gone_while_asking() {
    for answer in [SAVE, TEMP] {
        for close in [true, false] {
            let d = tmp();
            let f = setup();
            let p = open(&f, d.path(), "a.csv", "x\n");
            append(&f, "y\n");
            f.dialogs.answer_choose(&[answer]);
            // `App` を借りている間の答えは積まれ、次の `run` の終わりに届く
            f.app.borrow_mut().cmd_preview();
            assert_eq!(f.dialogs.choose_count(), 1);
            f.run(|a| {
                if close {
                    a.close_tab(0)
                } else {
                    a.vanished(0, false)
                }
            });
            assert!(launched(&f).is_empty(), "{answer} {close}");
            assert_eq!(fs::read(&p).unwrap(), b"x\n");
            assert!(f.dialogs.save_names.borrow().is_empty());
            assert!(f.app.borrow().preview_dir.is_none());
        }
    }
}

// ---- 一時ファイル ----

#[test]
fn temp_file_keeps_encoding_newline_and_bom() {
    let d = tmp();
    let f = setup();
    for (name, body, added, want) in [
        (
            "sjis.csv",
            &b"\x93\xfa\x96\x7b\r\n"[..],
            "本\n",
            &b"\x93\xfa\x96\x7b\r\n\x96\x7b\r\n"[..],
        ),
        (
            "bom.csv",
            b"\xef\xbb\xbfa\r\n",
            "b\n",
            b"\xef\xbb\xbfa\r\nb\r\n",
        ),
        ("lf.csv", b"a\n", "b\n", b"a\nb\n"),
    ] {
        open(&f, d.path(), name, body);
        append(&f, added);
        f.dialogs.answer_choose(&[TEMP]);
        f.alt("p");
        let t = launched(&f).last().unwrap().clone();
        assert_eq!(fs::read(t).unwrap(), want, "{name}");
    }
}

#[test]
fn temp_file_reports_replaced_chars() {
    let d = tmp();
    let f = setup();
    // Shift_JIS の「あ」
    let p = open(&f, d.path(), "a.csv", b"\x82\xa0\n");
    append(&f, "😀\n");
    f.dialogs.answer_choose(&[TEMP]);
    f.alt("p");
    assert_eq!(
        f.echo(),
        "一時ファイルを表示します (Shift_JIS で表せない文字 1 個を ＿ に置き換えました)"
    );
    assert_eq!(launched(&f), [temp_of(&f, &p)]);
}

// 掴まれていて消せないファイルがあっても、ほかの一時ファイルは消す
#[cfg(windows)]
#[test]
fn cleanup_continues_past_locked_file() {
    use std::os::windows::fs::OpenOptionsExt;
    let d = tmp();
    let f = setup();
    let mut temps = Vec::new();
    for name in ["a.csv", "b.csv", "c.csv"] {
        let p = open(&f, d.path(), name, "x\n");
        append(&f, "y\n");
        f.dialogs.answer_choose(&[TEMP]);
        f.alt("p");
        temps.push(temp_of(&f, &p));
    }
    // 共有を許さずに開く
    let lock = fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(&temps[0])
        .unwrap();
    let dir = f.app.borrow().preview_dir.clone().unwrap();
    f.run(|a| a.cleanup_preview());
    assert!(dir.is_dir());
    assert!(!temps[1].exists() && !temps[2].exists());
    drop(lock);
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn same_name_in_other_folders_does_not_collide() {
    let d = tmp();
    let f = setup();
    for sub in ["one", "two"] {
        let dir = d.path().join(sub);
        fs::create_dir(&dir).unwrap();
        open(&f, &dir, "a.csv", sub);
        append(&f, "!");
        f.dialogs.answer_choose(&[TEMP]);
        f.alt("p");
    }
    let l = launched(&f);
    assert_ne!(l[0], l[1]);
    assert_eq!(fs::read(&l[0]).unwrap(), b"one!");
    assert_eq!(fs::read(&l[1]).unwrap(), b"two!");
}

#[test]
fn temp_file_write_failure() {
    let d = tmp();
    let f = setup();
    let p = open(&f, d.path(), "a.csv", "x\n");
    append(&f, "y\n");
    // 一時ファイルの場所にディレクトリがあると書けない
    let dir = d.path().join("preview");
    f.run(|a| a.preview_dir = Some(dir.clone()));
    fs::create_dir_all(temp_of(&f, &p)).unwrap();
    f.dialogs.answer_choose(&[TEMP]);
    f.alt("p");
    assert!(
        f.echo().starts_with("プレビューを作成できません: "),
        "{}",
        f.echo()
    );
    assert!(launched(&f).is_empty());
}

// ---- パッケージ (MSIX) 版 ----

// 振り替えられたファイルは、ほかのアプリから見える実在のパスを渡す。保存の知らせは残す
#[test]
fn redirected_file_is_opened_by_real_path() {
    const FAMILY: &str = "cbtks.xmemo_0123456789abc";
    let d = tmp();
    let real = d
        .path()
        .join("Packages")
        .join(FAMILY)
        .join("LocalCache")
        .join("Roaming");
    fs::create_dir_all(&real).unwrap();
    let link = d.path().join("Roaming");
    crate::tests_files::link_dir(&real, &link);
    let f = setup();
    f.run(|a| {
        a.os = Os::Windows;
        a.env = a
            .env
            .clone()
            .with("LOCALAPPDATA", d.path().to_str().unwrap())
            .with_package_family(FAMILY);
    });
    let p = open(&f, &link, "a.csv", "x\n");
    f.alt("p");
    append(&f, "y\n");
    f.dialogs.answer_choose(&[SAVE]);
    f.alt("p");
    assert_eq!(f.echo(), redirected_message(&p, 0, false));
    let l = launched(&f);
    assert_eq!(l.len(), 2);
    for got in l {
        assert_ne!(got, p);
        assert!(!got.to_string_lossy().starts_with(r"\\?\"), "{got:?}");
        assert_eq!(
            fs::canonicalize(got).unwrap(),
            fs::canonicalize(real.join("a.csv")).unwrap()
        );
    }
}
