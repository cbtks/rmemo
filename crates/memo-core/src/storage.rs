//! データディレクトリ、無名メモの名前、session.json。
//!
//! 元の `memo/storage.py` の移植。
//!
//! - 保存先は `osdep::data_dir` (`RMEMO_DIR` / `~/.xmemo` / `%APPDATA%\xmemo`)。
//!   作るときだけ unix で 0700 にする (Windows では chmod しない)。
//! - session.json は Python 版と同じ形式・キーで読み書きする。読むときは次のように扱う。
//!   - 全体が壊れている (JSON でない、UTF-8 でない、`tabs` が配列でない、`tabs` の要素がオブジェクトでない、
//!     `active` が整数でない、`window` がオブジェクトでない) ときは `session.json.bak` に退避して既定値を使う。
//!   - それ以外は、キーごとに型を確かめ、不正なら既定値にする。`zoom` は -5..=20 に丸める。
//!   - 知らないキーは捨てる。
//!   - `remote_last` (ファイルのダイアログが最後に使った場所。`RemoteLast`) は Python 版と同じ形で読み書きする。
//!     何も覚えていなければ書かない。ホストが空なら dir は空、`/` で始まらない dir は無視、不正な `tab` は
//!     `local`。古い形 (`{host, dir}` だけ) も読める。
//!   - `window_position` (ウィンドウの位置とディスプレイの構成。xmemo で足したもの。`placement::WindowPosition`)
//!     は、無いか形が違えば None (`displays` が空、数値でない、大きさが 0 以下、`i32` / `u32` に入らない)。
//!     None なら書かない。元の memo と互換の `window` (`width`、`height`) とは別の項目にする。
//!   - `tabs` の `path` が文字列でない要素は捨てる。remote-ssh のタブ (`/ssh:host:/path` のような文字列) は
//!     ふつうの `path` として保持する。`DocPath::parse` で場所にするのは復元の段階 (UI 側) で、
//!     不正な書き方はそこで失敗として扱われる。
//! - 無名メモの名前は `memo-YYYYMMDD-HHMMSS.txt`。ローカル時刻は呼び出し側 (UI) が `LocalTime` で渡す。

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde::Serialize;
use serde_json::Value;

use crate::keymap::{self, Scheme};
use crate::osdep::{self, Env, Os};
use crate::placement::WindowPosition;
use crate::textio::atomic_write_bytes;
use crate::theme::{Appearance, normalize_appearance};

/// ズームの範囲。
pub const ZOOM_MIN: i64 = -5;
pub const ZOOM_MAX: i64 = 20;
/// 既定のウィンドウの大きさ。
pub const DEFAULT_WIDTH: u32 = 800;
pub const DEFAULT_HEIGHT: u32 = 600;

/// 呼び出し側が取得するローカル時刻 (無名メモの名前に使う)。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LocalTime {
    pub year: i32,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub min: u32,
    pub sec: u32,
}

impl LocalTime {
    pub fn new(year: i32, month: u32, day: u32, hour: u32, min: u32, sec: u32) -> Self {
        LocalTime {
            year,
            month,
            day,
            hour,
            min,
            sec,
        }
    }

    /// `YYYYMMDD-HHMMSS`。
    pub fn stamp(&self) -> String {
        format!(
            "{:04}{:02}{:02}-{:02}{:02}{:02}",
            self.year, self.month, self.day, self.hour, self.min, self.sec
        )
    }
}

/// プレビューでの HTML の扱い。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HtmlMode {
    /// タグを文字で表示する。
    Text,
    /// サニタイズして表示する。
    #[default]
    Safe,
    /// そのまま表示する。
    Raw,
}

impl HtmlMode {
    pub fn as_str(self) -> &'static str {
        match self {
            HtmlMode::Text => "text",
            HtmlMode::Safe => "safe",
            HtmlMode::Raw => "raw",
        }
    }

    /// 正しい名前ならそれ、それ以外は `Safe`。
    pub fn normalize(value: &str) -> HtmlMode {
        match value {
            "text" => HtmlMode::Text,
            "raw" => HtmlMode::Raw,
            _ => HtmlMode::Safe,
        }
    }
}

/// session.json のタブ 1 つ。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TabEntry {
    pub path: String,
    pub untitled: bool,
    /// カーソル位置 (文字単位)。
    pub cursor: usize,
}

/// ファイルのダイアログの、最後に使ったタブ。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PlaceTab {
    #[default]
    Local,
    Remote,
}

impl PlaceTab {
    pub fn as_str(self) -> &'static str {
        match self {
            PlaceTab::Local => "local",
            PlaceTab::Remote => "remote",
        }
    }

    /// 不正な名前は `Local`。
    pub fn normalize(value: &str) -> PlaceTab {
        match value {
            "remote" => PlaceTab::Remote,
            _ => PlaceTab::Local,
        }
    }
}

/// session.json の `remote_last`: ファイルのダイアログが最後に開いていた場所 (元の `LastPlace`)。
/// 何も覚えていなければ `Session.remote_last` は None で、キーも書かない。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RemoteLast {
    /// 接続先の欄の値 (`[user@]host[#port]`)。
    pub host: Option<String>,
    /// リモートの場所 (`/` で始まる)。`host` が無ければ None。
    pub dir: Option<String>,
    pub tab: PlaceTab,
    /// ローカルの場所。
    pub local_dir: Option<String>,
}

impl RemoteLast {
    /// 何か覚えているか (元の `remembers`)。
    pub fn remembers(&self) -> bool {
        self.host.is_some() || self.local_dir.is_some() || self.tab != PlaceTab::Local
    }

    /// session.json の値から読む (元の `LastPlace.load`)。オブジェクトでなければ None。
    /// 何も覚えていない内容も `Some` で返す (`Session` に入れるときに捨てる)。
    pub fn from_value(v: &Value) -> Option<RemoteLast> {
        let o = v.as_object()?;
        let nonempty = |k: &str| {
            o.get(k)
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
        };
        let host = nonempty("host");
        let dir = if host.is_some() {
            nonempty("dir").filter(|d| d.starts_with('/'))
        } else {
            None
        };
        Some(RemoteLast {
            host,
            dir,
            tab: o
                .get("tab")
                .and_then(Value::as_str)
                .map_or(PlaceTab::Local, PlaceTab::normalize),
            local_dir: nonempty("local_dir"),
        })
    }
}

/// session.json の内容 (正規化済み)。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Session {
    pub tabs: Vec<TabEntry>,
    pub active: usize,
    pub width: u32,
    pub height: u32,
    /// ウィンドウの位置 (物理 px) と、そのときのディスプレイの構成。無ければ None (キーも書かない)。
    pub window_position: Option<WindowPosition>,
    pub wrap: bool,
    pub zoom: i32,
    pub font: String,
    pub preview_html: HtmlMode,
    pub preview_line_numbers: bool,
    pub appearance: Appearance,
    pub keyscheme: Scheme,
    /// ファイルのダイアログの最後の場所。何も覚えていなければ None (キーも書かない)。
    pub remote_last: Option<RemoteLast>,
}

impl Session {
    /// 既定の内容。フォントは OS ごとの既定。
    pub fn empty(os: Os) -> Session {
        Session {
            tabs: Vec::new(),
            active: 0,
            width: DEFAULT_WIDTH,
            height: DEFAULT_HEIGHT,
            window_position: None,
            wrap: false,
            zoom: 0,
            font: osdep::default_font(os).to_owned(),
            preview_html: HtmlMode::Safe,
            preview_line_numbers: true,
            appearance: Appearance::System,
            keyscheme: Scheme::DEFAULT,
            remote_last: None,
        }
    }

    /// session.json の本文 (Python の `json.dumps(ensure_ascii=False, indent=2)` と同じ書式)。
    pub fn to_json(&self) -> Vec<u8> {
        #[derive(Serialize)]
        struct Tab<'a> {
            path: &'a str,
            untitled: bool,
            cursor: usize,
        }
        #[derive(Serialize)]
        struct Window {
            width: u32,
            height: u32,
        }
        #[derive(Serialize)]
        struct Last<'a> {
            host: &'a str,
            dir: &'a str,
            tab: &'a str,
            local_dir: &'a str,
        }
        #[derive(Serialize)]
        struct Out<'a> {
            version: u32,
            tabs: Vec<Tab<'a>>,
            active: usize,
            window: Window,
            #[serde(skip_serializing_if = "Option::is_none")]
            window_position: Option<&'a WindowPosition>,
            wrap: bool,
            zoom: i32,
            font: &'a str,
            preview_html: &'a str,
            preview_line_numbers: bool,
            appearance: &'a str,
            keyscheme: &'a str,
            #[serde(skip_serializing_if = "Option::is_none")]
            remote_last: Option<Last<'a>>,
        }
        let out = Out {
            version: 1,
            tabs: self
                .tabs
                .iter()
                .map(|t| Tab {
                    path: &t.path,
                    untitled: t.untitled,
                    cursor: t.cursor,
                })
                .collect(),
            active: self.active,
            window: Window {
                width: self.width,
                height: self.height,
            },
            window_position: self.window_position.as_ref(),
            wrap: self.wrap,
            zoom: self.zoom,
            font: &self.font,
            preview_html: self.preview_html.as_str(),
            preview_line_numbers: self.preview_line_numbers,
            appearance: self.appearance.as_str(),
            keyscheme: self.keyscheme.as_str(),
            remote_last: self
                .remote_last
                .as_ref()
                .filter(|l| l.remembers())
                .map(|l| Last {
                    host: l.host.as_deref().unwrap_or(""),
                    dir: if l.host.is_some() {
                        l.dir.as_deref().unwrap_or("")
                    } else {
                        ""
                    },
                    tab: l.tab.as_str(),
                    local_dir: l.local_dir.as_deref().unwrap_or(""),
                }),
        };
        serde_json::to_vec_pretty(&out).expect("session は常にシリアライズできる")
    }

    /// 解析済みの JSON から正規化する。全体が壊れていれば `None`。
    fn from_value(data: &Value, os: Os) -> Option<Session> {
        let obj = data.as_object()?;
        let tabs_raw = obj.get("tabs")?.as_array()?;
        if !tabs_raw.iter().all(Value::is_object) {
            return None;
        }
        if let Some(a) = obj.get("active")
            && !is_int(a)
        {
            return None;
        }
        if let Some(w) = obj.get("window")
            && !w.is_object()
        {
            return None;
        }

        let mut s = Session::empty(os);
        // 不正なタブを捨てるので、active は残ったタブでの番号に直す。active のタブ自身が捨てられたら、
        // 手前の残ったタブにする (元の版は復元のとき、`min(active, 最後)` から手前へ探す)。範囲外の active は最後のタブ。
        let raw_active = obj.get("active").and_then(Value::as_i64);
        for (i, t) in tabs_raw.iter().enumerate() {
            let Some(path) = t.get("path").and_then(Value::as_str) else {
                continue;
            };
            if raw_active.is_some_and(|a| i as i64 <= a) {
                s.active = s.tabs.len();
            }
            s.tabs.push(TabEntry {
                path: path.to_owned(),
                untitled: t.get("untitled").and_then(Value::as_bool).unwrap_or(false),
                cursor: t
                    .get("cursor")
                    .and_then(Value::as_i64)
                    .map_or(0, |c| c.max(0) as usize),
            });
        }
        if let Some(w) = obj.get("window") {
            for (key, slot) in [("width", &mut s.width), ("height", &mut s.height)] {
                if let Some(v) = w.get(key).and_then(Value::as_i64)
                    && v > 0
                    && v <= u32::MAX as i64
                {
                    *slot = v as u32;
                }
            }
        }
        s.window_position = obj
            .get("window_position")
            .and_then(WindowPosition::from_value);
        if let Some(b) = obj.get("wrap").and_then(Value::as_bool) {
            s.wrap = b;
        }
        if let Some(z) = obj.get("zoom").and_then(Value::as_i64) {
            s.zoom = z.clamp(ZOOM_MIN, ZOOM_MAX) as i32;
        }
        if let Some(f) = obj.get("font").and_then(Value::as_str) {
            s.font = f.to_owned();
        }
        s.preview_html = match obj.get("preview_html") {
            Some(v) => v.as_str().map_or(HtmlMode::Safe, HtmlMode::normalize),
            // 旧版の preview_sanitize からの引き継ぎ。旧版は触っていなくても false を書いていたので、
            // true (タグを文字で表示) だけを引き継ぎ、ほかは既定値にする。
            None => match obj.get("preview_sanitize") {
                Some(Value::Bool(true)) => HtmlMode::Text,
                _ => HtmlMode::Safe,
            },
        };
        if let Some(b) = obj.get("preview_line_numbers").and_then(Value::as_bool) {
            s.preview_line_numbers = b;
        }
        s.appearance = obj
            .get("appearance")
            .and_then(Value::as_str)
            .map_or(Appearance::System, normalize_appearance);
        s.keyscheme = obj
            .get("keyscheme")
            .and_then(Value::as_str)
            .map_or(Scheme::DEFAULT, keymap::normalize_scheme);
        s.remote_last = obj
            .get("remote_last")
            .and_then(RemoteLast::from_value)
            .filter(RemoteLast::remembers);
        Some(s)
    }
}

fn is_int(v: &Value) -> bool {
    v.is_i64() || v.is_u64()
}

/// データディレクトリと、そこでの操作。
#[derive(Debug, Clone)]
pub struct Storage {
    dir: PathBuf,
    os: Os,
}

impl Storage {
    /// OS と環境変数から保存先を決める。ディレクトリはまだ作らない。
    pub fn new(os: Os, env: &Env) -> Storage {
        Storage {
            dir: osdep::data_dir(os, env),
            os,
        }
    }

    /// 実行中のプロセスの OS と環境変数で。
    pub fn from_process() -> Storage {
        Storage::new(Os::current(), &Env::from_process())
    }

    /// 保存先を直接指定する (テスト用)。
    pub fn at(dir: impl Into<PathBuf>, os: Os) -> Storage {
        Storage {
            dir: dir.into(),
            os,
        }
    }

    /// 保存先 (作らない)。
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// 保存先を (無ければ) 作って返す。unix では 0700。
    pub fn memo_dir(&self) -> io::Result<&Path> {
        if !self.dir.is_dir() {
            create_private_dir(&self.dir)?;
        }
        Ok(&self.dir)
    }

    /// 新しい無名メモのパス (ファイルは作らない)。衝突したら `-2`、`-3` ... を付ける。
    pub fn new_untitled_path(&self, now: &LocalTime) -> io::Result<PathBuf> {
        let d = self.memo_dir()?;
        let base = format!("memo-{}", now.stamp());
        let mut p = d.join(format!("{base}.txt"));
        let mut n = 2;
        while p.exists() {
            p = d.join(format!("{base}-{n}.txt"));
            n += 1;
        }
        Ok(p)
    }

    /// `memo-*.txt` を、更新時刻、名前の順で。stat できないものは除く。
    pub fn list_untitled(&self) -> io::Result<Vec<PathBuf>> {
        let d = self.memo_dir()?;
        let mut items: Vec<(SystemTime, String, PathBuf)> = Vec::new();
        for ent in fs::read_dir(d)? {
            let Ok(ent) = ent else { continue };
            let Ok(name) = ent.file_name().into_string() else {
                continue;
            };
            if !(name.starts_with("memo-") && name.ends_with(".txt")) {
                continue;
            }
            let p = ent.path();
            let Ok(mtime) = fs::metadata(&p).and_then(|m| m.modified()) else {
                continue;
            };
            items.push((mtime, name, p));
        }
        items.sort();
        Ok(items.into_iter().map(|(_, _, p)| p).collect())
    }

    pub fn session_path(&self) -> PathBuf {
        self.dir.join("session.json")
    }

    /// session.json を読む。無ければ既定値。壊れていれば `session.json.bak` に退避して既定値。
    pub fn load_session(&self) -> io::Result<Session> {
        let p = self.session_path();
        let raw = match fs::read(&p) {
            Ok(r) => r,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Session::empty(self.os)),
            Err(e) => return Err(e),
        };
        let parsed = std::str::from_utf8(&raw)
            .ok()
            .and_then(|s| serde_json::from_str::<Value>(s).ok())
            .and_then(|v| Session::from_value(&v, self.os));
        match parsed {
            Some(s) => Ok(s),
            None => {
                fs::rename(&p, p.with_file_name("session.json.bak"))?;
                Ok(Session::empty(self.os))
            }
        }
    }

    /// session.json を原子的に書く。
    pub fn save_session(&self, data: &Session) -> io::Result<()> {
        self.memo_dir()?;
        atomic_write_bytes(&self.session_path(), &data.to_json())
    }
}

/// 自分だけが読み書きできるディレクトリを作る (unix では 0700。Windows ではユーザーごとの場所なのでそのまま)。
#[cfg(unix)]
pub fn create_private_dir(d: &Path) -> io::Result<()> {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(d)?;
    fs::set_permissions(d, fs::Permissions::from_mode(0o700))
}

#[cfg(not(unix))]
pub fn create_private_dir(d: &Path) -> io::Result<()> {
    fs::create_dir_all(d)
}

/// 導入済みのファミリー名から `name` を大文字小文字を区別せず探し、導入済み側の表記を返す。
/// 無ければ "" (総称 monospace)。保存してある名前は書き換えない。
pub fn resolve_font<S: AsRef<str>>(name: &str, installed: impl IntoIterator<Item = S>) -> String {
    if name.is_empty() {
        return String::new();
    }
    let key = name.to_lowercase();
    for fam in installed {
        if fam.as_ref().to_lowercase() == key {
            return fam.as_ref().to_owned();
        }
    }
    String::new()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::placement::Display;
    use serde_json::json;
    use tempfile::TempDir;

    fn now() -> LocalTime {
        LocalTime::new(2026, 1, 2, 3, 4, 5)
    }

    fn setup() -> (TempDir, Storage) {
        let t = TempDir::new().unwrap();
        let s = Storage::at(t.path().join("rmemo"), Os::Linux);
        s.memo_dir().unwrap();
        (t, s)
    }

    fn write_session(s: &Storage, v: &Value) {
        fs::write(s.session_path(), serde_json::to_string(v).unwrap()).unwrap();
    }

    fn empty_json() -> serde_json::Map<String, Value> {
        let v: Value = serde_json::from_slice(&Session::empty(Os::Linux).to_json()).unwrap();
        v.as_object().unwrap().clone()
    }

    #[cfg(unix)]
    #[test]
    fn dir_created_0700() {
        use std::os::unix::fs::PermissionsExt;
        let t = TempDir::new().unwrap();
        let d = t.path().join("new").join("memo");
        let s = Storage::at(&d, Os::Linux);
        assert_eq!(s.memo_dir().unwrap(), d);
        assert_eq!(
            fs::metadata(&d).unwrap().permissions().mode() & 0o777,
            0o700
        );
    }

    #[test]
    fn default_dir_is_home() {
        let env = Env::new("/home/u");
        assert_eq!(
            Storage::new(Os::Linux, &env).dir(),
            Path::new("/home/u/.xmemo")
        );
        let env = env.with("RMEMO_DIR", "/x/y");
        assert_eq!(Storage::new(Os::Linux, &env).dir(), Path::new("/x/y"));
    }

    #[test]
    fn default_dir_is_appdata_on_windows() {
        let t = TempDir::new().unwrap();
        let env = Env::new(t.path()).with("APPDATA", t.path().to_str().unwrap());
        let s = Storage::new(Os::Windows, &env);
        assert_eq!(s.dir(), t.path().join("xmemo"));
        assert_eq!(s.memo_dir().unwrap(), t.path().join("xmemo"));
        assert!(t.path().join("xmemo").is_dir());
    }

    #[test]
    fn untitled_name_and_collision() {
        let (_t, s) = setup();
        let d = s.dir().to_owned();
        let p1 = s.new_untitled_path(&now()).unwrap();
        assert_eq!(p1, d.join("memo-20260102-030405.txt"));
        assert!(!p1.exists());
        fs::write(&p1, "").unwrap();
        let p2 = s.new_untitled_path(&now()).unwrap();
        assert_eq!(p2.file_name().unwrap(), "memo-20260102-030405-2.txt");
        fs::write(&p2, "").unwrap();
        assert_eq!(
            s.new_untitled_path(&now()).unwrap().file_name().unwrap(),
            "memo-20260102-030405-3.txt"
        );
    }

    fn set_mtime(p: &Path, secs: u64) {
        let f = fs::File::options().write(true).open(p).unwrap();
        f.set_modified(SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(secs))
            .unwrap();
    }

    #[test]
    fn list_untitled_by_mtime() {
        let (_t, s) = setup();
        let d = s.dir().to_owned();
        let (a, b, c) = (
            d.join("memo-a.txt"),
            d.join("memo-b.txt"),
            d.join("memo-c.txt"),
        );
        for (p, t) in [(&a, 300), (&b, 100), (&c, 200)] {
            fs::write(p, "").unwrap();
            set_mtime(p, t);
        }
        fs::write(d.join("other.txt"), "").unwrap();
        fs::write(d.join("memo-x.md"), "").unwrap();
        assert_eq!(s.list_untitled().unwrap(), vec![b, c, a]);
    }

    #[test]
    fn list_untitled_ties_sorted_by_name() {
        let (_t, s) = setup();
        let d = s.dir().to_owned();
        for n in ["memo-b.txt", "memo-a.txt"] {
            fs::write(d.join(n), "").unwrap();
            set_mtime(&d.join(n), 50);
        }
        assert_eq!(
            s.list_untitled().unwrap(),
            vec![d.join("memo-a.txt"), d.join("memo-b.txt")]
        );
    }

    #[test]
    fn session_missing_font_per_os() {
        assert_eq!(Session::empty(Os::Linux).font, "Noto Sans Mono CJK JP");
        assert_eq!(Session::empty(Os::Windows).font, "BIZ UDゴシック");
    }

    #[test]
    fn session_missing() {
        let (_t, s) = setup();
        assert_eq!(s.load_session().unwrap(), Session::empty(Os::Linux));
        let e = Session::empty(Os::Linux);
        assert_eq!(e.tabs, vec![]);
        assert_eq!((e.active, e.width, e.height), (0, 800, 600));
        assert!(!e.wrap && e.preview_line_numbers);
        assert_eq!(e.zoom, 0);
        assert_eq!(e.font, osdep::default_font(Os::Linux));
        assert_eq!(e.preview_html, HtmlMode::Safe);
        assert_eq!(e.appearance, Appearance::System);
        assert_eq!(e.keyscheme, Scheme::Emacs);
    }

    #[test]
    fn empty_session_preview_html_is_safe() {
        let j = empty_json();
        assert_eq!(j["preview_html"], "safe");
        assert!(!j.contains_key("preview_sanitize"));
        assert_eq!(j["version"], 1);
    }

    #[test]
    fn session_legacy_preview_sanitize() {
        let cases = [
            (json!(true), HtmlMode::Text),
            (json!(false), HtmlMode::Safe),
            (json!("yes"), HtmlMode::Safe),
            (json!(1), HtmlMode::Safe),
            (Value::Null, HtmlMode::Safe),
        ];
        for (legacy, expected) in cases {
            let (_t, s) = setup();
            let mut j = empty_json();
            j.remove("preview_html");
            j.insert("preview_sanitize".into(), legacy.clone());
            write_session(&s, &Value::Object(j));
            assert_eq!(s.load_session().unwrap().preview_html, expected, "{legacy}");
            // 保存し直すと旧キーは残らない
            let out = s.session_path();
            s.save_session(&s.load_session().unwrap()).unwrap();
            assert!(
                !fs::read_to_string(out)
                    .unwrap()
                    .contains("preview_sanitize")
            );
        }
    }

    #[test]
    fn session_without_preview_html_is_safe() {
        let (_t, s) = setup();
        let mut j = empty_json();
        j.remove("preview_html");
        write_session(&s, &Value::Object(j));
        assert_eq!(s.load_session().unwrap().preview_html, HtmlMode::Safe);
    }

    #[test]
    fn session_new_key_wins_over_legacy() {
        for legacy in [true, false] {
            let (_t, s) = setup();
            let mut j = empty_json();
            j.insert("preview_html".into(), json!("raw"));
            j.insert("preview_sanitize".into(), json!(legacy));
            write_session(&s, &Value::Object(j));
            assert_eq!(s.load_session().unwrap().preview_html, HtmlMode::Raw);
        }
    }

    #[test]
    fn session_without_preview_line_numbers_is_true() {
        let (_t, s) = setup();
        let mut j = empty_json();
        j.remove("preview_line_numbers");
        write_session(&s, &Value::Object(j));
        assert!(s.load_session().unwrap().preview_line_numbers);
    }

    #[test]
    fn session_roundtrip() {
        let (_t, s) = setup();
        let mut d = Session::empty(Os::Linux);
        d.tabs = vec![
            TabEntry {
                path: "/x/日本語.txt".into(),
                untitled: false,
                cursor: 3,
            },
            TabEntry {
                path: "/y/memo-1.txt".into(),
                untitled: true,
                cursor: 0,
            },
        ];
        d.active = 1;
        d.zoom = 2;
        d.wrap = true;
        d.width = 1000;
        d.height = 700;
        d.preview_html = HtmlMode::Text;
        d.preview_line_numbers = false;
        d.appearance = Appearance::Dark;
        d.keyscheme = Scheme::Windows;
        s.save_session(&d).unwrap();
        assert_eq!(s.session_path(), s.dir().join("session.json"));
        assert_eq!(s.load_session().unwrap(), d);
        // 非 ASCII はそのまま、字下げは 2 つ
        let text = fs::read_to_string(s.session_path()).unwrap();
        assert!(text.contains("日本語"));
        assert!(text.contains("\n  \"tabs\": [\n    {\n      \"path\""));
    }

    #[test]
    fn broken_json_recovery() {
        let (_t, s) = setup();
        let p = s.session_path();
        fs::write(&p, "{not json").unwrap();
        assert_eq!(s.load_session().unwrap(), Session::empty(Os::Linux));
        assert!(!p.exists());
        assert_eq!(
            fs::read_to_string(s.dir().join("session.json.bak")).unwrap(),
            "{not json"
        );
    }

    #[test]
    fn invalid_utf8_recovery() {
        let (_t, s) = setup();
        fs::write(s.session_path(), b"\xff\xfe{}").unwrap();
        assert_eq!(s.load_session().unwrap(), Session::empty(Os::Linux));
        assert!(s.dir().join("session.json.bak").exists());
    }

    #[test]
    fn wrong_shape_recovery() {
        for bad in [
            json!({"tabs": "x"}),
            json!([]),
            json!({"tabs": [1]}),
            json!({"tabs": [], "active": "0"}),
            json!({"tabs": [], "window": []}),
            json!({}),
        ] {
            let (_t, s) = setup();
            write_session(&s, &bad);
            assert_eq!(
                s.load_session().unwrap(),
                Session::empty(Os::Linux),
                "{bad}"
            );
            assert!(s.dir().join("session.json.bak").exists(), "{bad}");
        }
    }

    #[test]
    fn bak_is_overwritten() {
        let (_t, s) = setup();
        fs::write(s.dir().join("session.json.bak"), "old").unwrap();
        fs::write(s.session_path(), "{bad").unwrap();
        s.load_session().unwrap();
        assert_eq!(
            fs::read_to_string(s.dir().join("session.json.bak")).unwrap(),
            "{bad"
        );
    }

    #[test]
    fn session_old_without_font() {
        let (_t, s) = setup();
        write_session(&s, &json!({"version": 1, "tabs": [], "zoom": 3}));
        let d = s.load_session().unwrap();
        assert_eq!(d.font, osdep::default_font(Os::Linux));
        assert_eq!(d.zoom, 3);
    }

    #[test]
    fn session_old_without_appearance() {
        let (_t, s) = setup();
        write_session(&s, &json!({"version": 1, "tabs": [], "zoom": 3}));
        assert_eq!(s.load_session().unwrap().appearance, Appearance::System);
    }

    #[test]
    fn per_key_defaults_and_clamp() {
        let (_t, s) = setup();
        write_session(
            &s,
            &json!({
                "tabs": [{"path": "/a", "untitled": "yes", "cursor": -4},
                         {"path": 5}, {"path": "/b", "cursor": 1.5}],
                "active": 2, "window": {"width": 0, "height": "x"},
                "wrap": 1, "zoom": 99, "font": 3, "preview_html": "bogus",
                "preview_line_numbers": "no", "appearance": ["dark"], "keyscheme": "vim",
            }),
        );
        let d = s.load_session().unwrap();
        assert_eq!(d.tabs.len(), 2);
        assert_eq!(
            d.tabs[0],
            TabEntry {
                path: "/a".into(),
                untitled: false,
                cursor: 0
            }
        );
        assert_eq!(d.tabs[1].cursor, 0);
        assert_eq!(d.active, 1); // 捨てたタブの分だけ詰める
        // 範囲外の active は最後のエントリに丸める
        write_session(
            &s,
            &json!({"tabs": [{"path": "/a"}, {"path": "/b"}], "active": 5}),
        );
        assert_eq!(s.load_session().unwrap().active, 1);
        // active のタブ自身が捨てられたら、手前の残ったタブ。手前に無ければ先頭
        write_session(
            &s,
            &json!({"tabs": [{"path": "/a"}, {"path": "/b"}, {"path": 5}, {"path": "/c"}], "active": 2}),
        );
        assert_eq!(s.load_session().unwrap().active, 1);
        write_session(
            &s,
            &json!({"tabs": [{"path": 5}, {"path": "/b"}], "active": 0}),
        );
        assert_eq!(s.load_session().unwrap().active, 0);
        assert_eq!((d.width, d.height), (800, 600));
        assert!(!d.wrap);
        assert_eq!(d.zoom, 20);
        assert_eq!(d.font, osdep::default_font(Os::Linux));
        assert_eq!(d.preview_html, HtmlMode::Safe);
        assert!(d.preview_line_numbers);
        assert_eq!(d.appearance, Appearance::System);
        assert_eq!(d.keyscheme, Scheme::Emacs);
        write_session(&s, &json!({"tabs": [], "zoom": -50}));
        assert_eq!(s.load_session().unwrap().zoom, -5);
    }

    /// Python 版 (ensure_ascii=False, indent=2) が書いた session.json をそのまま読める。
    #[test]
    fn reads_python_written_session() {
        let (_t, s) = setup();
        let text = r#"{
  "version": 1,
  "tabs": [
    {
      "path": "/home/u/日本語.txt",
      "untitled": false,
      "cursor": 12
    },
    {
      "path": "/home/u/.memo/memo-20260102-030405.txt",
      "untitled": true,
      "cursor": 0
    }
  ],
  "active": 1,
  "window": {
    "width": 1024,
    "height": 768
  },
  "wrap": true,
  "zoom": 4,
  "font": "DejaVu Sans Mono",
  "preview_html": "raw",
  "preview_line_numbers": false,
  "appearance": "dark",
  "keyscheme": "windows"
}"#;
        fs::write(s.session_path(), text).unwrap();
        let d = s.load_session().unwrap();
        assert_eq!(d.tabs.len(), 2);
        assert_eq!(d.tabs[0].path, "/home/u/日本語.txt");
        assert_eq!(d.tabs[0].cursor, 12);
        assert!(d.tabs[1].untitled);
        assert_eq!(d.active, 1);
        assert_eq!((d.width, d.height), (1024, 768));
        assert!(d.wrap);
        assert_eq!(d.zoom, 4);
        assert_eq!(d.font, "DejaVu Sans Mono");
        assert_eq!(d.preview_html, HtmlMode::Raw);
        assert!(!d.preview_line_numbers);
        assert_eq!(d.appearance, Appearance::Dark);
        assert_eq!(d.keyscheme, Scheme::Windows);
        assert!(!s.dir().join("session.json.bak").exists());
        // 書き戻すと Python 版と同じ本文になる
        assert_eq!(String::from_utf8(d.to_json()).unwrap(), text);
    }

    /// Windows 版 Python がリモートのタブと remote_last を書いたセッション (古い形の remote_last)。
    #[test]
    fn windows_python_remote_session_old_remote_last() {
        let (_t, s) = setup();
        write_session(
            &s,
            &json!({
                "version": 1,
                "tabs": [{"path": "/ssh:host:/etc/hosts", "untitled": false, "cursor": 2},
                         {"path": "C:\\Users\\u\\a.txt", "untitled": false, "cursor": 0}],
                "active": 0, "window": {"width": 800, "height": 600},
                "wrap": false, "zoom": 0, "font": "BIZ UDゴシック",
                "preview_html": "safe", "preview_line_numbers": true,
                "appearance": "system", "keyscheme": "emacs",
                "remote_last": {"host": "host", "dir": "/etc"},
            }),
        );
        let d = s.load_session().unwrap();
        assert_eq!(d.tabs.len(), 2);
        assert_eq!(d.tabs[0].path, "/ssh:host:/etc/hosts");
        assert_eq!(d.font, "BIZ UDゴシック");
        assert_eq!(
            d.remote_last,
            Some(RemoteLast {
                host: Some("host".into()),
                dir: Some("/etc".into()),
                tab: PlaceTab::Local,
                local_dir: None,
            })
        );
        s.save_session(&d).unwrap();
        let back: Value = serde_json::from_slice(&fs::read(s.session_path()).unwrap()).unwrap();
        assert_eq!(
            back["remote_last"],
            json!({"host": "host", "dir": "/etc", "tab": "local", "local_dir": ""})
        );
    }

    #[test]
    fn remote_last_roundtrip() {
        let (_t, s) = setup();
        let mut d = Session::empty(Os::Linux);
        d.remote_last = Some(RemoteLast {
            host: Some("me@host#2222".into()),
            dir: Some("/home/me".into()),
            tab: PlaceTab::Remote,
            local_dir: Some("/tmp/日本".into()),
        });
        s.save_session(&d).unwrap();
        assert_eq!(s.load_session().unwrap(), d);
        // 何も覚えていなければキーを書かない
        d.remote_last = Some(RemoteLast::default());
        s.save_session(&d).unwrap();
        assert!(
            !fs::read_to_string(s.session_path())
                .unwrap()
                .contains("remote_last")
        );
        assert_eq!(s.load_session().unwrap().remote_last, None);
        d.remote_last = None;
        s.save_session(&d).unwrap();
        assert!(
            !fs::read_to_string(s.session_path())
                .unwrap()
                .contains("remote_last")
        );
    }

    /// Python 版が書いた session.json (remote_last を含む) を読んで書き戻すと同じ本文になる。
    #[test]
    fn python_session_with_remote_last_roundtrips() {
        let (_t, s) = setup();
        let text = "{
  \"version\": 1,
  \"tabs\": [
    {
      \"path\": \"/ssh:me@host#2222:/home/me/a.txt\",
      \"untitled\": false,
      \"cursor\": 5
    }
  ],
  \"active\": 0,
  \"window\": {
    \"width\": 800,
    \"height\": 600
  },
  \"wrap\": false,
  \"zoom\": 0,
  \"font\": \"BIZ UDゴシック\",
  \"preview_html\": \"safe\",
  \"preview_line_numbers\": true,
  \"appearance\": \"system\",
  \"keyscheme\": \"emacs\",
  \"remote_last\": {
    \"host\": \"me@host#2222\",
    \"dir\": \"/home/me\",
    \"tab\": \"remote\",
    \"local_dir\": \"/tmp\"
  }
}";
        fs::write(s.session_path(), text).unwrap();
        let d = s.load_session().unwrap();
        assert_eq!(d.remote_last.as_ref().unwrap().tab, PlaceTab::Remote);
        assert_eq!(String::from_utf8(d.to_json()).unwrap(), text);
    }

    #[test]
    fn remote_last_parse_rules() {
        let parse = |v: Value| RemoteLast::from_value(&v);
        // host が空なら dir も覚えない
        let l = parse(json!({"host": "", "dir": "/x", "tab": "remote", "local_dir": ""})).unwrap();
        assert_eq!((l.host, l.dir, l.tab), (None, None, PlaceTab::Remote));
        // 不正な tab は local。/ で始まらない dir は無視
        let l = parse(json!({"host": "h", "dir": "x", "tab": "bogus", "local_dir": "/l"})).unwrap();
        assert_eq!(l.host.as_deref(), Some("h"));
        assert_eq!(l.dir, None);
        assert_eq!(l.tab, PlaceTab::Local);
        assert_eq!(l.local_dir.as_deref(), Some("/l"));
        // 型が違うものは無いものとして扱う
        let l = parse(json!({"host": 1, "dir": 2, "tab": 3, "local_dir": 4})).unwrap();
        assert!(!l.remembers());
        assert_eq!(parse(json!([])), None);
        // 覚えていなければ Session では None
        let (_t, s) = setup();
        for v in [json!({}), json!("x"), json!({"host": "", "tab": "local"})] {
            let mut j = empty_json();
            j.insert("remote_last".into(), v);
            write_session(&s, &Value::Object(j));
            assert_eq!(s.load_session().unwrap().remote_last, None);
        }
    }

    #[test]
    fn window_position_roundtrip() {
        let (_t, s) = setup();
        let display = |x, y, width, height| Display {
            x,
            y,
            width,
            height,
        };
        let (main, left) = (display(0, 0, 1920, 1080), display(-2560, -200, 2560, 1440));
        let mut d = Session::empty(Os::Linux);
        d.width = 1000;
        d.height = 700;
        d.window_position = Some(WindowPosition::new(-120, 80, vec![main, left]));
        s.save_session(&d).unwrap();

        let v: Value = serde_json::from_slice(&fs::read(s.session_path()).unwrap()).unwrap();
        assert_eq!(
            v["window_position"],
            json!({
                "x": -120,
                "y": 80,
                "displays": [
                    {"x": -2560, "y": -200, "width": 2560, "height": 1440},
                    {"x": 0, "y": 0, "width": 1920, "height": 1080},
                ],
            })
        );
        // window の形は変えない
        assert_eq!(v["window"], json!({"width": 1000, "height": 700}));
        assert_eq!(s.load_session().unwrap(), d);

        // 並びが違うファイルも、読むときに並べ替える
        let mut v = v;
        v["window_position"]["displays"]
            .as_array_mut()
            .unwrap()
            .reverse();
        write_session(&s, &v);
        assert_eq!(s.load_session().unwrap(), d);
    }

    #[test]
    fn window_position_is_omitted_when_none() {
        let (_t, s) = setup();
        let d = Session::empty(Os::Linux);
        assert_eq!(d.window_position, None);
        s.save_session(&d).unwrap();
        let text = fs::read_to_string(s.session_path()).unwrap();
        assert!(!text.contains("window_position"));
        // window は元の memo と同じ形のまま
        let v: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(v["window"], json!({"width": 800, "height": 600}));
        // 項目が無いファイルは None で読める
        assert_eq!(s.load_session().unwrap().window_position, None);
    }

    #[test]
    fn window_position_of_wrong_shape_is_ignored() {
        let good = json!({
            "x": 1, "y": 2,
            "displays": [{"x": 0, "y": 0, "width": 1920, "height": 1080}],
        });
        let (_t, s) = setup();
        let load = |v: &Value| {
            let mut j = empty_json();
            j.insert("window".into(), json!({"width": 1000, "height": 700}));
            j.insert("window_position".into(), v.clone());
            write_session(&s, &Value::Object(j));
            let d = s.load_session().unwrap();
            // ほかの項目は壊れたものとして扱わない
            assert!(!s.dir().join("session.json.bak").exists(), "{v}");
            assert_eq!((d.width, d.height), (1000, 700), "{v}");
            d.window_position
        };
        assert_eq!(
            load(&good),
            Some(WindowPosition::new(
                1,
                2,
                vec![Display {
                    x: 0,
                    y: 0,
                    width: 1920,
                    height: 1080,
                }]
            ))
        );
        let d = json!({"x": 0, "y": 0, "width": 1920, "height": 1080});
        for bad in [
            Value::Null,
            json!("1x2"),
            json!(5),
            json!({}),
            json!([1, 2, [[0, 0, 1920, 1080]]]),
            json!({"x": 1, "y": 2, "displays": []}),
            json!({"x": "1", "y": 2, "displays": [d]}),
            json!({"x": 1, "y": 2, "displays": [{"x": 0, "y": 0, "width": -1920, "height": 1080}]}),
            json!({"x": 2_147_483_648_i64, "y": 2, "displays": [d]}),
        ] {
            assert_eq!(load(&bad), None, "{bad}");
        }
    }

    #[test]
    fn resolve_font_cases() {
        let installed = ["DejaVu Sans Mono", "Noto Sans Mono CJK JP"];
        assert_eq!(
            resolve_font("DejaVu Sans Mono", installed),
            "DejaVu Sans Mono"
        );
        assert_eq!(
            resolve_font("dejavu sans mono", installed),
            "DejaVu Sans Mono"
        );
        assert_eq!(resolve_font("Missing", installed), "");
        assert_eq!(resolve_font("", installed), "");
        assert_eq!(resolve_font("", [""]), "");
        assert_eq!(resolve_font("x", Vec::<String>::new()), "");
        assert_eq!(
            resolve_font(
                "noto sans mono cjk jp",
                vec![String::from("Noto Sans Mono CJK JP")]
            ),
            "Noto Sans Mono CJK JP"
        );
    }

    #[test]
    fn local_time_stamp() {
        assert_eq!(
            LocalTime::new(2026, 12, 31, 23, 59, 59).stamp(),
            "20261231-235959"
        );
        assert_eq!(now().stamp(), "20260102-030405");
    }
}
