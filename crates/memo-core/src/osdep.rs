//! OS ごとの違い (データの場所、既定のフォント、既定の改行、URL を開く)。
//!
//! 元の Python 版 `memo/osdep.py` (windows ブランチ) の移植。
//! OS と環境変数は引数で受け取れるので、どの OS でも両方の分岐をテストできる。
//! 実環境を使う薄い関数は `*_here` / `Env::from_process` / `Os::current`。

use std::collections::HashMap;
use std::io;
use std::path::PathBuf;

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
    /// ホームディレクトリ (Python の `Path.home()` 相当)。
    pub home: PathBuf,
}

impl Env {
    /// 空の環境変数と、指定のホーム。
    pub fn new(home: impl Into<PathBuf>) -> Self {
        Env {
            vars: HashMap::new(),
            home: home.into(),
        }
    }

    /// 環境変数を 1 つ設定する。
    pub fn with(mut self, key: &str, value: impl Into<String>) -> Self {
        self.vars.insert(key.to_owned(), value.into());
        self
    }

    /// 実行中のプロセスの環境変数とホーム (取れなければ `.`)。UTF-8 でない値は無いものとして扱う。
    pub fn from_process() -> Self {
        Env {
            vars: std::env::vars().collect(),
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
}

/// メモの保存先。`RMEMO_DIR` が最優先。作成はしない。
/// 次に Windows は `%APPDATA%\rmemo` (無ければ `~/AppData/Roaming/rmemo`)、それ以外は `~/.rmemo`。
pub fn data_dir(os: Os, env: &Env) -> PathBuf {
    if let Some(d) = env.get("RMEMO_DIR") {
        return PathBuf::from(d);
    }
    match os {
        Os::Windows => {
            let base = match env.get("APPDATA") {
                Some(a) => PathBuf::from(a),
                None => env.home.join("AppData").join("Roaming"),
            };
            base.join("rmemo")
        }
        Os::Linux => env.home.join(".rmemo"),
    }
}

/// `mermaid.min.js` などの置き場所 (ローカルのデータ)。作成はしない。
/// Windows は `%LOCALAPPDATA%\rmemo`、それ以外は `${XDG_DATA_HOME:-~/.local/share}/rmemo`。
pub fn local_data_dir(os: Os, env: &Env) -> PathBuf {
    let base = match os {
        Os::Windows => match env.get("LOCALAPPDATA") {
            Some(l) => PathBuf::from(l),
            None => env.home.join("AppData").join("Local"),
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
    base.join("rmemo")
}

/// 二重起動の防止などのソケット用のディレクトリ。Linux は `$XDG_RUNTIME_DIR`。
/// 無ければ (Windows は常に) None。
pub fn runtime_dir(os: Os, env: &Env) -> Option<PathBuf> {
    match os {
        Os::Windows => None,
        Os::Linux => env.get("XDG_RUNTIME_DIR").map(PathBuf::from),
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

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
        assert_eq!(data_dir(WIN, &env), Path::new("/t/rmemo"));
    }

    // test_data_dir_windows_fallback
    #[test]
    fn data_dir_windows_fallback() {
        assert_eq!(
            data_dir(WIN, &home(Path::new("/h"))),
            Path::new("/h/AppData/Roaming/rmemo")
        );
    }

    // test_data_dir_linux
    #[test]
    fn data_dir_linux() {
        let env = home(Path::new("/h")).with("APPDATA", "ignored");
        assert_eq!(data_dir(LIN, &env), Path::new("/h/.rmemo"));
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
        assert_eq!(local_data_dir(WIN, &env), Path::new("/t/rmemo"));
    }

    // test_local_data_dir_windows_fallback
    #[test]
    fn local_data_dir_windows_fallback() {
        assert_eq!(
            local_data_dir(WIN, &home(Path::new("/h"))),
            Path::new("/h/AppData/Local/rmemo")
        );
    }

    // test_local_data_dir_linux
    #[test]
    fn local_data_dir_linux() {
        let env = home(Path::new("/h")).with("XDG_DATA_HOME", "/t");
        assert_eq!(local_data_dir(LIN, &env), Path::new("/t/rmemo"));
        let env = home(Path::new("/other")).with("HOME", "/t");
        assert_eq!(
            local_data_dir(LIN, &env),
            Path::new("/t/.local/share/rmemo")
        );
        // HOME も無ければ Env の home
        assert_eq!(
            local_data_dir(LIN, &home(Path::new("/h"))),
            Path::new("/h/.local/share/rmemo")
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
        assert_eq!(data_dir(WIN, &env), Path::new("/h/AppData/Roaming/rmemo"));
    }
}
