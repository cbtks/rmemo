//! ファイルのダイアログ (開く、名前を付けて保存) の状態と決めるときの規則。GUI に依存しない
//! (元の版の `tkui/filedialog.py` の、画面に依らない部分)。
//!
//! 「ローカル」と「リモート」のタブを持つ。ファイル名の欄、種類、状態の表示は、タブの外の共通の部品。
//! 画面 (rmemo の Slint) は、操作をこのモデルのメソッドに渡し、状態を読んで映す。
//! 上書きの確認のような、ダイアログを出す必要のある決定は `Outcome::Confirm` で返す
//! (画面が尋ねて、はいなら `finish_local` を呼ぶ)。
//!
//! リモートのタブ (接続先、場所、一覧、決めるときの規則) の通信は、画面側 (rmemo) がワーカーで行う。
//! このモデルは、始める前の確認 (`remote_list_request`)、結果の取り込み (`remote_listed`、
//! `remote_checked`)、決める規則 (`accept`) だけを持つ。別の操作が動いているかは、画面側が
//! `set_remote_state` で知らせる。

use std::path::{Path, PathBuf};

use crate::localfs::{self, Entry};
use crate::location::{DocPath, RemoteLocation};
use crate::osdep::{Env, Os};
use crate::remote::worker::BUSY_MSG;
use crate::storage::{PlaceTab, RemoteLast};

/// 上書きの確認のボタン (元の `OVERWRITE_BUTTONS`)。取り消しにあたるのは `OVERWRITE_CANCEL`。
pub const OVERWRITE_BUTTONS: [&str; 2] = ["上書き", "キャンセル"];
pub const OVERWRITE_CANCEL: usize = 1;
pub const OVERWRITE_MESSAGE: &str = "上書きしますか?";
/// リモートの操作ができない (ワーカーに結ばれていない) ときの、リモートのタブの状態の表示。
pub const REMOTE_UNAVAILABLE: &str = "リモートの操作はできません";
/// 接続先の欄が空のとき。
pub const HOST_EMPTY_MSG: &str = "接続先を入力してください";
pub const NAME_EMPTY_MSG: &str = "ファイル名を入力してください";
pub const REMOTE_DIR_MSG: &str = "場所は / で始まる絶対パスにしてください";
pub const CANCELLED_STATUS: &str = "取り消しました";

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

/// 一覧の 1 行 (名前、ディレクトリか)。根でなければ、先頭は `..`。
pub type Row = (String, bool);

/// 一覧の行を作る。`parent` なら先頭に `..` を付ける (根では付けない)。
fn with_parent_row(parent: bool, entries: impl IntoIterator<Item = Row>) -> Vec<Row> {
    parent
        .then(|| ("..".to_string(), true))
        .into_iter()
        .chain(entries)
        .collect()
}

/// 決めたり、一覧を開いたりした結果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// ダイアログは開いたまま (理由は状態の表示)。
    Stay,
    /// 上書きの確認が要る。はいなら `finish_local` を呼ぶ。
    Confirm(PathBuf),
    /// リモートの上書きの確認 (表示は `display_full`)。はいなら `finish_remote` を呼ぶ。
    ConfirmRemote(RemoteLocation),
    /// リモートの `path` の一覧を取る (ディレクトリへ移る)。画面が `remote_list_request` で始める。
    List(String),
    /// リモートの保存先が、サーバーにあるかを調べる。画面が `remote_check_begin` で始め、
    /// 結果を `remote_checked` に渡す。
    Check(RemoteLocation),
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
    /// リモートの初めの場所 (接続先と、そのパスを場所の欄に入れる。None なら最後の状態)。
    pub start_remote: Option<RemoteLocation>,
}

/// リモートの操作の実行の状態 (画面側が、モデルを呼ぶ前に知らせる)。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RemoteState {
    /// 何かのリモートの操作が動いている。
    pub busy: bool,
    /// 動いているのが、このダイアログが始めた操作。
    pub own_running: bool,
    /// そのうち、保存先の存在の確認。
    pub own_is_check: bool,
}

/// 一覧を取る依頼 (`remote_list_request` が返し、画面がワーカーで実行する)。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListReq {
    /// 接続先 (パスは使わない)。
    pub base: RemoteLocation,
    /// 開く場所。None ならホーム。
    pub want: Option<String>,
    /// 一覧を取ったときの接続先の欄の値。
    pub spec: String,
}

/// `[user@]host[#port]` の表記 (元の `host_spec`)。
pub fn host_spec(loc: &RemoteLocation) -> String {
    let host = if loc.host.contains(':') {
        format!("[{}]", loc.host)
    } else {
        loc.host.clone()
    };
    let user = loc.user.as_ref().map_or(String::new(), |u| format!("{u}@"));
    let port = loc.port.map_or(String::new(), |p| format!("#{p}"));
    format!("{user}{host}{port}")
}

/// `posixpath.join`。
fn posix_join(a: &str, b: &str) -> String {
    if b.starts_with('/') {
        b.to_string()
    } else if a.is_empty() || a.ends_with('/') {
        format!("{a}{b}")
    } else {
        format!("{a}/{b}")
    }
}

/// `posixpath.dirname`。
fn posix_dirname(p: &str) -> String {
    let i = p.rfind('/').map_or(0, |i| i + 1);
    let head = &p[..i];
    if !head.is_empty() && head.bytes().any(|b| b != b'/') {
        head.trim_end_matches('/').to_string()
    } else {
        head.to_string()
    }
}

/// `posixpath.basename`。
fn posix_basename(p: &str) -> &str {
    &p[p.rfind('/').map_or(0, |i| i + 1)..]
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
    /// ローカルのタブの場所の欄。
    dir_text: String,
    // ---- リモートのタブ ----
    /// 接続先の欄。
    host_text: String,
    hosts: Vec<String>,
    /// リモートのタブの場所の欄。
    rdir_text: String,
    rcwd: Option<String>,
    rshown: Vec<Row>,
    /// 一覧を取ったときの接続先の欄の値。
    listed_spec: Option<String>,
    /// 画面に出したか (出す前は自動で接続しない)。
    visible: bool,
    /// リモートのタブを初めて表示したときの一覧を済ませたか。
    auto_done: bool,
    /// 決めるために、このダイアログが始めた操作を取り消す。
    drop_own: bool,
    rs: RemoteState,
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
        let mut place = last.cloned().unwrap_or_default();
        if let Some(r) = &init.start_remote {
            place.host = Some(host_spec(r));
            place.dir = Some(r.path.clone());
        }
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
            host_text: String::new(),
            hosts: Vec::new(),
            rdir_text: String::new(),
            rcwd: None,
            rshown: Vec::new(),
            listed_spec: None,
            visible: false,
            auto_done: false,
            drop_own: false,
            rs: RemoteState::default(),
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
        d.host_text = d.place.host.clone().unwrap_or_default();
        d.rdir_text = if d.place.host.is_some() {
            d.place.dir.clone().unwrap_or_default()
        } else {
            String::new()
        };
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
    /// 表示中のタブの一覧の各行。
    pub fn shown(&self) -> &[Row] {
        if self.tab == PlaceTab::Local {
            &self.shown
        } else {
            &self.rshown
        }
    }
    /// 一覧の表示用の文字列。ディレクトリは末尾に区切りの文字を付ける (リモートは `/`)。
    /// 先頭の `..` (根では無い) には、区切りを付けない。
    pub fn display_rows(&self) -> Vec<String> {
        let sep = if self.tab == PlaceTab::Local {
            if self.os == Os::Windows { '\\' } else { '/' }
        } else {
            '/'
        };
        self.shown()
            .iter()
            .map(|(n, d)| {
                if *d && n != ".." {
                    format!("{n}{sep}")
                } else {
                    n.clone()
                }
            })
            .collect()
    }
    pub fn name(&self) -> &str {
        &self.name
    }
    /// 表示中のタブの場所の欄。
    pub fn dir_text(&self) -> &str {
        if self.tab == PlaceTab::Local {
            &self.dir_text
        } else {
            &self.rdir_text
        }
    }
    /// 場所の欄をユーザーが書き換えた (表示中のタブの欄)。
    pub fn set_dir_text(&mut self, text: &str) {
        if self.tab == PlaceTab::Local {
            self.dir_text = text.to_string();
        } else {
            self.rdir_text = text.to_string();
        }
    }
    /// 接続先の欄。
    pub fn host_text(&self) -> &str {
        &self.host_text
    }
    pub fn set_host_text(&mut self, text: &str) {
        self.host_text = text.to_string();
    }
    /// 接続先の候補 (`~/.ssh/config` の Host)。
    pub fn hosts(&self) -> &[String] {
        &self.hosts
    }
    pub fn set_hosts(&mut self, hosts: Vec<String>) {
        self.hosts = hosts;
    }
    /// リモートの一覧を取った場所 (取っていなければ None)。
    pub fn remote_cwd(&self) -> Option<&str> {
        self.rcwd.as_deref()
    }
    /// 一覧を取ったときの接続先の欄の値。
    pub fn listed_spec(&self) -> Option<&str> {
        self.listed_spec.as_deref()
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
    /// タブを選ぶ。前に処理したのと違うタブになったら true (同じタブへの切り替えは二重に処理しない)。
    pub fn select_tab(&mut self, tab: PlaceTab) -> bool {
        self.tab = tab;
        if self.handled_tab == Some(tab) {
            return false;
        }
        self.handled_tab = Some(tab);
        self.place.tab = tab;
        match tab {
            // テキストなら .txt を外して出す
            PlaceTab::Local => {
                let n = self.name.clone();
                self.set_local_name(&n);
            }
            // リモートでは名前をそのまま使う (外した .txt を戻す)。一覧は画面側が `want_auto_list` で取る
            PlaceTab::Remote => self.restore_full_name(),
        }
        true
    }

    /// 画面に出した (`want_auto_list` が接続を始めてよくなる)。
    pub fn mark_visible(&mut self) {
        self.visible = true;
    }

    /// リモートのタブを表示したときに、覚えている接続先の一覧を取るか。画面に出した後の初めの 1 回だけ。
    /// true なら、画面側が一覧を始め、始められたかを `auto_list_started` で知らせる
    /// (始められなければ、次にタブを表示したときにもう一度尋ねる)。接続先が空なら取らない。
    pub fn want_auto_list(&mut self) -> bool {
        if !self.visible || self.auto_done || self.tab != PlaceTab::Remote {
            return false;
        }
        if self.host_text.trim().is_empty() {
            self.auto_done = true;
            return false;
        }
        true
    }

    pub fn auto_list_started(&mut self, started: bool) {
        if started {
            self.auto_done = true;
        }
    }

    /// 次のタブ (Ctrl+Tab)。`back` なら前のタブ (Ctrl+Shift+Tab)。
    /// タブが変わったら (`select_tab` と同じ) true。
    pub fn cycle_tab(&mut self, back: bool) -> bool {
        let _ = back; // タブは 2 つなので、どちらも切り替えるだけ
        let next = match self.tab {
            PlaceTab::Local => PlaceTab::Remote,
            PlaceTab::Remote => PlaceTab::Local,
        };
        self.select_tab(next)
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
        let d = match localfs::resolve_dir(&text, &base, &self.env, self.os) {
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
        self.shown = with_parent_row(
            !localfs::is_root(self.os, &d),
            entries
                .into_iter()
                .map(|Entry { name, is_dir }| (name, is_dir)),
        );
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
            if let Some((name, false)) = self.rshown.get(index).cloned() {
                self.stripped = None;
                self.name = name;
            }
            return;
        }
        if let Some((name, false)) = self.shown.get(index).cloned() {
            self.set_local_name(&name);
        }
    }

    /// 一覧の `index` の行を開く: ディレクトリなら移動、ファイルなら (開くなら) 決定。
    pub fn activate(&mut self, index: usize) -> Outcome {
        if self.tab != PlaceTab::Local {
            return self.activate_remote(index);
        }
        let Some((name, is_dir)) = self.shown.get(index).cloned() else {
            return Outcome::Stay;
        };
        let Some(cwd) = self.cwd.clone() else {
            return Outcome::Stay;
        };
        if is_dir {
            let target = if name == ".." {
                // 根では `..` の行が無いので、ここへは来ない
                cwd.parent().map_or(cwd.clone(), Path::to_path_buf)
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
            PlaceTab::Remote => self.accept_remote(),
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
        let mut path = localfs::target_path(&name, &cwd, &self.env, self.os);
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

    // ---- リモートのタブ ----

    /// リモートの操作の実行の状態を知らせる (モデルの `accept` などを呼ぶ前に)。
    pub fn set_remote_state(&mut self, rs: RemoteState) {
        self.rs = rs;
    }

    /// 決めるために、このダイアログが始めた操作を取り消す必要があるか (読むと下ろす)。
    /// 画面側は、取り消してから `set_remote_state` で状態を知らせ直し、結果の続きを処理する。
    pub fn take_drop_own(&mut self) -> bool {
        std::mem::take(&mut self.drop_own)
    }

    /// リモートのタブの状態の表示を書く (進捗、取り消し)。
    pub fn set_remote_status(&mut self, text: impl Into<String>) {
        self.set_status(PlaceTab::Remote, text);
    }

    /// 接続先の欄 (`[user@]host[#port]`) から場所を作る。不正なら、そのまま見せる文言。
    pub fn spec_location(&self, path: &str) -> Result<RemoteLocation, String> {
        let spec = self.host_text.trim();
        if spec.is_empty() {
            return Err(HOST_EMPTY_MSG.to_string());
        }
        match DocPath::parse(&format!("/ssh:{spec}:/")) {
            Ok(DocPath::Remote(l)) => {
                RemoteLocation::new(l.user, l.host, l.port, path).map_err(|e| e.0)
            }
            Ok(DocPath::Local(_)) => Err(HOST_EMPTY_MSG.to_string()),
            Err(e) => Err(e.0),
        }
    }

    /// `path` (None なら「場所」の欄。空か `~` ならホーム) の一覧を取る依頼を作る。始められなければ
    /// (接続先が不正、別の操作が動いている、場所が絶対パスでない) 状態の表示に理由を出して None。
    /// `home` なら場所を見ずにホーム (「接続」)。
    pub fn remote_list_request(&mut self, path: Option<&str>, home: bool) -> Option<ListReq> {
        let base = match self.spec_location("/") {
            Ok(b) => b,
            Err(e) => {
                self.set_status(PlaceTab::Remote, e);
                return None;
            }
        };
        if self.rs.busy {
            self.set_status(PlaceTab::Remote, BUSY_MSG);
            return None;
        }
        let want = path.unwrap_or(&self.rdir_text).trim().to_string();
        let want = if home || want.is_empty() || want == "~" {
            None
        } else if want.starts_with('/') {
            Some(want)
        } else {
            self.set_status(PlaceTab::Remote, REMOTE_DIR_MSG);
            return None;
        };
        Some(ListReq {
            base,
            want,
            spec: self.host_text.trim().to_string(),
        })
    }

    /// 一覧の結果を取り込む。`Ok((場所, 一覧))`、または失敗の文言。
    pub fn remote_listed(&mut self, req: &ListReq, res: Result<(String, Vec<Row>), String>) {
        match res {
            Err(e) => self.set_status(PlaceTab::Remote, e),
            Ok((cwd, entries)) => {
                self.rshown = with_parent_row(cwd != "/", entries);
                self.rdir_text = cwd.clone();
                self.listed_spec = Some(req.spec.clone());
                self.set_status(PlaceTab::Remote, format!("{}: {cwd}", req.base.host));
                self.place.host = Some(req.spec.clone());
                self.place.dir = Some(cwd.clone());
                self.rcwd = Some(cwd);
            }
        }
    }

    fn activate_remote(&mut self, index: usize) -> Outcome {
        let Some(cwd) = self.rcwd.clone() else {
            return Outcome::Stay;
        };
        let Some((name, is_dir)) = self.rshown.get(index).cloned() else {
            return Outcome::Stay;
        };
        if is_dir {
            let target = if name == ".." {
                posix_dirname(&cwd)
            } else {
                posix_join(&cwd, &name)
            };
            Outcome::List(target)
        } else {
            self.name = name;
            if self.mode == Mode::Open {
                self.accept()
            } else {
                Outcome::Stay
            }
        }
    }

    /// ファイル名から場所を作って決める。保存で、一覧から分からないものはサーバーで調べる (`Outcome::Check`)。
    fn accept_remote(&mut self) -> Outcome {
        // 別の操作 (ダイアログを開く前からの保存など) や、このダイアログの存在の確認が実行中なら、
        // 閉じずに知らせる (閉じると、続く open_location / save_tab が「実行中」で失敗し、選んだものが消える)
        let rs = self.rs;
        if rs.busy && (!rs.own_running || rs.own_is_check) {
            self.set_status(PlaceTab::Remote, BUSY_MSG);
            return Outcome::Stay;
        }
        let name = self.name.trim().to_string();
        if name.is_empty() {
            self.set_status(PlaceTab::Remote, NAME_EMPTY_MSG);
            return Outcome::Stay;
        }
        let dir = self.rdir_text.trim();
        let directory = if !dir.is_empty() {
            dir.to_string()
        } else {
            self.rcwd.clone().unwrap_or_else(|| "/".to_string())
        };
        let path = if name.starts_with('/') {
            name
        } else {
            posix_join(&directory, &name)
        };
        let loc = match self.spec_location(&path) {
            Ok(l) => l,
            Err(e) => {
                self.set_status(PlaceTab::Remote, e);
                return Outcome::Stay;
            }
        };
        // このダイアログが取っている途中の一覧は、決定で置き換える (移動・存在の確認を始められるように)
        self.drop_own = true;
        let base = posix_basename(&loc.path).to_string();
        // 今の一覧 (同じ接続先で取ったもの) で確かめられるか
        let listed = self.rcwd.is_some()
            && self.listed_spec.as_deref() == Some(self.host_text.trim())
            && Some(posix_dirname(&loc.path)) == self.rcwd;
        let known = self.rshown.iter().find(|(n, _)| *n == base).map(|r| r.1);
        if listed && let Some(is_dir) = known {
            if is_dir {
                // ディレクトリならその中へ
                self.name.clear();
                self.stripped = None;
                return Outcome::List(loc.path);
            }
            if self.mode == Mode::Save {
                return Outcome::ConfirmRemote(loc);
            }
        } else if self.mode == Mode::Save && !listed {
            // 絶対パス、サブディレクトリ、「場所」の欄だけを書き換えた、など。一覧では分からないので
            // サーバーで調べる
            return Outcome::Check(loc);
        }
        self.finish_remote(&loc)
    }

    /// リモートの場所に決める (上書きの確認の後も、これを呼ぶ)。覚える場所は、決めたファイルのある場所。
    pub fn finish_remote(&mut self, loc: &RemoteLocation) -> Outcome {
        self.place.tab = PlaceTab::Remote;
        self.tab = PlaceTab::Remote;
        self.place.host = Some(self.host_text.trim().to_string()).filter(|h| !h.is_empty());
        self.place.dir = Some(posix_dirname(&loc.path));
        Outcome::Done(DocPath::Remote(loc.clone()))
    }

    /// 保存先の存在の確認を始められるか。別の操作が動いていれば、状態の表示に出して false。
    pub fn remote_check_begin(&mut self) -> bool {
        if self.rs.busy {
            self.set_status(PlaceTab::Remote, BUSY_MSG);
            return false;
        }
        true
    }

    /// 存在の確認の結果を取り込む。`Ok(None)` は無い、`Ok(Some(true))` はディレクトリ、
    /// `Ok(Some(false))` はファイル。
    pub fn remote_checked(
        &mut self,
        loc: &RemoteLocation,
        res: Result<Option<bool>, String>,
    ) -> Outcome {
        match res {
            Err(e) => {
                self.set_status(PlaceTab::Remote, format!("{}: {e}", loc.path));
                Outcome::Stay
            }
            // 無い: そのまま保存してよい
            Ok(None) => self.finish_remote(loc),
            Ok(Some(true)) => {
                self.name.clear();
                self.stripped = None;
                Outcome::List(loc.path.clone())
            }
            Ok(Some(false)) => Outcome::ConfirmRemote(loc.clone()),
        }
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
        let sep = '/';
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
    fn display_rows_use_backslash_on_windows() {
        let t = t();
        t.dir("sub");
        t.file("a.txt");
        let d = FileDialog::new(
            Mode::Open,
            Os::Windows,
            t.env.clone(),
            None,
            Init {
                start_dir: Some(t.work.clone()),
                ..Init::default()
            },
        );
        assert_eq!(d.display_rows(), ["..", "sub\\", "a.txt"]);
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
    fn local_root_has_no_parent_row() {
        let t = t();
        t.dir("sub");
        let mut d = t.dlg(Mode::Open, "");
        // 本物の根 (読むだけ。両方の OS で通る)
        let root = t.work.ancestors().last().unwrap().to_path_buf();
        assert!(d.list_local(Some(root.to_str().unwrap())));
        assert!(!names(&d).contains(&"..".to_string()));
        assert!(localfs::is_root(Os::Linux, d.cwd().unwrap()));
        // 根でなければ、先頭は ..
        assert!(d.list_local(Some(t.work.to_str().unwrap())));
        assert_eq!(names(&d).first().map(String::as_str), Some(".."));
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
        d.set_host_text("");
        assert!(d.remote_list_request(None, true).is_none());
        assert_eq!(d.status(), HOST_EMPTY_MSG);
        d.select_tab(PlaceTab::Local);
        assert_eq!(d.status(), local);
        d.select_tab(PlaceTab::Remote);
        assert_eq!(d.status(), HOST_EMPTY_MSG);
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

    // ---- リモートのタブ ----

    fn rloc(path: &str) -> RemoteLocation {
        RemoteLocation::new(None, "test", None, path).unwrap()
    }

    /// 接続先 test、場所 /home を覚えた、リモートのタブのダイアログ。
    fn rdlg(t: &T, mode: Mode, name: &str) -> FileDialog {
        let last = RemoteLast {
            host: Some("test".into()),
            dir: Some("/home".into()),
            tab: PlaceTab::Remote,
            local_dir: Some(t.work.to_string_lossy().into_owned()),
        };
        FileDialog::new(
            mode,
            Os::Linux,
            t.env.clone(),
            Some(&last),
            Init {
                name: name.into(),
                ..Init::default()
            },
        )
    }

    fn list(d: &mut FileDialog, cwd: &str, entries: &[(&str, bool)]) {
        let req = d.remote_list_request(Some(cwd), false).unwrap();
        let rows = entries.iter().map(|(n, k)| (n.to_string(), *k)).collect();
        d.remote_listed(&req, Ok((cwd.to_string(), rows)));
    }

    fn rnames(d: &FileDialog) -> Vec<String> {
        d.shown().iter().map(|(n, _)| n.clone()).collect()
    }

    #[test]
    fn posix_helpers_match_posixpath() {
        assert_eq!(posix_join("/home", "a"), "/home/a");
        assert_eq!(posix_join("/", "a"), "/a");
        assert_eq!(posix_join("/home/", "a"), "/home/a");
        assert_eq!(posix_join("", "a"), "a");
        assert_eq!(posix_join("/home", "/x"), "/x");
        assert_eq!(posix_dirname("/home/a"), "/home");
        assert_eq!(posix_dirname("/a"), "/");
        assert_eq!(posix_dirname("/"), "/");
        assert_eq!(posix_dirname("/home/sub/"), "/home/sub");
        assert_eq!(posix_dirname("a"), "");
        assert_eq!(posix_basename("/home/a"), "a");
        assert_eq!(posix_basename("/home/sub/"), "");
        assert_eq!(posix_basename("/"), "");
    }

    #[test]
    fn host_spec_formats_user_host_port() {
        let l = RemoteLocation::new(Some("bob".into()), "example.org", Some(2200), "/").unwrap();
        assert_eq!(host_spec(&l), "bob@example.org#2200");
        let l = RemoteLocation::new(None, "::1", None, "/").unwrap();
        assert_eq!(host_spec(&l), "[::1]");
        assert_eq!(host_spec(&rloc("/x")), "test");
    }

    #[test]
    fn remembered_host_and_dir_fill_the_remote_fields() {
        let t = t();
        let d = rdlg(&t, Mode::Open, "");
        assert_eq!(d.tab(), PlaceTab::Remote);
        assert_eq!((d.host_text(), d.dir_text()), ("test", "/home"));
        // 接続先を覚えていなければ、場所も出さない
        let last = RemoteLast {
            host: None,
            dir: Some("/x".into()),
            ..RemoteLast::default()
        };
        let d = FileDialog::new(
            Mode::Open,
            Os::Linux,
            t.env.clone(),
            Some(&last),
            Init::default(),
        );
        assert_eq!(d.host_text(), "");
        let mut d = d;
        d.select_tab(PlaceTab::Remote);
        assert_eq!(d.dir_text(), "");
    }

    #[test]
    fn start_remote_overrides_the_remembered_place() {
        let t = t();
        let last = RemoteLast {
            host: Some("other".into()),
            dir: Some("/x".into()),
            ..RemoteLast::default()
        };
        let loc = RemoteLocation::new(Some("u".into()), "test", Some(2200), "/home/sub").unwrap();
        let d = FileDialog::new(
            Mode::Save,
            Os::Linux,
            t.env.clone(),
            Some(&last),
            Init {
                name: "a.txt".into(),
                start_tab: Some(PlaceTab::Remote),
                start_remote: Some(loc),
                ..Init::default()
            },
        );
        assert_eq!(d.tab(), PlaceTab::Remote);
        assert_eq!((d.host_text(), d.dir_text()), ("u@test#2200", "/home/sub"));
        assert_eq!(d.name(), "a.txt"); // リモートのタブでは .txt を外さない
        assert_eq!(d.last_place().host.as_deref(), Some("u@test#2200"));
    }

    #[test]
    fn list_request_validates_in_the_original_order() {
        let t = t();
        let mut d = rdlg(&t, Mode::Open, "");
        d.set_host_text("  ");
        assert!(d.remote_list_request(None, false).is_none());
        assert_eq!(d.status(), "接続先を入力してください");
        d.set_host_text("a b");
        assert!(d.remote_list_request(None, false).is_none());
        assert!(d.status().contains("ホスト名が不正です"), "{}", d.status());
        d.set_host_text("test");
        d.set_remote_state(RemoteState {
            busy: true,
            ..RemoteState::default()
        });
        assert!(d.remote_list_request(None, false).is_none());
        assert_eq!(d.status(), BUSY_MSG);
        d.set_remote_state(RemoteState::default());
        d.set_dir_text("relative");
        assert!(d.remote_list_request(None, false).is_none());
        assert_eq!(d.status(), "場所は / で始まる絶対パスにしてください");
        // 空と ~ はホーム、「接続」は場所を見ない
        for text in ["", "  ", "~"] {
            d.set_dir_text(text);
            let r = d.remote_list_request(None, false).unwrap();
            assert_eq!((r.want, r.spec.as_str()), (None, "test"));
        }
        d.set_dir_text("relative");
        assert_eq!(d.remote_list_request(None, true).unwrap().want, None);
        d.set_dir_text(" /srv ");
        assert_eq!(
            d.remote_list_request(None, false).unwrap().want.as_deref(),
            Some("/srv")
        );
        d.set_host_text("bob@example.org#2200");
        let r = d.remote_list_request(Some("/x"), false).unwrap();
        assert_eq!(
            (r.base.user.as_deref(), r.base.host.as_str(), r.base.port),
            (Some("bob"), "example.org", Some(2200))
        );
    }

    #[test]
    fn listed_fills_rows_status_and_place() {
        let t = t();
        let mut d = rdlg(&t, Mode::Open, "");
        list(&mut d, "/home", &[("sub", true), ("a.txt", false)]);
        assert_eq!(rnames(&d), ["..", "sub", "a.txt"]);
        assert_eq!(d.display_rows(), ["..", "sub/", "a.txt"]);
        assert_eq!(d.status(), "test: /home");
        assert_eq!(d.remote_cwd(), Some("/home"));
        assert_eq!(d.listed_spec(), Some("test"));
        let p = d.last_place();
        assert_eq!(
            (p.host.as_deref(), p.dir.as_deref()),
            (Some("test"), Some("/home"))
        );
        // 失敗は一覧を変えず、理由を出す
        let req = d.remote_list_request(Some("/nope"), false).unwrap();
        d.remote_listed(&req, Err("見つかりません: /nope".into()));
        assert_eq!(d.status(), "見つかりません: /nope");
        assert_eq!(rnames(&d), ["..", "sub", "a.txt"]);
        assert_eq!(d.dir_text(), "/home");
    }

    #[test]
    fn remote_activate_navigates_and_open_accepts() {
        let t = t();
        let mut d = rdlg(&t, Mode::Open, "");
        list(&mut d, "/home/sub", &[("in.txt", false)]);
        assert_eq!(d.activate(0), Outcome::List("/home".into())); // ..
        assert_eq!(d.activate(9), Outcome::Stay);
        list(&mut d, "/", &[("etc", true)]);
        assert_eq!(d.activate(0), Outcome::List("/etc".into())); // / には .. が無い
        list(&mut d, "/home", &[("top.txt", false)]);
        let Outcome::Done(DocPath::Remote(l)) = d.activate(1) else {
            panic!("決まらない")
        };
        assert_eq!(l, rloc("/home/top.txt"));
        let p = d.last_place();
        assert_eq!((p.tab, p.dir.as_deref()), (PlaceTab::Remote, Some("/home")));
    }

    #[test]
    fn remote_root_has_no_parent_row() {
        let t = t();
        let mut d = rdlg(&t, Mode::Open, "");
        list(&mut d, "/", &[("etc", true), ("a.txt", false)]);
        assert_eq!(rnames(&d), ["etc", "a.txt"]);
        assert_eq!(d.activate(0), Outcome::List("/etc".into()));
        list(&mut d, "/", &[]);
        assert!(d.shown().is_empty());
        assert_eq!(d.activate(0), Outcome::Stay);
        list(&mut d, "/etc", &[]);
        assert_eq!(rnames(&d), [".."]);
    }

    #[test]
    fn remote_activate_file_in_save_only_fills_name() {
        let t = t();
        let mut d = rdlg(&t, Mode::Save, "");
        list(&mut d, "/home", &[("top.txt", false)]);
        assert_eq!(d.activate(1), Outcome::Stay);
        assert_eq!(d.name(), "top.txt");
        d.select(0); // ディレクトリでは欄を変えない
        assert_eq!(d.name(), "top.txt");
    }

    #[test]
    fn remote_accept_empty_name_and_host() {
        let t = t();
        let mut d = rdlg(&t, Mode::Save, "  ");
        assert_eq!(d.accept(), Outcome::Stay);
        assert_eq!(d.status(), "ファイル名を入力してください");
        assert!(!d.take_drop_own());
        d.set_name("x.txt");
        d.set_host_text("");
        assert_eq!(d.accept(), Outcome::Stay);
        assert_eq!(d.status(), "接続先を入力してください");
        assert!(!d.take_drop_own());
    }

    #[test]
    fn remote_open_decides_without_listing_and_without_txt() {
        let t = t();
        let mut d = rdlg(&t, Mode::Open, "x.txt");
        d.set_host_text("bob@example.org#2200");
        d.set_dir_text("/tmp/z");
        let Outcome::Done(DocPath::Remote(l)) = d.accept() else {
            panic!("決まらない")
        };
        assert_eq!(
            l,
            RemoteLocation::new(
                Some("bob".into()),
                "example.org",
                Some(2200),
                "/tmp/z/x.txt"
            )
            .unwrap()
        );
        assert!(d.take_drop_own());
        assert!(!d.take_drop_own()); // 読むと下りる
        let p = d.last_place();
        assert_eq!(
            (p.host.as_deref(), p.dir.as_deref()),
            (Some("bob@example.org#2200"), Some("/tmp/z"))
        );
    }

    #[test]
    fn remote_save_with_listing() {
        let t = t();
        let mut d = rdlg(&t, Mode::Save, "noext");
        list(&mut d, "/home", &[("sub", true), ("exists.txt", false)]);
        // 一覧で無いと分かる名前は、.txt を足さずにそのまま決める
        let Outcome::Done(DocPath::Remote(l)) = d.accept() else {
            panic!("決まらない")
        };
        assert_eq!(l.path, "/home/noext");
        // 一覧にあるファイルは上書きの確認
        d.set_name("exists.txt");
        assert_eq!(d.accept(), Outcome::ConfirmRemote(rloc("/home/exists.txt")));
        // ディレクトリならその中へ (欄は空になる)
        d.set_name("sub");
        assert_eq!(d.accept(), Outcome::List("/home/sub".into()));
        assert_eq!(d.name(), "");
        // 確認で「上書き」
        let o = d.finish_remote(&rloc("/home/exists.txt"));
        assert!(matches!(o, Outcome::Done(DocPath::Remote(_))));
    }

    #[test]
    fn remote_save_checks_what_the_listing_cannot_tell() {
        let t = t();
        let mut d = rdlg(&t, Mode::Save, "");
        list(&mut d, "/home", &[("a.txt", false)]);
        // 絶対パス、サブディレクトリ
        for (name, want) in [
            ("/home/sub/a.txt", "/home/sub/a.txt"),
            ("sub/a.txt", "/home/sub/a.txt"),
        ] {
            d.set_name(name);
            assert_eq!(d.accept(), Outcome::Check(rloc(want)), "{name}");
            assert!(d.take_drop_own());
        }
        // 「場所」の欄だけを書き換えた
        d.set_name("a.txt");
        d.set_dir_text("/home/sub");
        assert_eq!(d.accept(), Outcome::Check(rloc("/home/sub/a.txt")));
        d.set_dir_text("/home");
        // 一覧を取ったあとで接続先の欄を変えた
        d.set_host_text("tester@test");
        let want = RemoteLocation::new(Some("tester".into()), "test", None, "/home/a.txt").unwrap();
        assert_eq!(d.accept(), Outcome::Check(want));
    }

    #[test]
    fn remote_save_unlisted_when_nothing_was_listed() {
        let t = t();
        let mut d = rdlg(&t, Mode::Save, "/home/sub/a.txt");
        assert_eq!(d.accept(), Outcome::Check(rloc("/home/sub/a.txt")));
        // 開くでは、調べずに決める
        let mut d = rdlg(&t, Mode::Open, "/home/sub/a.txt");
        assert!(matches!(d.accept(), Outcome::Done(DocPath::Remote(_))));
    }

    #[test]
    fn remote_accept_busy_rules() {
        let t = t();
        let foreign = RemoteState {
            busy: true,
            ..RemoteState::default()
        };
        for mode in [Mode::Open, Mode::Save] {
            let mut d = rdlg(&t, mode, "/home/a.txt");
            d.set_remote_state(foreign);
            assert_eq!(d.accept(), Outcome::Stay);
            assert_eq!(d.status(), BUSY_MSG);
            assert!(!d.take_drop_own(), "別の操作は取り消さない");
        }
        // 自分の一覧の途中なら、置き換える
        let own = RemoteState {
            busy: true,
            own_running: true,
            own_is_check: false,
        };
        let mut d = rdlg(&t, Mode::Open, "/home/a.txt");
        d.set_remote_state(own);
        assert!(matches!(d.accept(), Outcome::Done(_)));
        assert!(d.take_drop_own());
        // 自分の存在の確認の途中は、二重に始めない
        let mut d = rdlg(&t, Mode::Save, "/home/a.txt");
        d.set_remote_state(RemoteState {
            own_is_check: true,
            ..own
        });
        assert_eq!(d.accept(), Outcome::Stay);
        assert_eq!(d.status(), BUSY_MSG);
        assert!(!d.take_drop_own());
        // 存在の確認を始めるときも、別の操作が動いていれば始めない
        d.set_remote_state(foreign);
        assert!(!d.remote_check_begin());
        d.set_remote_state(RemoteState::default());
        assert!(d.remote_check_begin());
    }

    #[test]
    fn remote_checked_results() {
        let t = t();
        let loc = rloc("/home/sub/a.txt");
        let mut d = rdlg(&t, Mode::Save, "a.txt");
        // 無い: 決める
        let o = d.remote_checked(&loc, Ok(None));
        assert_eq!(o, Outcome::Done(DocPath::Remote(loc.clone())));
        assert_eq!(d.last_place().dir.as_deref(), Some("/home/sub"));
        // ファイル: 上書きの確認
        let mut d = rdlg(&t, Mode::Save, "a.txt");
        assert_eq!(
            d.remote_checked(&loc, Ok(Some(false))),
            Outcome::ConfirmRemote(loc.clone())
        );
        // ディレクトリ: その中へ
        assert_eq!(
            d.remote_checked(&loc, Ok(Some(true))),
            Outcome::List("/home/sub/a.txt".into())
        );
        assert_eq!(d.name(), "");
        // 失敗: 理由を出して開いたまま
        assert_eq!(d.remote_checked(&loc, Err("切れた".into())), Outcome::Stay);
        assert_eq!(d.status(), "/home/sub/a.txt: 切れた");
    }

    #[test]
    fn tab_names_and_type_box_hidden_on_remote() {
        let t = t();
        let mut d = rdlg(&t, Mode::Save, "a.txt");
        assert!(!d.type_visible());
        assert_eq!(d.name(), "a.txt");
        d.select_tab(PlaceTab::Local);
        assert!(d.type_visible());
        assert_eq!(d.name(), "a"); // ローカルではテキストの規則
        d.select_tab(PlaceTab::Remote);
        assert_eq!(d.name(), "a.txt"); // 戻すと元の名前
    }

    #[test]
    fn auto_list_rules() {
        let t = t();
        let mut d = rdlg(&t, Mode::Open, "");
        assert!(!d.want_auto_list(), "表示する前は接続しない");
        d.mark_visible();
        assert!(d.want_auto_list());
        d.auto_list_started(false); // 別の操作の実行中で始められなかった
        assert!(d.want_auto_list(), "次の表示でもう一度試す");
        d.select_tab(PlaceTab::Local);
        assert!(!d.want_auto_list(), "ローカルのタブでは取らない");
        assert!(d.select_tab(PlaceTab::Remote));
        assert!(d.want_auto_list());
        d.auto_list_started(true);
        assert!(!d.want_auto_list(), "取れた後は取り直さない");
        // 接続先を覚えていなければ取らない (済んだことにする)
        let mut d = FileDialog::new(
            Mode::Open,
            Os::Linux,
            t.env.clone(),
            None,
            Init {
                start_tab: Some(PlaceTab::Remote),
                ..Init::default()
            },
        );
        d.mark_visible();
        assert!(!d.want_auto_list());
        d.set_host_text("test");
        assert!(!d.want_auto_list());
    }

    #[test]
    fn select_tab_reports_a_change_only_once() {
        let t = t();
        let mut d = t.dlg(Mode::Open, "");
        assert!(!d.select_tab(PlaceTab::Local));
        assert!(d.select_tab(PlaceTab::Remote));
        assert!(!d.select_tab(PlaceTab::Remote));
    }
}
