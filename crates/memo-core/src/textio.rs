//! UTF-8 / CP932、改行、BOM、原子的な保存、DiskStamp。
//!
//! 元の Python 版 `memo/textio.py` (windows ブランチ) の移植。
//! 文書はメモリ上では常に LF の `String` で持ち、保存のときに改行と文字コードを戻す。
//! CP932 の自動判定 (UTF-8 → CP932) は Windows / Linux の両方で使う。

use std::fmt;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, UNIX_EPOCH};

use crate::osdep::Os;

/// `REPLACEMENT` の CP932 でのバイト列 (テストで検証する)。
const REPLACEMENT_CP932: &[u8] = &[0x81, 0x51];

/// UTF-8 の BOM。
pub const BOM: &[u8] = b"\xef\xbb\xbf";

/// CP932 で表せない文字の代わりに書く文字 (U+FF3F。CP932 では 0x81 0x51)。
pub const REPLACEMENT: char = '＿';

/// 文字コード。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TextEncoding {
    #[default]
    Utf8,
    /// Shift_JIS (Windows-31J)。
    Cp932,
}

/// 各関数の既定の判定順 (UTF-8 だけ)。
pub const UTF8_ONLY: &[TextEncoding] = &[TextEncoding::Utf8];

/// 自動判定で順に試す文字コード (UTF-8 → CP932)。
pub const AUTO_ENCODINGS: &[TextEncoding] = &[TextEncoding::Utf8, TextEncoding::Cp932];

/// 文書の改行コード。メモリ上の文字列は常に LF。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Newline {
    #[default]
    Lf,
    Crlf,
}

/// 指定の文字コードのどれでも復号できないファイル。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodeError {
    /// エラーメッセージに出すファイル名 (パス)。
    pub path: String,
    /// 試した文字コード。
    pub encodings: Vec<TextEncoding>,
}

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.encodings.iter().any(|e| *e != TextEncoding::Utf8) {
            write!(
                f,
                "UTF-8 としても Shift_JIS (CP932) としても読めないため開けません: {}",
                self.path
            )
        } else {
            write!(f, "UTF-8 として読めないため開けません: {}", self.path)
        }
    }
}

impl std::error::Error for DecodeError {}

/// `read_text` のエラー。
#[derive(Debug)]
pub enum ReadError {
    Io(io::Error),
    Decode(DecodeError),
}

impl fmt::Display for ReadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ReadError::Io(e) => e.fmt(f),
            ReadError::Decode(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for ReadError {}

impl From<io::Error> for ReadError {
    fn from(e: io::Error) -> Self {
        ReadError::Io(e)
    }
}

impl From<DecodeError> for ReadError {
    fn from(e: DecodeError) -> Self {
        ReadError::Decode(e)
    }
}

/// 読み込んだ文書。`text` の改行は LF にそろえてある。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Document {
    pub text: String,
    pub newline: Newline,
    pub bom: bool,
    pub encoding: TextEncoding,
}

impl Document {
    /// LF・BOM 無し・UTF-8 の文書。
    pub fn new(text: impl Into<String>) -> Self {
        Document {
            text: text.into(),
            ..Document::default()
        }
    }
}

/// Python の cp932 は厳密でも単独の 0x80、0xA0、0xFD〜0xFF をこれらに復号する
/// (encoding_rs の Shift_JIS も同じ)。テキストにはまず現れないので、含めば CP932 として読めないとみなす。
fn is_cp932_suspect(c: char) -> bool {
    matches!(c, '\u{80}' | '\u{f8f0}'..='\u{f8f3}')
}

/// CP932 として読んだ結果に含めば失敗とみなす制御文字
/// (NUL を含む C0 のうち TAB, LF, CR, FF 以外と DEL)。BOM の無い UTF-16 などを誤って読まないため。
fn is_cp932_control(c: char) -> bool {
    (c < ' ' && !matches!(c, '\t' | '\n' | '\r' | '\u{0c}')) || c == '\u{7f}'
}

/// 厳密に復号する。読めなければ None。
fn try_decode(data: &[u8], encoding: TextEncoding) -> Option<String> {
    match encoding {
        TextEncoding::Utf8 => std::str::from_utf8(data).ok().map(str::to_owned),
        TextEncoding::Cp932 => {
            let text =
                encoding_rs::SHIFT_JIS.decode_without_bom_handling_and_without_replacement(data)?;
            if text
                .chars()
                .any(|c| is_cp932_suspect(c) || is_cp932_control(c))
            {
                None
            } else {
                Some(text.into_owned())
            }
        }
    }
}

/// バイト列を `Document` にする。BOM を外し、`encodings` を順に厳密に復号し、
/// 改行を判定して LF にそろえる (`\r\n` が 1 つでもあれば CRLF。単独の `\r` はそのまま)。
///
/// BOM で始まるときは UTF-8 だけを試す。どれでも復号できなければ `DecodeError`
/// (BOM 付きなら UTF-8 のメッセージ)。`name` はエラーメッセージに入れる名前。
/// `encoding` は最初に成功したもの。
pub fn decode_bytes(
    data: &[u8],
    name: &str,
    encodings: &[TextEncoding],
) -> Result<Document, DecodeError> {
    let bom = data.starts_with(BOM);
    let body = if bom { &data[BOM.len()..] } else { data };
    let candidates = if bom { UTF8_ONLY } else { encodings };
    let found = candidates
        .iter()
        .find_map(|&enc| try_decode(body, enc).map(|t| (t, enc)));
    let Some((mut text, encoding)) = found else {
        return Err(DecodeError {
            path: name.to_owned(),
            encodings: candidates.to_vec(),
        });
    };
    let newline = if text.contains("\r\n") {
        text = text.replace("\r\n", "\n");
        Newline::Crlf
    } else {
        Newline::Lf
    };
    Ok(Document {
        text,
        newline,
        bom,
        encoding,
    })
}

/// encoding_rs (WHATWG の Shift_JIS) と Python の cp932 で encode の結果が違う文字の扱い。
/// Python (= Windows の CP932) に合わせる。
enum Cp932Special {
    /// 表せない扱い (encoding_rs は ¥ を 0x5C、‾ を 0x7E にしてしまう)。
    Unmappable,
    /// このバイト列にする。
    Bytes([u8; 2]),
}

fn cp932_special(c: char) -> Option<Cp932Special> {
    use Cp932Special::{Bytes, Unmappable};
    match c {
        '\u{a5}' | '\u{203e}' => Some(Unmappable),
        // Windows の best fit (decode では FFE0 などになる文字)。
        '\u{a2}' => Some(Bytes([0x81, 0x91])),
        '\u{a3}' => Some(Bytes([0x81, 0x92])),
        '\u{ac}' => Some(Bytes([0x81, 0xca])),
        '\u{2016}' => Some(Bytes([0x81, 0x61])),
        '\u{301c}' => Some(Bytes([0x81, 0x60])),
        // 外字 (私用領域 U+E000..=U+E757 は 0xF040..=0xF9FC)。
        '\u{e000}'..='\u{e757}' => {
            let n = c as u32 - 0xe000;
            let trail = (n % 188) as u8 + 0x40;
            let trail = if trail >= 0x7f { trail + 1 } else { trail };
            Some(Bytes([0xf0 + (n / 188) as u8, trail]))
        }
        _ => None,
    }
}

/// `text` を CP932 に encode する。表せない文字は 1 文字ずつ `REPLACEMENT` に置き換える。
/// (バイト列, 置き換えた文字の数) を返す。
fn encode_cp932_replacing(text: &str) -> (Vec<u8>, usize) {
    let replacement = REPLACEMENT_CP932;
    let mut out = Vec::with_capacity(text.len());
    let mut count = 0;
    let mut rest = text;
    while !rest.is_empty() {
        let cut = rest
            .find(|c| cp932_special(c).is_some())
            .unwrap_or(rest.len());
        let (head, tail) = rest.split_at(cut);
        encode_segment(head, replacement, &mut out, &mut count);
        let Some(c) = tail.chars().next() else { break };
        match cp932_special(c) {
            Some(Cp932Special::Bytes(b)) => out.extend_from_slice(&b),
            _ => {
                out.extend_from_slice(replacement);
                count += 1;
            }
        }
        rest = &tail[c.len_utf8()..];
    }
    (out, count)
}

fn encode_segment(segment: &str, replacement: &[u8], out: &mut Vec<u8>, count: &mut usize) {
    use encoding_rs::EncoderResult;
    let mut encoder = encoding_rs::SHIFT_JIS.new_encoder();
    let mut src = segment;
    let mut buf = vec![0u8; 4096];
    while !src.is_empty() {
        let (result, read, written) =
            encoder.encode_from_utf8_without_replacement(src, &mut buf, true);
        out.extend_from_slice(&buf[..written]);
        src = &src[read..];
        if let EncoderResult::Unmappable(_) = result {
            // read にはこの文字が含まれている
            out.extend_from_slice(replacement);
            *count += 1;
        }
    }
}

/// `text` のうち `encoding` で表せない文字の数 (`encode_document` が `REPLACEMENT` に置き換える数)。
/// UTF-8 は常に 0。
pub fn count_unencodable(text: &str, encoding: TextEncoding) -> usize {
    match encoding {
        TextEncoding::Utf8 => 0,
        TextEncoding::Cp932 => encode_cp932_replacing(text).1,
    }
}

/// `decode_bytes` の逆。`text` は LF の文字列。
/// UTF-8 以外では、表せない文字を `REPLACEMENT` に置き換え、`bom` は無視する (BOM を付けない)。
pub fn encode_document(text: &str, newline: Newline, bom: bool, encoding: TextEncoding) -> Vec<u8> {
    let crlf;
    let text = match newline {
        Newline::Crlf => {
            crlf = text.replace('\n', "\r\n");
            crlf.as_str()
        }
        Newline::Lf => text,
    };
    match encoding {
        TextEncoding::Cp932 => encode_cp932_replacing(text).0,
        TextEncoding::Utf8 => {
            let mut data = Vec::with_capacity(text.len() + BOM.len());
            if bom {
                data.extend_from_slice(BOM);
            }
            data.extend_from_slice(text.as_bytes());
            data
        }
    }
}

/// ファイルを読んで `Document` にする。エラーメッセージの名前には `path` を使う。
pub fn read_text(path: &Path, encodings: &[TextEncoding]) -> Result<Document, ReadError> {
    let data = fs::read(path)?;
    Ok(decode_bytes(&data, &path.display().to_string(), encodings)?)
}

/// Windows で `rename` が PermissionDenied のときに試す回数と間隔。
pub const REPLACE_RETRIES: u32 = 5;
pub const REPLACE_WAIT: Duration = Duration::from_millis(50);

/// `src` を `dst` へ置き換える (os.replace 相当)。Windows ではウイルス対策などが開いていて
/// PermissionDenied になることがあるので、`wait` おいて `REPLACE_RETRIES` 回まで試す。
/// `rename` は差し替え用 (テスト)。
fn replace_file(
    src: &Path,
    dst: &Path,
    os: Os,
    wait: Duration,
    rename: &mut dyn FnMut(&Path, &Path) -> io::Result<()>,
) -> io::Result<()> {
    if os != Os::Windows {
        return rename(src, dst);
    }
    for _ in 1..REPLACE_RETRIES {
        match rename(src, dst) {
            Err(e) if e.kind() == io::ErrorKind::PermissionDenied => thread::sleep(wait),
            other => return other,
        }
    }
    rename(src, dst)
}

/// 同じディレクトリの一時ファイル (`.tmp-*.part`) に書き、fsync して置き換える。
///
/// - シンボリックリンクなら実体へ書く。
/// - 既存ファイルのモードを保つ。unix では所有者 (uid/gid) が自分と違えば保つ (chown の失敗は無視)。
/// - 新しいファイルのモードは `0o666 & !umask`。
/// - 失敗したときは一時ファイルを消す。
pub fn atomic_write_bytes(path: &Path, data: &[u8]) -> io::Result<()> {
    atomic_write_with(path, data, Os::current(), REPLACE_WAIT, &mut |s, d| {
        fs::rename(s, d)
    })
}

fn atomic_write_with(
    path: &Path,
    data: &[u8],
    os: Os,
    wait: Duration,
    rename: &mut dyn FnMut(&Path, &Path) -> io::Result<()>,
) -> io::Result<()> {
    let mut path = path.to_path_buf();
    if fs::symlink_metadata(&path).is_ok_and(|m| m.file_type().is_symlink()) {
        // シンボリックリンクを保つため実体へ書く
        path = fs::canonicalize(&path).or_else(|_| {
            // 宛先がまだ無いリンク。1 段だけ辿る。
            let target = fs::read_link(&path)?;
            Ok::<_, io::Error>(path.parent().unwrap_or(Path::new("")).join(target))
        })?;
    }
    let dir: PathBuf = match path.parent() {
        Some(p) if !p.as_os_str().is_empty() => p.to_path_buf(),
        _ => PathBuf::from("."),
    };
    let existing = match fs::metadata(&path) {
        Ok(m) => Some(m),
        Err(e)
            if matches!(
                e.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
            ) =>
        {
            None
        }
        Err(e) => return Err(e),
    };

    let mut builder = tempfile::Builder::new();
    builder.prefix(".tmp-").suffix(".part");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        // 作成時のモード。umask が掛かるので、新しいファイルは 0o666 & !umask になる。
        builder.permissions(fs::Permissions::from_mode(0o666));
    }
    let mut file = builder.tempfile_in(&dir)?;
    // 失敗したら TempPath の drop で一時ファイルが消える。
    file.write_all(data)?;
    file.flush()?;
    file.as_file().sync_all()?;
    let tmp = file.into_temp_path();

    #[cfg(unix)]
    if let Some(meta) = &existing {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        // 一時ファイルの所有者は自分 (uid/gid) なので、それと比べる。
        let own = fs::metadata(&tmp)?;
        if (meta.uid(), meta.gid()) != (own.uid(), own.gid()) {
            let _ = std::os::unix::fs::chown(&tmp, Some(meta.uid()), Some(meta.gid()));
        }
        fs::set_permissions(&tmp, fs::Permissions::from_mode(meta.mode() & 0o7777))?;
    }
    #[cfg(not(unix))]
    let _ = &existing;

    replace_file(&tmp, &path, os, wait, rename)?;
    // 置き換え済みなので drop の削除は無害に失敗する。
    let _ = tmp.close();
    Ok(())
}

/// `encode_document` してから `atomic_write_bytes` で書く。
pub fn write_text(
    path: &Path,
    text: &str,
    newline: Newline,
    bom: bool,
    encoding: TextEncoding,
) -> io::Result<()> {
    atomic_write_bytes(path, &encode_document(text, newline, bom, encoding))
}

/// ディスク上のファイルの状態の記録 (mtime のナノ秒と大きさ)。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct DiskStamp {
    /// UNIX エポックからのナノ秒 (それ以前なら負)。
    pub mtime_ns: i128,
    pub size: u64,
}

impl DiskStamp {
    /// SFTP の属性 (mtime は秒の粒度) から作る。
    pub fn from_secs(mtime_secs: i64, size: u64) -> Self {
        DiskStamp {
            mtime_ns: mtime_secs as i128 * 1_000_000_000,
            size,
        }
    }

    fn from_metadata(m: &fs::Metadata) -> io::Result<Self> {
        let mtime = m.modified()?;
        let mtime_ns = match mtime.duration_since(UNIX_EPOCH) {
            Ok(d) => d.as_nanos() as i128,
            Err(e) => -(e.duration().as_nanos() as i128),
        };
        Ok(DiskStamp {
            mtime_ns,
            size: m.len(),
        })
    }
}

/// `path` の `DiskStamp` を返す。無ければ (親が非ディレクトリも含む) None。他の I/O エラーはそのまま返す。
/// シンボリックリンクは実体を見る。
pub fn disk_stamp(path: &Path) -> io::Result<Option<DiskStamp>> {
    match fs::metadata(path) {
        Ok(m) => DiskStamp::from_metadata(&m).map(Some),
        Err(e)
            if matches!(
                e.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
            ) =>
        {
            Ok(None)
        }
        Err(e) => Err(e),
    }
}

/// 記録と現在の比較結果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiskState {
    Same,
    Changed,
    Missing,
}

/// 記録と現在を比べる。記録の無いタブは判定しない。呼ぶ側で除く。
pub fn disk_state(recorded: DiskStamp, current: Option<DiskStamp>) -> DiskState {
    match current {
        None => DiskState::Missing,
        Some(c) if c == recorded => DiskState::Same,
        Some(_) => DiskState::Changed,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::time::Instant;

    use Newline::{Crlf, Lf};
    use TextEncoding::{Cp932, Utf8};

    fn doc(text: &str, newline: Newline, bom: bool, encoding: TextEncoding) -> Document {
        Document {
            text: text.to_owned(),
            newline,
            bom,
            encoding,
        }
    }

    /// 文字列を CP932 に変換する (表せない文字は無いものとする)。
    fn sjis(s: &str) -> Vec<u8> {
        let (bytes, enc, had_errors) = encoding_rs::SHIFT_JIS.encode(s);
        assert!(!had_errors && enc == encoding_rs::SHIFT_JIS);
        bytes.into_owned()
    }

    fn tmp_files(dir: &Path) -> Vec<String> {
        fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|n| n.starts_with(".tmp-"))
            .collect()
    }

    fn read_utf8(path: &Path) -> io::Result<Document> {
        read_text(path, UTF8_ONLY).map_err(|e| match e {
            ReadError::Io(e) => e,
            ReadError::Decode(e) => io::Error::other(e),
        })
    }

    fn w(path: &Path, text: &str, nl: Newline) {
        write_text(path, text, nl, false, Utf8).unwrap();
    }

    // test_lf
    #[test]
    fn lf() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a.txt");
        fs::write(&p, b"a\nb\n").unwrap();
        assert_eq!(read_utf8(&p).unwrap(), doc("a\nb\n", Lf, false, Utf8));
    }

    // test_crlf_detect_and_roundtrip
    #[test]
    fn crlf_detect_and_roundtrip() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a.txt");
        fs::write(&p, b"a\r\nb\r\n").unwrap();
        let doc_ = read_utf8(&p).unwrap();
        assert_eq!(doc_, doc("a\nb\n", Crlf, false, Utf8));
        write_text(&p, &doc_.text, doc_.newline, doc_.bom, doc_.encoding).unwrap();
        assert_eq!(fs::read(&p).unwrap(), b"a\r\nb\r\n");
    }

    // test_bom_roundtrip
    #[test]
    fn bom_roundtrip() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a.txt");
        fs::write(&p, b"\xef\xbb\xbfhi\n").unwrap();
        let doc_ = read_utf8(&p).unwrap();
        assert!(doc_.bom && doc_.text == "hi\n");
        write_text(&p, &doc_.text, doc_.newline, doc_.bom, doc_.encoding).unwrap();
        assert_eq!(fs::read(&p).unwrap(), b"\xef\xbb\xbfhi\n");
    }

    // test_invalid_utf8
    #[test]
    fn invalid_utf8() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a.txt");
        fs::write(&p, b"\xff\xfe\x00bad").unwrap();
        match read_text(&p, UTF8_ONLY) {
            Err(ReadError::Decode(e)) => assert_eq!(e.path, p.display().to_string()),
            other => panic!("{other:?}"),
        }
    }

    // test_trailing_newline_preserved (4 テキスト x 2 改行)
    #[test]
    fn trailing_newline_preserved() {
        for text in ["a\nb\n", "a\nb", "", "\n"] {
            for nl in [Lf, Crlf] {
                let d = tempfile::tempdir().unwrap();
                let p = d.path().join("a.txt");
                w(&p, text, nl);
                let got = read_utf8(&p).unwrap();
                assert_eq!(got.text, text);
                w(&p, &got.text, nl);
                assert_eq!(read_utf8(&p).unwrap().text, text);
            }
        }
    }

    // test_permissions_preserved
    #[cfg(unix)]
    #[test]
    fn permissions_preserved() {
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a.txt");
        fs::write(&p, "x").unwrap();
        fs::set_permissions(&p, fs::Permissions::from_mode(0o640)).unwrap();
        w(&p, "y", Lf);
        let mode = fs::metadata(&p).unwrap().permissions().mode() & 0o7777;
        assert_eq!(mode, 0o640);
        assert_eq!(fs::read_to_string(&p).unwrap(), "y");
    }

    // test_new_file_uses_umask (umask を変えずに、普通に作ったファイルのモードと比べる)
    #[cfg(unix)]
    #[test]
    fn new_file_uses_umask() {
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        // File::create は 0o666 & !umask で作る。
        let reference = d.path().join("ref.txt");
        fs::File::create(&reference).unwrap();
        let expected = fs::metadata(&reference).unwrap().permissions().mode() & 0o7777;
        let p = d.path().join("new.txt");
        w(&p, "y", Lf);
        assert_eq!(
            fs::metadata(&p).unwrap().permissions().mode() & 0o7777,
            expected
        );
    }

    // 追加: 既存ファイルの所有者が同じなら chown せず、実行ビットなども保つ
    #[cfg(unix)]
    #[test]
    fn executable_bit_preserved() {
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a.sh");
        fs::write(&p, "x").unwrap();
        fs::set_permissions(&p, fs::Permissions::from_mode(0o755)).unwrap();
        w(&p, "y", Lf);
        assert_eq!(
            fs::metadata(&p).unwrap().permissions().mode() & 0o7777,
            0o755
        );
    }

    // test_no_temp_left_on_failure (ディレクトリへの置き換えは失敗する)
    #[test]
    fn no_temp_left_on_failure() {
        let d = tempfile::tempdir().unwrap();
        let target = d.path().join("dir");
        fs::create_dir(&target).unwrap();
        assert!(write_text(&target, "x", Lf, false, Utf8).is_err());
        assert!(tmp_files(d.path()).is_empty());
    }

    // test_symlink_preserved
    #[cfg(unix)]
    #[test]
    fn symlink_preserved() {
        let d = tempfile::tempdir().unwrap();
        let target = d.path().join("real.txt");
        fs::write(&target, "old").unwrap();
        let link = d.path().join("link.txt");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        w(&link, "new\n", Lf);
        assert!(
            fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(fs::read_to_string(&target).unwrap(), "new\n");
    }

    // test_write_without_getuid: Python の getuid の有無に当たる Windows の分岐 (Os::Windows) でも保存できる
    #[test]
    fn write_as_windows_without_unix_owner_handling() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a.txt");
        fs::write(&p, "old").unwrap();
        atomic_write_with(&p, b"new\n", Os::Windows, Duration::ZERO, &mut |s, t| {
            fs::rename(s, t)
        })
        .unwrap();
        assert_eq!(fs::read_to_string(&p).unwrap(), "new\n");
        assert!(tmp_files(d.path()).is_empty());
    }

    fn flaky_write(dir: &Path, os: Os, failures: u32) -> (io::Result<()>, u32) {
        let calls = Cell::new(0);
        let p = dir.join("a.txt");
        let r = atomic_write_with(&p, b"ok", os, Duration::ZERO, &mut |s, t| {
            calls.set(calls.get() + 1);
            if calls.get() <= failures {
                Err(io::Error::new(io::ErrorKind::PermissionDenied, "使用中"))
            } else {
                fs::rename(s, t)
            }
        });
        (r, calls.get())
    }

    // test_replace_retries_on_windows
    #[test]
    fn replace_retries_on_windows() {
        let d = tempfile::tempdir().unwrap();
        let (r, calls) = flaky_write(d.path(), Os::Windows, 2);
        r.unwrap();
        assert_eq!(fs::read_to_string(d.path().join("a.txt")).unwrap(), "ok");
        assert_eq!(calls, 3);
    }

    // test_replace_gives_up_after_limit
    #[test]
    fn replace_gives_up_after_limit() {
        let d = tempfile::tempdir().unwrap();
        let (r, calls) = flaky_write(d.path(), Os::Windows, 100);
        assert_eq!(r.unwrap_err().kind(), io::ErrorKind::PermissionDenied);
        assert_eq!(calls, REPLACE_RETRIES);
        assert!(!d.path().join("a.txt").exists());
        assert!(tmp_files(d.path()).is_empty());
    }

    // test_replace_no_retry_off_windows
    #[test]
    fn replace_no_retry_off_windows() {
        let d = tempfile::tempdir().unwrap();
        let (r, calls) = flaky_write(d.path(), Os::Linux, 100);
        assert!(r.is_err());
        assert_eq!(calls, 1);
    }

    // test_decode_bytes_plain_and_trailing_newline
    #[test]
    fn decode_bytes_plain_and_trailing_newline() {
        let dec = |b: &[u8]| decode_bytes(b, "", UTF8_ONLY).unwrap();
        assert_eq!(dec(b"a\nb\n"), doc("a\nb\n", Lf, false, Utf8));
        assert_eq!(dec(b"a\nb"), doc("a\nb", Lf, false, Utf8));
        assert_eq!(dec(b""), doc("", Lf, false, Utf8));
    }

    // test_decode_bytes_bom_crlf
    #[test]
    fn decode_bytes_bom_crlf() {
        assert_eq!(
            decode_bytes(b"\xef\xbb\xbfa\r\nb\r\n", "", UTF8_ONLY).unwrap(),
            doc("a\nb\n", Crlf, true, Utf8)
        );
    }

    // 追加: 単独の CR はそのまま、CRLF が無ければ LF
    #[test]
    fn lone_cr_untouched() {
        assert_eq!(
            decode_bytes(b"a\rb\n", "", UTF8_ONLY).unwrap(),
            doc("a\rb\n", Lf, false, Utf8)
        );
        assert_eq!(
            decode_bytes(b"a\rb\r\nc\n", "", UTF8_ONLY).unwrap(),
            doc("a\rb\nc\n", Crlf, false, Utf8)
        );
    }

    // test_decode_bytes_strict_error_has_name
    #[test]
    fn decode_bytes_strict_error_has_name() {
        let e = decode_bytes(b"\xff\xfe", "x.txt", UTF8_ONLY).unwrap_err();
        assert_eq!(e.path, "x.txt");
    }

    // test_encode_decode_roundtrip (5 データ)
    #[test]
    fn encode_decode_roundtrip() {
        let datas: [&[u8]; 5] = [
            b"a\nb\n",
            b"a\r\nb",
            b"\xef\xbb\xbf\xe3\x81\x82\r\n",
            b"",
            b"\xef\xbb\xbf",
        ];
        for data in datas {
            let d = decode_bytes(data, "", UTF8_ONLY).unwrap();
            assert_eq!(encode_document(&d.text, d.newline, d.bom, d.encoding), data);
        }
    }

    // test_encode_document_defaults
    #[test]
    fn encode_document_defaults() {
        assert_eq!(encode_document("a\n", Lf, false, Utf8), b"a\n");
        assert_eq!(
            encode_document("a\n", Crlf, true, Utf8),
            b"\xef\xbb\xbfa\r\n"
        );
    }

    // --- CP932 (Shift_JIS) ---

    const UTF8_MSG: &str = "UTF-8 として読めないため開けません: x.txt";
    const BOTH_MSG: &str = "UTF-8 としても Shift_JIS (CP932) としても読めないため開けません: x.txt";

    // test_default_rejects_cp932_with_same_message
    #[test]
    fn default_rejects_cp932_with_same_message() {
        let data = sjis("日本語\n");
        let e = decode_bytes(&data, "x.txt", UTF8_ONLY).unwrap_err();
        assert_eq!(e.to_string(), UTF8_MSG);
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a.txt");
        fs::write(&p, &data).unwrap();
        match read_text(&p, UTF8_ONLY) {
            Err(ReadError::Decode(e)) => assert_eq!(
                e.to_string(),
                format!("UTF-8 として読めないため開けません: {}", p.display())
            ),
            other => panic!("{other:?}"),
        }
    }

    // test_document_default_encoding
    #[test]
    fn document_default_encoding() {
        assert_eq!(Document::new("a").encoding, Utf8);
        assert_eq!(decode_bytes(b"a\n", "", UTF8_ONLY).unwrap().encoding, Utf8);
    }

    // test_auto_detect (7 ケース)
    #[test]
    fn auto_detect() {
        let mut bom_data = b"\xef\xbb\xbf".to_vec();
        bom_data.extend_from_slice("日本語\r\n".as_bytes());
        let cases: Vec<(Vec<u8>, Document)> = vec![
            (
                "日本語\n".as_bytes().to_vec(),
                doc("日本語\n", Lf, false, Utf8),
            ),
            (bom_data, doc("日本語\n", Crlf, true, Utf8)),
            (sjis("日本語\n"), doc("日本語\n", Lf, false, Cp932)),
            (sjis("ﾆﾎﾝｺﾞ\n"), doc("ﾆﾎﾝｺﾞ\n", Lf, false, Cp932)),
            (
                sjis("日本語\r\nｶﾅ\r\n"),
                doc("日本語\nｶﾅ\n", Crlf, false, Cp932),
            ),
            (b"abc\n".to_vec(), doc("abc\n", Lf, false, Utf8)),
            (b"".to_vec(), doc("", Lf, false, Utf8)),
        ];
        for (data, expected) in cases {
            assert_eq!(
                decode_bytes(&data, "x.txt", AUTO_ENCODINGS).unwrap(),
                expected
            );
        }
    }

    // test_auto_read_text
    #[test]
    fn auto_read_text() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a.txt");
        fs::write(&p, sjis("日本語\r\n")).unwrap();
        assert_eq!(
            read_text(&p, AUTO_ENCODINGS).unwrap(),
            doc("日本語\n", Crlf, false, Cp932)
        );
    }

    // test_bom_then_not_utf8_does_not_try_cp932
    #[test]
    fn bom_then_not_utf8_does_not_try_cp932() {
        let mut data = b"\xef\xbb\xbf".to_vec();
        data.extend(sjis("日本語"));
        let e = decode_bytes(&data, "x.txt", AUTO_ENCODINGS).unwrap_err();
        assert_eq!(e.to_string(), UTF8_MSG);
    }

    // test_cp932_suspect_single_bytes_rejected (3 バイト)
    #[test]
    fn cp932_suspect_single_bytes_rejected() {
        for byte in [0x80u8, 0xa0, 0xfd] {
            let mut data = b"abc".to_vec();
            data.push(byte);
            data.extend(sjis("日本語"));
            let e = decode_bytes(&data, "x.txt", AUTO_ENCODINGS).unwrap_err();
            assert_eq!(e.to_string(), BOTH_MSG);
            assert_eq!(e.path, "x.txt");
        }
    }

    // test_cp932_rejects_nul_utf16le_without_bom
    #[test]
    fn cp932_rejects_nul_utf16le_without_bom() {
        // BOM の無い UTF-16LE の "hi" は CP932 として読まない (NUL を含む)。
        // ただし UTF-8 としては正しいバイト列なので、AUTO_ENCODINGS では UTF-8 として読める。
        assert!(decode_bytes(b"h\x00i\x00", "x.txt", &[Cp932]).is_err());
        assert!(decode_bytes(b"h\x00i\x00", "x.txt", AUTO_ENCODINGS).is_ok());
        // UTF-8 としても読めない UTF-16LE ("hi日本") は AUTO_ENCODINGS で DecodeError。
        let data: Vec<u8> = "hi日本".encode_utf16().flat_map(u16::to_le_bytes).collect();
        let e = decode_bytes(&data, "x.txt", AUTO_ENCODINGS).unwrap_err();
        assert_eq!(e.to_string(), BOTH_MSG);
    }

    // test_cp932_control_chars_rejected (5 バイト)
    #[test]
    fn cp932_control_chars_rejected() {
        for byte in [0x00u8, 0x01, 0x1b, 0x1f, 0x7f] {
            let mut data = b"abc".to_vec();
            data.push(byte);
            data.extend(sjis("日本語"));
            let e = decode_bytes(&data, "x.txt", AUTO_ENCODINGS).unwrap_err();
            assert_eq!(e.to_string(), BOTH_MSG);
        }
    }

    // test_cp932_allows_tab_and_formfeed
    #[test]
    fn cp932_allows_tab_and_formfeed() {
        let data = sjis("a\tb\u{0c}日本語\r\n");
        assert_eq!(
            decode_bytes(&data, "x.txt", AUTO_ENCODINGS).unwrap(),
            doc("a\tb\u{0c}日本語\n", Crlf, false, Cp932)
        );
    }

    // test_cp932_encode_decode_roundtrip
    #[test]
    fn cp932_encode_decode_roundtrip() {
        for (text, nl) in [("日本語\nｶﾅ\n", Lf), ("日本語\nｶﾅ\n", Crlf), ("", Lf)] {
            let data = encode_document(text, nl, false, Cp932);
            let d = decode_bytes(&data, "", AUTO_ENCODINGS).unwrap();
            assert_eq!((d.text.as_str(), d.newline), (text, nl));
            if !text.is_empty() {
                assert_eq!(d.encoding, Cp932);
            }
        }
    }

    // test_cp932_crlf_bytes
    #[test]
    fn cp932_crlf_bytes() {
        assert_eq!(
            encode_document("あ\nい\n", Crlf, false, Cp932),
            sjis("あ\r\nい\r\n")
        );
    }

    // test_cp932_ignores_bom
    #[test]
    fn cp932_ignores_bom() {
        assert_eq!(encode_document("あ\n", Lf, true, Cp932), sjis("あ\n"));
    }

    // test_cp932_replaces_unencodable
    #[test]
    fn cp932_replaces_unencodable() {
        assert_eq!(REPLACEMENT, '＿');
        assert_eq!(REPLACEMENT_CP932, sjis("＿"));
        assert_eq!(
            encode_document("a\u{1f600}b\n", Lf, false, Cp932),
            sjis("a＿b\n")
        );
        assert_eq!(count_unencodable("a\u{1f600}b\n", Cp932), 1);
        assert_eq!(count_unencodable("日本語ｶﾅ\n", Cp932), 0);
        assert_eq!(count_unencodable("a\u{1f600}〜\n", Utf8), 0);
        assert_eq!(count_unencodable("\u{1f600}€\u{20b9f}", Cp932), 3);
        assert_eq!(
            encode_document("€\u{20b9f}", Lf, false, Cp932),
            sjis("＿＿")
        );
    }

    // 追加: Python の cp932 に合わせ、encoding_rs が 1 バイトに変換する ¥ と ‾ も表せない扱い
    #[test]
    fn cp932_yen_and_overline_are_unencodable() {
        assert_eq!(count_unencodable("¥\u{203e}", Cp932), 2);
        assert_eq!(encode_document("a¥b", Lf, false, Cp932), sjis("a＿b"));
    }

    // 追加: Python の cp932 と同じ best fit と外字 (私用領域)
    #[test]
    fn cp932_best_fit_and_user_defined() {
        assert_eq!(
            count_unencodable("¢£¬‖〜\u{e000}\u{e03e}\u{e03f}\u{e757}", Cp932),
            0
        );
        assert_eq!(
            encode_document("¢£¬‖〜\u{e000}\u{e03e}\u{e03f}\u{e757}", Lf, false, Cp932),
            [
                0x81, 0x91, 0x81, 0x92, 0x81, 0xca, 0x81, 0x61, 0x81, 0x60, 0xf0, 0x40, 0xf0, 0x7e,
                0xf0, 0x80, 0xf9, 0xfc
            ]
        );
    }

    // test_cp932_replaces_many_and_across_chunks
    #[test]
    fn cp932_replaces_many_and_across_chunks() {
        let text = "あ\u{1f600}".repeat(5000) + "\u{1f600}\u{1f600}";
        assert_eq!(count_unencodable(&text, Cp932), 5002);
        assert_eq!(
            encode_document(&text, Lf, false, Cp932),
            sjis(&text.replace('\u{1f600}', "＿"))
        );
    }

    // test_cp932_unencodable_large_text_is_fast
    #[test]
    fn cp932_unencodable_large_text_is_fast() {
        let base = "日本語のテキスト。ｶﾅ abc\n".repeat(70000);
        let mid = base.char_indices().nth(base.chars().count() / 2).unwrap().0;
        let text = format!("{}\u{1f600}{}", &base[..mid], &base[mid..]);
        let t0 = Instant::now();
        assert_eq!(count_unencodable(&text, Cp932), 1);
        let data = encode_document(&text, Lf, false, Cp932);
        // debug ビルドは encoding_rs が遅いので、上限を緩める (release では 0.1 秒未満)。
        let limit = if cfg!(debug_assertions) { 10 } else { 1 };
        assert!(
            t0.elapsed() < Duration::from_secs(limit),
            "{:?}",
            t0.elapsed()
        );
        assert_eq!(data, sjis(&text.replace('\u{1f600}', "＿")));
    }

    // test_write_text_cp932_roundtrip
    #[test]
    fn write_text_cp932_roundtrip() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a.txt");
        write_text(&p, "日本語\nｶﾅ\n", Crlf, false, Cp932).unwrap();
        assert_eq!(fs::read(&p).unwrap(), sjis("日本語\r\nｶﾅ\r\n"));
        assert_eq!(
            read_text(&p, AUTO_ENCODINGS).unwrap(),
            doc("日本語\nｶﾅ\n", Crlf, false, Cp932)
        );
    }

    // --- DiskStamp ---

    fn set_mtime_ns_offset(p: &Path, ns: i128) {
        let f = fs::OpenOptions::new().write(true).open(p).unwrap();
        let cur = f.metadata().unwrap().modified().unwrap();
        f.set_modified(cur + Duration::from_nanos(ns as u64))
            .unwrap();
    }

    fn set_mtime_ns(p: &Path, ns: u64) {
        let f = fs::OpenOptions::new().write(true).open(p).unwrap();
        f.set_modified(UNIX_EPOCH + Duration::from_nanos(ns))
            .unwrap();
    }

    // test_disk_stamp_exists_and_missing
    #[test]
    fn disk_stamp_exists_and_missing() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a.txt");
        assert_eq!(disk_stamp(&p).unwrap(), None);
        fs::write(&p, b"abc").unwrap();
        let st = disk_stamp(&p).unwrap().unwrap();
        assert_eq!(st.size, 3);
        let m = fs::metadata(&p).unwrap().modified().unwrap();
        assert_eq!(
            st.mtime_ns,
            m.duration_since(UNIX_EPOCH).unwrap().as_nanos() as i128
        );
        assert_eq!(disk_stamp(&p.join("child")).unwrap(), None); // NotADirectory
    }

    // test_disk_stamp_changes_on_mtime_and_size
    #[test]
    fn disk_stamp_changes_on_mtime_and_size() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a.txt");
        fs::write(&p, b"abc").unwrap();
        let s0 = disk_stamp(&p).unwrap().unwrap();
        set_mtime_ns_offset(&p, 1_000_000_000);
        let s1 = disk_stamp(&p).unwrap().unwrap();
        assert!(s1 != s0 && s1.size == s0.size);
        fs::write(&p, b"abcdef").unwrap();
        set_mtime_ns(&p, s1.mtime_ns as u64);
        let s2 = disk_stamp(&p).unwrap().unwrap();
        assert!(s2.mtime_ns == s1.mtime_ns && s2.size == 6 && s2 != s1);
    }

    // test_disk_state_three_ways
    #[test]
    fn disk_state_three_ways() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a.txt");
        fs::write(&p, b"abc").unwrap();
        let rec = disk_stamp(&p).unwrap().unwrap();
        assert_eq!(disk_state(rec, disk_stamp(&p).unwrap()), DiskState::Same);
        set_mtime_ns_offset(&p, 1_000_000_000);
        assert_eq!(disk_state(rec, disk_stamp(&p).unwrap()), DiskState::Changed);
        fs::remove_file(&p).unwrap();
        assert_eq!(disk_state(rec, disk_stamp(&p).unwrap()), DiskState::Missing);
    }

    // test_atomic_write_changes_stamp
    #[test]
    fn atomic_write_changes_stamp() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a.txt");
        fs::write(&p, b"abc").unwrap();
        set_mtime_ns(&p, 1_000_000_000);
        let before = disk_stamp(&p).unwrap();
        atomic_write_bytes(&p, b"abcd").unwrap();
        assert_ne!(disk_stamp(&p).unwrap(), before);
    }
}
