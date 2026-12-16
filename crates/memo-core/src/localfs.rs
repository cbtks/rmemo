//! ローカルのファイルのダイアログのための、GUI に依存しない処理 (元の版の `memo/localfs.py`)。
//!
//! 一覧 (ディレクトリが先、名前順、Windows では隠しとシステムの属性を除く)、ドライブの一覧、
//! 場所の欄とファイル名の欄の入力の解釈、`.txt` を補う規則を持つ。Windows 以外では隠しファイルも
//! 一覧に出す (元の版もそうで、リモートのタブとも同じ)。OS ごとの動きは `Os` と `Env` を引数に取るので、
//! どちらの OS の動きも Linux 上でテストできる。

use std::fs::{self, DirEntry};
use std::io;
use std::path::{Component, Path, PathBuf};

use crate::osdep::{Env, Os};

/// 一覧の 1 行。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub is_dir: bool,
}

impl Entry {
    pub fn new(name: &str, is_dir: bool) -> Entry {
        Entry {
            name: name.to_string(),
            is_dir,
        }
    }
}

/// パスを伴う I/O エラー (元の `OSError.filename` に当たる)。
#[derive(Debug)]
pub struct LocalError {
    pub err: io::Error,
    pub path: PathBuf,
}

impl LocalError {
    /// 状態の表示に出す文言。
    pub fn describe(&self) -> String {
        describe_error(&self.err, &self.path.to_string_lossy())
    }
}

/// OS のエラーの文言 (`strerror` に当たる。` (os error N)` は付けない)。
pub fn strerror(e: &io::Error) -> String {
    let s = e.to_string();
    match s.rfind(" (os error ") {
        Some(i) if e.raw_os_error().is_some() => s[..i].to_string(),
        _ => s,
    }
}

/// 一覧や開く操作が失敗したときの文言 (元の `_describe_oserror`)。
pub fn describe_error(e: &io::Error, path: &str) -> String {
    match e.kind() {
        io::ErrorKind::NotFound => format!("見つかりません: {path}"),
        io::ErrorKind::NotADirectory => format!("フォルダーではありません: {path}"),
        io::ErrorKind::PermissionDenied => format!("アクセスできません: {path}"),
        _ => format!("開けません: {path}: {}", strerror(e)),
    }
}

/// `st_file_attributes` が隠し (0x2) かシステム (0x4) か。
pub fn hidden_attrs(attrs: u32) -> bool {
    attrs & (0x2 | 0x4) != 0
}

/// Windows で、隠しかシステムの属性か。属性が取れなければ false。Windows 以外は常に false。
#[cfg(windows)]
pub fn is_hidden(e: &DirEntry) -> bool {
    use std::os::windows::fs::MetadataExt;
    e.metadata()
        .is_ok_and(|m| hidden_attrs(m.file_attributes()))
}

#[cfg(not(windows))]
pub fn is_hidden(_e: &DirEntry) -> bool {
    false
}

/// `*` と `?` だけの簡単な glob (元の `fnmatch.fnmatchcase`)。
pub fn glob_match(pat: &str, name: &str) -> bool {
    let p: Vec<char> = pat.chars().collect();
    let n: Vec<char> = name.chars().collect();
    fn go(p: &[char], n: &[char]) -> bool {
        match p.first() {
            None => n.is_empty(),
            Some('*') => (0..=n.len()).any(|i| go(&p[1..], &n[i..])),
            Some('?') => !n.is_empty() && go(&p[1..], &n[1..]),
            Some(c) => n.first() == Some(c) && go(&p[1..], &n[1..]),
        }
    }
    go(&p, &n)
}

/// `path` の中身を、ディレクトリが先、名前順 (大文字小文字を区別しない) で返す。
/// Windows (`os`) では隠しかシステムの属性のものを除く。`pattern` (例 `*.txt`) を渡すと、
/// ファイルだけを大文字小文字を区別せずに絞る (ディレクトリはすべて残す)。
/// ディレクトリへのリンクはディレクトリとして扱う。
pub fn listdir(path: &Path, pattern: Option<&str>, os: Os) -> io::Result<Vec<Entry>> {
    let skip: Option<&dyn Fn(&DirEntry) -> bool> = if os == Os::Windows {
        Some(&is_hidden)
    } else {
        None
    };
    listdir_with(path, pattern, skip)
}

/// `listdir` の、隠しの判定を差し替えられる版 (テスト用)。
pub fn listdir_with(
    path: &Path,
    pattern: Option<&str>,
    hidden: Option<&dyn Fn(&DirEntry) -> bool>,
) -> io::Result<Vec<Entry>> {
    let pat = pattern.map(str::to_lowercase);
    let mut out = Vec::new();
    for e in fs::read_dir(path)? {
        let e = e?;
        if hidden.is_some_and(|h| h(&e)) {
            continue;
        }
        let name = e.file_name().to_string_lossy().into_owned();
        // リンクは辿る
        let is_dir = fs::metadata(e.path()).map(|m| m.is_dir()).unwrap_or(false);
        if !is_dir
            && let Some(p) = &pat
            && !glob_match(p, &name.to_lowercase())
        {
            continue;
        }
        out.push(Entry { name, is_dir });
    }
    out.sort_by(|a, b| {
        (!a.is_dir, a.name.to_lowercase(), &a.name).cmp(&(
            !b.is_dir,
            b.name.to_lowercase(),
            &b.name,
        ))
    });
    Ok(out)
}

/// Windows のドライブの根 (`C:\` など) の一覧。Windows 以外は空。
pub fn drives(os: Os) -> Vec<String> {
    if os != Os::Windows {
        return Vec::new();
    }
    ('A'..='Z')
        .map(|c| format!("{c}:\\"))
        .filter(|d| Path::new(d).is_dir())
        .collect()
}

/// verbatim 形式 (`\\?\C:\…`、`\\?\UNC\server\share\…`) を普通の形 (`C:\…`、`\\server\share\…`) に直す。
fn strip_verbatim(path: &str) -> String {
    if let Some(rest) = path.strip_prefix("\\\\?\\UNC\\") {
        format!("\\\\{rest}")
    } else {
        path.strip_prefix("\\\\?\\").unwrap_or(path).to_string()
    }
}

/// `path` が根 (親が無い、または Windows のドライブの根や UNC の `\\server\share`) か。
/// ドライブの比較は、大文字小文字と末尾の区切りを無視する。
pub fn is_root(os: Os, path: &Path) -> bool {
    if path.parent().is_none() {
        return true;
    }
    let text = path.to_string_lossy();
    let drive = drive_of(os, &text);
    if drive.is_empty() {
        return false;
    }
    let norm = |s: &str| s.trim_end_matches(['\\', '/']).to_lowercase();
    norm(&strip_verbatim(&text)) == norm(&drive)
}

/// `path` のドライブの根 (`C:\`、UNC なら `\\server\share\`)。Windows 以外、ドライブが無ければ空文字列。
pub fn drive_of(os: Os, path: &str) -> String {
    if os != Os::Windows {
        return String::new();
    }
    let plain = strip_verbatim(path);
    let path = plain.as_str();
    let b: Vec<char> = path.chars().collect();
    let sep = |c: char| c == '\\' || c == '/';
    // UNC: \\server\share
    if b.len() >= 2 && sep(b[0]) && sep(b[1]) && !b.get(2).is_some_and(|c| sep(*c)) {
        let rest: String = b[2..].iter().collect();
        let mut parts = rest.split(['\\', '/']);
        if let (Some(server), Some(share)) = (parts.next(), parts.next())
            && !server.is_empty()
            && !share.is_empty()
        {
            return format!("\\\\{server}\\{share}\\");
        }
        return String::new();
    }
    if b.len() >= 2 && b[1] == ':' && b[0].is_ascii_alphabetic() {
        return format!("{}:\\", b[0]);
    }
    String::new()
}

/// 前後の空白と、それを除いた前後の 1 組の二重引用符 (エクスプローラーの「パスのコピー」) を外す。
fn unquote(text: &str) -> &str {
    let t = text.trim();
    if t.len() >= 2 && t.starts_with('"') && t.ends_with('"') {
        return t[1..t.len() - 1].trim();
    }
    t
}

/// `~` と `~/...` を、ホームに展開する。
pub fn expanduser(text: &str, env: &Env, os: Os) -> PathBuf {
    if text == "~" {
        return env.home.clone();
    }
    if let Some(rest) = text.strip_prefix("~/").or_else(|| {
        if os == Os::Windows {
            text.strip_prefix("~\\")
        } else {
            None
        }
    }) {
        return env.home.join(rest);
    }
    PathBuf::from(text)
}

/// 絶対パスにし、`.` と `..` を字面で整える (`os.path.abspath`。リンクは辿らない)。
pub fn abspath(p: &Path) -> PathBuf {
    let base = if p.is_absolute() {
        p.to_path_buf()
    } else {
        std::env::current_dir().unwrap_or_default().join(p)
    };
    let mut out = PathBuf::new();
    for c in base.components() {
        match c {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            c => out.push(c.as_os_str()),
        }
    }
    out
}

/// 場所の欄の入力をディレクトリの絶対パスにする。
///
/// 前後の空白と 1 組の二重引用符は外す。空ならホーム。`~` は展開し、相対パスは `cwd` から解釈する。
/// 存在しなければ `NotFound`、ディレクトリでなければ `NotADirectory`。
pub fn resolve_dir(text: &str, cwd: &Path, env: &Env, os: Os) -> Result<PathBuf, LocalError> {
    let text = unquote(text);
    let p = if text.is_empty() {
        env.home.clone()
    } else {
        cwd.join(expanduser(text, env, os))
    };
    let p = abspath(&p);
    let err = |kind| LocalError {
        err: io::Error::from(kind),
        path: p.clone(),
    };
    if !p.exists() {
        return Err(err(io::ErrorKind::NotFound));
    }
    if !p.is_dir() {
        return Err(err(io::ErrorKind::NotADirectory));
    }
    Ok(p)
}

/// ファイル名の欄の入力をパスにする。絶対パスならそれ、`~` は展開、相対なら `cwd` と結合。
/// 前後の空白と 1 組の二重引用符は外す (末尾の `.` は残す。`abspath` は通さない)。
pub fn target_path(name: &str, cwd: &Path, env: &Env, os: Os) -> PathBuf {
    cwd.join(expanduser(unquote(name), env, os))
}

/// 種類が「テキスト」(`text`) で、拡張子が無く、末尾が `.` でなければ `.txt` を足す。
pub fn complete_txt(path: &Path, text: bool) -> PathBuf {
    let s = path.to_string_lossy();
    let has_ext = path.extension().is_some_and(|e| !e.is_empty());
    if text && !has_ext && !s.ends_with('.') {
        return PathBuf::from(format!("{s}.txt"));
    }
    path.to_path_buf()
}

/// 候補のうち最初に存在するディレクトリ。無ければホーム。
pub fn initial_dir(candidates: &[Option<&Path>], env: &Env) -> PathBuf {
    for c in candidates.iter().flatten() {
        if !c.as_os_str().is_empty() && c.is_dir() {
            return c.to_path_buf();
        }
    }
    env.home.clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn home(t: &Path) -> Env {
        let h = t.join("home");
        fs::create_dir_all(&h).unwrap();
        Env::new(h)
    }

    fn root() -> tempfile::TempDir {
        tempfile::tempdir().unwrap()
    }

    fn make(dir: &Path, dirs: &[&str], files: &[&str]) {
        for d in dirs {
            fs::create_dir(dir.join(d)).unwrap();
        }
        for f in files {
            fs::write(dir.join(f), "x").unwrap();
        }
    }

    fn e(n: &str, d: bool) -> Entry {
        Entry::new(n, d)
    }

    #[test]
    fn listdir_dirs_first_casefold_order() {
        let t = root();
        make(t.path(), &["zeta", "Alpha"], &["b.txt", "A.md", "c"]);
        assert_eq!(
            listdir(t.path(), None, Os::Linux).unwrap(),
            vec![
                e("Alpha", true),
                e("zeta", true),
                e("A.md", false),
                e("b.txt", false),
                e("c", false)
            ]
        );
    }

    #[test]
    fn listdir_txt_pattern_case_insensitive() {
        let t = root();
        make(
            t.path(),
            &["sub.d"],
            &["a.txt", "B.TXT", "c.md", "d", "e.txt.bak"],
        );
        assert_eq!(
            listdir(t.path(), Some("*.txt"), Os::Linux).unwrap(),
            vec![e("sub.d", true), e("a.txt", false), e("B.TXT", false)]
        );
    }

    #[test]
    fn listdir_hidden_excluded_only_when_asked() {
        let t = root();
        make(t.path(), &["hdir", "vdir"], &["hidden.txt", "visible.txt"]);
        let h = |e: &DirEntry| e.file_name().to_string_lossy().starts_with('h');
        assert_eq!(
            listdir_with(t.path(), None, Some(&h)).unwrap(),
            vec![e("vdir", true), e("visible.txt", false)]
        );
        // Windows 以外は属性を見ない
        let names: Vec<String> = listdir(t.path(), None, Os::Linux)
            .unwrap()
            .into_iter()
            .map(|e| e.name)
            .collect();
        assert_eq!(names, ["hdir", "vdir", "hidden.txt", "visible.txt"]);
    }

    /// Linux では、ドットで始まる名前も出す (元の版の Windows 以外の動き。リモートのタブと同じ)。
    #[test]
    fn listdir_shows_dotfiles_on_linux() {
        let t = root();
        make(t.path(), &[".git"], &[".bashrc", "a"]);
        let names: Vec<String> = listdir(t.path(), None, Os::Linux)
            .unwrap()
            .into_iter()
            .map(|e| e.name)
            .collect();
        assert_eq!(names, [".git", ".bashrc", "a"]);
    }

    #[test]
    fn hidden_attribute_bits() {
        assert!(hidden_attrs(0x2));
        assert!(hidden_attrs(0x4));
        assert!(hidden_attrs(0x2 | 0x20));
        assert!(!hidden_attrs(0x20));
        assert!(!hidden_attrs(0));
    }

    #[test]
    fn hidden_is_false_off_windows() {
        let t = root();
        make(t.path(), &[], &["x"]);
        let ent = fs::read_dir(t.path()).unwrap().next().unwrap().unwrap();
        if cfg!(not(windows)) {
            assert!(!is_hidden(&ent));
        }
    }

    #[cfg(unix)]
    #[test]
    fn listdir_symlink_to_dir_is_dir() {
        use std::os::unix::fs::symlink;
        let t = root();
        make(t.path(), &["real"], &[]);
        symlink(t.path().join("real"), t.path().join("link")).unwrap();
        assert_eq!(
            listdir(t.path(), None, Os::Linux).unwrap(),
            vec![e("link", true), e("real", true)]
        );
    }

    #[test]
    fn listdir_missing_is_not_found() {
        let t = root();
        let err = listdir(&t.path().join("nope"), None, Os::Linux).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::NotFound);
    }

    #[test]
    fn drives_non_windows_empty() {
        assert!(drives(Os::Linux).is_empty());
    }

    #[test]
    fn drive_of_windows_forms() {
        let w = Os::Windows;
        assert_eq!(drive_of(w, "C:\\Users\\me"), "C:\\");
        assert_eq!(drive_of(w, "d:"), "d:\\");
        assert_eq!(drive_of(w, "C:\\"), "C:\\");
        assert_eq!(
            drive_of(w, "\\\\server\\share\\dir\\a.txt"),
            "\\\\server\\share\\"
        );
        assert_eq!(drive_of(w, "\\\\server\\share"), "\\\\server\\share\\");
        assert_eq!(drive_of(w, "relative\\x"), "");
        // canonicalize の verbatim 形式
        assert_eq!(drive_of(w, "\\\\?\\C:\\Users\\me"), "C:\\");
        assert_eq!(
            drive_of(w, "\\\\?\\UNC\\server\\share\\dir"),
            "\\\\server\\share\\"
        );
    }

    #[test]
    fn is_root_cases() {
        let w = Os::Windows;
        for p in [
            "C:\\",
            "c:\\",
            "\\\\server\\share\\",
            "\\\\server\\share",
            "\\\\?\\C:\\",
            "\\\\?\\UNC\\server\\share\\",
        ] {
            assert!(is_root(w, Path::new(p)), "{p}");
        }
        assert!(is_root(Os::Linux, Path::new("/")));
        for p in ["C:\\Users", "\\\\server\\share\\dir"] {
            assert!(!is_root(w, Path::new(p)), "{p}");
        }
        assert!(!is_root(Os::Linux, Path::new("/home")));
    }

    #[test]
    fn drive_of_posix() {
        assert_eq!(drive_of(Os::Linux, "/home/me"), "");
        assert_eq!(drive_of(Os::Linux, "C:\\x"), "");
    }

    #[test]
    fn resolve_dir_empty_is_home() {
        let t = root();
        let env = home(t.path());
        assert_eq!(
            resolve_dir("", t.path(), &env, Os::current()).unwrap(),
            env.home
        );
        assert_eq!(
            resolve_dir("  ", t.path(), &env, Os::current()).unwrap(),
            env.home
        );
    }

    #[test]
    fn expanduser_backslash_only_on_windows() {
        let env = Env::new(PathBuf::from("/h"));
        assert_eq!(
            expanduser("~\\x", &env, Os::Windows),
            PathBuf::from("/h").join("x")
        );
        assert_eq!(expanduser("~\\x", &env, Os::Linux), PathBuf::from("~\\x"));
        assert_eq!(
            expanduser("~/x", &env, Os::Linux),
            PathBuf::from("/h").join("x")
        );
    }

    #[test]
    fn resolve_dir_tilde() {
        let t = root();
        let env = home(t.path());
        fs::create_dir(env.home.join("docs")).unwrap();
        assert_eq!(
            resolve_dir("~", t.path(), &env, Os::current()).unwrap(),
            env.home
        );
        assert_eq!(
            resolve_dir("~/docs", t.path(), &env, Os::current()).unwrap(),
            env.home.join("docs")
        );
    }

    #[test]
    fn resolve_dir_relative_and_absolute() {
        let t = root();
        let env = home(t.path());
        make(t.path(), &["a"], &[]);
        fs::create_dir(t.path().join("a/b")).unwrap();
        let cwd = t.path().join("a");
        assert_eq!(
            resolve_dir("b", &cwd, &env, Os::current()).unwrap(),
            t.path().join("a/b")
        );
        assert_eq!(
            resolve_dir("..", &cwd, &env, Os::current()).unwrap(),
            t.path()
        );
        let abs = t.path().join("a/b");
        assert_eq!(
            resolve_dir(abs.to_str().unwrap(), t.path(), &env, Os::current()).unwrap(),
            abs
        );
    }

    #[test]
    fn resolve_dir_missing_and_file() {
        let t = root();
        let env = home(t.path());
        let err = resolve_dir("nope", t.path(), &env, Os::current()).unwrap_err();
        assert_eq!(err.err.kind(), io::ErrorKind::NotFound);
        assert_eq!(err.path, t.path().join("nope"));
        assert_eq!(
            err.describe(),
            format!("見つかりません: {}", t.path().join("nope").display())
        );
        make(t.path(), &[], &["f.txt"]);
        let err = resolve_dir("f.txt", t.path(), &env, Os::current()).unwrap_err();
        assert_eq!(err.err.kind(), io::ErrorKind::NotADirectory);
        assert!(err.describe().starts_with("フォルダーではありません: "));
    }

    #[test]
    fn resolve_dir_strips_spaces_and_quotes() {
        let t = root();
        let env = home(t.path());
        make(t.path(), &["a b"], &[]);
        let target = t.path().join("a b");
        for wrap in ["  {}  ", "\"{}\"", " \"{}\" ", "\" {} \"", "\t\"{}\"\n"] {
            let abs = wrap.replace("{}", target.to_str().unwrap());
            assert_eq!(
                resolve_dir(&abs, Path::new("/unused"), &env, Os::current()).unwrap(),
                target
            );
            let rel = wrap.replace("{}", "a b");
            assert_eq!(
                resolve_dir(&rel, t.path(), &env, Os::current()).unwrap(),
                target
            );
        }
    }

    #[test]
    fn resolve_dir_empty_quotes_is_home() {
        let t = root();
        let env = home(t.path());
        assert_eq!(
            resolve_dir(" \"\" ", t.path(), &env, Os::current()).unwrap(),
            env.home
        );
    }

    #[test]
    fn resolve_dir_strips_only_one_pair_of_quotes() {
        let t = root();
        let env = home(t.path());
        let text = format!("\"\"{}\"\"", t.path().display());
        let err = resolve_dir(&text, t.path(), &env, Os::current()).unwrap_err();
        assert_eq!(err.err.kind(), io::ErrorKind::NotFound);
    }

    #[test]
    fn target_path_absolute_and_relative() {
        let t = root();
        let env = home(t.path());
        let other = t.path().join("x/a.txt");
        assert_eq!(
            target_path(
                other.to_str().unwrap(),
                &t.path().join("cwd"),
                &env,
                Os::current()
            ),
            other
        );
        assert_eq!(
            target_path("a.txt", t.path(), &env, Os::current()),
            t.path().join("a.txt")
        );
        // 末尾の '.' を落とさない (complete_txt の規則のため)
        assert_eq!(
            target_path("a.", t.path(), &env, Os::current())
                .to_str()
                .unwrap(),
            format!("{}{}a.", t.path().display(), std::path::MAIN_SEPARATOR)
        );
    }

    #[test]
    fn target_path_strips_spaces_and_quotes() {
        let t = root();
        let env = home(t.path());
        let full = t.path().join("x y/a.txt");
        for wrap in ["  {}  ", "\"{}\"", " \"{}\" ", "\" {} \""] {
            let abs = wrap.replace("{}", full.to_str().unwrap());
            assert_eq!(target_path(&abs, t.path(), &env, Os::current()), full);
            let rel = wrap.replace("{}", "a.txt");
            assert_eq!(
                target_path(&rel, t.path(), &env, Os::current()),
                t.path().join("a.txt")
            );
            let dot = wrap.replace("{}", "a.");
            assert_eq!(
                target_path(&dot, t.path(), &env, Os::current())
                    .to_str()
                    .unwrap(),
                format!("{}{}a.", t.path().display(), std::path::MAIN_SEPARATOR)
            );
        }
    }

    #[test]
    fn target_path_tilde() {
        let t = root();
        let env = home(t.path());
        assert_eq!(
            target_path("~/a.txt", t.path(), &env, Os::current()),
            env.home.join("a.txt")
        );
    }

    #[test]
    fn complete_txt_rules() {
        let d = Path::new("/d");
        for (name, text, expect) in [
            ("a", true, "a.txt"),
            ("a.md", true, "a.md"),
            ("a.", true, "a."),
            ("a", false, "a"),
            ("a.md", false, "a.md"),
            (".bashrc", true, ".bashrc.txt"),
        ] {
            assert_eq!(complete_txt(&d.join(name), text), d.join(expect), "{name}");
        }
    }

    #[test]
    fn initial_dir_first_existing_then_home() {
        let t = root();
        let env = home(t.path());
        make(t.path(), &["b", "c"], &["f"]);
        let missing = t.path().join("missing");
        let f = t.path().join("f");
        let b = t.path().join("b");
        let c = t.path().join("c");
        let cands = [
            None,
            Some(missing.as_path()),
            Some(f.as_path()),
            Some(b.as_path()),
            Some(c.as_path()),
        ];
        assert_eq!(initial_dir(&cands, &env), b);
        assert_eq!(initial_dir(&[Some(missing.as_path())], &env), env.home);
        assert_eq!(initial_dir(&[], &env), env.home);
        // Windows の書き方 (別 OS が書いた値) は、存在しなければ無視する
        assert_eq!(
            initial_dir(&[Some(Path::new("C:\\Users\\x"))], &env),
            env.home
        );
    }

    #[test]
    fn describe_error_forms() {
        let nf = io::Error::from(io::ErrorKind::NotFound);
        assert_eq!(describe_error(&nf, "/p"), "見つかりません: /p");
        let pd = io::Error::from(io::ErrorKind::PermissionDenied);
        assert_eq!(describe_error(&pd, "/p"), "アクセスできません: /p");
        let other = io::Error::other("boom");
        assert_eq!(describe_error(&other, "/p"), "開けません: /p: boom");
        // 生の OS のエラー番号 (5 は Windows では PermissionDenied) は、文言に os error を含めない
        let raw = io::Error::from_raw_os_error(1);
        assert!(!describe_error(&raw, "/p").contains("os error"));
    }

    #[test]
    fn glob_basics() {
        assert!(glob_match("*.txt", "a.txt"));
        assert!(!glob_match("*.txt", "a.txt.bak"));
        assert!(glob_match("a?c", "abc"));
        assert!(glob_match("*", ""));
    }

    #[cfg(unix)]
    #[test]
    fn abspath_normalizes_lexically() {
        assert_eq!(abspath(Path::new("/a/b/../c/./d")), Path::new("/a/c/d"));
        assert_eq!(abspath(Path::new("/..")), Path::new("/"));
    }
}
