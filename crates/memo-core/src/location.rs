//! ファイルの場所 (ローカル / remote-ssh) の表記と比較。GUI にも ssh にも依存しない。
//!
//! 元の Python 版 `memo/location.py` (windows ブランチ) の移植。
//! リモートの表記は TRAMP に似た `/ssh:[ユーザー@]ホスト[#ポート]:/絶対パス`。
//! - ホストは `~/.ssh/config` の別名でもよい。
//! - IPv6 のアドレスは角括弧で囲む: `/ssh:[::1]:/tmp/a`。括弧なしの IPv6 は `:` と区別できないので受け付けない。
//! - パスは POSIX の絶対パスで、`posixpath.normpath` と同じに正規化する (先頭の `/` は 1 つ)。
//!
//! 同一性 (`same_place`) は、ローカルは realpath で比べる。リモートは字句での比較だけで、
//! サーバ側のシンボリックリンクの解決は SFTP が要るので、別の段階で行う。

use std::fmt;
use std::path::{Path, PathBuf};

use crate::osdep::Os;
use crate::preview::abspath;

/// リモートの表記の接頭辞。
pub const PREFIX: &str = "/ssh:";
/// ポートを省いたときの既定。
pub const DEFAULT_PORT: u16 = 22;

/// 場所の表記が不正なときのエラー。文言は元の版と同じ (そのまま利用者に見せる)。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocationError(pub String);

impl fmt::Display for LocationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for LocationError {}

fn err<T>(msg: String) -> Result<T, LocationError> {
    Err(LocationError(msg))
}

/// Python の `repr(str)` と同じ表記。引用符は `'`。`'` を含み `"` を含まないときだけ `"`。
pub fn py_repr(s: &str) -> String {
    let quote = if s.contains('\'') && !s.contains('"') {
        '"'
    } else {
        '\''
    };
    let mut out = String::with_capacity(s.len() + 2);
    out.push(quote);
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            c if c == quote => {
                out.push('\\');
                out.push(c);
            }
            c if py_printable(c) => out.push(c),
            c => {
                let n = c as u32;
                if n <= 0xff {
                    out.push_str(&format!("\\x{n:02x}"));
                } else if n <= 0xffff {
                    out.push_str(&format!("\\u{n:04x}"));
                } else {
                    out.push_str(&format!("\\U{n:08x}"));
                }
            }
        }
    }
    out.push(quote);
    out
}

/// Python の `str.isprintable` の近似 (Unicode のカテゴリ表を持たないので、
/// 制御文字、空白 (ASCII の空白を除く)、主な書式文字を「印字できない」とする)。
fn py_printable(c: char) -> bool {
    if c == ' ' {
        return true;
    }
    !(c.is_control()
        || c.is_whitespace()
        || matches!(c as u32,
            0xad | 0x600..=0x605 | 0x61c | 0x6dd | 0x70f | 0x180e
            | 0x200b..=0x200f | 0x202a..=0x202e | 0x2060..=0x2064
            | 0x2066..=0x206f | 0xfeff | 0xfff9..=0xfffb
            | 0xd800..=0xdfff | 0xe000..=0xf8ff))
}

/// `[^\s\x00-\x1f\x7f@:#/\[\]]` に当たるか (ユーザー名とホスト名に使える文字)。
fn is_name_char(c: char) -> bool {
    !(c.is_whitespace() || (c as u32) < 0x20 || c == '\x7f' || "@:#/[]".contains(c))
}

fn valid_name(s: &str) -> bool {
    !s.is_empty() && s.chars().all(is_name_char)
}

fn valid_ipv6(s: &str) -> bool {
    s.contains(':')
        && s.chars()
            .all(|c| c.is_ascii_hexdigit() || c == ':' || c == '.')
}

/// リモートのパスの正規化 (`posixpath.normpath`、先頭の `/` は 1 つにする)。
pub fn normalize_remote_path(path: &str) -> Result<String, LocationError> {
    if path.is_empty() {
        return err("リモートのパスが空です".into());
    }
    if path.contains('\0') {
        return err("リモートのパスに NUL は使えません".into());
    }
    if !path.starts_with('/') {
        return err(format!(
            "リモートのパスは / で始まる絶対パスにしてください: {}",
            py_repr(path)
        ));
    }
    let mut parts: Vec<&str> = Vec::new();
    for seg in path.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            s => parts.push(s),
        }
    }
    Ok(format!("/{}", parts.join("/")))
}

/// remote-ssh 先の場所。`path` は正規化済みの絶対パス。
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RemoteLocation {
    pub user: Option<String>,
    /// IPv6 は括弧なしで持つ。
    pub host: String,
    pub port: Option<u16>,
    pub path: String,
}

impl RemoteLocation {
    /// 検証して作る。`path` は正規化する。
    pub fn new(
        user: Option<String>,
        host: impl Into<String>,
        port: Option<u16>,
        path: &str,
    ) -> Result<Self, LocationError> {
        let host = host.into();
        if let Some(u) = user.as_deref().filter(|u| !valid_name(u)) {
            return err(format!("ユーザー名が不正です: {}", py_repr(u)));
        }
        if host.is_empty() {
            return err("ホスト名が空です".into());
        }
        let ok = if host.contains(':') {
            valid_ipv6(&host)
        } else {
            valid_name(&host)
        };
        if !ok {
            return err(format!("ホスト名が不正です: {}", py_repr(&host)));
        }
        if port == Some(0) {
            return err("ポートは 1 から 65535 の整数で指定してください: 0".into());
        }
        let path = normalize_remote_path(path)?;
        Ok(RemoteLocation {
            user,
            host,
            port,
            path,
        })
    }

    /// `/ssh:` を除いた `parse` の本体。
    fn parse_rest(text: &str) -> Result<Self, LocationError> {
        let mut rest = &text[PREFIX.len()..];
        let mut user = None;
        let run = rest.find(|c| ":/#@[]".contains(c)).unwrap_or(rest.len());
        if rest[run..].starts_with('@') {
            if run == 0 {
                return err("ユーザー名が空です (@ の前を省くか、名前を書いてください)".into());
            }
            user = Some(rest[..run].to_owned());
            rest = &rest[run + 1..];
        }
        let host;
        if let Some(inner) = rest.strip_prefix('[') {
            let Some(end) = inner.find(']') else {
                return err("IPv6 のホストの ']' がありません".into());
            };
            host = &inner[..end];
            rest = &inner[end + 1..];
            if !host.is_empty() && !host.contains(':') {
                return err(format!("角括弧は IPv6 のアドレスにだけ使えます: [{host}]"));
            }
        } else {
            let end = rest.find(|c| ":/#@[]".contains(c)).unwrap_or(rest.len());
            host = &rest[..end];
            rest = &rest[end..];
        }
        if host.is_empty() {
            return err("ホスト名が空です".into());
        }
        let mut port = None;
        if let Some(after) = rest.strip_prefix('#') {
            let ptxt = &after[..after.find(':').unwrap_or(after.len())];
            let value = if !ptxt.is_empty() && ptxt.bytes().all(|b| b.is_ascii_digit()) {
                ptxt.parse::<u32>().ok().filter(|n| (1..=65535).contains(n))
            } else {
                None
            };
            let Some(value) = value else {
                return err(format!(
                    "ポートは 1 から 65535 の整数で指定してください: {}",
                    py_repr(ptxt)
                ));
            };
            port = Some(value as u16);
            rest = &after[ptxt.len()..];
        }
        let Some(path) = rest.strip_prefix(':') else {
            return err("ホストの後に ':' とパスが必要です (/ssh:host:/path)".into());
        };
        if !path.starts_with('/') {
            return err(format!(
                "パスは / で始まる絶対パスにしてください: {}",
                py_repr(path)
            ));
        }
        RemoteLocation::new(user, host, port, path)
    }

    /// `[user@]host[#port]:path` (ツールチップ・ステータスバー用)。
    pub fn display_full(&self) -> String {
        self.to_string()[PREFIX.len()..].to_owned()
    }

    /// タブ名に使うファイル名。ルートは `/`。
    pub fn display_name(&self) -> String {
        match self.path.rsplit('/').next() {
            Some(n) if !n.is_empty() => n.to_owned(),
            _ => "/".to_owned(),
        }
    }

    /// 同一性の鍵: (host の小文字, user, port (既定 22), 正規化したパス)。
    fn key(&self) -> (String, Option<&str>, u16, &str) {
        (
            self.host.to_lowercase(),
            self.user.as_deref(),
            self.port.unwrap_or(DEFAULT_PORT),
            &self.path,
        )
    }
}

impl fmt::Display for RemoteLocation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(PREFIX)?;
        if let Some(u) = &self.user {
            write!(f, "{u}@")?;
        }
        if self.host.contains(':') {
            write!(f, "[{}]", self.host)?;
        } else {
            f.write_str(&self.host)?;
        }
        if let Some(p) = self.port {
            write!(f, "#{p}")?;
        }
        write!(f, ":{}", self.path)
    }
}

/// 文書の場所。ローカルのパスか、remote-ssh 先。
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum DocPath {
    Local(PathBuf),
    Remote(RemoteLocation),
}

impl DocPath {
    /// `/ssh:` で始まればリモートとして解析する。それ以外はローカル (絶対パスにする)。
    pub fn parse(text: &str) -> Result<DocPath, LocationError> {
        if text.starts_with(PREFIX) {
            return RemoteLocation::parse_rest(text).map(DocPath::Remote);
        }
        Self::local(Path::new(text))
    }

    /// ローカルのパス。空と NUL を含むものは不正。相対パスは現在のディレクトリで絶対にする。
    pub fn local(path: &Path) -> Result<DocPath, LocationError> {
        let s = path.to_string_lossy();
        if s.is_empty() || s.contains('\0') {
            return err(format!("ローカルのパスが不正です: {}", py_repr(&s)));
        }
        let abs = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
        Ok(DocPath::Local(abs))
    }

    pub fn is_remote(&self) -> bool {
        matches!(self, DocPath::Remote(_))
    }

    /// タブ名に使うファイル名。パスの最後の部品が無ければ (ルート) パス全体。
    pub fn file_name(&self) -> String {
        match self {
            DocPath::Remote(r) => r.display_name(),
            DocPath::Local(p) => match p.file_name() {
                Some(n) => n.to_string_lossy().into_owned(),
                None => p.display().to_string(),
            },
        }
    }

    /// ツールチップ・ステータスバー用。リモートは `[user@]host[#port]:path`、ローカルはパス。
    pub fn display_full(&self) -> String {
        match self {
            DocPath::Remote(r) => r.display_full(),
            DocPath::Local(p) => p.display().to_string(),
        }
    }

    /// 同じ場所か (実行中の OS で)。
    pub fn same_place(&self, other: &DocPath) -> bool {
        self.same_place_on(other, Os::current())
    }

    /// 同じ場所か。ローカルは realpath で比べ、Windows は大文字小文字を無視する。
    /// リモートは (host の小文字, user, port (既定 22), 正規化したパス) の字句での比較。
    /// ローカルとリモートは常に別。
    pub fn same_place_on(&self, other: &DocPath, os: Os) -> bool {
        match (self, other) {
            (DocPath::Remote(a), DocPath::Remote(b)) => a.key() == b.key(),
            (DocPath::Local(a), DocPath::Local(b)) => local_key(a, os) == local_key(b, os),
            _ => false,
        }
    }
}

/// ローカルのパスの文字列。`/ssh:` で始まるパスは、リモートの表記と取り違えないように
/// `/./ssh:...` にする (同じファイルを指す)。session.json と二重起動の受け渡しで使う。
pub fn local_to_text(path: &Path) -> String {
    let s = path.to_string_lossy();
    if s.starts_with(PREFIX) {
        format!("/.{s}")
    } else {
        s.into_owned()
    }
}

/// `local_to_text` の逆。`/./ssh:...` を `/ssh:...` に戻す。ほかは変えない。
pub fn local_from_text(text: &str) -> PathBuf {
    match text.strip_prefix("/.") {
        Some(rest) if rest.starts_with(PREFIX) => PathBuf::from(rest),
        _ => PathBuf::from(text),
    }
}

/// session.json に書く文字列 (`parse` の逆)。
impl fmt::Display for DocPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DocPath::Local(p) => f.write_str(&local_to_text(p)),
            DocPath::Remote(r) => r.fmt(f),
        }
    }
}

/// コマンドラインの引数や、二重起動の受け渡しで指定された、開くもの。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpenTarget {
    /// ローカルのパス (絶対パス)。
    Local(PathBuf),
    Remote(RemoteLocation),
    /// `/ssh:` で始まるが、表記が誤っているもの。
    Invalid {
        text: String,
        reason: String,
    },
}

impl OpenTarget {
    /// `/ssh:` で始まればリモート。それ以外はローカル。
    ///
    /// 判定は絶対パスにする前の文字列で行う。`/./ssh:...` や、作業ディレクトリと合わせて
    /// `/ssh:...` になる相対パスはローカルになる。
    pub fn from_arg(arg: &Path) -> OpenTarget {
        let bytes = arg.as_os_str().as_encoded_bytes();
        if !bytes.starts_with(PREFIX.as_bytes()) {
            return OpenTarget::Local(abspath(arg));
        }
        let invalid = |reason: String| OpenTarget::Invalid {
            text: arg.to_string_lossy().into_owned(),
            reason,
        };
        match arg.to_str() {
            Some(text) => match RemoteLocation::parse_rest(text) {
                Ok(loc) => OpenTarget::Remote(loc),
                Err(e) => invalid(e.0),
            },
            None => invalid("場所が UTF-8 ではありません".into()),
        }
    }
}

/// ローカルの比較の鍵。存在しない末尾の部品があっても、親を解決して補う。
fn local_key(path: &Path, os: Os) -> String {
    let abs = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let real = std::fs::canonicalize(&abs).unwrap_or_else(|_| {
        match (
            abs.parent().and_then(|p| std::fs::canonicalize(p).ok()),
            abs.file_name(),
        ) {
            (Some(parent), Some(name)) => parent.join(name),
            _ => abs.clone(),
        }
    });
    let s = real.to_string_lossy().into_owned();
    match os {
        Os::Windows => s.to_lowercase(),
        Os::Linux => s,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(s: &str) -> DocPath {
        DocPath::parse(s).unwrap()
    }

    fn remote(s: &str) -> RemoteLocation {
        match p(s) {
            DocPath::Remote(r) => r,
            DocPath::Local(_) => panic!("not remote: {s}"),
        }
    }

    // test_parse_roundtrip
    #[test]
    fn parse_roundtrip() {
        type Case = (
            &'static str,
            Option<&'static str>,
            &'static str,
            Option<u16>,
            &'static str,
        );
        let cases: [Case; 8] = [
            (
                "/ssh:build01:/home/dev/a.md",
                None,
                "build01",
                None,
                "/home/dev/a.md",
            ),
            (
                "/ssh:dev@build01:/home/dev/a.md",
                Some("dev"),
                "build01",
                None,
                "/home/dev/a.md",
            ),
            (
                "/ssh:dev@build01#2222:/a",
                Some("dev"),
                "build01",
                Some(2222),
                "/a",
            ),
            ("/ssh:build01#22:/", None, "build01", Some(22), "/"),
            ("/ssh:[::1]:/tmp/a", None, "::1", None, "/tmp/a"),
            (
                "/ssh:u@[fe80::1]#2200:/tmp/a b",
                Some("u"),
                "fe80::1",
                Some(2200),
                "/tmp/a b",
            ),
            ("/ssh:h:/dir/file@x:y", None, "h", None, "/dir/file@x:y"),
            (
                "/ssh:a.b-c_d.example.com:/x",
                None,
                "a.b-c_d.example.com",
                None,
                "/x",
            ),
        ];
        for (text, user, host, port, path) in cases {
            let loc = p(text);
            let want = RemoteLocation::new(user.map(String::from), host, port, path).unwrap();
            assert_eq!(loc, DocPath::Remote(want), "{text}");
            assert_eq!(loc.to_string(), text);
            assert_eq!(p(&loc.to_string()), loc);
            assert!(loc.is_remote());
        }
    }

    // test_remote_path_normalised
    #[test]
    fn remote_path_normalised() {
        assert_eq!(remote("/ssh:h:/a//b/./c/../d/").path, "/a/b/d");
        assert_eq!(remote("/ssh:h://a").path, "/a");
        assert_eq!(remote("/ssh:h:/../x").path, "/x");
        assert_eq!(remote("/ssh:h:/").path, "/");
        assert_eq!(remote("/ssh:h:/a/..").path, "/");
    }

    // test_parse_invalid (24 件) と、エラー文言
    #[test]
    fn parse_invalid() {
        let host_empty = "ホスト名が空です";
        let cases: [(&str, String); 24] = [
            ("/ssh:", host_empty.into()),
            ("/ssh::/a", host_empty.into()),
            (
                "/ssh:@h:/a",
                "ユーザー名が空です (@ の前を省くか、名前を書いてください)".into(),
            ),
            (
                "/ssh:h",
                "ホストの後に ':' とパスが必要です (/ssh:host:/path)".into(),
            ),
            (
                "/ssh:h:",
                "パスは / で始まる絶対パスにしてください: ''".into(),
            ),
            (
                "/ssh:h:a/b",
                "パスは / で始まる絶対パスにしてください: 'a/b'".into(),
            ),
            (
                "/ssh:h:relative",
                "パスは / で始まる絶対パスにしてください: 'relative'".into(),
            ),
            (
                "/ssh:h#:/a",
                "ポートは 1 から 65535 の整数で指定してください: ''".into(),
            ),
            (
                "/ssh:h#0:/a",
                "ポートは 1 から 65535 の整数で指定してください: '0'".into(),
            ),
            (
                "/ssh:h#65536:/a",
                "ポートは 1 から 65535 の整数で指定してください: '65536'".into(),
            ),
            (
                "/ssh:h#abc:/a",
                "ポートは 1 から 65535 の整数で指定してください: 'abc'".into(),
            ),
            (
                "/ssh:h#-1:/a",
                "ポートは 1 から 65535 の整数で指定してください: '-1'".into(),
            ),
            (
                "/ssh:h#2 2:/a",
                "ポートは 1 から 65535 の整数で指定してください: '2 2'".into(),
            ),
            (
                "/ssh:h#22",
                "ホストの後に ':' とパスが必要です (/ssh:host:/path)".into(),
            ),
            ("/ssh:ho st:/a", "ホスト名が不正です: 'ho st'".into()),
            ("/ssh:h\tx:/a", "ホスト名が不正です: 'h\\tx'".into()),
            ("/ssh:us er@h:/a", "ユーザー名が不正です: 'us er'".into()),
            ("/ssh:h:/a\0b", "リモートのパスに NUL は使えません".into()),
            ("/ssh:[::1:/a", "IPv6 のホストの ']' がありません".into()),
            ("/ssh:[]:/a", host_empty.into()),
            (
                "/ssh:[zz]:/a",
                "角括弧は IPv6 のアドレスにだけ使えます: [zz]".into(),
            ),
            (
                "/ssh:[abc]:/a",
                "角括弧は IPv6 のアドレスにだけ使えます: [abc]".into(),
            ),
            ("/ssh:::1:/a", host_empty.into()),
            (
                "/ssh:h#٢٢:/a",
                "ポートは 1 から 65535 の整数で指定してください: '٢٢'".into(),
            ),
        ];
        for (text, msg) in cases {
            assert_eq!(DocPath::parse(text).unwrap_err().0, msg, "{text:?}");
        }
    }

    // test_constructor_validation と、残りの文言
    #[test]
    fn constructor_validation() {
        let n = |u: Option<&str>, h: &str, port, path: &str| {
            RemoteLocation::new(u.map(String::from), h, port, path)
                .unwrap_err()
                .0
        };
        assert_eq!(n(None, "", None, "/a"), "ホスト名が空です");
        assert_eq!(
            n(None, "h", Some(0), "/a"),
            "ポートは 1 から 65535 の整数で指定してください: 0"
        );
        assert_eq!(n(Some(""), "h", None, "/a"), "ユーザー名が不正です: ''");
        assert_eq!(
            n(None, "h", None, "a"),
            "リモートのパスは / で始まる絶対パスにしてください: 'a'"
        );
        assert_eq!(n(None, "h", None, ""), "リモートのパスが空です");
        assert_eq!(n(None, "zz:g", None, "/a"), "ホスト名が不正です: 'zz:g'");
        assert_eq!(n(None, "a b", None, "/a"), "ホスト名が不正です: 'a b'");
        assert_eq!(
            DocPath::parse("").unwrap_err().0,
            "ローカルのパスが不正です: ''"
        );
        assert_eq!(
            DocPath::parse("a\0b").unwrap_err().0,
            "ローカルのパスが不正です: 'a\\x00b'"
        );
    }

    #[test]
    fn py_repr_cases() {
        let cases = [
            ("abc", "'abc'"),
            ("", "''"),
            ("it's", "\"it's\""),
            ("a\"b", "'a\"b'"),
            ("it's \"x\"", "'it\\'s \"x\"'"),
            ("a\\b", "'a\\\\b'"),
            ("a\tb\nc\rd", "'a\\tb\\nc\\rd'"),
            ("\0\x7f\x1f", "'\\x00\\x7f\\x1f'"),
            ("日本語 ٢", "'日本語 ٢'"),
            ("\u{a0}\u{2028}\u{feff}", "'\\xa0\\u2028\\ufeff'"),
            ("\u{e000}", "'\\ue000'"),
        ];
        for (s, want) in cases {
            assert_eq!(py_repr(s), want, "{s:?}");
        }
    }

    #[test]
    fn hashable_and_eq() {
        let a = remote("/ssh:h:/a");
        let set: std::collections::HashSet<_> = [a.clone(), remote("/ssh:h:/a")].into();
        assert_eq!(set.len(), 1);
    }

    // test_local_classification
    #[test]
    fn local_classification() {
        for t in [
            "C:\\Users\\a\\b.txt",
            "C:/Users/a/b.txt",
            "\\\\server\\share\\f.txt",
            "/home/u/a.txt",
            "rel/a.txt",
            "/ssh/a",
        ] {
            let d = p(t);
            assert!(!d.is_remote(), "{t}");
            let DocPath::Local(path) = d else {
                unreachable!()
            };
            assert!(path.is_absolute() || cfg!(windows), "{t}");
        }
        // Windows ではドライブ名が付く (絶対化)
        #[cfg(unix)]
        assert_eq!(p("/home/u/a.txt").to_string(), "/home/u/a.txt");
    }

    fn arg(s: &str) -> OpenTarget {
        OpenTarget::from_arg(Path::new(s))
    }

    #[test]
    fn open_target_local() {
        for s in ["a.txt", "sub/../a.txt", "ssh:h:/a", "/ssh/a"] {
            assert_eq!(arg(s), OpenTarget::Local(abspath(Path::new(s))), "{s}");
        }
        let abs = std::env::temp_dir().join("a.txt");
        assert_eq!(OpenTarget::from_arg(&abs), OpenTarget::Local(abs.clone()));
        let OpenTarget::Local(rel) = arg("a.txt") else {
            panic!("not local");
        };
        assert!(rel.is_absolute());
    }

    #[test]
    fn open_target_remote() {
        for s in ["/ssh:u@h#22:/a", "/ssh:[::1]:/tmp/a"] {
            assert_eq!(arg(s), OpenTarget::Remote(remote(s)), "{s}");
        }
        assert_eq!(
            arg("/ssh:h"),
            OpenTarget::Invalid {
                text: "/ssh:h".into(),
                reason: "ホストの後に ':' とパスが必要です (/ssh:host:/path)".into(),
            }
        );
    }

    #[test]
    fn local_text_is_not_confused_with_remote() {
        let local = DocPath::Local(PathBuf::from("/ssh:h:/a"));
        assert_eq!(local.to_string(), "/./ssh:h:/a");
        assert_eq!(local.display_full(), "/ssh:h:/a"); // 画面にはそのまま出す
        assert_ne!(local.to_string(), p("/ssh:h:/a").to_string());
        assert_eq!(local_from_text("/./ssh:h:/a").to_str(), Some("/ssh:h:/a"));
        for s in ["/home/u/a.txt", "/./a", "/ssh/a", "ssh:h:/a", "C:\\a.txt"] {
            assert_eq!(local_to_text(Path::new(s)), s);
            assert_eq!(local_from_text(s).to_str(), Some(s));
        }
        #[cfg(unix)]
        {
            let DocPath::Local(back) = p(&local.to_string()) else {
                panic!("リモートになった");
            };
            assert_eq!(back.to_str(), Some("/ssh:h:/a"));
        }
    }

    #[cfg(unix)]
    #[test]
    fn open_target_local_ssh_name_and_non_utf8() {
        use std::os::unix::ffi::OsStrExt;
        assert_eq!(
            arg("/./ssh:h:/a"),
            OpenTarget::Local(PathBuf::from("/ssh:h:/a"))
        );
        let raw = |b: &'static [u8]| Path::new(std::ffi::OsStr::from_bytes(b));
        assert!(matches!(
            OpenTarget::from_arg(raw(b"/ssh:h:/\xff")),
            OpenTarget::Invalid { .. }
        ));
        // ローカルのパスは、UTF-8 でなくてもそのまま
        assert_eq!(
            OpenTarget::from_arg(raw(b"/tmp/\xff")),
            OpenTarget::Local(raw(b"/tmp/\xff").to_path_buf())
        );
    }

    // test_display
    #[test]
    fn display() {
        let r = p("/ssh:dev@h#2222:/home/dev/notes.md");
        assert_eq!(r.file_name(), "notes.md");
        assert_eq!(r.display_full(), "dev@h#2222:/home/dev/notes.md");
        assert_eq!(p("/ssh:h:/a").display_full(), "h:/a");
        assert_eq!(p("/ssh:h:/").file_name(), "/");
        assert_eq!(p("/ssh:[::1]:/a").display_full(), "[::1]:/a");
        if cfg!(unix) {
            let l = p("/tmp/x/y.txt");
            assert_eq!(l.file_name(), "y.txt");
            assert_eq!(l.display_full(), "/tmp/x/y.txt");
            assert_eq!(p("/").file_name(), "/");
        }
    }

    // test_same_place_remote
    #[test]
    fn same_place_remote() {
        let same = |a, b| p(a).same_place(&p(b));
        assert!(same("/ssh:Build01:/a/b", "/ssh:build01:/a//b/"));
        assert!(same("/ssh:h:/a", "/ssh:h#22:/a"));
        assert!(!same("/ssh:h:/a", "/ssh:h#2222:/a"));
        assert!(!same("/ssh:u@h:/a", "/ssh:h:/a"));
        assert!(!same("/ssh:u@h:/a", "/ssh:v@h:/a"));
        assert!(!same("/ssh:h:/a", "/ssh:h:/A"));
        assert!(!same("/ssh:h:/a", "/ssh:g:/a"));
    }

    // test_same_place_mixed
    #[test]
    fn same_place_mixed() {
        assert!(!p("/ssh:h:/tmp/a").same_place(&p("/tmp/a")));
        assert!(!p("/tmp/a").same_place(&p("/ssh:h:/tmp/a")));
    }

    // test_same_place_local / _case_windows
    #[test]
    fn same_place_local() {
        let dir = std::env::temp_dir().join(format!("rmemo-loc-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("a.txt");
        std::fs::write(&f, "x").unwrap();
        let dp = |x: &Path| DocPath::local(x).unwrap();
        assert!(dp(&f).same_place(&dp(&dir.join(".").join("a.txt"))));
        assert!(!dp(&f).same_place(&dp(&dir.join("b.txt"))));
        #[cfg(unix)]
        {
            let link = dir.join("l.txt");
            std::os::unix::fs::symlink(&f, &link).unwrap();
            assert!(dp(&f).same_place(&dp(&link)));
        }
        std::fs::remove_dir_all(&dir).unwrap();

        // 存在しないパスでも、大文字小文字の扱いを OS ごとに確かめる
        let (a, b) = (
            p("/nonexistent-rmemo/Foo.txt"),
            p("/nonexistent-rmemo/foo.txt"),
        );
        assert!(!a.same_place_on(&b, Os::Linux));
        assert!(a.same_place_on(&b, Os::Windows));
    }
}
