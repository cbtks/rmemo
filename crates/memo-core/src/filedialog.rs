//! ファイルのダイアログ (開く、名前を付けて保存) の状態と決めるときの規則。GUI に依存しない
//! (元の版の `tkui/filedialog.py` の、画面に依らない部分)。
//!
//! 「ローカル」と「リモート」のタブを持つ。ファイル名の欄、種類、状態の表示は、タブの外の共通の部品。
//! 画面 (rmemo の Slint) は、操作をこのモデルのメソッドに渡し、状態を読んで映す。
//! 上書きの確認のような、ダイアログを出す必要のある決定は `Outcome::Confirm` で返す
//! (画面が尋ねて、はいなら `finish_local` を呼ぶ)。
//!
//! リモートのタブは S13b で足す (今は状態の表示に「まだ使えません」と出すだけ)。

use std::path::{Path, PathBuf};

use crate::localfs::{self, Entry};
use crate::location::DocPath;
use crate::osdep::{Env, Os};
use crate::storage::{PlaceTab, RemoteLast};

/// 上書きの確認のボタン (元の `OVERWRITE_BUTTONS`)。取り消しにあたるのは `OVERWRITE_CANCEL`。
pub const OVERWRITE_BUTTONS: [&str; 2] = ["上書き", "キャンセル"];
pub const OVERWRITE_CANCEL: usize = 1;
pub const OVERWRITE_MESSAGE: &str = "上書きしますか?";
/// リモートのタブの状態の表示 (S13b で作るまで)。
pub const REMOTE_PENDING: &str = "リモートのタブはまだ使えません";

/// 開くか、名前を付けて保存か。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Open,
    Save,
}

/// 種類 (ローカルのタブだけに効く)。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// テキスト ファイル (*.txt)
    Text,
    /// すべてのファイル (*.*)
    All,
}

impl Kind {
    pub const LABELS: [&'static str; 2] = ["テキスト ファイル (*.txt)", "すべてのファイル (*.*)"];

    pub fn label(self) -> &'static str {
        match self {
            Kind::Text => Self::LABELS[0],
            Kind::All => Self::LABELS[1],
        }
    }

    pub fn from_label(s: &str) -> Option<Kind> {
        [Kind::Text, Kind::All].into_iter().find(|k| k.label() == s)
    }

    /// 一覧を絞るパターン。
    pub fn pattern(self) -> Option<&'static str> {
        match self {
            Kind::Text => Some("*.txt"),
            Kind::All => None,
        }
    }
}

/// 一覧の 1 行 (名前、ディレクトリか)。先頭は `..`。
pub type Row = (String, bool);

/// 決めたり、一覧を開いたりした結果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// ダイアログは開いたまま (理由は状態の表示)。
    Stay,
    /// 上書きの確認が要る。はいなら `finish_local` を呼ぶ。
    Confirm(PathBuf),
    /// 決まった。
    Done(DocPath),
}

/// ダイアログを開くときの初めの状態。
#[derive(Debug, Clone, Default)]
pub struct Init {
    /// ファイル名の欄の初めの値。
    pub name: String,
    /// 初めのタブ (None なら最後の状態)。
    pub start_tab: Option<PlaceTab>,
    /// ローカルの初めの場所 (None なら最後の状態)。
    pub start_dir: Option<PathBuf>,
}

pub struct FileDialog {
    mode: Mode,
    os: Os,
    env: Env,
    kind: Kind,
    tab: PlaceTab,
    /// 最後に処理したタブ (同じタブへの切り替えは二重に処理しない)。
    handled_tab: Option<PlaceTab>,
    /// ダイアログを開いている間の記憶 (閉じるときに `RemoteLast` として返す)。
    place: RemoteLast,
    cwd: Option<PathBuf>,
    shown: Vec<Row>,
    name: String,
    /// 種類が「テキスト」のとき、ファイル名の欄から外した .txt: (欄に出した名前, 元の名前)。
    stripped: Option<(String, String)>,
    /// 場所の欄。
    dir_text: String,
    drives: Vec<String>,
    drive: String,
    status: [String; 2],
}

fn tab_index(t: PlaceTab) -> usize {
    match t {
        PlaceTab::Local => 0,
        PlaceTab::Remote => 1,
    }
}

impl FileDialog {
    /// 開く。ローカルの一覧は同期で取る。`last` は最後の状態 (`session.json` の `remote_last`)。
    pub fn new(mode: Mode, os: Os, env: Env, last: Option<&RemoteLast>, init: Init) -> FileDialog {
        let place = last.cloned().unwrap_or_default();
        let mut d = FileDialog {
            mode,
            os,
            kind: if mode == Mode::Open {
                Kind::All
            } else {
                Kind::Text
            },
            tab: PlaceTab::Local,
            handled_tab: None,
            place,
            cwd: None,
            shown: Vec::new(),
            name: init.name,
            stripped: None,
            dir_text: String::new(),
            drives: localfs::drives(os),
            drive: String::new(),
            env,
            status: [String::new(), String::new()],
        };
        // 覚えている場所が無い (別の OS が書いた値など) なら Documents、ホームの順
        let docs = d.env.home.join("Documents");
        let place_dir = d.place.local_dir.as_ref().map(PathBuf::from);
        let first = localfs::initial_dir(
            &[
                init.start_dir.as_deref(),
                place_dir.as_deref(),
                Some(docs.as_path()),
            ],
            &d.env,
        );
        if !d.list_local(Some(&first.to_string_lossy())) {
            let home = d.env.home.to_string_lossy().into_owned();
            d.list_local(Some(&home));
        }
        d.select_tab(init.start_tab.unwrap_or(d.place.tab));
        d
    }

    // ---- 状態の読み出し ----
    pub fn mode(&self) -> Mode {
        self.mode
    }
    pub fn os(&self) -> Os {
        self.os
    }
    pub fn kind(&self) -> Kind {
        self.kind
    }
    pub fn tab(&self) -> PlaceTab {
        self.tab
    }
    pub fn cwd(&self) -> Option<&Path> {
        self.cwd.as_deref()
    }
    /// 表示中のタブの一覧の各行。リモートのタブは S13b まで空。
    pub fn shown(&self) -> &[Row] {
        if self.tab == PlaceTab::Local {
            &self.shown
        } else {
            &[]
        }
    }
    /// 一覧の表示用の文字列 (ディレクトリは末尾に区切りの文字。`..` は付けない)。
    pub fn display_rows(&self) -> Vec<String> {
        self.shown()
            .iter()
            .map(|(n, d)| {
                if *d && n != ".." {
                    format!("{n}{}", std::path::MAIN_SEPARATOR)
                } else {
                    n.clone()
                }
            })
            .collect()
    }
    pub fn name(&self) -> &str {
        &self.name
    }
    pub fn dir_text(&self) -> &str {
        &self.dir_text
    }
    /// 場所の欄をユーザーが書き換えた。
    pub fn set_dir_text(&mut self, text: &str) {
        self.dir_text = text.to_string();
    }
    /// 種類の欄を出すか (ローカルのタブだけ)。
    pub fn type_visible(&self) -> bool {
        self.tab == PlaceTab::Local
    }
    /// ドライブの欄を出すか (Windows のローカルのタブ)。
    pub fn drive_visible(&self) -> bool {
        self.os == Os::Windows
    }
    pub fn drives(&self) -> &[String] {
        &self.drives
    }
    /// 今の場所のドライブ。
    pub fn drive(&self) -> &str {
        &self.drive
    }
    /// 表示中のタブの状態の表示。
    pub fn status(&self) -> &str {
        &self.status[tab_index(self.tab)]
    }
    /// 閉じるときに覚える状態 (`tab` を今のタブにして返す)。
    pub fn last_place(&self) -> RemoteLast {
        let mut p = self.place.clone();
        p.tab = self.tab;
        p
    }

    fn set_status(&mut self, tab: PlaceTab, text: impl Into<String>) {
        self.status[tab_index(tab)] = text.into();
    }

    /// ドライブの一覧を差し替える (テスト用。`drive` は今の場所から取り直す)。
    pub fn set_drives(&mut self, drives: Vec<String>) {
        self.drives = drives;
        if let Some(c) = &self.cwd {
            self.drive = localfs::drive_of(self.os, &c.to_string_lossy());
        }
    }

    // ---- タブ ----
    pub fn select_tab(&mut self, tab: PlaceTab) {
        self.tab = tab;
        if self.handled_tab == Some(tab) {
            return;
        }
        self.handled_tab = Some(tab);
        self.place.tab = tab;
        match tab {
            // テキストなら .txt を外して出す
            PlaceTab::Local => {
                let n = self.name.clone();
                self.set_local_name(&n);
            }
            // リモートでは名前をそのまま使う (外した .txt を戻す)。S13b: ここで一覧を取る
            PlaceTab::Remote => {
                self.restore_full_name();
                if self.status[1].is_empty() {
                    self.status[1] = REMOTE_PENDING.to_string();
                }
            }
        }
    }

    /// 次のタブ (Ctrl+Tab)。`back` なら前のタブ (Ctrl+Shift+Tab)。
    pub fn cycle_tab(&mut self, back: bool) {
        let _ = back; // タブは 2 つなので、どちらも切り替えるだけ
        let next = match self.tab {
            PlaceTab::Local => PlaceTab::Remote,
            PlaceTab::Remote => PlaceTab::Local,
        };
        self.select_tab(next);
    }

    // ---- ファイル名の欄 (ローカルのタブ。種類が「テキスト」のとき .txt を外して出す) ----

    /// 欄をユーザーが書き換えた。
    pub fn set_name(&mut self, name: &str) {
        self.name = name.to_string();
    }

    /// ローカルのタブの欄に `name` を入れる。種類がテキストで末尾が .txt (大文字小文字を区別しない)
    /// なら外して出し、(外した名前, 元の名前) を覚える。`.txt` だけの名前は外さない。
    fn set_local_name(&mut self, name: &str) {
        let n = name.len();
        if self.kind == Kind::Text
            && n > 4
            && name.is_char_boundary(n - 4)
            && name[n - 4..].eq_ignore_ascii_case(".txt")
        {
            let stem = name[..n - 4].to_string();
            self.stripped = Some((stem.clone(), name.to_string()));
            self.name = stem;
        } else {
            self.stripped = None;
            self.name = name.to_string();
        }
    }

    /// 欄が外した名前のままなら、元の名前 (.txt 付き) に戻す。
    fn restore_full_name(&mut self) {
        if let Some((stem, full)) = self.stripped.take()
            && self.name == stem
        {
            self.name = full;
        }
    }

    /// 決定に使うファイル名。欄が外した名前のままなら元の名前。
    fn local_name(&self) -> String {
        if let Some((stem, full)) = &self.stripped
            && self.name == *stem
        {
            return full.clone();
        }
        self.name.trim().to_string()
    }

    // ---- ローカルのタブ ----

    /// 種類を選び、一覧を取り直す。
    pub fn set_type(&mut self, kind: Kind) {
        let old = std::mem::replace(&mut self.kind, kind);
        if old != kind && self.tab == PlaceTab::Local {
            if kind == Kind::All {
                self.restore_full_name();
            } else {
                let n = self.name.clone();
                self.set_local_name(&n);
            }
        }
        if let Some(c) = self.cwd.clone() {
            self.list_local(Some(&c.to_string_lossy()));
        }
    }

    /// ドライブ (`C:\` など) の根を表示する。開けなければ、欄を今の場所のドライブに戻して false。
    pub fn set_drive(&mut self, drive: &str) -> bool {
        self.drive = drive.to_string();
        if self.list_local(Some(drive)) {
            return true;
        }
        if let Some(c) = &self.cwd {
            self.drive = localfs::drive_of(self.os, &c.to_string_lossy());
        }
        false
    }

    /// `path` (None なら「場所」の欄) のディレクトリの一覧を表示する。
    ///
    /// 場所の欄の解釈は `localfs::resolve_dir` (空ならホーム、`~` を展開、相対は今の場所から)。
    /// 無い・ディレクトリでない・読めないときは状態の表示に理由を出し、一覧を変えずに false。
    pub fn list_local(&mut self, path: Option<&str>) -> bool {
        let text = path.map_or_else(|| self.dir_text.clone(), str::to_string);
        let base = self.cwd.clone().unwrap_or_else(|| self.env.home.clone());
        let d = match localfs::resolve_dir(&text, &base, &self.env) {
            Ok(d) => d,
            Err(e) => {
                let shown = if e.path.as_os_str().is_empty() {
                    text.clone()
                } else {
                    e.path.to_string_lossy().into_owned()
                };
                let msg = localfs::describe_error(&e.err, &shown);
                self.set_status(PlaceTab::Local, msg);
                return false;
            }
        };
        let entries = match localfs::listdir(&d, self.kind.pattern(), self.os) {
            Ok(v) => v,
            Err(e) => {
                let msg = localfs::describe_error(&e, &d.to_string_lossy());
                self.set_status(PlaceTab::Local, msg);
                return false;
            }
        };
        self.shown = std::iter::once(("..".to_string(), true))
            .chain(
                entries
                    .into_iter()
                    .map(|Entry { name, is_dir }| (name, is_dir)),
            )
            .collect();
        let s = d.to_string_lossy().into_owned();
        self.dir_text = s.clone();
        self.drive = localfs::drive_of(self.os, &s);
        self.place.local_dir = Some(s.clone());
        self.cwd = Some(d);
        self.set_status(PlaceTab::Local, s);
        true
    }

    /// 一覧の `index` の行を選んだ (クリック、矢印)。ファイルならファイル名の欄に入れる。
    pub fn select(&mut self, index: usize) {
        if self.tab != PlaceTab::Local {
            return;
        }
        if let Some((name, false)) = self.shown.get(index).cloned() {
            self.set_local_name(&name);
        }
    }

    /// 一覧の `index` の行を開く: ディレクトリなら移動、ファイルなら (開くなら) 決定。
    pub fn activate(&mut self, index: usize) -> Outcome {
        if self.tab != PlaceTab::Local {
            return Outcome::Stay; // S13b: リモートの一覧
        }
        let Some((name, is_dir)) = self.shown.get(index).cloned() else {
            return Outcome::Stay;
        };
        let Some(cwd) = self.cwd.clone() else {
            return Outcome::Stay;
        };
        if is_dir {
            let target = if name == ".." {
                // ドライブの根 (UNC の \\server\share\ を含む) ではそのまま
                let cs = cwd.to_string_lossy().to_lowercase();
                let root = localfs::drive_of(self.os, &cs).to_lowercase();
                if !root.is_empty() && cs == root {
                    cwd
                } else {
                    cwd.parent().map_or(cwd.clone(), Path::to_path_buf)
                }
            } else {
                cwd.join(&name)
            };
            self.list_local(Some(&target.to_string_lossy()));
            Outcome::Stay
        } else {
            self.set_local_name(&name);
            if self.mode == Mode::Open {
                self.accept() // 欄は .txt を外していても、元の名前のファイルを開く
            } else {
                Outcome::Stay
            }
        }
    }

    /// 「開く」「保存」。表示中のタブで決める。
    pub fn accept(&mut self) -> Outcome {
        match self.tab {
            PlaceTab::Local => self.accept_local(),
            PlaceTab::Remote => {
                self.set_status(PlaceTab::Remote, REMOTE_PENDING); // S13b
                Outcome::Stay
            }
        }
    }

    fn enter_dir(&mut self, path: &Path) -> Outcome {
        if self.list_local(Some(&path.to_string_lossy())) {
            self.name.clear();
            self.stripped = None;
        }
        Outcome::Stay
    }

    fn accept_local(&mut self) -> Outcome {
        let name = self.local_name();
        if name.is_empty() {
            self.set_status(PlaceTab::Local, "ファイル名を入力してください");
            return Outcome::Stay;
        }
        let cwd = self.cwd.clone().unwrap_or_else(|| self.env.home.clone());
        // 絶対パスなら場所の欄より優先する
        let mut path = localfs::target_path(&name, &cwd, &self.env);
        if path.is_dir() {
            return self.enter_dir(&path); // ディレクトリならその中へ
        }
        if self.mode == Mode::Save {
            path = localfs::complete_txt(&path, self.kind == Kind::Text);
            if path.is_dir() {
                return self.enter_dir(&path);
            }
        }
        // 決めてから正規化する (Windows では末尾の '.' や空白が落ちる。OS が作る名前と同じになる)
        let mut fin = localfs::abspath(&path);
        if self.mode == Mode::Open {
            if !fin.is_file() && self.kind == Kind::Text && !name.to_lowercase().ends_with(".txt") {
                let with =
                    localfs::abspath(&PathBuf::from(format!("{}.txt", path.to_string_lossy())));
                if with.is_file() {
                    fin = with; // テキストなら .txt を省いて開ける (保存と同じ)
                }
            }
            if !fin.is_file() {
                let msg = format!("見つかりません: {}", fin.display());
                self.set_status(PlaceTab::Local, msg);
                return Outcome::Stay;
            }
        } else {
            let parent = fin.parent().map(Path::to_path_buf).unwrap_or_default();
            if !parent.is_dir() {
                let msg = format!("フォルダーがありません: {}", parent.display());
                self.set_status(PlaceTab::Local, msg);
                return Outcome::Stay;
            }
            if fin.exists() {
                if !fin.is_file() {
                    let msg = format!("ファイルではありません: {}", fin.display());
                    self.set_status(PlaceTab::Local, msg);
                    return Outcome::Stay;
                }
                return Outcome::Confirm(fin);
            }
        }
        self.finish_local(&fin)
    }

    /// ローカルのパスに決める (上書きの確認の後も、これを呼ぶ)。覚える場所は、決めたファイルのある場所。
    pub fn finish_local(&mut self, path: &Path) -> Outcome {
        self.place.tab = PlaceTab::Local;
        self.tab = PlaceTab::Local;
        self.place.local_dir = path.parent().map(|p| p.to_string_lossy().into_owned());
        Outcome::Done(DocPath::Local(path.to_path_buf()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    struct T {
        _tmp: tempfile::TempDir,
        work: PathBuf,
        env: Env,
    }

    fn t() -> T {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path().canonicalize().unwrap();
        let work = base.join("work");
        let home = base.join("home");
        fs::create_dir(&work).unwrap();
        fs::create_dir(&home).unwrap();
        T {
            work,
            env: Env::new(home),
            _tmp: tmp,
        }
    }

    impl T {
        fn file(&self, rel: &str) {
            let p = self.work.join(rel);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, "x").unwrap();
        }
        fn dir(&self, rel: &str) {
            fs::create_dir_all(self.work.join(rel)).unwrap();
        }
        fn dlg(&self, mode: Mode, name: &str) -> FileDialog {
            FileDialog::new(
                mode,
                Os::Linux,
                self.env.clone(),
                None,
                Init {
                    name: name.into(),
                    start_dir: Some(self.work.clone()),
                    ..Init::default()
                },
            )
        }
    }

    fn names(d: &FileDialog) -> Vec<String> {
        d.shown().iter().map(|(n, _)| n.clone()).collect()
    }

    fn done(o: Outcome) -> PathBuf {
        match o {
            Outcome::Done(DocPath::Local(p)) => p,
            o => panic!("決まっていない: {o:?}"),
        }
    }

    #[test]
    fn listing_parent_first_then_dirs() {
        let t = t();
        t.file("b.txt");
        t.file("A.md");
        t.dir("sub");
        t.dir("Zdir");
        let d = t.dlg(Mode::Open, "");
        assert_eq!(d.tab(), PlaceTab::Local);
        assert_eq!(d.cwd(), Some(t.work.as_path()));
        assert_eq!(
            d.shown(),
            [
                ("..".to_string(), true),
                ("sub".to_string(), true),
                ("Zdir".to_string(), true),
                ("A.md".to_string(), false),
                ("b.txt".to_string(), false)
            ]
        );
        let sep = std::path::MAIN_SEPARATOR;
        assert_eq!(
            d.display_rows(),
            [
                "..".to_string(),
                format!("sub{sep}"),
                format!("Zdir{sep}"),
                "A.md".into(),
                "b.txt".into()
            ]
        );
        assert_eq!(d.dir_text(), t.work.to_str().unwrap());
        assert_eq!(d.status(), t.work.to_str().unwrap());
    }

    #[test]
    fn activate_moves_and_open_accepts() {
        let t = t();
        t.file("sub/inner.txt");
        let mut d = t.dlg(Mode::Open, "");
        assert_eq!(d.activate(1), Outcome::Stay); // sub へ
        assert_eq!(d.cwd(), Some(t.work.join("sub").as_path()));
        assert_eq!(names(&d), ["..", "inner.txt"]);
        d.activate(0); // ..
        assert_eq!(d.cwd(), Some(t.work.as_path()));
        d.activate(1);
        let o = d.activate(1); // 開くではファイルで決定
        assert_eq!(done(o), t.work.join("sub/inner.txt"));
    }

    #[test]
    fn activate_file_in_save_only_fills_name() {
        let t = t();
        t.file("a.txt");
        let mut d = t.dlg(Mode::Save, "");
        assert_eq!(d.activate(1), Outcome::Stay);
        assert_eq!(d.name(), "a"); // テキストなので .txt を外す
    }

    #[test]
    fn location_field() {
        let t = t();
        t.file("a.txt");
        t.dir("sub");
        fs::create_dir(t.env.home.join("docs")).unwrap();
        let mut d = t.dlg(Mode::Open, "");
        let go = |d: &mut FileDialog, s: &str| {
            d.set_dir_text(s);
            d.list_local(None)
        };
        assert!(go(&mut d, "sub")); // 相対は今の場所から
        assert_eq!(d.cwd(), Some(t.work.join("sub").as_path()));
        assert!(go(&mut d, ".."));
        assert_eq!(d.cwd(), Some(t.work.as_path()));
        assert!(go(&mut d, "~"));
        assert_eq!(d.cwd(), Some(t.env.home.as_path()));
        assert!(go(&mut d, "~/docs"));
        assert_eq!(d.cwd(), Some(t.env.home.join("docs").as_path()));
        assert!(go(&mut d, "")); // 空ならホーム
        assert_eq!(d.cwd(), Some(t.env.home.as_path()));
        d.list_local(Some(t.work.to_str().unwrap()));
        let before = d.shown().to_vec();
        assert!(!go(&mut d, "nope")); // 無い場所: 理由を出し、一覧は変えない
        assert!(d.status().contains("見つかりません"));
        assert_eq!(d.cwd(), Some(t.work.as_path()));
        assert_eq!(d.shown(), before);
        assert!(!go(&mut d, "a.txt")); // ディレクトリでない
        assert!(d.status().contains("フォルダーではありません"));
    }

    #[test]
    fn absolute_name_overrides_location() {
        let t = t();
        let other = t.work.parent().unwrap().join("other");
        fs::create_dir(&other).unwrap();
        fs::write(other.join("x.txt"), "x").unwrap();
        let mut d = t.dlg(Mode::Open, "");
        d.set_name(other.join("x.txt").to_str().unwrap());
        assert_eq!(done(d.accept()), other.join("x.txt"));
        let mut d = t.dlg(Mode::Save, "");
        d.set_name(other.join("new.txt").to_str().unwrap());
        assert_eq!(done(d.accept()), other.join("new.txt"));
    }

    #[test]
    fn open_missing_file_shows_error_and_stays() {
        let t = t();
        let mut d = t.dlg(Mode::Open, "");
        d.set_name("nope.txt");
        assert_eq!(d.accept(), Outcome::Stay);
        assert_eq!(
            d.status(),
            format!("見つかりません: {}", t.work.join("nope.txt").display())
        );
        d.set_name("");
        assert_eq!(d.accept(), Outcome::Stay);
        assert_eq!(d.status(), "ファイル名を入力してください");
    }

    #[test]
    fn save_overwrite_needs_confirmation() {
        let t = t();
        t.file("a.txt");
        let mut d = t.dlg(Mode::Save, "a.txt");
        let o = d.accept();
        assert_eq!(o, Outcome::Confirm(t.work.join("a.txt")));
        assert_eq!(
            done(d.finish_local(&t.work.join("a.txt"))),
            t.work.join("a.txt")
        );
        assert_eq!(OVERWRITE_BUTTONS, ["上書き", "キャンセル"]);
        assert_eq!(OVERWRITE_BUTTONS[OVERWRITE_CANCEL], "キャンセル");
    }

    #[test]
    fn save_txt_rule() {
        let t = t();
        for (kind, typed, expect) in [
            (Kind::Text, "foo", "foo.txt"),
            (Kind::Text, "foo.md", "foo.md"),
            (Kind::Text, "foo.txt", "foo.txt"),
            (Kind::All, "foo", "foo"),
            (Kind::All, "foo.txt", "foo.txt"),
        ] {
            let mut d = t.dlg(Mode::Save, "");
            d.set_type(kind);
            d.set_name(typed);
            assert_eq!(done(d.accept()), t.work.join(expect), "{typed}");
        }
    }

    #[test]
    fn save_suggested_name_is_kept() {
        let t = t();
        let mut d = t.dlg(Mode::Save, "no_extension.txt");
        assert_eq!(d.name(), "no_extension");
        assert_eq!(done(d.accept()), t.work.join("no_extension.txt"));
    }

    #[test]
    fn save_asks_before_overwriting_added_extension() {
        let t = t();
        t.file("foo.txt");
        let mut d = t.dlg(Mode::Save, "foo");
        assert_eq!(d.accept(), Outcome::Confirm(t.work.join("foo.txt")));
    }

    #[test]
    fn save_directory_name_moves_into_it() {
        let t = t();
        t.dir("sub");
        let mut d = t.dlg(Mode::Save, "sub");
        assert_eq!(d.accept(), Outcome::Stay);
        assert_eq!(d.cwd(), Some(t.work.join("sub").as_path()));
        assert_eq!(d.name(), "");
    }

    #[test]
    fn save_missing_parent_is_an_error() {
        let t = t();
        let mut d = t.dlg(Mode::Save, "nope/x.txt");
        assert_eq!(d.accept(), Outcome::Stay);
        assert!(d.status().starts_with("フォルダーがありません: "));
    }

    #[test]
    fn save_name_of_directory_with_extension_moves_into_it() {
        let t = t();
        t.dir("d.txt");
        let mut d = t.dlg(Mode::Save, "");
        d.set_type(Kind::All);
        // 拡張子があっても、ディレクトリならその中へ移る
        d.set_name("d.txt");
        assert_eq!(d.accept(), Outcome::Stay);
        assert_eq!(d.cwd(), Some(t.work.join("d.txt").as_path()));
    }

    #[test]
    fn save_remembers_directory() {
        let t = t();
        t.dir("sub");
        let mut d = t.dlg(Mode::Save, "sub/x.txt");
        let p = done(d.accept());
        assert_eq!(p, t.work.join("sub/x.txt"));
        let last = d.last_place();
        assert_eq!(last.tab, PlaceTab::Local);
        assert_eq!(last.local_dir.as_deref(), t.work.join("sub").to_str());
        // 次のダイアログはその場所から
        let d = FileDialog::new(
            Mode::Open,
            Os::Linux,
            t.env.clone(),
            Some(&last),
            Init::default(),
        );
        assert_eq!(d.cwd(), Some(t.work.join("sub").as_path()));
    }

    #[test]
    fn type_defaults() {
        let t = t();
        let d = t.dlg(Mode::Open, "");
        assert_eq!(d.kind(), Kind::All);
        let d = t.dlg(Mode::Save, "");
        assert_eq!(d.kind(), Kind::Text);
        assert_eq!(Kind::Text.label(), "テキスト ファイル (*.txt)");
        assert_eq!(Kind::All.label(), "すべてのファイル (*.*)");
        assert_eq!(Kind::from_label("すべてのファイル (*.*)"), Some(Kind::All));
        assert_eq!(Kind::from_label("x"), None);
    }

    #[test]
    fn type_text_hides_other_files() {
        let t = t();
        for n in ["a.txt", "B.TXT", "c.md", "noext"] {
            t.file(n);
        }
        t.dir("sub");
        let mut d = t.dlg(Mode::Open, "");
        assert_eq!(names(&d), ["..", "sub", "a.txt", "B.TXT", "c.md", "noext"]);
        d.set_type(Kind::Text);
        assert_eq!(names(&d), ["..", "sub", "a.txt", "B.TXT"]);
        d.set_type(Kind::All);
        assert_eq!(d.shown().len(), 6);
    }

    #[test]
    fn type_box_only_on_local_tab() {
        let t = t();
        let mut d = t.dlg(Mode::Open, "");
        assert!(d.type_visible());
        d.select_tab(PlaceTab::Remote);
        assert!(!d.type_visible());
        d.select_tab(PlaceTab::Local);
        assert!(d.type_visible());
    }

    #[test]
    fn drive_box_on_windows() {
        let t = t();
        t.dir("d1");
        t.dir("d2");
        t.file("d2/in.txt");
        let mut d = FileDialog::new(
            Mode::Open,
            Os::Windows,
            t.env.clone(),
            None,
            Init {
                start_dir: Some(t.work.clone()),
                ..Init::default()
            },
        );
        assert!(d.drive_visible());
        let (d1, d2) = (t.work.join("d1"), t.work.join("d2"));
        d.set_drives(vec![
            d1.to_str().unwrap().into(),
            d2.to_str().unwrap().into(),
        ]);
        assert_eq!(d.drives().len(), 2);
        // Linux 上のパスにはドライブが無い
        #[cfg(not(windows))]
        assert_eq!(d.drive(), "");
        assert!(d.set_drive(d2.to_str().unwrap()));
        assert_eq!(d.cwd(), Some(d2.as_path()));
        assert!(d.shown().contains(&("in.txt".to_string(), false)));
    }

    #[test]
    fn no_drive_box_outside_windows() {
        let t = t();
        assert!(!t.dlg(Mode::Open, "").drive_visible());
    }

    #[test]
    fn set_drive_failure_keeps_dialog_state() {
        let t = t();
        let mut d = t.dlg(Mode::Open, "");
        let before = d.drive().to_string();
        let missing = t.work.join("missing");
        assert!(!d.set_drive(missing.to_str().unwrap()));
        assert_eq!(d.drive(), before);
        assert_eq!(d.cwd(), Some(t.work.as_path()));
        assert!(d.status().contains("見つかりません"));
    }

    #[test]
    fn windows_up_stops_at_drive_root() {
        let t = t();
        let mut d = FileDialog::new(
            Mode::Open,
            Os::Windows,
            t.env.clone(),
            None,
            Init::default(),
        );
        // Linux 上では実在しないので、通常の親への移動だけ確かめる
        d.list_local(Some(t.work.to_str().unwrap()));
        d.activate(0);
        assert_eq!(d.cwd(), t.work.parent());
    }

    #[test]
    fn tab_names_and_cycle() {
        let t = t();
        let mut d = t.dlg(Mode::Open, "");
        assert_eq!(d.tab(), PlaceTab::Local);
        d.cycle_tab(false);
        assert_eq!(d.tab(), PlaceTab::Remote);
        d.cycle_tab(true);
        assert_eq!(d.tab(), PlaceTab::Local);
    }

    #[test]
    fn status_is_kept_per_tab() {
        let t = t();
        let mut d = t.dlg(Mode::Open, "");
        let local = t.work.to_str().unwrap().to_string();
        assert_eq!(d.status(), local);
        d.select_tab(PlaceTab::Remote);
        assert_eq!(d.status(), REMOTE_PENDING);
        d.select_tab(PlaceTab::Local);
        assert_eq!(d.status(), local);
    }

    #[test]
    fn start_tab_wins_over_last_place() {
        let t = t();
        let last = RemoteLast {
            tab: PlaceTab::Remote,
            ..RemoteLast::default()
        };
        let d = FileDialog::new(
            Mode::Open,
            Os::Linux,
            t.env.clone(),
            Some(&last),
            Init::default(),
        );
        assert_eq!(d.tab(), PlaceTab::Remote);
        let d = FileDialog::new(
            Mode::Open,
            Os::Linux,
            t.env.clone(),
            Some(&last),
            Init {
                start_tab: Some(PlaceTab::Local),
                ..Init::default()
            },
        );
        assert_eq!(d.tab(), PlaceTab::Local);
        assert_eq!(d.last_place().tab, PlaceTab::Local);
    }

    #[test]
    fn missing_local_dir_falls_back_to_documents_then_home() {
        let t = t();
        let last = RemoteLast {
            local_dir: Some(t.work.join("gone").to_string_lossy().into_owned()),
            ..RemoteLast::default()
        };
        let d = FileDialog::new(
            Mode::Open,
            Os::Linux,
            t.env.clone(),
            Some(&last),
            Init::default(),
        );
        assert_eq!(d.cwd(), Some(t.env.home.as_path())); // Documents が無ければホーム
        fs::create_dir(t.env.home.join("Documents")).unwrap();
        let d = FileDialog::new(
            Mode::Open,
            Os::Linux,
            t.env.clone(),
            Some(&last),
            Init::default(),
        );
        assert_eq!(d.cwd(), Some(t.env.home.join("Documents").as_path()));
    }

    /// 別の OS (Windows) が書いた `C:\...` は、Linux では存在しないので無視する (未決事項 4)。
    #[test]
    fn local_dir_written_by_another_os_is_ignored() {
        let t = t();
        let last = RemoteLast {
            local_dir: Some("C:\\Users\\someone\\Documents".into()),
            ..RemoteLast::default()
        };
        let d = FileDialog::new(
            Mode::Open,
            Os::Linux,
            t.env.clone(),
            Some(&last),
            Init::default(),
        );
        assert_eq!(d.cwd(), Some(t.env.home.as_path()));
    }

    #[test]
    fn text_list_click_strips_txt_but_list_keeps_full_names() {
        let t = t();
        for n in ["a.txt", "b.TXT", ".txt", "c.md"] {
            t.file(n);
        }
        let mut d = t.dlg(Mode::Open, "");
        d.set_type(Kind::Text);
        assert!(names(&d).contains(&"a.txt".to_string())); // 一覧は .txt 付きのまま
        let idx = |d: &FileDialog, n: &str| names(d).iter().position(|x| x == n).unwrap();
        let i = idx(&d, "a.txt");
        d.select(i);
        assert_eq!(d.name(), "a");
        let i = idx(&d, "b.TXT");
        d.select(i);
        assert_eq!(d.name(), "b");
        assert_eq!(done(d.accept()), t.work.join("b.TXT")); // 元の名前 (大文字の .TXT) のまま
        let mut d = t.dlg(Mode::Open, "");
        d.set_type(Kind::Text);
        let i = idx(&d, ".txt");
        d.select(i);
        assert_eq!(d.name(), ".txt"); // 外すと空になる名前は外さない
        d.set_type(Kind::All);
        let i = idx(&d, "c.md");
        d.select(i);
        assert_eq!(d.name(), "c.md");
        let i = idx(&d, "a.txt");
        d.select(i);
        assert_eq!(d.name(), "a.txt"); // すべてのファイルなら外さない
    }

    #[test]
    fn text_save_initial_name_strips_only_in_text() {
        let t = t();
        let mut d = t.dlg(Mode::Save, "無題.txt");
        assert_eq!(d.kind(), Kind::Text);
        assert_eq!(d.name(), "無題");
        assert_eq!(done(d.accept()), t.work.join("無題.txt"));
        let d = t.dlg(Mode::Open, "x.txt"); // 開くの既定はすべてのファイル
        assert_eq!(d.kind(), Kind::All);
        assert_eq!(d.name(), "x.txt");
    }

    #[test]
    fn text_type_round_trip() {
        let t = t();
        let mut d = t.dlg(Mode::Save, "memo.txt");
        assert_eq!(d.name(), "memo");
        d.set_type(Kind::All); // 外した名前のままなら元に戻す
        assert_eq!(d.name(), "memo.txt");
        d.set_type(Kind::Text);
        assert_eq!(d.name(), "memo");
        d.set_type(Kind::All);
        d.set_name("other");
        d.set_type(Kind::Text);
        assert_eq!(d.name(), "other"); // .txt で終わらない名前はそのまま
        d.set_name("z.txt");
        d.set_type(Kind::All);
        d.set_type(Kind::Text);
        assert_eq!(d.name(), "z");
        d.set_name("zz"); // 書き換えたら、すべてのファイルにしても元の名前に戻さない
        d.set_type(Kind::All);
        assert_eq!(d.name(), "zz");
    }

    #[test]
    fn text_dotted_name_uses_remembered_full_name() {
        let t = t();
        t.file("a.b.txt");
        let mut d = t.dlg(Mode::Open, "");
        d.set_type(Kind::Text);
        let i = names(&d).iter().position(|x| x == "a.b.txt").unwrap();
        d.select(i);
        assert_eq!(d.name(), "a.b");
        assert_eq!(done(d.accept()), t.work.join("a.b.txt"));
        let mut d = t.dlg(Mode::Save, "a.b.txt");
        assert_eq!(d.name(), "a.b");
        // complete_txt では付かない名前なので、元の名前で上書きの確認になる
        assert_eq!(d.accept(), Outcome::Confirm(t.work.join("a.b.txt")));
    }

    #[test]
    fn text_edited_name_does_not_use_remembered_full_name() {
        let t = t();
        t.file("a.b.txt");
        let mut d = t.dlg(Mode::Save, "");
        let i = names(&d).iter().position(|x| x == "a.b.txt").unwrap();
        d.select(i);
        assert_eq!(d.name(), "a.b");
        d.set_name("a.c"); // 書き換えた: 普通の規則 (拡張子があるので .txt を補わない)
        assert_eq!(done(d.accept()), t.work.join("a.c"));
    }

    #[test]
    fn text_activate_file_in_open_opens_actual_file() {
        let t = t();
        t.file("a.txt");
        let mut d = t.dlg(Mode::Open, "");
        d.set_type(Kind::Text);
        let i = names(&d).iter().position(|x| x == "a.txt").unwrap();
        assert_eq!(done(d.activate(i)), t.work.join("a.txt"));
    }

    #[test]
    fn text_open_can_omit_txt() {
        let t = t();
        t.file("notes.txt");
        t.file("README");
        t.file("README.txt");
        let mut d = t.dlg(Mode::Open, "");
        d.set_type(Kind::Text);
        d.set_name("notes"); // 無いので notes.txt を開く
        assert_eq!(done(d.accept()), t.work.join("notes.txt"));
        let mut d = t.dlg(Mode::Open, "");
        d.set_type(Kind::Text);
        d.set_name("README"); // 入力した名前のファイルがあれば、それを開く
        assert_eq!(done(d.accept()), t.work.join("README"));
        let mut d = t.dlg(Mode::Open, "");
        d.set_type(Kind::Text);
        d.set_name("nope");
        assert_eq!(d.accept(), Outcome::Stay);
        assert_eq!(
            d.status(),
            format!("見つかりません: {}", t.work.join("nope").display())
        );
        d.set_type(Kind::All); // すべてのファイルなら補わない
        d.set_name("notes");
        assert_eq!(d.accept(), Outcome::Stay);
        assert!(d.status().contains("見つかりません"));
    }

    #[test]
    fn text_rule_does_not_touch_remote_tab() {
        let t = t();
        let mut d = t.dlg(Mode::Save, "memo.txt");
        assert_eq!(d.name(), "memo");
        d.select_tab(PlaceTab::Remote); // リモートでは名前をそのまま使う
        assert_eq!(d.name(), "memo.txt");
        d.select_tab(PlaceTab::Local);
        assert_eq!(d.name(), "memo");
    }

    #[test]
    fn open_name_with_multibyte_tail_does_not_panic() {
        let t = t();
        let mut d = t.dlg(Mode::Save, "ああ");
        assert_eq!(d.name(), "ああ");
        d.set_type(Kind::All);
        d.set_type(Kind::Text);
    }
}
