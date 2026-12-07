//! リモートのファイルの操作 (読み込み、原子的な保存、一覧、実パス)。元の `remote.py` の同名の部分の移植。
//!
//! すべて [`RemoteManager::call`] の上で動く (切断のときの張り直し、応答の時間切れ、エラーの対応はそちら)。
//! 失敗は [`RemoteError`] で、文言は元の版と同じ。

use std::io;

use russh_sftp::client::SftpSession;
use russh_sftp::client::error::Error as SftpError;
use russh_sftp::protocol::{FileAttributes, StatusCode};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use super::{CallError, Conn, Ctx, MAX_READ_BYTES, RemoteError, RemoteManager};
use crate::location::RemoteLocation;
use crate::textio::{
    AUTO_ENCODINGS, DiskStamp, Document, Newline, TextEncoding, decode_bytes, encode_document,
};

/// 新しいファイルの mode。
pub const DEFAULT_MODE: u32 = 0o644;

const S_IFMT: u32 = 0o170000;
const S_IFDIR: u32 = 0o040000;
const S_IFLNK: u32 = 0o120000;

fn is_dir_mode(mode: Option<u32>) -> bool {
    mode.is_some_and(|m| m & S_IFMT == S_IFDIR)
}

fn is_link_mode(mode: Option<u32>) -> bool {
    mode.is_some_and(|m| m & S_IFMT == S_IFLNK)
}

/// `stat` の結果 (シンボリックリンクは先をたどる)。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RemoteStat {
    pub size: u64,
    /// 秒の粒度。
    pub mtime: u64,
    pub mode: u32,
    pub is_dir: bool,
}

impl RemoteStat {
    fn of(a: &FileAttributes) -> Self {
        RemoteStat {
            size: a.size.unwrap_or(0),
            mtime: a.mtime.unwrap_or(0) as u64,
            mode: a.permissions.unwrap_or(0),
            is_dir: is_dir_mode(a.permissions),
        }
    }

    /// `DiskStamp` (mtime は秒の粒度)。
    pub fn stamp(&self) -> DiskStamp {
        DiskStamp::from_secs(self.mtime as i64, self.size)
    }
}

/// `listdir` の 1 件。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteEntry {
    pub name: String,
    /// シンボリックリンクは、先がディレクトリならディレクトリ。
    pub is_dir: bool,
    pub size: u64,
    pub mtime: u64,
    pub mode: u32,
}

/// 場所の種類 (ファイルダイアログの確認用)。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathKind {
    Missing,
    File,
    Dir,
}

// ---- パスの道具 (posixpath の split / join) ----

fn split(path: &str) -> (&str, &str) {
    let i = path.rfind('/').map_or(0, |i| i + 1);
    let (head, tail) = path.split_at(i);
    let head = if head.chars().all(|c| c == '/') {
        head
    } else {
        head.trim_end_matches('/')
    };
    (head, tail)
}

fn join(a: &str, b: &str) -> String {
    if b.starts_with('/') || a.is_empty() {
        b.to_owned()
    } else if a.ends_with('/') {
        format!("{a}{b}")
    } else {
        format!("{a}/{b}")
    }
}

fn dirname(path: &str) -> &str {
    let d = split(path).0;
    if d.is_empty() { "/" } else { d }
}

fn is_status(e: &SftpError, code: StatusCode) -> bool {
    matches!(e, SftpError::Status(s) if s.status_code == code)
}

fn rand_hex(bytes: usize) -> String {
    let mut b = [0u8; 8];
    // 失敗しても名前が決まらないだけ (衝突は open の前に起きない) なので、時刻で補う。
    if getrandom::fill(&mut b[..bytes]).is_err() {
        let t = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        b = (t as u64).to_le_bytes();
    }
    b[..bytes].iter().map(|x| format!("{x:02x}")).collect()
}

/// `File` の読み書きの `io::Error` を `CallError` にする。接続の失敗は元の SFTP のエラーに戻す
/// (切断なら張り直す)。サーバーの Status の失敗 (文字列だけ) は、その文言を出す。
fn io_err(e: io::Error, path: &str) -> CallError {
    if let Some(inner) = e.get_ref().and_then(|i| i.downcast_ref::<SftpError>()) {
        return CallError::Sftp(inner.clone());
    }
    if e.kind() == io::ErrorKind::TimedOut {
        return CallError::Sftp(SftpError::Timeout);
    }
    match e.kind() {
        io::ErrorKind::Other => CallError::Remote(RemoteError::Other(format!(
            "リモートの操作に失敗しました: {path}: {e}"
        ))),
        _ => CallError::Sftp(SftpError::IO(e.to_string())),
    }
}

fn perm_attrs(mode: u32) -> FileAttributes {
    FileAttributes {
        permissions: Some(mode & 0o7777),
        ..FileAttributes::empty()
    }
}

/// サーバーでのシンボリックリンクを解決した実パス。最後の部分が無くてもよい。
async fn realpath_of(sftp: &SftpSession, path: &str) -> Result<String, SftpError> {
    match sftp.canonicalize(path).await {
        Ok(p) => return Ok(p.to_string()),
        Err(e) if is_status(&e, StatusCode::NoSuchFile) => {}
        Err(e) => return Err(e),
    }
    let (parent, base) = split(path);
    let parent = sftp
        .canonicalize(if parent.is_empty() { "/" } else { parent })
        .await?;
    Ok(join(&parent, base))
}

// ---- 情報 ----

/// ファイルの情報 (シンボリックリンクは先をたどる)。無ければ `NotFound`。
pub async fn stat(mgr: &RemoteManager, loc: &RemoteLocation) -> Result<RemoteStat, RemoteError> {
    mgr.call(loc, "stat", |c| {
        let path = loc.path.clone();
        async move { Ok(RemoteStat::of(&c.sftp.metadata(path).await?)) }
    })
    .await
}

/// `loc` が無いか、ファイルか、ディレクトリか。
pub async fn stat_kind(mgr: &RemoteManager, loc: &RemoteLocation) -> Result<PathKind, RemoteError> {
    match stat(mgr, loc).await {
        Ok(st) if st.is_dir => Ok(PathKind::Dir),
        Ok(_) => Ok(PathKind::File),
        Err(RemoteError::NotFound(_)) => Ok(PathKind::Missing),
        Err(e) => Err(e),
    }
}

/// `loc` の `DiskStamp` (シンボリックリンクは先をたどる)。無ければ None。
/// 他の失敗 (接続、権限など) は `RemoteError` のまま返す。
pub async fn disk_stamp(
    mgr: &RemoteManager,
    loc: &RemoteLocation,
) -> Result<Option<DiskStamp>, RemoteError> {
    match stat(mgr, loc).await {
        Ok(st) => Ok(Some(st.stamp())),
        Err(RemoteError::NotFound(_)) => Ok(None),
        Err(e) => Err(e),
    }
}

/// サーバーでのシンボリックリンクを解決した実パス。最後の部分が無くてもよい。
pub async fn realpath(mgr: &RemoteManager, loc: &RemoteLocation) -> Result<String, RemoteError> {
    mgr.call(loc, "realpath", |c| {
        let path = loc.path.clone();
        async move { Ok(realpath_of(&c.sftp, &path).await?) }
    })
    .await
}

/// シンボリックリンクを解決した `RemoteLocation` (同じ場所かの判定に使う)。
/// 接続先の正規化 (`~/.ssh/config`) は [`RemoteManager::canonical`]。
pub async fn resolve(
    mgr: &RemoteManager,
    loc: &RemoteLocation,
) -> Result<RemoteLocation, RemoteError> {
    Ok(RemoteLocation {
        path: realpath(mgr, loc).await?,
        ..loc.clone()
    })
}

/// そのホストのホームディレクトリ (`loc.path` は使わない)。
pub async fn home(mgr: &RemoteManager, loc: &RemoteLocation) -> Result<String, RemoteError> {
    mgr.call(loc, "home", |c| async move {
        Ok(c.sftp.canonicalize(".").await?.to_string())
    })
    .await
}

/// ディレクトリの一覧。ディレクトリが先、名前順 (大文字小文字を区別しない。同じなら名前の順)。
///
/// 名前の比較は `to_lowercase` (元の `casefold` は ß → ss のような全角の畳み込みもするが、
/// 並びが変わるのは稀な名前だけなので、そこは合わせない)。
pub async fn listdir(
    mgr: &RemoteManager,
    loc: &RemoteLocation,
) -> Result<Vec<RemoteEntry>, RemoteError> {
    mgr.call(loc, "listdir", |c| {
        let dir = loc.path.clone();
        async move {
            let mut out = Vec::new();
            for e in c.sftp.read_dir(dir.clone()).await? {
                let a = e.metadata();
                let name = e.file_name().to_string();
                let mut is_dir = is_dir_mode(a.permissions);
                if is_link_mode(a.permissions) {
                    // リンク先がディレクトリなら、ディレクトリとして扱う (失敗は無視)
                    if let Ok(t) = c.sftp.metadata(join(&dir, &name)).await {
                        is_dir = is_dir_mode(t.permissions);
                    }
                }
                out.push(RemoteEntry {
                    name,
                    is_dir,
                    size: a.size.unwrap_or(0),
                    mtime: a.mtime.unwrap_or(0) as u64,
                    mode: a.permissions.unwrap_or(0),
                });
            }
            out.sort_by_cached_key(|e| (!e.is_dir, e.name.to_lowercase(), e.name.clone()));
            Ok(out)
        }
    })
    .await
}

// ---- 読み込み ----

/// ファイルを読む (文字コードは UTF-8、だめなら CP932)。
/// 20 MB を超えれば `TooLarge`、どちらでも読めなければ `Decode`。
pub async fn read(mgr: &RemoteManager, loc: &RemoteLocation) -> Result<Document, RemoteError> {
    read_with(mgr, loc, AUTO_ENCODINGS).await
}

/// [`read`] で、試す文字コードを指定する。
pub async fn read_with(
    mgr: &RemoteManager,
    loc: &RemoteLocation,
    encodings: &[TextEncoding],
) -> Result<Document, RemoteError> {
    let data = read_bytes(mgr, loc).await?;
    mgr.ctx
        .log(&format!("読み込み: {} {} バイト", loc.host, data.len()));
    decode_bytes(&data, &loc.to_string(), encodings).map_err(RemoteError::Decode)
}

async fn read_bytes(mgr: &RemoteManager, loc: &RemoteLocation) -> Result<Vec<u8>, RemoteError> {
    mgr.call(loc, "read", |c| {
        let path = loc.path.clone();
        async move {
            let st = c.sftp.metadata(path.clone()).await?;
            if is_dir_mode(st.permissions) {
                return Err(RemoteError::Other(format!("ディレクトリは開けません: {path}")).into());
            }
            let size = st.size.unwrap_or(0);
            if size > MAX_READ_BYTES {
                return Err(RemoteError::TooLarge {
                    size,
                    limit: MAX_READ_BYTES,
                }
                .into());
            }
            let mut f = c.sftp.open(path.clone()).await?;
            let mut data = Vec::with_capacity(size as usize);
            // 上限を 1 バイト超えたところで読むのをやめる (stat の大きさが嘘でも守る)
            (&mut f)
                .take(MAX_READ_BYTES + 1)
                .read_to_end(&mut data)
                .await
                .map_err(|e| io_err(e, &path))?;
            let _ = f.close().await;
            if data.len() as u64 > MAX_READ_BYTES {
                return Err(RemoteError::TooLarge {
                    size: data.len() as u64,
                    limit: MAX_READ_BYTES,
                }
                .into());
            }
            Ok(data)
        }
    })
    .await
}

/// [`read`] と同じく読み、`(Document, DiskStamp または None)` を返す。
/// stamp は読む前に取る (読んだ後に取ると、その間の外部の変更を見逃す)。stamp の stat の失敗は
/// 読み込みを失敗させず、stamp を None にする (無ければ `read` が `NotFound` を返す)。
pub async fn read_with_stamp(
    mgr: &RemoteManager,
    loc: &RemoteLocation,
) -> Result<(Document, Option<DiskStamp>), RemoteError> {
    let stamp = disk_stamp(mgr, loc).await.unwrap_or(None);
    Ok((read(mgr, loc).await?, stamp))
}

// ---- 保存 ----

/// 文書を符号化して [`write`] する。CP932 なら、表せない文字は `＿` にして書き、BOM は付けない。
pub async fn write_document(
    mgr: &RemoteManager,
    loc: &RemoteLocation,
    text: &str,
    newline: Newline,
    bom: bool,
    encoding: TextEncoding,
) -> Result<RemoteLocation, RemoteError> {
    write(mgr, loc, &encode_document(text, newline, bom, encoding)).await
}

/// [`write_document`] と同じく保存し、`(実際に書いた場所, 保存の後の DiskStamp)` を返す。
/// 保存の後の stat に失敗しても保存は成功として扱い、stamp は None にする。
pub async fn write_document_with_stamp(
    mgr: &RemoteManager,
    loc: &RemoteLocation,
    text: &str,
    newline: Newline,
    bom: bool,
    encoding: TextEncoding,
) -> Result<(RemoteLocation, Option<DiskStamp>), RemoteError> {
    let fin = write_document(mgr, loc, text, newline, bom, encoding).await?;
    let stamp = disk_stamp(mgr, &fin).await.unwrap_or(None);
    Ok((fin, stamp))
}

/// `data` を原子的に保存する。戻り値は実際に書いた場所 (シンボリックリンクの先)。
///
/// 同じディレクトリの一時ファイル (`.tmp-<8 桁の 16 進>.part`、mode 0600) に書いて rename する。
/// 既存のファイルの mode は保つ (新しいファイルは 0644)。posix-rename が使えなければ、
/// 退避 (`.bak-<8 桁>`) を経由する。
pub async fn write(
    mgr: &RemoteManager,
    loc: &RemoteLocation,
    data: &[u8],
) -> Result<RemoteLocation, RemoteError> {
    let real = mgr
        .call(loc, "write", |c| {
            let path = loc.path.clone();
            let host = loc.host.to_lowercase();
            let ctx = &*mgr.ctx;
            async move { atomic_write(ctx, &c, &host, &path, data).await }
        })
        .await?;
    mgr.ctx
        .log(&format!("保存: {} {} バイト", loc.host, data.len()));
    Ok(RemoteLocation {
        path: real,
        ..loc.clone()
    })
}

/// 既存のファイルが読み取り専用なら `PermissionDenied` にする (一時ファイル経由の置き換えは
/// ディレクトリの書き込み権限だけで通ってしまうため、ここで明示的に確かめる)。
/// 一時ファイルの所有者が接続したユーザー。補助グループは分からないので、疑わしきは許す。
fn check_writable(
    target: &FileAttributes,
    mine: &FileAttributes,
    path: &str,
) -> Result<(), CallError> {
    let (Some(uid), Some(mode)) = (mine.uid, target.permissions) else {
        return Ok(());
    };
    let Some(target_uid) = target.uid else {
        return Ok(());
    };
    if uid == 0 {
        return Ok(());
    }
    let ok = if target_uid == uid {
        mode & 0o200 != 0
    } else {
        // グループ (補助グループ含む) か他人に書き込みを許している
        mode & 0o020 != 0 || mode & 0o002 != 0
    };
    if ok {
        Ok(())
    } else {
        Err(RemoteError::PermissionDenied(path.to_owned()).into())
    }
}

async fn atomic_write(
    ctx: &Ctx,
    conn: &Conn,
    host: &str,
    path: &str,
    data: &[u8],
) -> Result<String, CallError> {
    let sftp = &*conn.sftp;
    let mut path = path.to_owned();
    match sftp.symlink_metadata(path.clone()).await {
        Ok(l) if is_link_mode(l.permissions) => path = realpath_of(sftp, &path).await?,
        Ok(_) => {}
        Err(e) if is_status(&e, StatusCode::NoSuchFile) => {}
        Err(e) => return Err(e.into()),
    }
    let (mut exists, mut mode, mut target_st) = (true, DEFAULT_MODE, None);
    match sftp.metadata(path.clone()).await {
        Ok(st) => {
            if is_dir_mode(st.permissions) {
                return Err(
                    RemoteError::Other(format!("ディレクトリには保存できません: {path}")).into(),
                );
            }
            if let Some(m) = st.permissions {
                mode = m & 0o7777;
            }
            target_st = Some(st);
        }
        Err(e) if is_status(&e, StatusCode::NoSuchFile) => exists = false,
        Err(e) => return Err(e.into()),
    }
    let dir = dirname(&path).to_owned();
    let tmp = join(&dir, &format!(".tmp-{}.part", rand_hex(4)));
    let r = replace_via_tmp(
        ctx, conn, host, &path, &dir, &tmp, data, exists, mode, target_st,
    )
    .await;
    if r.is_err() {
        // rename 済みか、接続が切れている場合は失敗するが、かまわない
        let _ = sftp.remove_file(tmp).await;
    }
    r.map(|()| path)
}

#[allow(clippy::too_many_arguments)]
async fn replace_via_tmp(
    ctx: &Ctx,
    conn: &Conn,
    host: &str,
    path: &str,
    dir: &str,
    tmp: &str,
    data: &[u8],
    exists: bool,
    mode: u32,
    target_st: Option<FileAttributes>,
) -> Result<(), CallError> {
    use std::sync::atomic::Ordering;
    let sftp = &*conn.sftp;
    {
        let mut f = sftp
            .open_with_flags_and_attributes(
                tmp.to_owned(),
                russh_sftp::protocol::OpenFlags::CREATE
                    | russh_sftp::protocol::OpenFlags::TRUNCATE
                    | russh_sftp::protocol::OpenFlags::WRITE,
                perm_attrs(0o600),
            )
            .await?;
        // 内容を書く前に、他のユーザーから読めないようにする
        f.set_metadata(perm_attrs(0o600)).await?;
        if exists && let Some(t) = &target_st {
            let mine = sftp.metadata(tmp.to_owned()).await?;
            check_writable(t, &mine, path)?;
        }
        f.write_all(data).await.map_err(|e| io_err(e, path))?;
        f.close().await.map_err(|e| io_err(e, path))?;
    }
    sftp.set_metadata(tmp.to_owned(), perm_attrs(mode)).await?;
    if conn.posix_rename.load(Ordering::SeqCst) {
        match sftp.posix_rename(tmp.to_owned(), path.to_owned()).await {
            Ok(true) => return Ok(()),
            // 「サポートしていない」(SSH_FX_OP_UNSUPPORTED、または拡張が無い) のときだけ使えないとする。
            // それ以外の失敗 (SSH_FX_FAILURE など) は、この保存の失敗とする。
            Ok(false) => {}
            Err(e) if is_status(&e, StatusCode::OpUnsupported) => {}
            Err(e) => return Err(e.into()),
        }
        conn.posix_rename.store(false, Ordering::SeqCst);
        ctx.log(&format!("posix-rename が使えない: {host}"));
    }
    if !exists {
        // 置き換える相手が無いので、退避せずにそのまま rename する
        sftp.rename(tmp.to_owned(), path.to_owned()).await?;
        return Ok(());
    }
    let bak = join(dir, &format!(".bak-{}", rand_hex(4)));
    sftp.rename(path.to_owned(), bak.clone()).await?;
    if let Err(e) = sftp.rename(tmp.to_owned(), path.to_owned()).await {
        if sftp.rename(bak.clone(), path.to_owned()).await.is_err() {
            ctx.log(&format!("退避したファイルを戻せなかった: {bak}"));
        }
        return Err(e.into());
    }
    if sftp.remove_file(bak.clone()).await.is_err() {
        ctx.log(&format!("退避したファイルを消せなかった: {bak}"));
    }
    Ok(())
}
