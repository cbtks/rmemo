//! OS ごとの違い (データの場所、既定のフォント、既定の改行、URL を開く)。
//!
//! 元の Python 版 `memo/osdep.py` (windows ブランチ) の移植。
//! OS と環境変数は引数で受け取れるので、どの OS でも両方の分岐をテストできる。
//! 実環境を使う薄い関数は `*_here` / `Env::from_process` / `Os::current`。

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};

use crate::location::DocPath;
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

    /// 実行中のプロセスの環境変数とホーム (取れなければ `.`)。UTF-8 でない値は無いものとして扱う。
    /// Windows の自分のパッケージとして動いているときは、そのファミリ名も入れる。
    pub fn from_process() -> Self {
        Env {
            vars: std::env::vars().collect(),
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
}
