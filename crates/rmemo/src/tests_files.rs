//! ファイル操作、セッション、自動保存、二重起動の防止の結合テスト。
//!
//! 元の版 (Python) の `tests/test_files.py` を移したもの。ダイアログは `FakeDialogs` (用意した答えを
//! 順に返し、出した確認を記録する) に差し替え、データの場所は一時ディレクトリにする (`RMEMO_DIR` に当たる)。
//! 実際の `~/.xmemo` には触らない。

use std::cell::Cell;
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, SystemTime};

use memo_core::location::OpenTarget;
use memo_core::osdep::{self, Os};
use memo_core::placement::{Display, WindowPosition};
use memo_core::storage::{HtmlMode, Session, Storage, TabEntry};
use memo_core::textio::Newline;
use slint::platform::{Key, WindowEvent};
use slint::{ComponentHandle, LogicalSize};

use crate::app::App;
use crate::dialogs::{Choice, Dialogs, SlintDialogs};
use crate::fileops::redirected_message;
use crate::placement::EndState;
use crate::tests::{Fixture, setup, setup_in, setup_with};

impl Fixture {
    /// `App` に操作をして、積まれた続きの処理 (ダイアログの答えなど) まで実行する。
    pub(crate) fn run<R>(&self, op: impl FnOnce(&mut App) -> R) -> R {
        let r = op(&mut self.app.borrow_mut());
        let link = self.app.borrow().link.clone();
        link.pump();
        r
    }

    fn n_tabs(&self) -> usize {
        self.app.borrow().tab_count()
    }

    fn texts(&self) -> Vec<String> {
        self.app
            .borrow()
            .tabs
            .iter()
            .map(|t| t.ed.text().to_string())
            .collect()
    }

    fn cur_path(&self) -> Option<PathBuf> {
        match self.app.borrow().ed().path.clone() {
            Some(memo_core::location::DocPath::Local(p)) => Some(p),
            Some(other) => panic!("ローカルのはず: {other}"),
            None => None,
        }
    }

    fn cur_untitled(&self) -> Option<PathBuf> {
        self.app.borrow().ed().untitled_path.clone()
    }

    fn modified(&self) -> bool {
        self.app.borrow().ed().modified()
    }

    fn cur_id(&self) -> u64 {
        self.app.borrow().tabs[self.app.borrow().current_index()].id
    }

    fn alive(&self, id: u64) -> bool {
        self.app.borrow().index_of(id).is_some()
    }

    /// 現在のタブの本文を置き換える (編集と同じ。履歴に残る)。
    fn set_text(&self, text: &str) {
        self.run(|a| {
            let n = a.ed().len();
            a.tab_mut().ed.replace_range(0, n, text);
            a.refresh(false);
        });
    }

    /// 現在のタブの保存待ちを待たずに書く (元の `flush_autosave`)。
    fn flush(&self) {
        self.run(|a| {
            let i = a.current_index();
            let plan = a.tabs[i].ed.flush_autosave();
            a.run_autosave_plan(i, plan);
            a.refresh(false);
        });
    }

    fn open(&self, p: &Path) -> Option<u64> {
        self.run(|a| a.open_path(p))
    }

    fn restore(&self) -> Vec<String> {
        self.run(|a| a.restore_session())
    }

    pub(crate) fn cmd(&self, name: &str) {
        self.run(|a| a.run_command(name));
    }

    fn session(&self) -> Session {
        Storage::at(&self.data, Os::current())
            .load_session()
            .unwrap()
    }

    fn session_tabs(&self) -> Vec<TabEntry> {
        self.session().tabs
    }

    fn set_cursor(&self, pos: usize) {
        self.run(|a| a.tab_mut().ed.set_cursor(pos));
    }

    fn quit_state(&self) -> (bool, bool) {
        let a = self.app.borrow();
        (a.quit_confirmed, a.quitting)
    }

    fn close_button(&self) {
        self.dispatch(WindowEvent::CloseRequested);
        let link = self.app.borrow().link.clone();
        link.pump();
    }
}

fn p(dir: &Path, name: &str) -> PathBuf {
    dir.join(name)
}

fn tmp() -> tempfile::TempDir {
    tempfile::tempdir().unwrap()
}

/// 外でファイルを書き換えたことにする。mtime は確実に 1 秒進める。
fn bump(path: &Path, text: &str) {
    fs::write(path, text).unwrap();
    let t = fs::metadata(path).unwrap().modified().unwrap() + Duration::from_secs(1);
    fs::OpenOptions::new()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(t)
        .unwrap();
}

/// 名前のあるファイルを開く。
fn opened(f: &Fixture, dir: &Path, text: &str, name: &str) -> (u64, PathBuf) {
    let path = p(dir, name);
    fs::write(&path, text).unwrap();
    (f.open(&path).unwrap(), path)
}

fn named_modified(f: &Fixture, dir: &Path) -> (u64, PathBuf) {
    let (id, path) = opened(f, dir, "orig", "m.txt");
    f.set_text("changed");
    assert!(f.modified());
    (id, path)
}

fn untitled_with_text(f: &Fixture) -> (u64, PathBuf) {
    f.set_text("memo text");
    f.flush();
    (f.cur_id(), f.cur_untitled().unwrap())
}

fn write_session(data: &Path, json: &str) {
    fs::create_dir_all(data).unwrap();
    fs::write(data.join("session.json"), json).unwrap();
}

/// JSON の文字列の中に入れるパス。
fn js(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "\\\\")
}

fn restored(data: &Path, json: &str) -> Fixture {
    write_session(data, json);
    let f = setup_in(data);
    f.restore();
    f
}

fn set_mtime(path: &Path, secs: u64) {
    fs::OpenOptions::new()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(secs))
        .unwrap();
}

// ---- 開く・保存 ----

#[test]
fn open_save_roundtrip_crlf_bom() {
    let d = tmp();
    let path = p(d.path(), "a.txt");
    fs::write(&path, b"\xef\xbb\xbfhello\r\nworld\r\n").unwrap();
    let f = setup();
    f.dialogs.answer_open(Some(&path));
    f.cmd("find-file");
    assert_eq!(f.cur_path().as_deref(), Some(path.as_path()));
    assert_eq!(f.texts(), ["hello\nworld\n"]);
    assert_eq!(f.n_tabs(), 1); // 空の無名タブを置き換えた
    f.set_text("hello\nthere\n");
    f.cmd("save");
    assert_eq!(fs::read(&path).unwrap(), b"\xef\xbb\xbfhello\r\nthere\r\n");
    assert!(!f.modified());
    assert_eq!(f.echo(), format!("保存しました: {}", path.display()));
    assert_eq!(f.ui.get_newline_text(), "CRLF");
    let q = p(d.path(), "b.txt");
    f.dialogs.answer_save(Some(&q));
    f.cmd("write-file");
    assert_eq!(*f.dialogs.save_names.borrow(), ["a.txt"]);
    // 名前のあるタブの「名前を付けて保存」は、そのファイルのある場所から始める
    assert_eq!(f.dialogs.save_dirs.borrow()[0].as_deref(), Some(d.path()));
    assert_eq!(
        *f.dialogs.save_tabs.borrow(),
        vec![Some(memo_core::storage::PlaceTab::Local)]
    );
    assert_eq!(fs::read(&q).unwrap(), b"\xef\xbb\xbfhello\r\nthere\r\n");
    assert_eq!(f.cur_path().as_deref(), Some(q.as_path()));
}

#[test]
fn open_already_open_switches() {
    let d = tmp();
    let f = setup();
    let (t1, path) = opened(&f, d.path(), "x", "a.txt");
    f.run(|a| a.new_tab());
    assert_ne!(f.cur_id(), t1);
    let n = f.n_tabs();
    let again = d.path().join(".").join("a.txt");
    assert_eq!(f.open(&again), Some(t1));
    assert_eq!(f.cur_id(), t1);
    assert_eq!(f.n_tabs(), n);
    assert_eq!(f.cur_path().as_deref(), Some(path.as_path()));
}

#[test]
fn reuse_empty_untitled() {
    let d = tmp();
    let path = p(d.path(), "a.txt");
    fs::write(&path, "x").unwrap();
    let f = setup();
    let blank = f.cur_id();
    let t = f.open(&path).unwrap();
    assert_eq!(f.n_tabs(), 1);
    assert_ne!(t, blank);
    assert!(!f.alive(blank));
    // 内容のある無名タブは再利用しない
    let f2 = setup();
    f2.set_text("memo");
    f2.open(&path);
    assert_eq!(f2.n_tabs(), 2);
    // 空の無名タブが 2 番目でも、その位置のまま置き換える
    let f3 = setup();
    f3.set_text("first");
    f3.run(|a| a.new_tab());
    f3.open(&path);
    assert_eq!(f3.texts(), ["first", "x"]);
}

#[test]
fn invalid_encoding_error() {
    let d = tmp();
    let path = p(d.path(), "bad.txt");
    fs::write(&path, b"\xff\xfe\x00bad").unwrap();
    let f = setup();
    assert_eq!(f.open(&path), None);
    assert_eq!(
        f.dialogs.error_list(),
        [format!(
            "UTF-8 としても Shift_JIS (CP932) としても読めないため開けません: {}",
            path.display()
        )]
    );
    assert_eq!(f.n_tabs(), 1);
    let none = p(d.path(), "none.txt");
    assert_eq!(f.open(&none), None);
    let errs = f.dialogs.error_list();
    assert_eq!(errs.len(), 2);
    assert_eq!(
        errs[1],
        format!(
            "開けません: {}: {}",
            none.display(),
            // OS のエラー文 (Linux は "No such file or directory"、Windows は日本語環境で変わる)
            crate::fileops::os_msg(&std::fs::read(&none).unwrap_err())
        )
    );
}

#[test]
fn save_untitled_goes_through_dialog() {
    let d = tmp();
    let f = setup();
    f.set_text("hello\n");
    f.flush();
    let mf = f.cur_untitled().unwrap();
    assert!(mf.exists());
    let out = p(d.path(), "out.txt");
    f.dialogs.answer_save(Some(&out));
    f.cmd("save");
    assert_eq!(*f.dialogs.save_names.borrow(), ["hello.txt"]);
    let eol = match memo_core::osdep::default_newline_here() {
        memo_core::textio::Newline::Lf => "\n",
        memo_core::textio::Newline::Crlf => "\r\n",
    };
    assert_eq!(fs::read_to_string(&out).unwrap(), format!("hello{eol}"));
    assert!(!mf.exists());
    assert_eq!(f.cur_untitled(), None);
    assert_eq!(f.ui.get_window_title(), "xmemo — out.txt");
}

#[test]
fn save_error_dialog() {
    let d = tmp();
    let f = setup();
    f.set_text("x");
    let bad = d.path().join("nodir").join("f.txt");
    f.dialogs.answer_save(Some(&bad));
    f.cmd("write-file");
    let errs = f.dialogs.error_list();
    assert_eq!(errs.len(), 1);
    assert!(
        errs[0].starts_with(&format!("保存できません: {}: ", bad.display())),
        "{}",
        errs[0]
    );
    assert_eq!(f.cur_path(), None);
}

#[test]
fn suggested_save_name() {
    use crate::fileops::suggest_name;
    assert_eq!(suggest_name("a/b", false), "a_b.txt");
    assert_eq!(suggest_name("a:b?", false), "a:b?.txt");
    assert_eq!(suggest_name("a/b:c*d", true), "a_b_c_d.txt");
}

#[test]
fn save_as_already_open_in_other_tab() {
    let d = tmp();
    let f = setup();
    let (_, path) = opened(&f, d.path(), "orig", "a.txt");
    f.run(|a| a.new_tab());
    f.set_text("new");
    let other = f.cur_id();
    f.dialogs.answer_save(Some(&path));
    let res = Rc::new(Cell::new(None));
    let r = res.clone();
    f.run(|a| a.write_file(other, Box::new(move |_, ok| r.set(Some(ok)))));
    assert_eq!(res.get(), Some(false));
    assert_eq!(fs::read_to_string(&path).unwrap(), "orig");
    assert_eq!(
        f.dialogs.error_list(),
        [format!("既に別のタブで開いています: {}", path.display())]
    );
    assert_eq!(f.cur_path(), None);
}

// ---- 文字コード ----

#[test]
fn cp932_open_message_keep_encoding_and_replacement_count() {
    let d = tmp();
    let path = p(d.path(), "sj.txt");
    fs::write(&path, [0x82, 0xA0, 0x0A]).unwrap(); // "あ\n"
    let f = setup();
    f.open(&path);
    assert_eq!(f.texts(), ["あ\n"]);
    assert_eq!(
        f.echo(),
        format!("Shift_JIS (CP932) として開きました: {}", path.display())
    );
    assert_eq!(f.ui.get_encoding_text(), "Shift_JIS");
    // 上書きは CP932 のまま。表せない文字は ＿ に置き換え、数を知らせる
    f.set_text("い😀\n");
    f.cmd("save");
    assert_eq!(fs::read(&path).unwrap(), [0x82, 0xA2, 0x81, 0x51, 0x0A]);
    assert_eq!(
        f.echo(),
        format!(
            "Shift_JIS で表せない文字 1 個を ＿ に置き換えて保存しました: {}",
            path.display()
        )
    );
    assert_eq!(f.ui.get_encoding_text(), "Shift_JIS");
    // 置き換えが無ければふつうのメッセージ
    f.set_text("う\n");
    f.cmd("save");
    assert_eq!(f.echo(), format!("保存しました: {}", path.display()));
    // 名前を付けて保存は UTF-8
    let q = p(d.path(), "u.txt");
    f.dialogs.answer_save(Some(&q));
    f.cmd("write-file");
    assert_eq!(fs::read(&q).unwrap(), "う\n".as_bytes());
    assert_eq!(f.echo(), format!("UTF-8 で保存しました: {}", q.display()));
    assert_eq!(f.ui.get_encoding_text(), "UTF-8");
    f.set_text("え\n");
    f.cmd("save");
    assert_eq!(fs::read(&q).unwrap(), "え\n".as_bytes());
    assert_eq!(f.echo(), format!("保存しました: {}", q.display()));
}

// ---- パッケージ (MSIX) 版の、振り替えられた保存の知らせ ----

#[test]
fn redirected_message_keeps_save_details() {
    const HEAD: &str = "別の場所に保存してください。";
    const TAIL: &str = "Store 版専用の場所に入り、ほかのアプリから見えず、\
        アンインストールで消えます: /a/b.txt";
    for (replaced, to_utf8, saved) in [
        (0, false, ""),
        (
            2,
            false,
            "Shift_JIS で表せない文字 2 個を ＿ に置き換えて保存しました。",
        ),
        (0, true, "UTF-8 で保存しました。"),
    ] {
        assert_eq!(
            redirected_message(Path::new("/a/b.txt"), replaced, to_utf8),
            format!("{HEAD}{saved}{TAIL}")
        );
    }
}

/// `link` を `dir` に向ける。Windows は、権限の要らないジャンクションを使う。
pub(crate) fn link_dir(dir: &Path, link: &Path) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(dir, link).unwrap();
    #[cfg(windows)]
    {
        let out = std::process::Command::new("cmd")
            .args(["/d", "/c", "mklink", "/J"])
            .args([link, dir])
            .stdin(std::process::Stdio::null())
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
    }
}

// Windows の振り替えの代わりに、`LocalCache` の中を指すリンクを使う
#[test]
fn package_save_into_local_cache_is_reported() {
    const FAMILY: &str = "cbtks.xmemo_0123456789abc";
    let d = tmp();
    let cache = d.path().join("Packages").join(FAMILY).join("LocalCache");
    let (real, link, normal) = (
        cache.join("Roaming"),
        d.path().join("Roaming"),
        d.path().join("docs"),
    );
    fs::create_dir_all(&real).unwrap();
    fs::create_dir(&normal).unwrap();
    link_dir(&real, &link);
    // canonicalize の結果と比べるので、一時ディレクトリも実際の場所にする (短い名前などを避ける)
    let local = fs::canonicalize(d.path()).unwrap();

    let f = setup();
    let write = |q: &Path| {
        f.set_text("x");
        f.dialogs.answer_save(Some(q));
        f.cmd("write-file");
        assert_eq!(fs::read(q).unwrap(), b"x");
        f.echo()
    };
    let plain = |q: &Path| format!("保存しました: {}", q.display());
    f.run(|a| {
        a.os = Os::Windows;
        a.env = a.env.clone().with("LOCALAPPDATA", local.to_str().unwrap());
    });
    // パッケージ版でなければ、今までと同じ
    let q = link.join("a.txt");
    assert_eq!(write(&q), plain(&q));

    f.run(|a| a.env = a.env.clone().with_package_family(FAMILY));
    let q = link.join("b.txt");
    assert_eq!(write(&q), redirected_message(&q, 0, false));
    // 上書きでも知らせる
    f.set_text("y");
    f.cmd("save");
    assert_eq!(f.echo(), redirected_message(&q, 0, false));
    // 普通の場所と、意図して `LocalCache` に保存したとき
    for q in [
        normal.join("c.txt"),
        local
            .join(real.strip_prefix(d.path()).unwrap())
            .join("d.txt"),
    ] {
        assert_eq!(write(&q), plain(&q));
    }
}

#[test]
fn utf8_open_has_no_encoding_message() {
    let d = tmp();
    let f = setup();
    opened(&f, d.path(), "plain\n", "u.txt");
    assert_eq!(f.echo(), "");
    assert_eq!(f.ui.get_encoding_text(), "UTF-8");
}

#[test]
fn new_documents_use_os_default_newline_and_autosave_is_lf() {
    let f = setup();
    let nl = osdep::default_newline_here();
    assert_eq!(f.app.borrow().ed().newline, nl);
    f.run(|a| a.new_tab());
    assert_eq!(f.app.borrow().ed().newline, nl);
    // 無名タブのファイルは、タブの改行コードによらず LF
    f.run(|a| a.tab_mut().ed.newline = Newline::Crlf);
    f.set_text("a\nb");
    f.flush();
    assert_eq!(fs::read(f.cur_untitled().unwrap()).unwrap(), b"a\nb");
    // 名前を付けて保存すると、タブの改行コードで書く
    let d = tmp();
    let out = p(d.path(), "crlf.txt");
    f.dialogs.answer_save(Some(&out));
    f.cmd("save");
    assert_eq!(fs::read(&out).unwrap(), b"a\r\nb");
}

// ---- セッション ----

#[test]
fn session_restore() {
    let d = tmp();
    let named = p(d.path(), "n.txt");
    fs::write(&named, "named file\n").unwrap();
    let f = setup();
    let data = f.data.clone();
    f.restore();
    f.ui.window().set_size(LogicalSize::new(500.0, 400.0));
    f.set_text("untitled body\nline2");
    f.set_cursor(5);
    f.open(&named);
    f.set_cursor(3);
    f.run(|a| a.new_tab());
    f.set_text("second");
    f.set_cursor(2);
    f.run(|a| {
        a.select_tab(1);
        a.set_wrap(true);
        a.set_zoom(2);
        a.set_preview_html(HtmlMode::Text);
        a.set_preview_line_numbers(false);
        a.set_appearance(memo_core::theme::Appearance::Dark);
        a.set_font("Foo Mono");
        a.set_scheme(memo_core::keymap::Scheme::Windows);
    });
    f.cmd("quit");
    assert_eq!(f.quit_state(), (true, false));
    assert!(data.join("session.json").exists());

    let f2 = setup_in(&data);
    assert!(f2.restore().is_empty());
    assert_eq!(
        f2.texts(),
        ["untitled body\nline2", "named file\n", "second"]
    );
    let cursors: Vec<usize> = f2.app.borrow().tabs.iter().map(|t| t.ed.cursor()).collect();
    assert_eq!(cursors, [5, 3, 2]);
    assert_eq!(
        f2.app.borrow().tabs[1].ed.path,
        Some(memo_core::location::DocPath::Local(named.clone()))
    );
    assert_eq!(f2.app.borrow().current_index(), 1);
    let a = f2.app.borrow();
    assert!(a.wrap() && a.zoom() == 2);
    assert_eq!(a.font(), "Foo Mono");
    assert_eq!(a.preview_html(), HtmlMode::Text);
    assert!(!a.preview_line_numbers());
    assert_eq!(a.appearance(), memo_core::theme::Appearance::Dark);
    assert_eq!(a.scheme(), memo_core::keymap::Scheme::Windows);
    drop(a);
    // ウィンドウの大きさ
    let s = f2.ui.window().size();
    assert_eq!((s.width, s.height), (500, 400));
    assert_eq!(f2.session().width, 500);
}

/// ウィンドウの位置 (#16)。物理 px。ディスプレイは 1920x1080 が 1 台。
fn window_at(x: i32, y: i32) -> WindowPosition {
    WindowPosition::new(
        x,
        y,
        vec![Display {
            x: 0,
            y: 0,
            width: 1920,
            height: 1080,
        }],
    )
}

#[test]
fn quit_saves_window_position_and_displays() {
    let f = setup();
    f.restore();
    f.ui.window().set_size(LogicalSize::new(500.0, 400.0));
    *f.end_state.borrow_mut() = EndState::Normal(Some(window_at(120, 80)));
    f.cmd("quit");
    assert_eq!(f.quit_state(), (true, false));
    let s = f.session();
    assert_eq!((s.width, s.height), (500, 400));
    assert_eq!(s.window_position, Some(window_at(120, 80)));
    let json = fs::read_to_string(f.data.join("session.json")).unwrap();
    assert!(json.contains(r#""window_position""#), "{json}");
    // 次の起動で読み、App が覚える (窓を作る直前に placement::Restorer へ渡す値)
    let f2 = setup_in(&f.data);
    f2.restore();
    assert_eq!(f2.app.borrow().last_position, Some(window_at(120, 80)));
    assert_eq!(f2.app.borrow().last_size, (500, 400));
}

#[test]
fn window_position_kept_when_unavailable() {
    // 位置が取れない (Wayland、窓がまだ無い) ときは、大きさだけ保存し、位置は前の値を残す
    let d = tmp();
    let data = d.path().join("data");
    write_session(
        &data,
        r#"{"version": 1, "tabs": [], "window": {"width": 700, "height": 500},
            "window_position": {"x": 30, "y": 40,
              "displays": [{"x": 0, "y": 0, "width": 1920, "height": 1080}]}}"#,
    );
    let f = setup_in(&data);
    f.restore();
    f.ui.window().set_size(LogicalSize::new(640.0, 480.0));
    assert_eq!(*f.end_state.borrow(), EndState::Normal(None));
    f.cmd("quit");
    let s = f.session();
    assert_eq!((s.width, s.height), (640, 480));
    assert_eq!(s.window_position, Some(window_at(30, 40)));
    // 保存したことが無ければ、位置の項目を書かない
    let f = setup();
    f.restore();
    f.cmd("quit");
    assert_eq!(f.session().window_position, None);
    let json = fs::read_to_string(f.data.join("session.json")).unwrap();
    assert!(!json.contains("window_position"), "{json}");
}

#[test]
fn window_size_and_position_kept_when_not_normal() {
    // 最大化、最小化、全画面のまま終了したら、大きさも位置も前の値を残す
    let d = tmp();
    let data = d.path().join("data");
    write_session(
        &data,
        r#"{"version": 1, "tabs": [], "window": {"width": 700, "height": 500},
            "window_position": {"x": 30, "y": 40,
              "displays": [{"x": 0, "y": 0, "width": 1920, "height": 1080}]}}"#,
    );
    let f = setup_in(&data);
    f.restore();
    f.ui.window().set_size(LogicalSize::new(1280.0, 720.0));
    *f.end_state.borrow_mut() = EndState::NotNormal;
    f.cmd("quit");
    let s = f.session();
    assert_eq!((s.width, s.height), (700, 500));
    assert_eq!(s.window_position, Some(window_at(30, 40)));
}

#[test]
fn window_keeps_last_normal_state_while_not_normal() {
    // 途中でふつうの窓として保存した値が、その後の最大化のままの終了で残る
    let f = setup();
    f.restore();
    f.ui.window().set_size(LogicalSize::new(500.0, 400.0));
    *f.end_state.borrow_mut() = EndState::Normal(Some(window_at(7, 8)));
    f.run(|a| a.save_session_now());
    f.ui.window().set_size(LogicalSize::new(1280.0, 720.0));
    *f.end_state.borrow_mut() = EndState::NotNormal;
    f.cmd("quit");
    let s = f.session();
    assert_eq!((s.width, s.height), (500, 400));
    assert_eq!(s.window_position, Some(window_at(7, 8)));
}

#[test]
fn session_restore_defaults_and_legacy_keys() {
    let d = tmp();
    // session.json が無い
    let f = setup();
    f.restore();
    assert_eq!(f.app.borrow().preview_html(), HtmlMode::Safe);
    assert!(f.app.borrow().preview_line_numbers());
    assert_eq!(f.n_tabs(), 1);
    // 旧キー preview_sanitize の引き継ぎ
    for (legacy, expected) in [(true, HtmlMode::Text), (false, HtmlMode::Safe)] {
        let f = restored(
            &d.path().join(format!("legacy{legacy}")),
            &format!(r#"{{"version": 1, "tabs": [], "preview_sanitize": {legacy}}}"#),
        );
        assert_eq!(f.app.borrow().preview_html(), expected);
    }
    // 新しいキーが旧キーに勝つ。不正な値は既定値
    let f = restored(
        &d.path().join("new"),
        r#"{"version": 1, "tabs": [], "preview_html": "raw", "preview_sanitize": true}"#,
    );
    assert_eq!(f.app.borrow().preview_html(), HtmlMode::Raw);
    let f = restored(
        &d.path().join("bad"),
        r#"{"version": 1, "tabs": [], "preview_html": "yes", "preview_sanitize": true,
            "preview_line_numbers": "no", "appearance": "blue", "keyscheme": "vi", "font": 5}"#,
    );
    let a = f.app.borrow();
    assert_eq!(a.preview_html(), HtmlMode::Safe);
    assert!(a.preview_line_numbers());
    assert_eq!(a.appearance(), memo_core::theme::Appearance::System);
    assert_eq!(a.scheme(), memo_core::keymap::Scheme::Emacs);
    assert_eq!(a.font(), osdep::default_font_here());
}

#[test]
fn session_empty_font_allowed_and_keyscheme_roundtrip() {
    let d = tmp();
    let f = restored(
        &d.path().join("a"),
        r#"{"version": 1, "tabs": [], "font": "", "keyscheme": "windows"}"#,
    );
    assert_eq!(f.app.borrow().font(), "");
    assert_eq!(f.app.borrow().scheme(), memo_core::keymap::Scheme::Windows);
    assert_eq!(f.session().keyscheme, memo_core::keymap::Scheme::Windows);
    // 保存した内容に keyscheme が入る
    let f = setup();
    f.restore();
    f.run(|a| a.set_scheme(memo_core::keymap::Scheme::Windows));
    let json = fs::read_to_string(f.data.join("session.json")).unwrap();
    assert!(json.contains(r#""keyscheme": "windows""#), "{json}");
}

#[test]
fn session_not_written_before_restore() {
    let f = setup();
    f.run(|a| a.new_tab());
    f.set_text("x");
    f.run(|a| a.save_session_now());
    assert!(!f.data.join("session.json").exists());
    f.restore();
    assert!(f.data.join("session.json").exists());
}

#[test]
fn orphan_restored_after_session_tabs() {
    let d = tmp();
    // session.json が無ければ、memo-*.txt を復元する
    let data1 = d.path().join("d1");
    fs::create_dir_all(&data1).unwrap();
    fs::write(data1.join("memo-20240101-000000.txt"), "orphan").unwrap();
    let f = setup_in(&data1);
    f.restore();
    assert_eq!(f.texts(), ["orphan"]);

    // session のタブが先、session に無い memo-*.txt が後。範囲外の active は最後のエントリ
    let data2 = d.path().join("d2");
    fs::create_dir_all(&data2).unwrap();
    fs::write(data2.join("memo-20240101-000000.txt"), "orphan").unwrap();
    let a = data2.join("memo-20240102-000000.txt");
    fs::write(&a, "in session").unwrap();
    set_mtime(&a, 1);
    write_session(
        &data2,
        &format!(
            r#"{{"version": 1, "tabs": [{{"path": "{}", "untitled": true, "cursor": 99}}],
              "active": 5, "window": {{"width": 500, "height": 400}}, "wrap": false, "zoom": 0}}"#,
            js(&a)
        ),
    );
    let f2 = setup_in(&data2);
    f2.restore();
    assert_eq!(f2.texts(), ["in session", "orphan"]);
    assert_eq!(f2.app.borrow().tabs[0].ed.cursor(), "in session".len()); // 範囲を超えるカーソルは末尾に丸める
    assert_eq!(f2.app.borrow().current_index(), 0);
}

#[test]
fn missing_named_skipped() {
    let d = tmp();
    let gone = p(d.path(), "gone.txt");
    let f = restored(
        &d.path().join("data"),
        &format!(
            r#"{{"version": 1, "tabs": [{{"path": "{}", "untitled": false, "cursor": 0}}],
              "active": 0, "window": {{"width": 800, "height": 600}}, "wrap": false, "zoom": 0}}"#,
            js(&gone)
        ),
    );
    assert_eq!(f.n_tabs(), 1);
    assert_eq!(f.texts(), [""]);
    assert_eq!(
        f.echo(),
        format!("見つからないため復元しませんでした: {}", gone.display())
    );
}

#[test]
fn restore_messages_are_joined_with_semicolon() {
    let d = tmp();
    let (g1, g2) = (p(d.path(), "g1.txt"), p(d.path(), "g2.txt"));
    let bad = p(d.path(), "bad.txt");
    fs::write(&bad, b"\xff\xfe\x00bad").unwrap();
    let f = restored(
        &d.path().join("data"),
        &format!(
            r#"{{"version": 1, "tabs": [{{"path": "{}"}}, {{"path": "{}"}}, {{"path": "{}"}}]}}"#,
            js(&g1),
            js(&bad),
            js(&g2)
        ),
    );
    assert_eq!(
        f.echo(),
        format!(
            "見つからないため復元しませんでした: {}; \
             UTF-8 としても Shift_JIS (CP932) としても読めないため開けません: {}; \
             見つからないため復元しませんでした: {}",
            g1.display(),
            bad.display(),
            g2.display()
        )
    );
}

#[test]
fn restore_untitled_outside_memo_dir_skipped() {
    let d = tmp();
    let data = d.path().join("data");
    fs::create_dir_all(&data).unwrap();
    let out = p(d.path(), "memo-20240101-000000.txt");
    fs::write(&out, "outside").unwrap();
    let bad = data.join("notmemo.txt");
    fs::write(&bad, "badname").unwrap();
    let f = restored(
        &data,
        &format!(
            r#"{{"version": 1, "tabs": [{{"path": "{}", "untitled": true}},
              {{"path": "{}", "untitled": true}}]}}"#,
            js(&out),
            js(&bad)
        ),
    );
    assert_eq!(f.texts(), [""]);
    assert_eq!(fs::read_to_string(&out).unwrap(), "outside");
    assert_eq!(fs::read_to_string(&bad).unwrap(), "badname");
}

#[test]
fn restore_dedupes() {
    let d = tmp();
    let data = d.path().join("data");
    fs::create_dir_all(&data).unwrap();
    let n = p(d.path(), "n.txt");
    fs::write(&n, "named").unwrap();
    let u = data.join("memo-20240101-000000.txt");
    fs::write(&u, "untitled").unwrap();
    let f = restored(
        &data,
        &format!(
            r#"{{"version": 1, "tabs": [{{"path": "{n}"}}, {{"path": "{n}"}},
              {{"path": "{u}", "untitled": true}}, {{"path": "{u}", "untitled": true}}]}}"#,
            n = js(&n),
            u = js(&u)
        ),
    );
    let mut t = f.texts();
    t.sort();
    assert_eq!(t, ["named", "untitled"]);
}

#[test]
fn restore_active_maps_to_entry() {
    let d = tmp();
    let data = d.path().join("data");
    fs::create_dir_all(&data).unwrap();
    let (a, b, c) = (
        p(d.path(), "a.txt"),
        p(d.path(), "b.txt"),
        p(d.path(), "c.txt"),
    );
    fs::write(&b, "b").unwrap();
    fs::write(&c, "c").unwrap();
    fs::write(data.join("memo-20240101-000000.txt"), "orphan").unwrap();
    let json = format!(
        r#"{{"version": 1, "tabs": [{{"path": "{}"}}, {{"path": "{}"}}, {{"path": "{}"}}], "active": 2}}"#,
        js(&a),
        js(&b),
        js(&c)
    );
    let f = restored(&data, &json);
    assert_eq!(f.cur_path().as_deref(), Some(c.as_path()));
    // active のエントリが欠けたら、手前の復元済みのエントリ
    fs::remove_file(&c).unwrap();
    let f2 = restored(&data, &json);
    assert_eq!(f2.cur_path().as_deref(), Some(b.as_path()));
}

#[test]
fn app_restores_then_opens_cli_file() {
    let d = tmp();
    let data = d.path().join("data");
    fs::create_dir_all(&data).unwrap();
    fs::write(data.join("memo-20240101-000000.txt"), "orphan").unwrap();
    let c = p(d.path(), "c.txt");
    fs::write(&c, "cli").unwrap();
    let f = setup_in(&data);
    let args = [OpenTarget::from_arg(&c)];
    f.run(|a| a.startup(&args));
    assert_eq!(f.texts(), ["orphan", "cli"]);
    assert_eq!(f.cur_path().as_deref(), Some(c.as_path()));
    // 復元できるものが無ければ、空の無名タブをコマンドラインのファイルで置き換える
    let f2 = setup_in(&d.path().join("empty"));
    f2.run(|a| a.startup(&args));
    assert_eq!(f2.texts(), ["cli"]);
}

#[test]
fn build_session_flushes_only_pending() {
    let f = setup();
    f.restore();
    f.set_text("zero");
    f.flush();
    let f0 = f.cur_untitled().unwrap();
    f.run(|a| a.new_tab());
    f.set_text("one");
    f.flush();
    let f1 = f.cur_untitled().unwrap();
    f.set_text("one-changed"); // 2 番目だけ保存待ち
    assert!(f.app.borrow().tabs[1].ed.has_pending_autosave());
    assert!(!f.app.borrow().tabs[0].ed.has_pending_autosave());
    fs::write(&f0, "MARK").unwrap(); // 書き直されたら MARK が消える
    let s = f.run(|a| a.build_session());
    assert_eq!(s.tabs.len(), 2);
    assert_eq!(fs::read_to_string(&f0).unwrap(), "MARK");
    assert_eq!(fs::read_to_string(&f1).unwrap(), "one-changed");
    assert!(!f.app.borrow().tabs[1].ed.has_pending_autosave());
    assert_eq!(s.active, 1);
}

#[test]
fn empty_untitled_tabs_are_not_in_session() {
    let f = setup();
    f.restore();
    f.run(|a| a.new_tab());
    assert!(f.session_tabs().is_empty());
    f.set_text("x");
    f.run(|a| a.save_session_now());
    let tabs = f.session_tabs();
    assert_eq!(tabs.len(), 1);
    assert!(tabs[0].untitled);
}

// ---- 閉じる ----

#[test]
fn close_named_modified() {
    for (answer, saved, closed) in [(0, true, true), (1, false, true), (2, false, false)] {
        let d = tmp();
        let f = setup();
        let (id, path) = named_modified(&f, d.path());
        f.dialogs.answer_choose(&[answer]);
        f.run(|a| a.request_close_tab(0));
        assert_eq!(
            f.dialogs.chooses.borrow()[0],
            (
                "変更を保存しますか?".to_string(),
                path.display().to_string(),
                vec!["保存".into(), "保存しない".into(), "キャンセル".into()]
            )
        );
        assert_eq!(fs::read_to_string(&path).unwrap() == "changed", saved);
        assert_eq!(!f.alive(id), closed, "answer {answer}");
    }
}

#[test]
fn close_named_unmodified_no_ask() {
    let d = tmp();
    let f = setup();
    let (id, _) = opened(&f, d.path(), "x", "u.txt");
    f.run(|a| a.request_close_tab(0));
    assert!(!f.alive(id));
    assert_eq!(f.dialogs.choose_count(), 0);
    assert_eq!(f.n_tabs(), 1); // 最後のタブを閉じたら空のタブ
    assert_eq!(f.cur_path(), None);
}

#[test]
fn close_named_save_failure_keeps_tab() {
    let d = tmp();
    let f = setup();
    let (id, path) = named_modified(&f, d.path());
    fs::remove_file(&path).unwrap();
    fs::create_dir(&path).unwrap();
    f.dialogs.answer_choose(&[0, 0]);
    f.run(|a| a.request_close_tab(0));
    assert!(f.alive(id));
    assert_eq!(f.dialogs.error_list().len(), 1);
}

#[test]
fn close_untitled_delete() {
    let f = setup();
    let (id, file) = untitled_with_text(&f);
    f.dialogs.answer_choose(&[0]);
    f.run(|a| a.request_close_tab(0));
    assert!(!f.alive(id));
    assert!(!file.exists());
    let c = f.dialogs.chooses.borrow()[0].clone();
    assert_eq!(c.0, "このメモを削除しますか?");
    assert_eq!(
        c.1,
        format!(
            "削除すると {} に保存された内容も消えます。",
            f.data.display()
        )
    );
    assert_eq!(c.2, ["削除して閉じる", "名前を付けて保存", "キャンセル"]);
}

#[test]
fn close_untitled_save_as() {
    let d = tmp();
    let f = setup();
    let (id, file) = untitled_with_text(&f);
    let out = p(d.path(), "s.txt");
    f.dialogs.answer_choose(&[1]);
    f.dialogs.answer_save(Some(&out));
    f.run(|a| a.request_close_tab(0));
    assert!(!f.alive(id));
    assert_eq!(fs::read_to_string(&out).unwrap(), "memo text");
    assert!(!file.exists());
}

#[test]
fn close_untitled_save_as_cancelled_keeps() {
    let f = setup();
    let (id, file) = untitled_with_text(&f);
    f.dialogs.answer_choose(&[1]);
    f.dialogs.answer_save(None);
    f.run(|a| a.request_close_tab(0));
    assert!(f.alive(id));
    assert!(file.exists());
}

#[test]
fn close_untitled_cancel() {
    let f = setup();
    let (id, file) = untitled_with_text(&f);
    f.dialogs.answer_choose(&[2]);
    f.run(|a| a.request_close_tab(0));
    assert!(f.alive(id));
    assert!(file.exists());
}

#[test]
fn close_empty_untitled_without_asking_removes_file() {
    let f = setup();
    f.run(|a| a.new_tab());
    let (id, file) = untitled_with_text(&f);
    f.set_text(""); // 全部消した
    f.flush();
    assert!(file.exists());
    f.run(|a| a.run_command("close-tab"));
    assert!(!f.alive(id));
    assert!(!file.exists());
    assert_eq!(f.dialogs.choose_count(), 0);
    assert_eq!(f.n_tabs(), 1);
}

#[test]
fn close_tab_by_command_asks_and_keeps_other_tabs() {
    let f = setup();
    f.set_text("first");
    f.run(|a| a.new_tab());
    f.set_text("second");
    f.dialogs.answer_choose(&[0]);
    f.cmd("close-tab");
    assert_eq!(f.texts(), ["first"]);
    assert_eq!(f.app.borrow().current_index(), 0);
}

// ---- 終了 ----

#[test]
fn quit_cancel_keeps_everything() {
    let d = tmp();
    let f = setup();
    f.restore();
    let (id, path) = named_modified(&f, d.path());
    f.dialogs.answer_choose(&[2]);
    f.run(|a| a.request_quit());
    assert_eq!(f.quit_state(), (false, false));
    assert!(f.alive(id));
    assert_eq!(fs::read_to_string(&path).unwrap(), "orig");
    // 閉じるボタン経由: 閉じない
    f.dialogs.answer_choose(&[2]);
    f.close_button();
    assert_eq!(f.quit_state(), (false, false));
    // 保存しない → 終了が確定する
    f.dialogs.answer_choose(&[1]);
    f.close_button();
    assert_eq!(f.quit_state(), (true, false));
    assert_eq!(fs::read_to_string(&path).unwrap(), "orig");
}

#[test]
fn quit_saves_and_keeps_untitled() {
    let d = tmp();
    let f = setup();
    f.restore();
    let (_, u) = untitled_with_text(&f);
    let (_, path) = named_modified(&f, d.path());
    f.dialogs.answer_choose(&[0]);
    f.cmd("quit");
    assert_eq!(f.quit_state(), (true, false));
    assert_eq!(fs::read_to_string(&path).unwrap(), "changed");
    assert!(u.exists());
    let tabs = f.session_tabs();
    assert_eq!(tabs.len(), 2);
    assert_eq!(tabs[0].path, u.to_string_lossy());
    assert!(tabs[0].untitled);
}

#[test]
fn quit_asks_each_modified_tab_in_order_and_switches_to_it() {
    let d = tmp();
    let f = setup();
    f.restore();
    let (a, pa) = opened(&f, d.path(), "A", "a.txt");
    f.set_text("A2");
    let (b, pb) = opened(&f, d.path(), "B", "b.txt");
    f.set_text("B2");
    f.run(|x| x.select_tab(0));
    // 1 つめは「保存」、2 つめは「保存しない」
    f.dialogs.answer_choose(&[0, 1]);
    f.cmd("quit");
    assert_eq!(f.quit_state(), (true, false));
    assert_eq!(fs::read_to_string(&pa).unwrap(), "A2");
    assert_eq!(fs::read_to_string(&pb).unwrap(), "B");
    let c = f.dialogs.chooses.borrow().clone();
    assert_eq!(c[0].1, pa.display().to_string());
    assert_eq!(c[1].1, pb.display().to_string());
    // 確認した最後のタブが表示される
    assert_eq!(f.cur_id(), b);
    assert!(f.alive(a));
}

#[test]
fn quit_with_real_dialog_and_close_button() {
    let d = tmp();
    let data = d.path().join("data");
    let f = setup_with(&data, |ui| {
        let r: Rc<dyn Dialogs> = SlintDialogs::new(ui);
        Some(r)
    });
    f.restore();
    let (id, path) = named_modified(&f, d.path());
    // 閉じるボタン: 確認のダイアログが出る (閉じない)
    f.close_button();
    assert!(f.ui.get_dlg_visible());
    assert_eq!(f.ui.get_dlg_message(), "変更を保存しますか?");
    assert_eq!(f.ui.get_dlg_detail(), path.display().to_string());
    assert_eq!(f.quit_state(), (false, true));
    // 出している間は、文字もメニューのコマンドも受けない
    f.type_str("zzz");
    f.cmd("new-tab");
    assert_eq!(f.texts(), ["changed"]);
    assert_eq!(f.n_tabs(), 1);
    // ESC で取り消し (キャンセル)
    f.key(&char::from(Key::Escape).to_string());
    assert!(!f.ui.get_dlg_visible());
    assert_eq!(f.quit_state(), (false, false));
    assert!(f.alive(id));
    // もう一度。右へ 2 回 (保存しない → キャンセル)、左へ戻って Return (保存しない)
    f.close_button();
    f.key(&char::from(Key::RightArrow).to_string());
    assert_eq!(f.ui.get_dlg_sel(), 1);
    f.key(&char::from(Key::Tab).to_string());
    assert_eq!(f.ui.get_dlg_sel(), 2);
    f.key(&char::from(Key::Tab).to_string()); // 端から先頭へ回る
    assert_eq!(f.ui.get_dlg_sel(), 0);
    f.key(&char::from(Key::LeftArrow).to_string());
    assert_eq!(f.ui.get_dlg_sel(), 2);
    f.key(&char::from(Key::LeftArrow).to_string());
    f.key("\n");
    assert_eq!(f.quit_state(), (true, false));
    assert_eq!(fs::read_to_string(&path).unwrap(), "orig");
}

#[test]
fn real_dialog_save_default_button_and_c_g_cancel() {
    let d = tmp();
    let data = d.path().join("data");
    let f = setup_with(&data, |ui| {
        let r: Rc<dyn Dialogs> = SlintDialogs::new(ui);
        Some(r)
    });
    f.restore();
    let (_, path) = named_modified(&f, d.path());
    f.close_button();
    f.ctrl("g"); // C-g も取り消し
    assert!(!f.ui.get_dlg_visible());
    assert_eq!(f.quit_state(), (false, false));
    f.close_button();
    f.key("\n"); // 初めの選択は「保存」
    assert_eq!(f.quit_state(), (true, false));
    assert_eq!(fs::read_to_string(&path).unwrap(), "changed");
}

#[test]
fn real_dialogs_queue_in_order_and_error_has_ok_only() {
    let data = tmp();
    let f = setup_with(&data.path().join("data"), |ui| {
        let r: Rc<dyn Dialogs> = SlintDialogs::new(ui);
        Some(r)
    });
    let d = SlintDialogs::new(&f.ui);
    let got = Rc::new(Cell::new(None));
    let g = got.clone();
    d.error("開けません: x");
    d.choose(
        Choice {
            message: "second".into(),
            detail: String::new(),
            buttons: vec!["a".into(), "b".into()],
            cancel: 1,
        },
        Box::new(move |i| g.set(Some(i))),
    );
    // エラーが先 (OK だけ)
    assert_eq!(f.ui.get_dlg_message(), "開けません: x");
    assert_eq!(slint::Model::row_count(&f.ui.get_dlg_buttons()), 1);
    f.key("\n");
    assert!(f.ui.get_dlg_visible());
    assert_eq!(f.ui.get_dlg_message(), "second");
    assert_eq!(f.ui.get_dlg_cancel(), 1);
    f.key(&char::from(Key::Escape).to_string());
    assert_eq!(got.get(), Some(1));
    assert!(!f.ui.get_dlg_visible());
}

#[test]
fn quit_missing_modified_tab_goes_untitled() {
    let d = tmp();
    let f = setup();
    f.restore();
    let (id, path) = opened(&f, d.path(), "a\nb\n", "f.txt");
    f.set_text("mine");
    fs::remove_file(&path).unwrap();
    f.cmd("quit");
    assert_eq!(f.quit_state(), (true, false));
    assert_eq!(f.dialogs.choose_count(), 0);
    assert!(f.alive(id));
    assert_eq!(f.cur_path(), None);
    let u = f.cur_untitled().unwrap();
    assert_eq!(fs::read_to_string(&u).unwrap(), "mine");
    let cursor = f.app.borrow().ed().cursor();
    assert_eq!(
        f.session_tabs(),
        [TabEntry {
            path: u.to_string_lossy().into_owned(),
            untitled: true,
            cursor
        }]
    );
}

#[test]
fn quit_changed_modified_tab_asks_overwrite() {
    let d = tmp();
    let f = setup();
    f.restore();
    let (_, path) = opened(&f, d.path(), "a\nb\n", "f.txt");
    f.set_text("mine");
    bump(&path, "outside");
    f.dialogs.answer_choose(&[0, 1]); // 保存 → キャンセル
    f.cmd("quit");
    assert_eq!(
        f.dialogs.choose_messages(),
        [
            "変更を保存しますか?",
            "ディスク上のファイルが、読み込んだ後に変更されています。上書きしますか?"
        ]
    );
    assert_eq!(f.quit_state(), (false, false));
    assert_eq!(fs::read_to_string(&path).unwrap(), "outside");
    f.dialogs.answer_choose(&[0, 0]);
    f.cmd("quit");
    assert_eq!(f.quit_state(), (true, false));
    assert_eq!(fs::read_to_string(&path).unwrap(), "mine");
}

#[test]
fn quit_unmodified_tab_asks_nothing() {
    for how in ["delete", "change"] {
        let d = tmp();
        let f = setup();
        f.restore();
        let (_, path) = opened(&f, d.path(), "a\nb\n", "f.txt");
        if how == "delete" {
            fs::remove_file(&path).unwrap();
        } else {
            bump(&path, "outside");
        }
        f.cmd("quit");
        assert_eq!(f.quit_state(), (true, false));
        assert_eq!(f.dialogs.choose_count(), 0);
        assert_eq!(f.cur_path().as_deref(), Some(path.as_path()));
        assert_eq!(
            f.session_tabs(),
            [TabEntry {
                path: path.to_string_lossy().into_owned(),
                untitled: false,
                cursor: 0
            }]
        );
    }
}

#[test]
fn quit_removes_preview_dir_hook() {
    let d = tmp();
    let pv = d.path().join("preview");
    fs::create_dir_all(&pv).unwrap();
    fs::write(pv.join("a.html"), "x").unwrap();
    let f = setup();
    f.restore();
    f.run(|a| a.preview_dir = Some(pv.clone()));
    f.cmd("quit");
    assert!(!pv.exists());
}

// ---- 外部の変更の検知・再読み込み ----

#[test]
fn reload_untitled_noop() {
    let f = setup();
    f.set_text("x");
    f.run(|a| a.set_echo(""));
    f.cmd("reload-file");
    assert_eq!(f.texts(), ["x"]);
    assert_eq!(f.dialogs.choose_count(), 0);
    assert_eq!(f.echo(), "");
}

#[test]
fn reload_same_disk_noop() {
    let d = tmp();
    let f = setup();
    opened(&f, d.path(), "a\nb\n", "f.txt");
    f.set_text("dirty");
    f.cmd("reload-file");
    assert_eq!(f.texts(), ["dirty"]);
    assert!(f.modified());
    assert_eq!(f.dialogs.choose_count(), 0);
    assert_eq!(f.echo(), "");
}

#[test]
fn reload_changed_clean_tab() {
    let d = tmp();
    let f = setup();
    let (_, path) = opened(&f, d.path(), "abc\ndefg\nhij\n", "f.txt");
    f.set_cursor("abc\nde".chars().count());
    bump(&path, "xyz\n12345\n");
    f.cmd("reload-file");
    assert_eq!(f.texts(), ["xyz\n12345\n"]);
    assert!(!f.modified());
    assert_eq!(f.dialogs.choose_count(), 0);
    assert_eq!(
        f.app.borrow().ed().line_col(f.app.borrow().ed().cursor()),
        (1, 2)
    );
    assert_eq!(f.echo(), "最新のファイルを読み込みました");
    f.run(|a| a.set_echo(""));
    f.cmd("reload-file"); // 読み込み後は同じ
    assert_eq!(f.echo(), "");
}

#[test]
fn reload_cursor_to_end_when_lines_shrink() {
    let d = tmp();
    let f = setup();
    let (_, path) = opened(&f, d.path(), "a\nb\nc\nd\n", "f.txt");
    f.set_cursor("a\nb\nc\n".chars().count());
    bump(&path, "x\ny");
    f.cmd("reload-file");
    let a = f.app.borrow();
    assert_eq!(a.ed().cursor(), a.ed().len());
}

#[test]
fn reload_changed_modified_tab() {
    for answer in [0, 1] {
        let d = tmp();
        let f = setup();
        let (_, path) = opened(&f, d.path(), "a\nb\n", "f.txt");
        f.set_text("mine");
        bump(&path, "new");
        f.dialogs.answer_choose(&[answer]);
        f.cmd("reload-file");
        assert_eq!(f.dialogs.choose_count(), 1);
        let c = f.dialogs.chooses.borrow()[0].clone();
        assert_eq!(c.0, "ディスク上のファイルが変更されています。");
        assert_eq!(c.1, path.display().to_string());
        assert_eq!(c.2, ["破棄・再読み込み", "無視"]);
        assert_eq!(f.texts(), [if answer == 0 { "new" } else { "mine" }]);
        assert_eq!(f.modified(), answer == 1);
        if answer == 1 {
            // 無視した後も、もう一度の再読み込みで再び確認が出る
            f.dialogs.answer_choose(&[1]);
            f.cmd("reload-file");
            assert_eq!(f.dialogs.choose_count(), 2);
            assert_eq!(f.dialogs.choose_buttons(1), ["破棄・再読み込み", "無視"]);
            assert_eq!(f.texts(), ["mine"]);
            // 保存でも上書きの確認が出る
            f.dialogs.answer_choose(&[1]);
            f.cmd("save");
            assert_eq!(f.dialogs.choose_count(), 3);
            assert_eq!(f.dialogs.choose_buttons(2), ["上書き保存", "キャンセル"]);
            assert_eq!(fs::read_to_string(&path).unwrap(), "new");
        }
    }
}

#[test]
fn reload_missing() {
    let d = tmp();
    let f = setup();
    f.restore();
    let (_, path) = opened(&f, d.path(), "gone body\nline2\n", "f.txt");
    f.run(|a| a.tab_mut().ed.type_text("mine "));
    f.run(|a| a.tab_mut().ed.mark_modified());
    fs::remove_file(&path).unwrap();
    f.cmd("reload-file");
    assert_eq!(f.echo(), "ファイルが削除されました");
    assert_eq!(f.cur_path(), None);
    assert_eq!(f.texts(), ["mine gone body\nline2\n"]);
    // undo の履歴が残る
    f.run(|a| a.tab_mut().ed.undo_command());
    assert_eq!(f.texts(), ["gone body\nline2\n"]);
    f.run(|a| a.tab_mut().ed.redo_command());
    let u = f.cur_untitled().unwrap();
    assert_eq!(u.parent(), Some(f.data.as_path()));
    assert_eq!(fs::read_to_string(&u).unwrap(), "mine gone body\nline2\n");
    assert_eq!(f.app.borrow().ed().title(), "mine gone body");
    let cursor = f.app.borrow().ed().cursor();
    assert_eq!(
        f.session_tabs(),
        [TabEntry {
            path: u.to_string_lossy().into_owned(),
            untitled: true,
            cursor
        }]
    );
}

#[test]
fn save_same_disk_no_confirm() {
    let d = tmp();
    let f = setup();
    let (_, path) = opened(&f, d.path(), "a\nb\n", "f.txt");
    f.set_text("one");
    f.cmd("save");
    f.set_text("two");
    f.cmd("save"); // 保存の後の記録の更新
    assert_eq!(f.dialogs.choose_count(), 0);
    assert_eq!(fs::read_to_string(&path).unwrap(), "two");
}

#[test]
fn save_changed_overwrite_or_cancel() {
    let d = tmp();
    let f = setup();
    let (_, path) = opened(&f, d.path(), "a\nb\n", "f.txt");
    f.set_text("mine");
    bump(&path, "outside");
    f.dialogs.answer_choose(&[1]);
    f.cmd("save");
    let c = f.dialogs.chooses.borrow()[0].clone();
    assert_eq!(
        c.0,
        "ディスク上のファイルが、読み込んだ後に変更されています。上書きしますか?"
    );
    assert_eq!(c.1, path.display().to_string());
    assert_eq!(c.2, ["上書き保存", "キャンセル"]);
    assert_eq!(fs::read_to_string(&path).unwrap(), "outside");
    assert!(f.modified());
    f.dialogs.answer_choose(&[0]);
    f.cmd("save");
    assert_eq!(fs::read_to_string(&path).unwrap(), "mine");
    assert!(!f.modified());
    f.cmd("save");
    assert_eq!(f.dialogs.choose_count(), 2);
}

#[test]
fn close_save_overwrite_cancel_keeps_tab() {
    let d = tmp();
    let f = setup();
    let (id, path) = opened(&f, d.path(), "a\nb\n", "f.txt");
    f.set_text("mine");
    bump(&path, "outside");
    f.dialogs.answer_choose(&[0, 1]); // 保存 → キャンセル
    f.run(|a| a.request_close_tab(0));
    assert!(f.alive(id));
    assert_eq!(fs::read_to_string(&path).unwrap(), "outside");
    assert!(f.modified());
}

#[test]
fn save_missing_goes_untitled() {
    let d = tmp();
    let f = setup();
    let (_, path) = opened(&f, d.path(), "a\nb\n", "f.txt");
    f.set_text("mine");
    fs::remove_file(&path).unwrap();
    f.cmd("save");
    assert_eq!(f.dialogs.choose_count(), 0);
    assert!(!path.exists());
    assert_eq!(f.cur_path(), None);
    assert_eq!(f.texts(), ["mine"]);
    assert_eq!(
        fs::read_to_string(f.cur_untitled().unwrap()).unwrap(),
        "mine"
    );
    assert_eq!(f.echo(), "ファイルが削除されました");
}

#[test]
fn close_save_missing_goes_untitled_keeps_tab() {
    let d = tmp();
    let f = setup();
    let (id, path) = opened(&f, d.path(), "a\nb\n", "f.txt");
    f.set_text("mine");
    fs::remove_file(&path).unwrap();
    f.dialogs.answer_choose(&[0]);
    f.run(|a| a.request_close_tab(0));
    assert!(f.alive(id));
    assert_eq!(f.cur_path(), None);
    assert!(!path.exists());
    assert_eq!(f.dialogs.choose_count(), 1);
}

#[test]
fn untitled_file_external_edit_ignored() {
    let f = setup();
    let (_, file) = untitled_with_text(&f);
    bump(&file, "outside");
    f.cmd("reload-file");
    assert_eq!(f.texts(), ["memo text"]);
    assert_eq!(f.dialogs.choose_count(), 0);
    f.set_text("memo text2");
    f.flush();
    assert_eq!(fs::read_to_string(&file).unwrap(), "memo text2");
}

// ---- 自動保存 ----

fn memo_files(data: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = fs::read_dir(data)
        .map(|r| {
            r.filter_map(|e| e.ok())
                .map(|e| e.path())
                .filter(|p| {
                    p.file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|n| n.starts_with("memo-") && n.ends_with(".txt"))
                })
                .collect()
        })
        .unwrap_or_default();
    v.sort();
    v
}

#[test]
fn autosave_creates_updates_and_deletes() {
    let f = setup();
    f.restore();
    assert!(memo_files(&f.data).is_empty()); // 空の無名タブにはファイルを作らない
    f.set_text("hello");
    // 1 秒たつまでは書かない。待つタブのために timer が掛かっている
    f.run(|a| {
        let now = a.now_ms();
        a.autosave_at(now);
    });
    assert!(memo_files(&f.data).is_empty());
    assert!(f.app.borrow().armed_deadline.is_some());
    // 1 秒後に作る
    f.run(|a| {
        let now = a.now_ms();
        a.autosave_at(now + 1500);
    });
    let files = memo_files(&f.data);
    assert_eq!(files.len(), 1);
    assert_eq!(fs::read_to_string(&files[0]).unwrap(), "hello");
    assert_eq!(f.cur_untitled().as_deref(), Some(files[0].as_path()));
    assert!(f.app.borrow().armed_deadline.is_none());
    // 変更すると更新する (同じファイル)
    f.set_text("hello2");
    f.run(|a| {
        let now = a.now_ms();
        a.autosave_at(now + 1500);
    });
    assert_eq!(memo_files(&f.data), files);
    assert_eq!(fs::read_to_string(&files[0]).unwrap(), "hello2");
    // 閉じると削除する
    f.dialogs.answer_choose(&[0]);
    f.run(|a| a.request_close_tab(0));
    assert!(memo_files(&f.data).is_empty());
}

#[test]
fn autosave_never_for_named_tabs() {
    let d = tmp();
    let f = setup();
    f.restore();
    let (_, path) = opened(&f, d.path(), "a", "f.txt");
    f.set_text("changed");
    f.run(|a| {
        let now = a.now_ms();
        a.autosave_at(now + 5000);
    });
    assert!(memo_files(&f.data).is_empty());
    assert_eq!(fs::read_to_string(&path).unwrap(), "a");
    assert!(!f.app.borrow().tabs[0].ed.has_pending_autosave());
}

#[cfg(unix)]
#[test]
fn autosave_oserror_does_not_propagate() {
    use std::os::unix::fs::PermissionsExt;
    let f = setup();
    f.restore();
    let data = f.data.clone();
    fs::set_permissions(&data, fs::Permissions::from_mode(0o500)).unwrap();
    let writable = fs::write(data.join("probe"), "x").is_ok();
    if writable {
        // root などで権限が効かない環境では確かめられない
        fs::set_permissions(&data, fs::Permissions::from_mode(0o700)).unwrap();
        return;
    }
    f.set_text("hello");
    f.flush(); // 例外にならない
    assert!(f.echo().starts_with("自動保存できません: "), "{}", f.echo());
    assert_eq!(f.texts(), ["hello"]);
    f.run(|a| a.set_echo(""));
    f.run(|a| a.save_session_now());
    assert!(
        f.app
            .borrow()
            .echo_message()
            .starts_with("セッションを保存できません: "),
        "{}",
        f.app.borrow().echo_message()
    );
    // 名前を付けて保存は、データの場所に書けなくても完了する
    let d = tmp();
    let q = p(d.path(), "saved.txt");
    f.dialogs.answer_save(Some(&q));
    f.cmd("write-file");
    fs::set_permissions(&data, fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(fs::read_to_string(&q).unwrap(), "hello");
    assert_eq!(f.cur_path().as_deref(), Some(q.as_path()));
}

// ---- 二重起動の防止 ----

#[test]
fn instance_request_opens_files_and_raises() {
    use memo_core::instance::{self, Config, Request, Server};
    use memo_core::osdep::Env;

    let base = tempfile::Builder::new().prefix("mi").tempdir().unwrap();
    fs::create_dir(base.path().join("rt")).unwrap();
    fs::create_dir(base.path().join("data")).unwrap();
    let config = Config {
        os: Os::current(),
        env: Env::new(base.path().join("home"))
            .with("RMEMO_DIR", base.path().join("data").to_str().unwrap())
            .with("XDG_RUNTIME_DIR", base.path().join("rt").to_str().unwrap()),
        user: "tester".into(),
        temp_dir: base.path().join("tmp"),
        uid: None,
        single_instance: None,
    };
    let d = tmp();
    let file = p(d.path(), "from_second.txt");
    fs::write(&file, "second launch").unwrap();

    let f = setup();
    f.restore();
    let server = Server::start(&config).unwrap();
    f.run(|a| a.start_instance_server(server));
    // 2 つ目の起動から届く
    let msg = instance::build_message(&[OpenTarget::from_arg(&file)], Some(d.path()));
    let cfg = config.clone();
    let sender = std::thread::spawn(move || instance::send(&cfg, &msg));
    let mut got = false;
    for _ in 0..300 {
        if f.run(|a| a.poll_instance()) {
            got = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(got, "要求が届かなかった");
    assert!(sender.join().unwrap());
    assert_eq!(f.texts(), ["second launch"]);
    assert_eq!(f.cur_path().as_deref(), Some(file.as_path()));
    // ファイルが無ければ前面に出すだけ
    f.run(|a| a.handle_request(Request::Activate));
    assert_eq!(f.n_tabs(), 1);
    // RMEMO_SINGLE_INSTANCE=0 で無効
    assert!(!instance::enabled(Some("0")));
    assert!(Config::from_process().enabled() || std::env::var("RMEMO_SINGLE_INSTANCE").is_ok());
}
