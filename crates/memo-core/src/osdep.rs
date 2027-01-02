//! OS ごとの違い (データの場所、既定のフォント、既定の改行、URL を開く、関連付けられたアプリ)。
//!
//! 元の Python 版 `memo/osdep.py` (windows ブランチ) の移植。
//! OS と環境変数は引数で受け取れるので、どの OS でも両方の分岐をテストできる。
//! 実環境を使う薄い関数は `*_here` / `Env::from_process` / `Os::current`。

use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::io;
use std::path::{Path, PathBuf};

use crate::location::DocPath;
use crate::preview;
use crate::textio::Newline;

/// Ubuntu での既定のフォント。
pub const LINUX_FONT: &str = "Noto Sans Mono CJK JP";
/// Windows での既定のフォント。
pub const WINDOWS_FONT: &str = "BIZ UDゴシック";
/// Windows で `WINDOWS_FONT` が無いときに順に試す。
pub const FONT_FALLBACKS: &[&str] = &["BIZ UDGothic", "MS ゴシック", "MS Gothic"];

/// OS の種類。Windows 以外は Linux と同じ扱い (XDG の規約)。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Os {
    Linux,
    Windows,
}

impl Os {
    /// 実行中の OS。
    pub const fn current() -> Os {
        if cfg!(windows) {
            Os::Windows
        } else {
            Os::Linux
        }
    }
}

/// 環境変数とホームディレクトリ。テストで差し替えるための入れ物。
#[derive(Debug, Clone, Default)]
pub struct Env {
    vars: HashMap<String, String>,
    /// パッケージ (MSIX) のファミリ名。パッケージとして動いていなければ None。
    package_family: Option<String>,
    /// ホームディレクトリ (Python の `Path.home()` 相当)。
    pub home: PathBuf,
}

impl Env {
    /// 空の環境変数と、指定のホーム。
    pub fn new(home: impl Into<PathBuf>) -> Self {
        Env {
            vars: HashMap::new(),
            package_family: None,
            home: home.into(),
        }
    }

    /// 環境変数を 1 つ設定する。
    pub fn with(mut self, key: &str, value: impl Into<String>) -> Self {
        self.vars.insert(key.to_owned(), value.into());
        self
    }

    /// パッケージ (MSIX) のファミリ名を設定する。空文字は「無い」として扱う。
    pub fn with_package_family(mut self, name: impl Into<String>) -> Self {
        self.package_family = Some(name.into()).filter(|n| !n.is_empty());
        self
    }

    /// 実行中のプロセスの環境変数とホーム (取れなければ `.`)。
    /// 名前か値が Unicode でない変数は、無いものとして扱う (xmemo が使う変数の誤りは `invalid_vars` で調べる)。
    /// Windows の自分のパッケージとして動いているときは、そのファミリ名も入れる。
    pub fn from_process() -> Self {
        Env {
            vars: unicode_vars(std::env::vars_os()),
            package_family: current_package_family(),
            home: std::env::home_dir().unwrap_or_else(|| PathBuf::from(".")),
        }
    }

    /// 環境変数の値。空文字は「無い」として扱う。
    fn get(&self, key: &str) -> Option<&str> {
        self.vars
            .get(key)
            .map(String::as_str)
            .filter(|v| !v.is_empty())
    }

    /// パッケージ (MSIX) のファミリ名。パッケージとして動いていなければ None。
    pub fn package_family(&self) -> Option<&str> {
        self.package_family.as_deref()
    }
}

/// 名前と値の両方が Unicode の変数だけを残す。`std::env::vars` は、Unicode でないものが 1 つでもあると panic する。
fn unicode_vars(vars: impl IntoIterator<Item = (OsString, OsString)>) -> HashMap<String, String> {
    vars.into_iter()
        .filter_map(|(k, v)| Some((k.into_string().ok()?, v.into_string().ok()?)))
        .collect()
}

// xmemo が自分で読む環境変数。`invalid_vars` はこの順に返す。
// xmemo が環境変数を新しく読むようにしたら、ここにも足す (`instance.rs` と `errlog.rs` で読むものも含む)。
/// 両方の OS で使う変数。
const COMMON_VARS: &[&str] = &[
    "RMEMO_DIR",
    "RMEMO_SINGLE_INSTANCE",
    "RMEMO_DEBUG",
    "LOGNAME",
    "USER",
    "LNAME",
    "USERNAME",
];
/// Windows だけで使う変数。
const WINDOWS_VARS: &[&str] = &["APPDATA", "LOCALAPPDATA", "PATHEXT"];
/// Linux だけで使う変数。
const LINUX_VARS: &[&str] = &["HOME", "XDG_DATA_HOME", "XDG_RUNTIME_DIR", "SSH_AUTH_SOCK"];

/// xmemo が使う環境変数のうち、値が Unicode でないもの。名前と、表示用の値 (正しくない文字は `\u{FFFD}`) の組で、
/// 決まった順に返す。名前は、Windows では ASCII の大文字と小文字を区別しない。
pub fn invalid_vars(
    os: Os,
    vars: impl IntoIterator<Item = (OsString, OsString)>,
) -> Vec<(String, String)> {
    let invalid: Vec<(OsString, OsString)> = vars
        .into_iter()
        .filter(|(_, v)| v.to_str().is_none())
        .collect();
    let (os_vars, same): (_, fn(&OsStr, &str) -> bool) = match os {
        Os::Windows => (WINDOWS_VARS, |k, name| k.eq_ignore_ascii_case(name)),
        Os::Linux => (LINUX_VARS, |k, name| k == name),
    };
    COMMON_VARS
        .iter()
        .chain(os_vars)
        .filter_map(|name| {
            let (_, v) = invalid.iter().find(|(k, _)| same(k, name))?;
            Some(((*name).to_owned(), v.to_string_lossy().into_owned()))
        })
        .collect()
}

/// xmemo のパッケージのファミリ名の、発行元のハッシュより前の部分 (マニフェストの Identity の Name と `_`)。
#[cfg(any(windows, test))]
const OWN_FAMILY_PREFIX: &str = "cbtks.xmemo_";

/// xmemo 自身のパッケージのファミリ名か。別のパッケージのアプリから起動されると、そのアプリの
/// ファミリ名を引き継ぐことがある。そのときは使わない (メモが別のアプリの場所に入ってしまう)。
#[cfg(any(windows, test))]
fn is_own_family(name: &str) -> bool {
    name.starts_with(OWN_FAMILY_PREFIX)
}

/// 実行中のプロセスのパッケージのファミリ名。プロセスの間は変わらないので、1 回だけ調べる。
#[cfg(windows)]
fn current_package_family() -> Option<String> {
    static FAMILY: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    FAMILY.get_or_init(query_package_family).clone()
}

/// パッケージは Windows だけにある。
#[cfg(not(windows))]
fn current_package_family() -> Option<String> {
    None
}

/// Windows API にファミリ名を尋ねる。パッケージでない (`APPMODEL_ERROR_NO_PACKAGE`) ときと、
/// ほかの失敗は None (パッケージなしと同じ場所を使う)。
#[cfg(windows)]
fn query_package_family() -> Option<String> {
    use windows_sys::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, ERROR_SUCCESS};
    use windows_sys::Win32::Storage::Packaging::Appx::GetCurrentPackageFamilyName;

    let mut len = 0u32;
    // SAFETY: len は有効な変数。長さ 0 なので、API はバッファー (null) に書かず、要る長さだけを len に入れる。
    let rc = unsafe { GetCurrentPackageFamilyName(&mut len, std::ptr::null_mut()) };
    if rc != ERROR_INSUFFICIENT_BUFFER {
        return None;
    }
    let mut buf = vec![0u16; len as usize];
    // SAFETY: buf は len 文字分 (終端の NUL を含む) の書き込める領域で、呼び出しの間は生きている。
    let rc = unsafe { GetCurrentPackageFamilyName(&mut len, buf.as_mut_ptr()) };
    if rc != ERROR_SUCCESS {
        return None;
    }
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16(&buf[..end])
        .ok()
        .filter(|n| is_own_family(n))
}

/// `%LOCALAPPDATA%` (無ければ `~/AppData/Local`)。
fn local_app_data(env: &Env) -> PathBuf {
    match env.get("LOCALAPPDATA") {
        Some(l) => PathBuf::from(l),
        None => env.home.join("AppData").join("Local"),
    }
}

/// パッケージ (MSIX) の AppData の実の場所: `%LOCALAPPDATA%\Packages\<ファミリ名>\LocalCache`。
/// パッケージとして動いていなければ (Linux は常に) None。
///
/// パッケージのアプリが AppData に新しく作ったファイルは、Windows がこの下の `Roaming` と `Local` に
/// 振り替える。パッケージの外のアプリ (ブラウザなど) からは元のパスで見えないので、
/// 渡したパスをそのまま開けるように、初めから振り替え先のパスを使う。
pub fn package_local_cache(os: Os, env: &Env) -> Option<PathBuf> {
    if os != Os::Windows {
        return None;
    }
    let family = env.package_family()?;
    Some(
        local_app_data(env)
            .join("Packages")
            .join(family)
            .join("LocalCache"),
    )
}

/// メモの保存先。`RMEMO_DIR` が最優先。作成はしない。
/// 次に Windows は `%APPDATA%\xmemo` (無ければ `~/AppData/Roaming/xmemo`)、それ以外は `~/.xmemo`。
/// パッケージ (MSIX) として動いているときは `%LOCALAPPDATA%\Packages\<ファミリ名>\LocalCache\Roaming\xmemo`
/// (理由は `package_local_cache`)。
pub fn data_dir(os: Os, env: &Env) -> PathBuf {
    if let Some(d) = env.get("RMEMO_DIR") {
        return PathBuf::from(d);
    }
    match os {
        Os::Windows => {
            let base = match (package_local_cache(os, env), env.get("APPDATA")) {
                (Some(p), _) => p.join("Roaming"),
                (None, Some(a)) => PathBuf::from(a),
                (None, None) => env.home.join("AppData").join("Roaming"),
            };
            base.join("xmemo")
        }
        Os::Linux => env.home.join(".xmemo"),
    }
}

/// `mermaid.min.js` などの置き場所 (ローカルのデータ)。作成はしない。
/// Windows は `%LOCALAPPDATA%\xmemo`、それ以外は `${XDG_DATA_HOME:-~/.local/share}/xmemo`。
/// パッケージ (MSIX) として動いているときは `%LOCALAPPDATA%\Packages\<ファミリ名>\LocalCache\Local\xmemo`
/// (理由は `package_local_cache`)。`RMEMO_DIR` には関わらない。
pub fn local_data_dir(os: Os, env: &Env) -> PathBuf {
    let base = match os {
        Os::Windows => match package_local_cache(os, env) {
            Some(p) => p.join("Local"),
            None => local_app_data(env),
        },
        Os::Linux => match env.get("XDG_DATA_HOME") {
            Some(d) => PathBuf::from(d),
            None => {
                let home = env.get("HOME").map(PathBuf::from);
                home.unwrap_or_else(|| env.home.clone())
                    .join(".local")
                    .join("share")
            }
        },
    };
    base.join("xmemo")
}

/// 二重起動の防止などのソケット用のディレクトリ。Linux は `$XDG_RUNTIME_DIR`。
/// 無ければ (Windows は常に) None。
pub fn runtime_dir(os: Os, env: &Env) -> Option<PathBuf> {
    match os {
        Os::Windows => None,
        Os::Linux => env.get("XDG_RUNTIME_DIR").map(PathBuf::from),
    }
}

/// プレビューの HTML のディレクトリを置く親。作成はしない。
/// パッケージ (MSIX) として動いているときは `local_data_dir` の下の `preview` (一時ディレクトリは振り替えられ、
/// ブラウザから開けないことがある)。それ以外は、`$XDG_RUNTIME_DIR` (Linux) があればそこ、
/// 無ければ `temp_dir` (システムの一時ディレクトリ)。
pub fn preview_parent(os: Os, env: &Env, temp_dir: &Path) -> PathBuf {
    if package_local_cache(os, env).is_some() {
        return local_data_dir(os, env).join("preview");
    }
    runtime_dir(os, env)
        .filter(|d| d.is_dir())
        .unwrap_or_else(|| temp_dir.to_path_buf())
}

/// Windows のパスを比べるための形。`\\?\` の接頭辞、区切り、大文字小文字、続いた区切り、
/// 末尾の区切りの違いをなくす。Linux 上でもテストできるように、文字列として扱う
/// (Linux の `Path::join` は `\` で終わる値にも `/` を足すので、区切りが続くことがある)。
fn windows_path_key(p: &Path) -> String {
    let s = p.to_string_lossy().replace('/', "\\").to_lowercase();
    let s = match s.strip_prefix(r"\\?\unc\") {
        Some(rest) => format!(r"\\{rest}"),
        None => s.strip_prefix(r"\\?\").unwrap_or(&s).to_owned(),
    };
    // UNC の先頭の `\\` は残し、そのあとの続いた区切りを 1 つにする
    let (head, rest) = match s.strip_prefix(r"\\") {
        Some(rest) => (r"\\", rest),
        None => ("", s.as_str()),
    };
    let mut key = String::from(head);
    for c in rest.chars() {
        if !(c == '\\' && key.ends_with('\\') && key.len() > head.len()) {
            key.push(c);
        }
    }
    key.trim_end_matches('\\').to_owned()
}

/// パッケージ版で、保存が自分の `LocalCache` に振り替えられたか。`requested` は頼んだ保存先、
/// `actual` はその `canonicalize` の結果。頼んだ先が初めから `LocalCache` の下なら、振り替えではない。
/// パッケージとして動いていなければ常に false。
pub fn is_redirected(os: Os, env: &Env, requested: &Path, actual: &Path) -> bool {
    let Some(cache) = package_local_cache(os, env) else {
        return false;
    };
    // `actual` は canonicalize で短い名前 (8.3) やリンクが解かれている。`%LOCALAPPDATA%` がそれらを
    // 含むときにも合うように、LocalCache も解いた形と比べる。解けなければ書かれたままの形だけ
    let mut caches = vec![windows_path_key(&cache)];
    if let Ok(real) = std::fs::canonicalize(&cache) {
        caches.push(windows_path_key(&real));
    }
    let inside = |p: &Path| {
        let p = windows_path_key(p);
        caches.iter().any(|c| {
            p.strip_prefix(c.as_str())
                .is_some_and(|rest| rest.is_empty() || rest.starts_with('\\'))
        })
    };
    !inside(requested) && inside(actual)
}

/// 外部のアプリに渡すパス。パッケージ版で、ファイルが自分の `LocalCache` に振り替えられているときは
/// (`is_redirected`)、外のアプリからも見える実在のパスを返す。そのほか (ファイルが無いときを含む) は、
/// `path` のまま。
pub fn external_path(os: Os, env: &Env, path: &Path) -> PathBuf {
    match std::fs::canonicalize(path) {
        Ok(actual) if is_redirected(os, env, &preview::abspath(path), &actual) => {
            strip_verbatim(&actual)
        }
        _ => path.to_path_buf(),
    }
}

/// `canonicalize` が付ける `\\?\` と `\\?\UNC\` を外す (受け取れないアプリがある)。ドライブ名が続かないもの
/// (`\\?\Volume{...}` など) は、外すと別の意味になるので変えない。
fn strip_verbatim(path: &Path) -> PathBuf {
    let Some(rest) = path.to_str().and_then(|s| s.strip_prefix(r"\\?\")) else {
        return path.to_path_buf();
    };
    match rest.as_bytes() {
        [b'U' | b'u', b'N' | b'n', b'C' | b'c', b'\\', ..] => {
            PathBuf::from(format!(r"\\{}", &rest[4..]))
        }
        [d, b':', b'\\', ..] if d.is_ascii_alphabetic() => PathBuf::from(rest),
        _ => path.to_path_buf(),
    }
}

/// 既定のフォント。
pub fn default_font(os: Os) -> &'static str {
    match os {
        Os::Windows => WINDOWS_FONT,
        Os::Linux => LINUX_FONT,
    }
}

/// 新しく作る文書の改行コード。Windows は CRLF、それ以外は LF。
/// remote-ssh 先の文書は `default_newline_for` を使う (常に LF)。
pub fn default_newline(os: Os) -> Newline {
    match os {
        Os::Windows => Newline::Crlf,
        Os::Linux => Newline::Lf,
    }
}

/// 場所に応じた、新しく作る文書の改行コード。remote-ssh 先は常に LF、ローカルは `default_newline`。
pub fn default_newline_for(os: Os, path: &DocPath) -> Newline {
    if path.is_remote() {
        Newline::Lf
    } else {
        default_newline(os)
    }
}

/// OpenSSH の設定の置き場所 (`~/.ssh`)。Windows は `%USERPROFILE%\.ssh` (= `Env.home/.ssh`)。作成はしない。
pub fn ssh_dir(_os: Os, env: &Env) -> PathBuf {
    env.home.join(".ssh")
}

/// ローカルのユーザー名。Python の `getpass.getuser()` と同じく LOGNAME、USER、LNAME、USERNAME の順に見る。
/// どれも無い (空を含む) と None。
pub fn local_user(env: &Env) -> Option<String> {
    ["LOGNAME", "USER", "LNAME", "USERNAME"]
        .iter()
        .find_map(|k| env.get(k).filter(|v| !v.is_empty()).map(str::to_owned))
}

/// ssh-agent のソケット (`SSH_AUTH_SOCK`)。Unix のときだけ意味を持つ。
/// Windows の名前付きパイプは別の経路で扱うので、ここでは使わない。無ければ (空も) None。
pub fn ssh_auth_sock(env: &Env) -> Option<PathBuf> {
    env.get("SSH_AUTH_SOCK").map(PathBuf::from)
}

/// 実環境のデータの保存先。
pub fn data_dir_here() -> PathBuf {
    data_dir(Os::current(), &Env::from_process())
}

/// 実環境のローカルのデータの置き場所。
pub fn local_data_dir_here() -> PathBuf {
    local_data_dir(Os::current(), &Env::from_process())
}

/// 実環境のランタイムディレクトリ。
pub fn runtime_dir_here() -> Option<PathBuf> {
    runtime_dir(Os::current(), &Env::from_process())
}

/// 実環境の既定のフォント。
pub fn default_font_here() -> &'static str {
    default_font(Os::current())
}

/// 実環境の新規文書の改行コード。
pub fn default_newline_here() -> Newline {
    default_newline(Os::current())
}

/// 既定のブラウザで `url` を開く (両方の OS で同じ動き)。
/// Linux は `xdg-open`、Windows は ShellExecute 相当 (`opener` クレート)。
/// 起動だけして待たない。単体テストはしない (環境のブラウザを起動してしまうため)。
pub fn open_url(url: &str) -> io::Result<()> {
    opener::open_browser(url).map_err(|e| io::Error::other(e.to_string()))
}

/// ファイルに関連付けられたアプリ。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Association {
    /// 無い。
    None,
    /// xmemo 自身。
    Own,
    /// ほかのアプリ。
    Other,
    /// 調べられない。
    Unknown,
}

/// 実環境で、`path` に関連付けられたアプリを調べる。アプリは起動しない。
///
/// - Windows: 拡張子だけで調べるので、`path` のファイルが無くてもよい。拡張子が無ければ None。
/// - Linux: `xdg-mime` がファイルの中身も見るので、実在する通常のファイルが要る。リモートの文書や
///   消えたファイルなど、`path` にファイルが無いときは Unknown を返す。一時ファイルを書いた後に、
///   そのパスで調べ直す。`xdg-mime` を使えないときと、
///   `XDG_MIME_TIMEOUT` までに答えないときも Unknown。外部のコマンドを 2 回待つ。
pub fn association(path: &Path) -> Association {
    #[cfg(windows)]
    return windows_association(path);
    #[cfg(not(windows))]
    return xdg_association(path);
}

/// 関連付けられたアプリで `path` を開く (Linux は `xdg-open`、Windows は ShellExecute の `open`)。
/// `open_url` と違い、環境変数 `BROWSER` は見ない。起動だけして待たない。Linux では、関連付けが無くても
/// 成功に見える。開いてよいかは確かめないので、先に `preview::preview_kind`、`is_dangerous`、`association` を見る。
/// 単体テストはしない (環境のアプリを起動してしまうため)。
pub fn open_associated(path: &Path) -> io::Result<()> {
    opener::open(path).map_err(|e| io::Error::other(e.to_string()))
}

/// `path` を開くとプログラムが動くおそれがあると、OS がみなすか (`preview::BLOCKED_EXTENSIONS` の漏れへの備え)。
///
/// - Windows: 環境変数 `PATHEXT` の拡張子か、`AssocIsDangerous` が true の拡張子。名前だけで決めるので、
///   ファイルが無くても、リモートのファイル名でもよい。
/// - Linux: 実行の権限が付いた通常のファイル (リンクは先を見る)。ファイルが無ければ false。
pub fn is_dangerous(os: Os, env: &Env, path: &Path) -> bool {
    match os {
        Os::Windows => {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            let pathext = pathext_extensions(env.get("PATHEXT").unwrap_or_default());
            preview::extension_candidates(&name)
                .any(|e| pathext.contains(&e) || assoc_is_dangerous(&e))
        }
        Os::Linux => is_executable_file(path),
    }
}

/// `PATHEXT` (`.COM;.EXE;...`) の拡張子 (点なしの小文字)。
fn pathext_extensions(value: &str) -> Vec<String> {
    value
        .split(';')
        .map(|e| e.trim().trim_start_matches('.').to_lowercase())
        .filter(|e| !e.is_empty())
        .collect()
}

/// 実行の権限 (所有者、グループ、その他のどれか) が付いた通常のファイルか。
#[cfg(unix)]
fn is_executable_file(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

/// 実行の権限は unix だけにある。
#[cfg(not(unix))]
fn is_executable_file(_path: &Path) -> bool {
    false
}

/// Windows が危険とみなす拡張子 (点なし) か。
#[cfg(windows)]
fn assoc_is_dangerous(ext: &str) -> bool {
    let ext = wide(&format!(".{ext}"));
    // SAFETY: ext は NUL で終わる UTF-16 の文字列で、呼び出しの間は生きている。
    unsafe { windows_sys::Win32::UI::Shell::AssocIsDangerous(ext.as_ptr()) != 0 }
}

/// `AssocIsDangerous` は Windows だけにある。
#[cfg(not(windows))]
fn assoc_is_dangerous(_ext: &str) -> bool {
    false
}

/// NUL で終わる UTF-16 の文字列。
#[cfg(windows)]
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

/// `AssocQueryStringW` の結果。失敗は HRESULT。
#[cfg(any(windows, test))]
type AssocResult = Result<String, i32>;

/// 関連付けが無いときの HRESULT (`HRESULT_FROM_WIN32(ERROR_NO_ASSOCIATION)`)。
#[cfg(any(windows, test))]
const HR_NO_ASSOCIATION: i32 = 0x8007_0483_u32 as i32;

/// `AssocQueryStringW` の結果から決める (#40 の S2 で測った順番)。
/// ストアアプリには EXECUTABLE を返さないものがあるので、APPID と DELEGATEEXECUTE も見る。
#[cfg(any(windows, test))]
fn classify_windows(
    app_id: &AssocResult,
    executable: &AssocResult,
    delegate_execute: &AssocResult,
) -> Association {
    let found = |r: &AssocResult| r.as_ref().is_ok_and(|s| !s.is_empty());
    if app_id
        .as_ref()
        .is_ok_and(|id| id.to_lowercase().starts_with(OWN_FAMILY_PREFIX))
    {
        return Association::Own;
    }
    match executable {
        Ok(exe) => {
            let name = exe.rsplit(['\\', '/']).next().unwrap_or_default();
            if name.eq_ignore_ascii_case("xmemo.exe") {
                Association::Own
            } else if name.eq_ignore_ascii_case("OpenWith.exe") {
                // 「プログラムから開く」の画面。関連付けが無いときに返る
                Association::None
            } else {
                Association::Other
            }
        }
        Err(HR_NO_ASSOCIATION) if found(app_id) || found(delegate_execute) => Association::Other,
        Err(HR_NO_ASSOCIATION) => Association::None,
        Err(_) => Association::Unknown,
    }
}

/// 拡張子に関連付けられたアプリを Windows に尋ねる。
#[cfg(windows)]
fn windows_association(path: &Path) -> Association {
    use windows_sys::Win32::UI::Shell::{
        ASSOCSTR_APPID, ASSOCSTR_DELEGATEEXECUTE, ASSOCSTR_EXECUTABLE,
    };

    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let Some(ext) = preview::dot_extension(&name) else {
        return Association::None;
    };
    classify_windows(
        &assoc_query(ASSOCSTR_APPID, &ext),
        &assoc_query(ASSOCSTR_EXECUTABLE, &ext),
        &assoc_query(ASSOCSTR_DELEGATEEXECUTE, &ext),
    )
}

/// 拡張子 (点付き) の `open` の情報を 1 つ取る。フラグは 0 (`ASSOCF_INIT_IGNOREUNKNOWN` を付けると、
/// 関連付けの無い `.tsv` でメモ帳が返る)。
#[cfg(windows)]
fn assoc_query(what: windows_sys::Win32::UI::Shell::ASSOCSTR, ext: &str) -> AssocResult {
    use windows_sys::Win32::UI::Shell::{ASSOCF_NONE, AssocQueryStringW};

    let (ext, verb) = (wide(ext), wide("open"));
    let mut len = 0u32;
    // SAFETY: ext と verb は NUL で終わる UTF-16 の文字列、len は有効な変数。出力が null なので、API は要る長さ
    // だけを len に入れる。
    let hr = unsafe {
        AssocQueryStringW(
            ASSOCF_NONE,
            what,
            ext.as_ptr(),
            verb.as_ptr(),
            std::ptr::null_mut(),
            &mut len,
        )
    };
    if hr < 0 {
        return Err(hr);
    }
    let mut buf = vec![0u16; len as usize];
    // SAFETY: buf は len 文字分 (終端の NUL を含む) の書き込める領域で、ほかは上と同じ。
    let hr = unsafe {
        AssocQueryStringW(
            ASSOCF_NONE,
            what,
            ext.as_ptr(),
            verb.as_ptr(),
            buf.as_mut_ptr(),
            &mut len,
        )
    };
    if hr < 0 {
        return Err(hr);
    }
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    Ok(String::from_utf16_lossy(&buf[..end]))
}

/// xmemo の `.desktop` のファイル名。
#[cfg(any(not(windows), test))]
const OWN_DESKTOP_FILE: &str = "io.github.cbtks.Rmemo.desktop";

/// `xdg-mime query filetype` の出力から MIME の種類を取る (`text/html; charset=...` の後ろは除く)。
/// 読み取れなければ None。
#[cfg(any(not(windows), test))]
fn parse_mime_type(output: &str) -> Option<&str> {
    let mime = output.trim().lines().next()?.split(';').next()?.trim();
    let (major, minor) = mime.split_once('/')?;
    let valid = |s: &str| !s.is_empty() && !s.contains(char::is_whitespace);
    (valid(major) && valid(minor)).then_some(mime)
}

/// `xdg-mime query default` の出力 (`.desktop` のファイル名。無ければ空) から決める。
#[cfg(any(not(windows), test))]
fn classify_desktop(output: &str) -> Association {
    match output.trim().lines().next().unwrap_or_default().trim() {
        "" => Association::None,
        OWN_DESKTOP_FILE => Association::Own,
        _ => Association::Other,
    }
}

/// ファイルの種類と、その既定のアプリを `xdg-mime` に尋ねる。
#[cfg(not(windows))]
fn xdg_association(path: &Path) -> Association {
    let path = preview::abspath(path);
    if !path.is_file() {
        return Association::Unknown;
    }
    let Some(filetype) = xdg_mime_query("filetype", path.as_os_str()) else {
        return Association::Unknown;
    };
    let Some(mime) = parse_mime_type(&filetype) else {
        return Association::Unknown;
    };
    match xdg_mime_query("default", mime.as_ref()) {
        Some(desktop) => classify_desktop(&desktop),
        None => Association::Unknown,
    }
}

/// `xdg-mime` の 1 回の答えを待つ時間 (画面のスレッドで待つので、止まり続けないようにする)。
#[cfg(not(windows))]
const XDG_MIME_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(2);

/// `xdg-mime query <what> <arg>` の標準出力。起動できない、失敗した、時間内に答えないときは None。
/// 時間切れのときは、待つスレッドを残して先へ進む (コマンドが終われば、スレッドも終わる)。
#[cfg(not(windows))]
fn xdg_mime_query(what: &str, arg: &std::ffi::OsStr) -> Option<String> {
    let mut cmd = std::process::Command::new("xdg-mime");
    cmd.args(["query", what])
        .arg(arg)
        .stdin(std::process::Stdio::null());
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(cmd.output());
    });
    let out = rx.recv_timeout(XDG_MIME_TIMEOUT).ok()?.ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    const WIN: Os = Os::Windows;
    const LIN: Os = Os::Linux;

    fn home(p: &Path) -> Env {
        Env::new(p)
    }

    #[test]
    fn default_newline_for_remote_is_lf() {
        let local = DocPath::parse("/tmp/a").unwrap();
        let remote = DocPath::parse("/ssh:h:/a").unwrap();
        assert_eq!(default_newline_for(WIN, &local), Newline::Crlf);
        assert_eq!(default_newline_for(LIN, &local), Newline::Lf);
        assert_eq!(default_newline_for(WIN, &remote), Newline::Lf);
        assert_eq!(default_newline_for(LIN, &remote), Newline::Lf);
    }

    #[test]
    fn ssh_dir_and_auth_sock() {
        let env = home(Path::new("/h")).with("SSH_AUTH_SOCK", "/run/agent");
        assert_eq!(ssh_dir(LIN, &env), Path::new("/h/.ssh"));
        assert_eq!(ssh_dir(WIN, &env), Path::new("/h/.ssh"));
        assert_eq!(ssh_auth_sock(&env), Some(PathBuf::from("/run/agent")));
        assert_eq!(ssh_auth_sock(&home(Path::new("/h"))), None);
        assert_eq!(
            ssh_auth_sock(&home(Path::new("/h")).with("SSH_AUTH_SOCK", "")),
            None
        );
    }

    // test_data_dir_memo_dir_wins (MEMO_DIR -> RMEMO_DIR)
    #[test]
    fn data_dir_rmemo_dir_wins() {
        let t = Path::new("/t");
        let env = home(t).with("RMEMO_DIR", "/t/m").with("APPDATA", "/t/ap");
        assert_eq!(data_dir(WIN, &env), Path::new("/t/m"));
        assert_eq!(data_dir(LIN, &env), Path::new("/t/m"));
    }

    // test_data_dir_windows
    #[test]
    fn data_dir_windows() {
        let env = home(Path::new("/h")).with("APPDATA", "/t");
        assert_eq!(data_dir(WIN, &env), Path::new("/t/xmemo"));
    }

    // test_data_dir_windows_fallback
    #[test]
    fn data_dir_windows_fallback() {
        assert_eq!(
            data_dir(WIN, &home(Path::new("/h"))),
            Path::new("/h/AppData/Roaming/xmemo")
        );
    }

    // test_data_dir_linux
    #[test]
    fn data_dir_linux() {
        let env = home(Path::new("/h")).with("APPDATA", "ignored");
        assert_eq!(data_dir(LIN, &env), Path::new("/h/.xmemo"));
    }

    // test_data_dir_does_not_create
    #[test]
    fn data_dir_does_not_create() {
        let t = tempfile::tempdir().unwrap();
        let d = data_dir(LIN, &home(t.path()));
        assert!(!d.exists());
    }

    // test_local_data_dir_windows
    #[test]
    fn local_data_dir_windows() {
        let env = home(Path::new("/h")).with("LOCALAPPDATA", "/t");
        assert_eq!(local_data_dir(WIN, &env), Path::new("/t/xmemo"));
    }

    // test_local_data_dir_windows_fallback
    #[test]
    fn local_data_dir_windows_fallback() {
        assert_eq!(
            local_data_dir(WIN, &home(Path::new("/h"))),
            Path::new("/h/AppData/Local/xmemo")
        );
    }

    // test_local_data_dir_linux
    #[test]
    fn local_data_dir_linux() {
        let env = home(Path::new("/h")).with("XDG_DATA_HOME", "/t");
        assert_eq!(local_data_dir(LIN, &env), Path::new("/t/xmemo"));
        let env = home(Path::new("/other")).with("HOME", "/t");
        assert_eq!(
            local_data_dir(LIN, &env),
            Path::new("/t/.local/share/xmemo")
        );
        // HOME も無ければ Env の home
        assert_eq!(
            local_data_dir(LIN, &home(Path::new("/h"))),
            Path::new("/h/.local/share/xmemo")
        );
    }

    // test_runtime_dir_linux
    #[test]
    fn runtime_dir_linux() {
        let env = Env::new("/h").with("XDG_RUNTIME_DIR", "/run/user/1");
        assert_eq!(runtime_dir(LIN, &env), Some(PathBuf::from("/run/user/1")));
        assert_eq!(runtime_dir(LIN, &Env::new("/h")), None);
        assert_eq!(
            runtime_dir(LIN, &Env::new("/h").with("XDG_RUNTIME_DIR", "")),
            None
        );
    }

    // test_runtime_dir_windows
    #[test]
    fn runtime_dir_windows() {
        let env = Env::new("/h").with("XDG_RUNTIME_DIR", "/run/user/1");
        assert_eq!(runtime_dir(WIN, &env), None);
    }

    // test_default_font
    #[test]
    fn default_font_per_os() {
        assert_eq!(default_font(LIN), "Noto Sans Mono CJK JP");
        assert_eq!(default_font(WIN), "BIZ UDゴシック");
        assert_eq!(FONT_FALLBACKS, ["BIZ UDGothic", "MS ゴシック", "MS Gothic"]);
    }

    // test_default_newline (remote の分は範囲外)
    #[test]
    fn default_newline_per_os() {
        assert_eq!(default_newline(WIN), Newline::Crlf);
        assert_eq!(default_newline(LIN), Newline::Lf);
    }

    // 実環境の薄い関数が、実際の OS の引数と一致する (Env::from_process の疎通)
    #[test]
    fn here_wrappers_match_current_os() {
        assert_eq!(default_font_here(), default_font(Os::current()));
        assert_eq!(default_newline_here(), default_newline(Os::current()));
        assert_eq!(Os::current() == Os::Windows, cfg!(windows));
    }

    // 追加: 空の環境変数は「無い」として扱う
    #[test]
    fn empty_env_values_are_ignored() {
        let env = Env::new("/h").with("RMEMO_DIR", "").with("APPDATA", "");
        assert_eq!(data_dir(WIN, &env), Path::new("/h/AppData/Roaming/xmemo"));
    }

    // ---- Unicode でない環境変数 ----

    /// `head` の後ろに、Unicode でない 1 文字を付けた文字列。
    #[cfg(windows)]
    fn bad(head: &str) -> OsString {
        use std::os::windows::ffi::OsStringExt;
        // 対になっていないサロゲート
        let units: Vec<u16> = head.encode_utf16().chain([0xD800]).collect();
        OsString::from_wide(&units)
    }

    /// `head` の後ろに、Unicode でない 1 文字を付けた文字列。
    #[cfg(unix)]
    fn bad(head: &str) -> OsString {
        use std::os::unix::ffi::OsStringExt;
        let mut bytes = head.as_bytes().to_vec();
        bytes.push(0xFF);
        OsString::from_vec(bytes)
    }

    #[test]
    fn unicode_vars_drops_only_invalid_pairs() {
        let vars = unicode_vars([
            ("A".into(), "1".into()),
            ("BAD_VALUE".into(), bad("x")),
            (bad("BAD_NAME"), "2".into()),
            ("日本語".into(), "値".into()),
            ("EMPTY".into(), "".into()),
        ]);
        let want = [("A", "1"), ("日本語", "値"), ("EMPTY", "")]
            .map(|(k, v)| (k.to_owned(), v.to_owned()));
        assert_eq!(vars, HashMap::from(want));
    }

    // 対象の変数。定数を使わずに書き、一覧の漏れと順の違いを見つける
    const COMMON: [&str; 7] = [
        "RMEMO_DIR",
        "RMEMO_SINGLE_INSTANCE",
        "RMEMO_DEBUG",
        "LOGNAME",
        "USER",
        "LNAME",
        "USERNAME",
    ];
    const WIN_ONLY: [&str; 3] = ["APPDATA", "LOCALAPPDATA", "PATHEXT"];
    const LIN_ONLY: [&str; 4] = ["HOME", "XDG_DATA_HOME", "XDG_RUNTIME_DIR", "SSH_AUTH_SOCK"];

    #[test]
    fn invalid_vars_finds_all_in_order() {
        for (os, own, other) in [
            (WIN, &WIN_ONLY[..], &LIN_ONLY[..]),
            (LIN, &LIN_ONLY[..], &WIN_ONLY[..]),
        ] {
            let names: Vec<&str> = COMMON.iter().chain(own).copied().collect();
            let want: Vec<(String, String)> = names
                .iter()
                .map(|n| (n.to_string(), format!("{n}-\u{FFFD}")))
                .collect();
            // 対象外の変数と、もう一方の OS だけの変数も混ぜる
            let mut vars: Vec<(OsString, OsString)> = names
                .iter()
                .chain(other)
                .chain(&["PATH", "XMEMO_BAD"])
                .map(|n| (n.into(), bad(&format!("{n}-"))))
                .collect();
            vars.push((bad("RMEMO_DIR"), bad("x")));
            assert_eq!(invalid_vars(os, vars.clone()), want, "{os:?}");
            // 入力の順が違っても、返す順は同じ
            vars.reverse();
            assert_eq!(invalid_vars(os, vars), want, "{os:?}");
        }
    }

    #[test]
    fn invalid_vars_ignores_valid_values() {
        for os in [WIN, LIN] {
            let names = || COMMON.iter().chain(&WIN_ONLY).chain(&LIN_ONLY);
            for value in ["", "C:\\メモ"] {
                let vars = names().map(|n| (n.into(), value.into()));
                assert_eq!(invalid_vars(os, vars), [], "{os:?} {value:?}");
            }
            // 正しい値に混ざった 1 つだけを返す
            let vars = names().map(|n| {
                let v = if *n == "USER" { bad("u") } else { "ok".into() };
                (n.into(), v)
            });
            let want = [("USER".to_owned(), "u\u{FFFD}".to_owned())];
            assert_eq!(invalid_vars(os, vars), want, "{os:?}");
        }
    }

    // 名前の大文字と小文字は、Windows だけ区別しない。返す名前は一覧の表記
    #[test]
    fn invalid_vars_name_case() {
        let vars = || [("LocalAppData", "a"), ("rmemo_dir", "b")].map(|(k, v)| (k.into(), bad(v)));
        let want = [("RMEMO_DIR", "b\u{FFFD}"), ("LOCALAPPDATA", "a\u{FFFD}")]
            .map(|(k, v)| (k.to_owned(), v.to_owned()));
        assert_eq!(invalid_vars(WIN, vars()), want);
        assert_eq!(invalid_vars(LIN, vars()), []);
    }

    // 子プロセスは、このテストバイナリ自身を `--exact osdep::tests::from_process_child` で起動し、
    // 環境変数 RMEMO_TEST_OSDEP_CHILD で子だと分かる。環境変数が無ければ何もしない。
    #[test]
    fn from_process_child() {
        if std::env::var_os("RMEMO_TEST_OSDEP_CHILD").is_none() {
            return;
        }
        // 正しくない変数が、本当に渡っていることを先に確かめる
        assert_eq!(
            std::env::var_os("RMEMO_TEST_OSDEP_BAD_VALUE"),
            Some(bad("x"))
        );
        assert!(std::env::vars_os().any(|(k, _)| k == bad("RMEMO_TEST_OSDEP_BAD_NAME")));
        let env = Env::from_process();
        assert_eq!(env.get("RMEMO_TEST_OSDEP_GOOD"), Some("正しい値"));
        assert!(
            !env.vars
                .keys()
                .any(|k| k.starts_with("RMEMO_TEST_OSDEP_BAD"))
        );
    }

    // Unicode でない環境変数があっても、`from_process` は panic しない (#44)
    #[test]
    fn from_process_skips_non_unicode_vars() {
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "osdep::tests::from_process_child",
                "--nocapture",
                "--test-threads=1",
            ])
            .env("RMEMO_TEST_OSDEP_CHILD", "1")
            .env("RMEMO_TEST_OSDEP_GOOD", "正しい値")
            .env("RMEMO_TEST_OSDEP_BAD_VALUE", bad("x"))
            .env(bad("RMEMO_TEST_OSDEP_BAD_NAME"), "1")
            .stdin(std::process::Stdio::null())
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&out.stdout);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{}\n{stdout}\n{stderr}", out.status);
        // 名前の誤りで 0 件のまま成功していない
        assert!(stdout.contains("1 passed"), "{stdout}");
    }

    // ---- パッケージ (MSIX) ----

    const FAMILY: &str = "cbtks.xmemo_0123456789abc";

    /// 3 つの場所 (データ、ローカルのデータ、プレビューの親)。
    fn dirs(os: Os, env: &Env) -> [PathBuf; 3] {
        [
            data_dir(os, env),
            local_data_dir(os, env),
            preview_parent(os, env, Path::new("/tmp-dir")),
        ]
    }

    fn paths(p: [&str; 3]) -> [PathBuf; 3] {
        p.map(PathBuf::from)
    }

    #[test]
    fn package_family_dirs() {
        let plain = home(Path::new("/h"))
            .with("APPDATA", "/r")
            .with("LOCALAPPDATA", "/l");
        let packaged = plain.clone().with_package_family(FAMILY);
        assert_eq!(plain.package_family(), None);
        assert_eq!(packaged.package_family(), Some(FAMILY));

        let win_plain = ["/r/xmemo", "/l/xmemo", "/tmp-dir"];
        let win_packaged = [
            "/l/Packages/cbtks.xmemo_0123456789abc/LocalCache/Roaming/xmemo",
            "/l/Packages/cbtks.xmemo_0123456789abc/LocalCache/Local/xmemo",
            "/l/Packages/cbtks.xmemo_0123456789abc/LocalCache/Local/xmemo/preview",
        ];
        // Linux ではファミリ名を無視する
        let linux = ["/h/.xmemo", "/h/.local/share/xmemo", "/tmp-dir"];
        for (os, env, want) in [
            (WIN, &plain, win_plain),
            (WIN, &packaged, win_packaged),
            (LIN, &plain, linux),
            (LIN, &packaged, linux),
        ] {
            assert_eq!(dirs(os, env), paths(want), "{os:?} {env:?}");
            // RMEMO_DIR が最優先 (データの場所だけ。ほかの 2 つは変わらない)
            let env = env.clone().with("RMEMO_DIR", "/m");
            let want = paths(["/m", want[1], want[2]]);
            assert_eq!(dirs(os, &env), want, "{os:?} {env:?}");
        }
    }

    // LOCALAPPDATA が無ければホームから組む。APPDATA はパッケージの場所に関わらない
    #[test]
    fn package_family_without_localappdata() {
        let env = home(Path::new("/h"))
            .with("APPDATA", "/r")
            .with_package_family(FAMILY);
        let base = Path::new("/h/AppData/Local/Packages")
            .join(FAMILY)
            .join("LocalCache");
        assert_eq!(
            dirs(WIN, &env),
            [
                base.join("Roaming/xmemo"),
                base.join("Local/xmemo"),
                base.join("Local/xmemo/preview"),
            ]
        );
    }

    // 空のファミリ名は「無い」として扱う
    #[test]
    fn empty_package_family_is_ignored() {
        let plain = home(Path::new("/h")).with("LOCALAPPDATA", "/l");
        let env = plain.clone().with_package_family("");
        assert_eq!(env.package_family(), None);
        assert_eq!(dirs(WIN, &env), dirs(WIN, &plain));
    }

    // 別のパッケージから引き継いだファミリ名は使わない
    #[test]
    fn only_own_package_family_is_used() {
        assert!(is_own_family(FAMILY));
        for other in [
            "Microsoft.WindowsTerminal_8wekyb3d8bbwe",
            "cbtks.rviewer_0123456789abc",
            "cbtks.xmemox_0123456789abc",
            "cbtks.xmemo.probe_0123456789abc",
            "",
        ] {
            assert!(!is_own_family(other), "{other}");
        }
    }

    // テストのプロセスは自分のパッケージではない
    #[test]
    fn test_process_has_no_package_family() {
        assert_eq!(Env::from_process().package_family(), None);
    }

    #[test]
    fn preview_parent_uses_existing_runtime_dir() {
        let t = tempfile::tempdir().unwrap();
        let temp = Path::new("/tmp-dir");
        let env = home(Path::new("/h")).with("XDG_RUNTIME_DIR", t.path().to_str().unwrap());
        assert_eq!(preview_parent(LIN, &env, temp), t.path());
        assert_eq!(preview_parent(WIN, &env, temp), temp);
        // 値はあるが、ディレクトリが無い
        let gone = t.path().join("gone");
        let env = env.with("XDG_RUNTIME_DIR", gone.to_str().unwrap());
        assert_eq!(preview_parent(LIN, &env, temp), temp);
    }

    #[test]
    fn is_redirected_cases() {
        let env = home(Path::new("/h"))
            .with("LOCALAPPDATA", r"C:\Users\Me\AppData\Local")
            .with_package_family(FAMILY);
        let asked = r"C:\Users\Me\AppData\Roaming\a.txt";
        let own = r"C:\Users\Me\AppData\Local\Packages\cbtks.xmemo_0123456789abc\LocalCache";
        let inside = format!(r"{own}\Roaming\a.txt");
        let cases = [
            ("振り替え", asked, inside.clone(), true),
            ("接頭辞", asked, format!(r"\\?\{inside}"), true),
            ("大文字小文字", asked, inside.to_uppercase(), true),
            ("区切り", asked, inside.replace('\\', "/"), true),
            (
                "続いた区切り",
                asked,
                inside.replace(r"\LocalCache", r"\/\LocalCache"),
                true,
            ),
            (
                "意図した保存 (続いた区切り)",
                &inside.replace(r"\Roaming", r"\\Roaming"),
                inside.clone(),
                false,
            ),
            ("普通の場所", asked, format!(r"\\?\{asked}"), false),
            ("意図した保存", &inside, format!(r"\\?\{inside}"), false),
            (
                "意図した保存 (表記の違い)",
                &inside.to_lowercase().replace('\\', "/"),
                format!(r"\\?\{inside}"),
                false,
            ),
            (
                "別のパッケージ",
                asked,
                inside.replace("cbtks.xmemo_", "cbtks.rviewer_"),
                false,
            ),
            (
                "前方一致するだけのファミリ",
                asked,
                inside.replace(FAMILY, &format!("{FAMILY}d")),
                false,
            ),
            (
                "前方一致するだけのフォルダー",
                asked,
                inside.replace("LocalCache", "LocalCache2"),
                false,
            ),
            (
                "頼んだ先が前方一致するだけ",
                &inside.replace("LocalCache", "LocalCache2"),
                inside.clone(),
                true,
            ),
        ];
        for (name, requested, actual, want) in cases {
            let (r, a) = (Path::new(requested), Path::new(&actual));
            assert_eq!(is_redirected(WIN, &env, r, a), want, "{name}");
            // Linux では常に false
            assert!(!is_redirected(LIN, &env, r, a), "{name}");
        }
        // パッケージ版でない
        let plain = env.with_package_family("");
        assert!(!is_redirected(
            WIN,
            &plain,
            Path::new(asked),
            Path::new(&inside)
        ));
    }

    // LOCALAPPDATA がリンク (Windows では短い名前やジャンクションも同じ) を通っていても、
    // canonicalize で解かれた実際の場所を LocalCache の中と判定する
    #[cfg(unix)]
    #[test]
    fn is_redirected_through_link() {
        let t = tempfile::tempdir().unwrap();
        let real = t.path().join("real");
        let cache = real.join("Packages").join(FAMILY).join("LocalCache");
        std::fs::create_dir_all(cache.join("Roaming")).unwrap();
        let link = t.path().join("link");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let env = home(Path::new("/h"))
            .with("LOCALAPPDATA", link.to_str().unwrap())
            .with_package_family(FAMILY);
        let file = cache.join("Roaming").join("a.txt");
        std::fs::write(&file, "x").unwrap();
        let actual = std::fs::canonicalize(&file).unwrap();
        let asked = t.path().join("Roaming").join("a.txt");
        assert!(is_redirected(WIN, &env, &asked, &actual));
        // 頼んだ先がリンクを通した LocalCache の中なら、振り替えではない
        let own = link
            .join("Packages")
            .join(FAMILY)
            .join("LocalCache")
            .join("Roaming")
            .join("a.txt");
        assert!(!is_redirected(WIN, &env, &own, &actual));
        // 頼んだ先が実際の LocalCache の中でも同じ
        assert!(!is_redirected(WIN, &env, &file, &actual));
    }

    // Windows: LOCALAPPDATA がジャンクションを通っている (管理者の権限は要らない)
    #[cfg(windows)]
    #[test]
    fn is_redirected_through_junction() {
        let t = tempfile::tempdir().unwrap();
        let real = t.path().join("real");
        let cache = real.join("Packages").join(FAMILY).join("LocalCache");
        std::fs::create_dir_all(cache.join("Roaming")).unwrap();
        let link = t.path().join("link");
        let made = std::process::Command::new("cmd")
            .arg("/C")
            .arg("mklink")
            .arg("/J")
            .arg(&link)
            .arg(&real)
            .output()
            .unwrap();
        assert!(made.status.success(), "{made:?}");
        let env = home(Path::new("/h"))
            .with("LOCALAPPDATA", link.to_str().unwrap())
            .with_package_family(FAMILY);
        let file = cache.join("Roaming").join("a.txt");
        std::fs::write(&file, "x").unwrap();
        let actual = std::fs::canonicalize(
            link.join("Packages")
                .join(FAMILY)
                .join("LocalCache")
                .join("Roaming")
                .join("a.txt"),
        )
        .unwrap();
        assert!(is_redirected(WIN, &env, &t.path().join("a.txt"), &actual));
        // 頼んだ先が実際の LocalCache の中なら、振り替えではない。一時ディレクトリは短い名前
        // (CI の `C:\Users\RUNNER~1\...`) を含むことがあるので、解いた形で頼む
        let own = std::fs::canonicalize(cache.join("Roaming"))
            .unwrap()
            .join("a.txt");
        assert!(!is_redirected(WIN, &env, &own, &actual));
    }

    // ネットワークの場所にある LOCALAPPDATA (canonicalize は `\\?\UNC\` を付ける)
    #[test]
    fn is_redirected_unc() {
        let env = home(Path::new("/h"))
            .with("LOCALAPPDATA", r"\\srv\share\Local\")
            .with_package_family(FAMILY);
        let actual = format!(r"\\?\UNC\srv\share\Local\Packages\{FAMILY}\LocalCache\Local\a.txt");
        let asked = Path::new(r"\\srv\share\Local\a.txt");
        assert!(is_redirected(WIN, &env, asked, Path::new(&actual)));
    }

    // ---- 関連付け ----

    #[test]
    fn classify_windows_cases() {
        use Association::{None, Other, Own, Unknown};
        let ok = |s: &str| Ok(s.to_owned());
        let no = || Err(HR_NO_ASSOCIATION);
        // E_ACCESSDENIED
        let denied = || Err(0x8007_0005_u32 as i32);
        let own_id = "cbtks.xmemo_0123456789abc!cbtks.xmemo";
        let clsid = "{4ED3A719-CEA8-4BD9-910D-E252F997AFC2}";
        for (name, app_id, exe, delegate, want) in [
            ("自身 (パッケージ版)", ok(own_id), no(), ok(clsid), Own),
            ("自身 (ID が先)", ok(own_id), ok(r"C:\x\a.exe"), no(), Own),
            (
                "自身 (ID の大文字)",
                ok(&own_id.to_uppercase()),
                no(),
                no(),
                Own,
            ),
            ("自身 (exe)", no(), ok(r"C:\Apps\xmemo.exe"), no(), Own),
            (
                "自身 (exe の大文字)",
                no(),
                ok(r"C:\Apps\XMEMO.EXE"),
                no(),
                Own,
            ),
            (
                "関連付けなしの画面",
                no(),
                ok(r"C:\Windows\System32\OpenWith.exe"),
                no(),
                None,
            ),
            ("ほかのアプリ", no(), ok(r"C:\Apps\chrome.exe"), no(), Other),
            (
                "名前が似たアプリ",
                no(),
                ok(r"C:\Apps\myxmemo.exe"),
                no(),
                Other,
            ),
            (
                "フォルダーだけが xmemo.exe",
                no(),
                ok(r"C:\xmemo.exe\a.exe"),
                no(),
                Other,
            ),
            (
                "ストアアプリ (ID)",
                ok("cbtks.xmemox_0!App"),
                no(),
                no(),
                Other,
            ),
            (
                "ストアアプリ (DelegateExecute)",
                no(),
                no(),
                ok(clsid),
                Other,
            ),
            ("なし", no(), no(), no(), None),
            (
                "空の値は、取れなかったものとする",
                ok(""),
                no(),
                ok(""),
                None,
            ),
            ("ほかのエラー", no(), denied(), no(), Unknown),
            (
                "ほかのエラー (ID あり)",
                ok("a_0!App"),
                denied(),
                ok(clsid),
                Unknown,
            ),
            ("ID だけほかのエラー", denied(), no(), denied(), None),
        ] {
            assert_eq!(classify_windows(&app_id, &exe, &delegate), want, "{name}");
        }
    }

    // 実際の API。どの PC でも変わらないものだけを見る
    #[cfg(windows)]
    #[test]
    fn association_of_unregistered_extension() {
        for name in [
            "a.xmemo-no-such-ext",
            "a.xmemo-no-such-ext. ",
            "README",
            ".bashrc",
        ] {
            let p = Path::new(r"C:\no-such-dir").join(name);
            assert_eq!(association(&p), Association::None, "{name}");
        }
    }

    #[test]
    fn parse_mime_type_cases() {
        for (output, want) in [
            ("text/html\n", Some("text/html")),
            ("text/html; charset=utf-8\n", Some("text/html")),
            ("  message/rfc822  \r\n", Some("message/rfc822")),
            ("\ntext/csv\nextra\n", Some("text/csv")),
            ("application/vnd.ms-excel", Some("application/vnd.ms-excel")),
            ("", None),
            ("\n", None),
            ("cannot open file\n", None),
            ("cannot open `/tmp/a.html'\n", None),
            ("text/\n", None),
        ] {
            assert_eq!(parse_mime_type(output), want, "{output:?}");
        }
    }

    #[test]
    fn classify_desktop_cases() {
        for (output, want) in [
            ("", Association::None),
            ("\n", Association::None),
            ("io.github.cbtks.Rmemo.desktop\n", Association::Own),
            ("firefox_firefox.desktop\n", Association::Other),
            ("x.io.github.cbtks.Rmemo.desktop\n", Association::Other),
        ] {
            assert_eq!(classify_desktop(output), want, "{output:?}");
        }
    }

    // 実ファイルが無ければ、xdg-mime を呼ばずに Unknown
    #[cfg(not(windows))]
    #[test]
    fn association_of_missing_file_is_unknown() {
        let t = tempfile::tempdir().unwrap();
        for p in [t.path().join("a.html"), t.path().to_path_buf()] {
            assert_eq!(association(&p), Association::Unknown, "{p:?}");
        }
    }

    #[test]
    fn pathext_extensions_cases() {
        assert_eq!(
            pathext_extensions(".COM;.EXE; .Py ;;PYW;."),
            ["com", "exe", "py", "pyw"]
        );
        assert!(pathext_extensions("").is_empty());
    }

    #[test]
    fn is_dangerous_by_pathext() {
        let env = Env::new("/h").with("PATHEXT", ".COM;.FOO");
        for (name, want) in [
            ("a.foo", true),
            ("a.FOO", true),
            ("a.html.foo", true),
            ("a.foo.", true),
            ("a.foo ", true),
            ("a.foo::$DATA", true),
            ("a.foo:x.html", true),
            ("a.html", false),
            ("a.foo.html", false),
            ("foo", false),
        ] {
            let p = Path::new("/no-such-dir").join(name);
            assert_eq!(is_dangerous(WIN, &env, &p), want, "{name:?}");
            // Linux では PATHEXT を見ない
            assert!(!is_dangerous(LIN, &env, &p), "{name:?}");
        }
        // PATHEXT が無い
        assert!(!is_dangerous(WIN, &Env::new("/h"), Path::new("/x/a.foo")));
    }

    // 実際の API。PATHEXT が無くても、OS が危険とみなす拡張子は分かる
    #[cfg(windows)]
    #[test]
    fn is_dangerous_by_windows() {
        let env = Env::new("/h");
        for (name, want) in [("a.bat", true), ("a.BAT. ", true), ("a.html", false)] {
            let p = Path::new(r"C:\no-such-dir").join(name);
            assert_eq!(is_dangerous(WIN, &env, &p), want, "{name:?}");
        }
    }

    // 実環境の PATHEXT が Env に入る
    #[cfg(windows)]
    #[test]
    fn process_env_has_pathext() {
        let env = Env::from_process();
        let exts = pathext_extensions(env.get("PATHEXT").unwrap_or_default());
        assert!(exts.contains(&"exe".to_owned()), "{exts:?}");
    }

    #[cfg(unix)]
    #[test]
    fn is_dangerous_by_permission() {
        use std::os::unix::fs::PermissionsExt;
        let t = tempfile::tempdir().unwrap();
        let env = Env::new("/h");
        let file = t.path().join("a.html");
        std::fs::write(&file, "x").unwrap();
        let link = t.path().join("link.html");
        std::os::unix::fs::symlink(&file, &link).unwrap();
        for (mode, want) in [
            (0o644, false),
            (0o744, true),
            (0o654, true),
            (0o645, true),
            (0o755, true),
        ] {
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(mode)).unwrap();
            assert_eq!(is_dangerous(LIN, &env, &file), want, "{mode:o}");
            assert_eq!(is_dangerous(LIN, &env, &link), want, "リンク {mode:o}");
        }
        // フォルダーと、無いファイル
        assert!(!is_dangerous(LIN, &env, t.path()));
        assert!(!is_dangerous(LIN, &env, &t.path().join("gone")));
    }

    // ---- 外部のアプリに渡すパス ----

    #[test]
    fn strip_verbatim_cases() {
        for (path, want) in [
            (r"\\?\C:\a\b.html", r"C:\a\b.html"),
            (r"\\?\UNC\srv\share\b.html", r"\\srv\share\b.html"),
            (r"\\?\unc\srv\share\b.html", r"\\srv\share\b.html"),
            (r"C:\a\b.html", r"C:\a\b.html"),
            (r"\\srv\share\b.html", r"\\srv\share\b.html"),
            (r"\\?\Volume{0}\b.html", r"\\?\Volume{0}\b.html"),
            (r"\\?\あ", r"\\?\あ"),
            ("/a/b.html", "/a/b.html"),
        ] {
            let got = strip_verbatim(Path::new(path));
            assert_eq!(got.to_str(), Some(want), "{path}");
        }
    }

    /// ディレクトリへのリンク (Windows はジャンクション。管理者の権限は要らない)。
    fn link_dir(target: &Path, link: &Path) {
        #[cfg(unix)]
        std::os::unix::fs::symlink(target, link).unwrap();
        #[cfg(windows)]
        {
            let made = std::process::Command::new("cmd")
                .args(["/C", "mklink", "/J"])
                .arg(link)
                .arg(target)
                .output()
                .unwrap();
            assert!(made.status.success(), "{made:?}");
        }
    }

    // 振り替えの代わりに、LocalCache の中へのリンクを使う
    #[test]
    fn external_path_returns_redirected_place() {
        let t = tempfile::tempdir().unwrap();
        // 一時ディレクトリは短い名前やリンクを含むことがあるので、解いた形にする
        let base = strip_verbatim(&std::fs::canonicalize(t.path()).unwrap());
        let cache = base.join("Packages").join(FAMILY).join("LocalCache");
        let real = cache.join("Roaming");
        std::fs::create_dir_all(&real).unwrap();
        std::fs::write(real.join("a.html"), "x").unwrap();
        let asked_dir = base.join("Roaming");
        link_dir(&real, &asked_dir);
        let asked = asked_dir.join("a.html");

        let plain = home(Path::new("/h")).with("LOCALAPPDATA", base.to_str().unwrap());
        let env = plain.clone().with_package_family(FAMILY);
        assert_eq!(external_path(WIN, &env, &asked), real.join("a.html"));
        // 初めから LocalCache の中、ファイルが無い、パッケージ版でない、Linux は、頼んだパスのまま
        let own = real.join("a.html");
        assert_eq!(external_path(WIN, &env, &own), own);
        let gone = asked_dir.join("gone.html");
        assert_eq!(external_path(WIN, &env, &gone), gone);
        assert_eq!(external_path(WIN, &plain, &asked), asked);
        assert_eq!(external_path(LIN, &env, &asked), asked);
    }
}
