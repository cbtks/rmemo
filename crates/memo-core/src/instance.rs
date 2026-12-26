//! 二重起動の防止 (ローカルソケットまたは名前付きパイプ + JSON)。
//!
//! 元の Python 版 `memo/tkui/instance.py` (windows ブランチ) の移植。2 つ目の起動から、動いている
//! rmemo へファイルを渡す。通信路は `interprocess` のローカルソケット (Linux は
//! `$XDG_RUNTIME_DIR` 下のソケット、Windows は名前付きパイプ)。
//!
//! - 宛先: ユーザー名とデータ置き場の短いハッシュを含む。別のユーザー、別の `RMEMO_DIR` の
//!   rmemo と混ざらない。
//! - 認証: データ置き場の `instance.key` (ランダムな 32 バイト、unix は 0600) を鍵にした
//!   HMAC-SHA256 の challenge-response (双方向)。鍵は決してログに出さない。Python 版
//!   (`multiprocessing.connection`) とは通信できない (必要も無い)。
//! - 受信は JSON のバイト列 (4 バイト長 + 本文) で、大きさと形を厳しく検査する。
//! - listener のスレッドは UI に触らない。受けた要求はチャネルに積み、UI が `Server::try_recv` で取る。

use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use interprocess::local_socket::traits::{Listener as _, Stream as _};
use interprocess::local_socket::{GenericFilePath, ListenerOptions, Stream, ToFsName};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::location::{OpenTarget, PREFIX, local_to_text};
use crate::osdep::{self, Env, Os};
use crate::preview::abspath;

pub const KEY_NAME: &str = "instance.key";
pub const KEY_BYTES: usize = 32;
pub const MAX_MESSAGE_BYTES: usize = 64 * 1024;
pub const MAX_FILES: usize = 256;
pub const MAX_PATH_CHARS: usize = 32768;
/// 既存のインスタンスの応答を待つ上限。
pub const CLIENT_TIMEOUT: Duration = Duration::from_secs(3);
/// AF_UNIX の sun_path の上限 (Linux 108、macOS 104) より少し小さく。
pub const UNIX_PATH_LIMIT: usize = 100;
/// `negotiate` の既定の試行回数。
pub const NEGOTIATE_ATTEMPTS: usize = 5;
/// `Server::close` が、待ち受けのスレッドの終わりを待つ上限。
const CLOSE_TIMEOUT: Duration = Duration::from_secs(1);
/// 同時に処理する接続の上限 (超えた接続は切る)。
const MAX_ACTIVE_HANDLERS: usize = 8;

const CHALLENGE_LEN: usize = 32;
const TAG_CLIENT: &[u8] = b"rmemo-instance-client";
const TAG_SERVER: &[u8] = b"rmemo-instance-server";

/// 宛先やデータ置き場を決める環境。テストで差し替えられるようにまとめてある。
#[derive(Debug, Clone)]
pub struct Config {
    pub os: Os,
    pub env: Env,
    /// 宛先に入れるユーザー名 (そのままでよい。使うときに整える)。
    pub user: String,
    /// unix で `$XDG_RUNTIME_DIR` が使えないときの、自分専用ディレクトリを作る場所。
    pub temp_dir: PathBuf,
    /// unix のユーザー ID。None なら一時ディレクトリにファイルを作って調べる。
    pub uid: Option<u32>,
    /// `RMEMO_SINGLE_INSTANCE` の値。
    pub single_instance: Option<String>,
}

impl Config {
    /// 実行中のプロセスの環境。
    pub fn from_process() -> Config {
        let user = ["LOGNAME", "USER", "LNAME", "USERNAME"]
            .iter()
            .find_map(|k| std::env::var(k).ok().filter(|v| !v.is_empty()))
            .unwrap_or_else(|| "user".to_owned());
        Config {
            os: Os::current(),
            env: Env::from_process(),
            user,
            temp_dir: std::env::temp_dir(),
            uid: None,
            single_instance: std::env::var("RMEMO_SINGLE_INSTANCE").ok(),
        }
    }

    /// `RMEMO_SINGLE_INSTANCE` で無効にされていないか。
    pub fn enabled(&self) -> bool {
        enabled(self.single_instance.as_deref())
    }

    fn data_dir(&self) -> PathBuf {
        osdep::data_dir(self.os, &self.env)
    }
}

/// `RMEMO_SINGLE_INSTANCE` の値から有効かどうか。未設定と空は有効。
pub fn enabled(value: Option<&str>) -> bool {
    let v = value.unwrap_or("").trim().to_lowercase();
    !matches!(v.as_str(), "0" | "false" | "off" | "no")
}

// ---- 宛先 ----

fn user_name(config: &Config) -> String {
    let s: String = config
        .user
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-') {
                c
            } else {
                '_'
            }
        })
        .take(32)
        .collect();
    if s.is_empty() { "user".to_owned() } else { s }
}

fn dir_hash(config: &Config) -> String {
    let data = config.data_dir();
    let resolved = fs::canonicalize(&data).unwrap_or(data);
    let mut s = resolved.to_string_lossy().into_owned();
    if config.os == Os::Windows {
        if let Some(r) = s.strip_prefix(r"\\?\") {
            s = r.to_owned();
        }
        // os.path.normcase 相当 (大文字小文字と区切りを揃える)
        s = s.replace('/', "\\").to_lowercase();
    }
    let digest = Sha256::digest(s.as_bytes());
    digest.iter().take(4).map(|b| format!("{b:02x}")).collect()
}

/// 一時ディレクトリの下の、自分専用のディレクトリ (0700) を返す。安全でなければ PermissionDenied。
#[cfg(unix)]
fn private_dir(config: &Config) -> io::Result<PathBuf> {
    use std::os::unix::fs::{DirBuilderExt, MetadataExt};
    let uid = match config.uid {
        Some(u) => u,
        None => {
            // 自分が作ったファイルの所有者が自分のユーザー ID
            let f = tempfile::Builder::new()
                .prefix(".rmemo-uid")
                .tempfile_in(&config.temp_dir)?;
            f.as_file().metadata()?.uid()
        }
    };
    let d = config.temp_dir.join(format!("rmemo-{uid}"));
    match fs::DirBuilder::new().mode(0o700).create(&d) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
        Err(e) => return Err(e),
    }
    let m = fs::symlink_metadata(&d)?;
    if !m.file_type().is_dir() || m.uid() != uid || m.mode() & 0o077 != 0 {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!(
                "安全でないディレクトリ (実体のディレクトリでない・所有者違い・権限が広い): {}",
                d.display()
            ),
        ));
    }
    Ok(d)
}

#[cfg(not(unix))]
fn private_dir(_config: &Config) -> io::Result<PathBuf> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "自分専用のディレクトリは unix だけ",
    ))
}

/// 待ち受けの宛先 (unix はソケットのパス、Windows は `\\.\pipe\rmemo-{user}-{hash8}`)。
pub fn address(config: &Config) -> io::Result<PathBuf> {
    let user = user_name(config);
    let h = dir_hash(config);
    if config.os == Os::Windows {
        return Ok(PathBuf::from(format!(r"\\.\pipe\rmemo-{user}-{h}")));
    }
    if let Some(base) = osdep::runtime_dir(config.os, &config.env) {
        let path = base.join(format!("rmemo-{user}-{h}.sock"));
        if path.as_os_str().len() <= UNIX_PATH_LIMIT {
            return Ok(path);
        }
    }
    // XDG_RUNTIME_DIR が無い・長すぎるときは、共有の /tmp に予測できる名前を置かず、
    // 自分専用 (0700) のディレクトリの中にソケットを置く
    let path = private_dir(config)?.join(format!("rmemo-{h}.sock"));
    if path.as_os_str().len() > UNIX_PATH_LIMIT {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("ソケットのパスが長すぎる: {}", path.display()),
        ));
    }
    Ok(path)
}

// ---- 鍵 ----

pub fn key_path(config: &Config) -> PathBuf {
    config.data_dir().join(KEY_NAME)
}

fn read_key(path: &Path) -> Option<Vec<u8>> {
    let data = fs::read(path).ok()?;
    (data.len() == KEY_BYTES).then_some(data)
}

fn random_bytes<const N: usize>() -> io::Result<[u8; N]> {
    let mut b = [0u8; N];
    getrandom::fill(&mut b).map_err(|e| io::Error::other(e.to_string()))?;
    Ok(b)
}

static KEY_TMP_SEQ: AtomicUsize = AtomicUsize::new(0);

/// authkey を読む。無ければランダムに作る (unix は 0600)。同時に作った相手がいれば先に置かれた鍵を採る。
pub fn load_key(config: &Config) -> io::Result<Vec<u8>> {
    let path = key_path(config);
    if let Some(key) = read_key(&path) {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if let Ok(m) = fs::metadata(&path)
                && m.permissions().mode() & 0o077 != 0
            {
                let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o600));
            }
        }
        return Ok(key);
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let new = random_bytes::<KEY_BYTES>()?.to_vec();
    let tmp = path.with_file_name(format!(
        "{KEY_NAME}.{}.{}.tmp",
        std::process::id(),
        KEY_TMP_SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    let mut opts = fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let result = (|| {
        let mut f = opts.open(&tmp)?;
        f.write_all(&new)?;
        f.sync_all()?;
        drop(f);
        // 同時に作った相手がいたら、先に置かれたほうを採る (原子的)
        match fs::hard_link(&tmp, &path) {
            Ok(()) => Ok(new.clone()),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => match read_key(&path) {
                Some(other) => Ok(other),
                None => {
                    fs::rename(&tmp, &path)?; // 壊れた鍵 (長さが違う) は置き換える
                    Ok(new.clone())
                }
            },
            Err(_) => {
                fs::rename(&tmp, &path)?;
                Ok(new.clone())
            }
        }
    })();
    let _ = fs::remove_file(&tmp);
    result
}

// ---- メッセージ ----

/// 受け取った要求 (検査済み)。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    /// ファイルを開く (ローカルは絶対パス)。
    Open(Vec<OpenTarget>),
    /// ウィンドウを前面に出すだけ。
    Activate,
}

/// 送るメッセージを作る。ファイルが無ければ activate、あれば open。
/// ローカルは絶対パス、リモートと誤った表記は `/ssh:` で始まる文字列にする。
pub fn build_message(files: &[OpenTarget], cwd: Option<&Path>) -> Value {
    if files.is_empty() {
        return json!({"cmd": "activate"});
    }
    let files: Vec<String> = files
        .iter()
        .map(|f| match f {
            // `/./ssh:...` にしたものは、受け取る側の normpath が元に戻す
            OpenTarget::Local(p) => local_to_text(&abspath(p)),
            OpenTarget::Remote(r) => r.to_string(),
            OpenTarget::Invalid { text, .. } => text.clone(),
        })
        .collect();
    let cwd = cwd
        .map(Path::to_path_buf)
        .or_else(|| std::env::current_dir().ok())
        .unwrap_or_default();
    json!({"cmd": "open", "files": files, "cwd": cwd.to_string_lossy()})
}

/// 検査して `Request` にする。不正なら None (呼び出し側は無視する)。相対パスは `cwd` で絶対にする。
/// `/ssh:` で始まる要素はリモートの場所とみなす。表記の誤りは `OpenTarget::Invalid` にする。
pub fn validate_message(obj: &Value) -> Option<Request> {
    let obj = obj.as_object()?;
    match obj.get("cmd")?.as_str()? {
        "activate" => return Some(Request::Activate),
        "open" => {}
        _ => return None,
    }
    let files = match obj.get("files") {
        None => &Vec::new(),
        Some(v) => v.as_array()?,
    };
    if files.len() > MAX_FILES {
        return None;
    }
    let cwd = match obj.get("cwd") {
        None | Some(Value::Null) => None,
        Some(v) => {
            let s = v.as_str()?;
            if s.chars().count() > MAX_PATH_CHARS || s.contains('\0') {
                return None;
            }
            Some(s)
        }
    };
    let mut out = Vec::new();
    for f in files {
        let f = f.as_str()?;
        if f.is_empty() || f.chars().count() > MAX_PATH_CHARS || f.contains('\0') {
            return None;
        }
        let p = Path::new(f);
        if f.starts_with(PREFIX) {
            out.push(OpenTarget::from_arg(p));
            continue;
        }
        let full = if p.is_absolute() {
            p.to_path_buf()
        } else {
            let cwd = Path::new(cwd.filter(|c| !c.is_empty())?);
            if !cwd.is_absolute() {
                return None;
            }
            cwd.join(p)
        };
        out.push(OpenTarget::Local(crate::preview::normpath(&full)));
    }
    Some(Request::Open(out))
}

// ---- 認証 ----

fn hmac_sha256(key: &[u8], parts: &[&[u8]]) -> [u8; 32] {
    let mut k = [0u8; 64];
    if key.len() > 64 {
        k[..32].copy_from_slice(&Sha256::digest(key));
    } else {
        k[..key.len()].copy_from_slice(key);
    }
    let mut inner = Sha256::new();
    inner.update(k.map(|b| b ^ 0x36));
    for p in parts {
        inner.update(p);
    }
    let inner = inner.finalize();
    let mut outer = Sha256::new();
    outer.update(k.map(|b| b ^ 0x5c));
    outer.update(inner);
    outer.finalize().into()
}

fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// 受ける側の認証。鍵を知らない相手なら false (その接続は切る)。
fn server_handshake<S: Read + Write>(s: &mut S, key: &[u8]) -> io::Result<bool> {
    let chal = random_bytes::<CHALLENGE_LEN>()?;
    s.write_all(&chal)?;
    let mut resp = [0u8; 32];
    s.read_exact(&mut resp)?;
    let ok = ct_eq(&resp, &hmac_sha256(key, &[TAG_CLIENT, &chal]));
    s.write_all(if ok { b"OK" } else { b"NO" })?;
    if !ok {
        return Ok(false);
    }
    let mut chal2 = [0u8; CHALLENGE_LEN];
    s.read_exact(&mut chal2)?;
    s.write_all(&hmac_sha256(key, &[TAG_SERVER, &chal2]))?;
    Ok(true)
}

/// 送る側の認証 (相手が本物の rmemo かも確かめる)。
fn client_handshake<S: Read + Write>(s: &mut S, key: &[u8]) -> io::Result<bool> {
    let mut chal = [0u8; CHALLENGE_LEN];
    s.read_exact(&mut chal)?;
    s.write_all(&hmac_sha256(key, &[TAG_CLIENT, &chal]))?;
    let mut verdict = [0u8; 2];
    s.read_exact(&mut verdict)?;
    if &verdict != b"OK" {
        return Ok(false);
    }
    let chal2 = random_bytes::<CHALLENGE_LEN>()?;
    s.write_all(&chal2)?;
    let mut resp = [0u8; 32];
    s.read_exact(&mut resp)?;
    Ok(ct_eq(&resp, &hmac_sha256(key, &[TAG_SERVER, &chal2])))
}

// ---- クライアント ----

fn connect(addr: &Path) -> io::Result<Stream> {
    let name = addr.as_os_str().to_fs_name::<GenericFilePath>()?;
    Stream::connect(name)
}

fn send_once(addr: &Path, key: &[u8], payload: &[u8]) -> io::Result<bool> {
    let mut s = connect(addr)?;
    // Windows の名前付きパイプはタイムアウトを設定できない (呼び出し側のスレッドで待ち切る)
    let _ = s.set_recv_timeout(Some(CLIENT_TIMEOUT));
    let _ = s.set_send_timeout(Some(CLIENT_TIMEOUT));
    if !client_handshake(&mut s, key)? {
        return Ok(false);
    }
    let len = u32::try_from(payload.len()).map_err(|_| io::Error::other("大きすぎる"))?;
    s.write_all(&len.to_be_bytes())?;
    s.write_all(payload)?;
    let mut reply = [0u8; 2];
    s.read_exact(&mut reply)?;
    Ok(&reply == b"ok")
}

/// 動いている rmemo へ送り、"ok" の返事を受けたら true。相手がいない・失敗・時間切れなら false。
pub fn send(config: &Config, message: &Value) -> bool {
    send_with_timeout(config, message, CLIENT_TIMEOUT)
}

pub fn send_with_timeout(config: &Config, message: &Value, timeout: Duration) -> bool {
    let (addr, key) = match (address(config), load_key(config)) {
        (Ok(a), Ok(k)) => (a, k),
        _ => return false,
    };
    let payload = message.to_string().into_bytes();
    let (tx, rx) = mpsc::channel();
    // 相手が固まっていても (認証の途中でも) 待ち続けない
    let spawned = thread::Builder::new()
        .name("rmemo-instance-send".into())
        .spawn(move || {
            let _ = tx.send(send_once(&addr, &key, &payload).unwrap_or(false));
        });
    spawned.is_ok() && rx.recv_timeout(timeout).unwrap_or(false)
}

// ---- サーバ ----

/// 待ち受けを始められない理由。
#[derive(Debug)]
pub enum StartError {
    /// すでに別のインスタンスが待ち受けている。
    AddressInUse,
    Io(io::Error),
}

impl std::fmt::Display for StartError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            StartError::AddressInUse => write!(f, "すでに別のインスタンスが待ち受けている"),
            StartError::Io(e) => write!(f, "待ち受けを始められない: {e}"),
        }
    }
}

impl std::error::Error for StartError {}

/// ファイルはあるが誰も listen していないソケット (ECONNREFUSED) を消す。
///
/// 相手が bind と listen の間にいる可能性があるので、数回確かめてから消す。生きた相手 (接続できる)
/// のときと、ソケットでないファイルは消さない。
#[cfg(unix)]
fn remove_stale_socket(path: &Path) {
    use std::os::unix::fs::FileTypeExt;
    use std::os::unix::net::UnixStream;
    for _ in 0..3 {
        match fs::symlink_metadata(path) {
            Ok(m) if m.file_type().is_socket() => {}
            _ => return,
        }
        match UnixStream::connect(path) {
            Ok(_) => return, // 生きている
            Err(e) if e.kind() == io::ErrorKind::ConnectionRefused => {
                thread::sleep(Duration::from_millis(50));
            }
            Err(_) => return,
        }
    }
    let _ = fs::remove_file(path);
}

/// 待ち受けているインスタンス。`close` か drop で止まる。
pub struct Server {
    addr: PathBuf,
    rx: Receiver<Request>,
    closed: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Server {
    /// 待ち受けを始める。すでに使われていれば `AddressInUse`。
    pub fn start(config: &Config) -> Result<Server, StartError> {
        let addr = address(config).map_err(StartError::Io)?;
        let key = load_key(config).map_err(StartError::Io)?;
        #[cfg(unix)]
        remove_stale_socket(&addr);
        let name = addr
            .as_os_str()
            .to_fs_name::<GenericFilePath>()
            .map_err(StartError::Io)?;
        let listener = ListenerOptions::new()
            .name(name)
            .reclaim_name(true)
            .create_sync()
            .map_err(|e| {
                // unix: EADDRINUSE。Windows のパイプ: 最初のインスタンスの作成に失敗 (アクセス拒否など)
                let busy = matches!(
                    e.kind(),
                    io::ErrorKind::AddrInUse | io::ErrorKind::AlreadyExists
                ) || (cfg!(windows) && e.kind() == io::ErrorKind::PermissionDenied)
                    || (cfg!(windows) && matches!(e.raw_os_error(), Some(5 | 231)));
                if busy {
                    StartError::AddressInUse
                } else {
                    StartError::Io(e)
                }
            })?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&addr, fs::Permissions::from_mode(0o600));
        }
        let (tx, rx) = mpsc::channel();
        let closed = Arc::new(AtomicBool::new(false));
        let thread = {
            let closed = Arc::clone(&closed);
            let tx = Arc::new(Mutex::new(tx));
            thread::Builder::new()
                .name("rmemo-instance".into())
                .spawn(move || serve(listener, key, tx, closed))
                .map_err(StartError::Io)?
        };
        Ok(Server {
            addr,
            rx,
            closed,
            thread: Some(thread),
        })
    }

    /// 待ち受けている宛先。
    pub fn address(&self) -> &Path {
        &self.addr
    }

    /// 受けた要求を 1 件取る (無ければ None)。UI のタイマーから呼ぶ。
    pub fn try_recv(&self) -> Option<Request> {
        self.rx.try_recv().ok()
    }

    /// 受けた要求をすべて取る。
    pub fn drain(&self) -> Vec<Request> {
        self.rx.try_iter().collect()
    }

    /// 待ち受けを止める。accept 中のスレッドを起こして終わらせ、以後は誰も接続できない。
    /// 閉じた後に届いた要求は処理しない。
    /// スレッドを起こせないときは、`CLOSE_TIMEOUT` で諦めて戻る (待ち受けは残ることがあるが、次に
    /// 受けた接続は処理せずに切って終わる)。ダミーの接続を作る時間は、この上限に含まない。
    pub fn close(&mut self) {
        if self.closed.swap(true, Ordering::SeqCst) {
            return;
        }
        // accept で待っているスレッドを、ダミーの接続で起こす。接続は、スレッドが終わるまで切らない。
        // Windows では、accept に入る前に切れた接続は捨てられ、次の接続を待ち続ける (#35)
        let wake = connect(&self.addr);
        if let Some(t) = self.thread.take() {
            // unix でソケットのファイルが消えると、繋げないか、同じ場所で待ち受けた別のインスタンスに
            // 繋がり、起こせない。繋げないのは、スレッドが終わる途中のときもあるので、どちらも待つ
            let end = Instant::now() + CLOSE_TIMEOUT;
            while !t.is_finished() && Instant::now() < end {
                thread::sleep(Duration::from_millis(1));
            }
            if t.is_finished() {
                let _ = t.join();
            }
        }
        drop(wake);
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.close();
    }
}

fn serve(
    listener: interprocess::local_socket::Listener,
    key: Vec<u8>,
    tx: Arc<Mutex<Sender<Request>>>,
    closed: Arc<AtomicBool>,
) {
    let active = Arc::new(AtomicUsize::new(0));
    let key: Arc<[u8]> = key.into();
    while !closed.load(Ordering::SeqCst) {
        let conn = match listener.accept() {
            Ok(c) => c,
            Err(_) => {
                if closed.load(Ordering::SeqCst) {
                    break;
                }
                thread::sleep(Duration::from_millis(50));
                continue;
            }
        };
        if closed.load(Ordering::SeqCst) {
            break;
        }
        if active.fetch_add(1, Ordering::SeqCst) >= MAX_ACTIVE_HANDLERS {
            active.fetch_sub(1, Ordering::SeqCst);
            continue; // 切る
        }
        let (key, tx, closed, active2) = (
            Arc::clone(&key),
            Arc::clone(&tx),
            Arc::clone(&closed),
            Arc::clone(&active),
        );
        let spawned = thread::Builder::new()
            .name("rmemo-instance-conn".into())
            .spawn(move || {
                let _ = handle(conn, &key, &tx, &closed);
                active2.fetch_sub(1, Ordering::SeqCst);
            });
        if spawned.is_err() {
            active.fetch_sub(1, Ordering::SeqCst);
        }
    }
}

/// 1 つの接続を処理する。不正なものは黙って切る (エラーを返す)。
fn handle(
    mut conn: Stream,
    key: &[u8],
    tx: &Mutex<Sender<Request>>,
    closed: &AtomicBool,
) -> io::Result<()> {
    // Windows の名前付きパイプはタイムアウトを設定できない
    let _ = conn.set_recv_timeout(Some(CLIENT_TIMEOUT));
    let _ = conn.set_send_timeout(Some(CLIENT_TIMEOUT));
    if !server_handshake(&mut conn, key)? {
        return Ok(());
    }
    let mut len = [0u8; 4];
    conn.read_exact(&mut len)?;
    let len = u32::from_be_bytes(len) as usize;
    if len > MAX_MESSAGE_BYTES {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "大きすぎる"));
    }
    let mut buf = vec![0u8; len];
    conn.read_exact(&mut buf)?;
    let req = serde_json::from_slice::<Value>(&buf)
        .ok()
        .and_then(|v| validate_message(&v))
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "不正なメッセージ"))?;
    if closed.load(Ordering::SeqCst) {
        return Ok(()); // 閉じた後は何も処理しない
    }
    tx.lock()
        .map_err(|_| io::Error::other("poisoned"))?
        .send(req)
        .map_err(io::Error::other)?;
    conn.write_all(b"ok")?;
    Ok(())
}

// ---- 起動時の取り決め ----

/// `negotiate` の結果。
pub enum Negotiation {
    /// 動いている rmemo へ渡して終わり (自分は終了してよい)。
    Sent,
    /// 自分が本体になった。
    Server(Server),
    /// 単一インスタンスにしない (待ち受けを作れない、または既存に繋がらない)。
    None,
}

/// まず既存のインスタンスへ送り、いなければ自分が待ち受ける。同時起動の競合のときは繰り返す。
pub fn negotiate(config: &Config, message: &Value, attempts: usize) -> Negotiation {
    for i in 0..attempts {
        if send(config, message) {
            return Negotiation::Sent;
        }
        match Server::start(config) {
            Ok(s) => return Negotiation::Server(s),
            Err(StartError::AddressInUse) => {
                // 同時起動の競合。もう一度つなぐ
                thread::sleep(Duration::from_millis(100 * (i as u64 + 1)));
            }
            Err(StartError::Io(_)) => return Negotiation::None,
        }
    }
    Negotiation::None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 短い一時ディレクトリ (AF_UNIX のパス長の上限に収まる) の下に、データ置き場と runtime を作る。
    /// 実際の rmemo (~/.xmemo、$XDG_RUNTIME_DIR) には触らない。
    struct Fixture {
        dir: tempfile::TempDir,
    }

    impl Fixture {
        fn new() -> Fixture {
            let dir = tempfile::Builder::new().prefix("mi").tempdir().unwrap();
            fs::create_dir(dir.path().join("rt")).unwrap();
            fs::create_dir(dir.path().join("data")).unwrap();
            Fixture { dir }
        }

        fn config(&self) -> Config {
            config_for(self.dir.path())
        }

        fn data(&self) -> PathBuf {
            self.dir.path().join("data")
        }
    }

    fn config_for(base: &Path) -> Config {
        let env = Env::new(base.join("home"))
            .with("RMEMO_DIR", base.join("data").to_str().unwrap())
            .with("XDG_RUNTIME_DIR", base.join("rt").to_str().unwrap());
        Config {
            os: Os::current(),
            env,
            user: "tester".into(),
            temp_dir: base.join("tmp"),
            uid: None,
            single_instance: None,
        }
    }

    fn abs(p: &str) -> PathBuf {
        abspath(Path::new(p))
    }

    fn wait_for(mut pred: impl FnMut() -> bool, secs: u64) -> bool {
        let end = Instant::now() + Duration::from_secs(secs);
        while Instant::now() < end {
            if pred() {
                return true;
            }
            thread::sleep(Duration::from_millis(20));
        }
        pred()
    }

    fn recv(s: &Server) -> Option<Request> {
        let mut got = None;
        wait_for(
            || {
                got = s.try_recv();
                got.is_some()
            },
            5,
        );
        got
    }

    fn start(c: &Config) -> Server {
        match negotiate(c, &json!({"cmd": "activate"}), NEGOTIATE_ATTEMPTS) {
            Negotiation::Server(s) => s,
            _ => panic!("サーバになれなかった"),
        }
    }

    // ---- 宛先 ----
    fn windows_config(data: &str, user: &str) -> Config {
        Config {
            os: Os::Windows,
            env: Env::new("/h").with("RMEMO_DIR", data),
            user: user.into(),
            temp_dir: PathBuf::from("/t"),
            uid: None,
            single_instance: None,
        }
    }

    #[test]
    fn address_windows_pipe_name() {
        let a = address(&windows_config("C:/x", "Taro Y")).unwrap();
        let s = a.to_str().unwrap();
        assert!(s.starts_with(r"\\.\pipe\rmemo-Taro_Y-"), "{s}");
        assert!(!s.contains(' '));
        let hash = s.rsplit('-').next().unwrap();
        assert_eq!(hash.len(), 8);
    }

    #[test]
    fn address_windows_hash_ignores_case_and_slash() {
        let a = address(&windows_config("C:/Users/X/rmemo", "u")).unwrap();
        let b = address(&windows_config(r"c:\users\x\RMEMO", "u")).unwrap();
        assert_eq!(a, b);
    }

    #[test]
    fn address_differs_by_data_dir() {
        let a1 = address(&windows_config("C:/a", "u")).unwrap();
        let a2 = address(&windows_config("C:/b", "u")).unwrap();
        let a3 = address(&windows_config("C:/a", "u")).unwrap();
        assert_ne!(a1, a2);
        assert_eq!(a1, a3);
    }

    // パッケージ (MSIX) 版と自分でビルドした版は、別のアプリとして同時に動く
    #[test]
    fn address_differs_by_package() {
        let mut c = windows_config("", "u");
        c.env = c.env.with("APPDATA", "C:/r").with("LOCALAPPDATA", "C:/l");
        let plain = address(&c).unwrap();
        c.env = c.env.with_package_family("cbtks.xmemo_0123456789abc");
        assert_ne!(address(&c).unwrap(), plain);
    }

    #[test]
    fn user_name_sanitized() {
        let a = address(&windows_config("C:/x", "日本 語/..\\x")).unwrap();
        let name = a.to_str().unwrap().strip_prefix(r"\\.\pipe\").unwrap();
        assert!(!name.contains(['/', '\\', ' ']));
        assert!(name.starts_with("rmemo-"));
    }

    #[cfg(unix)]
    mod unix_addr {
        use super::*;
        use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};

        fn base() -> (Fixture, Config) {
            let f = Fixture::new();
            fs::create_dir(f.dir.path().join("tmp")).unwrap();
            let c = f.config();
            (f, c)
        }

        fn no_runtime(c: &Config) -> Config {
            Config {
                env: Env::new(c.env.home.clone()).with("RMEMO_DIR", c.data_dir().to_str().unwrap()),
                ..c.clone()
            }
        }

        #[test]
        fn uses_runtime_dir() {
            let (f, c) = base();
            let a = address(&c).unwrap();
            assert!(a.starts_with(f.dir.path().join("rt")));
            assert!(a.to_str().unwrap().ends_with(".sock"));
            assert!(
                a.file_name()
                    .unwrap()
                    .to_str()
                    .unwrap()
                    .starts_with("rmemo-tester-")
            );
        }

        #[test]
        fn stays_under_limit_with_long_runtime_dir() {
            let (_f, c) = base();
            let long = format!("/{}", "d".repeat(200));
            let c = Config {
                env: c.env.clone().with("XDG_RUNTIME_DIR", long),
                ..c
            };
            let a = address(&c).unwrap();
            assert!(a.as_os_str().len() <= UNIX_PATH_LIMIT);
            assert!(a.starts_with(&c.temp_dir));
        }

        #[test]
        fn fallback_private_dir_created_0700() {
            let (_f, c) = base();
            let c = no_runtime(&c);
            let a = address(&c).unwrap();
            let d = a.parent().unwrap();
            assert!(d.starts_with(&c.temp_dir));
            assert!(
                d.file_name()
                    .unwrap()
                    .to_str()
                    .unwrap()
                    .starts_with("rmemo-")
            );
            assert_eq!(fs::metadata(d).unwrap().permissions().mode() & 0o777, 0o700);
            assert_eq!(address(&c).unwrap(), a); // 2 回目 (既存) も通る
        }

        #[test]
        fn fallback_refuses_loose_mode() {
            for mode in [0o755, 0o770, 0o707] {
                let (_f, c) = base();
                let c = no_runtime(&c);
                let d = address(&c).unwrap().parent().unwrap().to_path_buf();
                fs::set_permissions(&d, fs::Permissions::from_mode(mode)).unwrap();
                assert!(address(&c).is_err(), "{mode:o}");
            }
        }

        #[test]
        fn fallback_refuses_symlink() {
            let (f, c) = base();
            let c = no_runtime(&c);
            let d = address(&c).unwrap().parent().unwrap().to_path_buf();
            fs::remove_dir_all(&d).unwrap();
            let target = f.dir.path().join("elsewhere");
            fs::create_dir(&target).unwrap();
            fs::set_permissions(&target, fs::Permissions::from_mode(0o700)).unwrap();
            symlink(&target, &d).unwrap();
            assert!(address(&c).is_err());
        }

        #[test]
        fn fallback_refuses_other_owner() {
            let (_f, c) = base();
            let c = no_runtime(&c);
            let d = address(&c).unwrap().parent().unwrap().to_path_buf();
            let real = fs::metadata(&d).unwrap().uid();
            // 実際の所有者とは別のユーザー ID として振る舞わせ、その名前のディレクトリを自分で作っておく
            let fake = real + 1;
            let fd = c.temp_dir.join(format!("rmemo-{fake}"));
            fs::create_dir(&fd).unwrap();
            fs::set_permissions(&fd, fs::Permissions::from_mode(0o700)).unwrap();
            let c2 = Config {
                uid: Some(fake),
                ..c
            };
            assert_eq!(
                address(&c2).unwrap_err().kind(),
                io::ErrorKind::PermissionDenied
            );
        }

        #[test]
        fn negotiate_without_safe_dir_runs_without_single_instance() {
            let (_f, c) = base();
            let c = no_runtime(&c);
            let d = address(&c).unwrap().parent().unwrap().to_path_buf();
            fs::remove_dir_all(&d).unwrap();
            symlink(&c.temp_dir, &d).unwrap();
            assert!(matches!(
                negotiate(&c, &json!({"cmd": "activate"}), NEGOTIATE_ATTEMPTS),
                Negotiation::None
            ));
        }

        #[test]
        fn stale_socket_is_removed_and_close_unlinks() {
            let f = Fixture::new();
            let c = f.config();
            let a = address(&c).unwrap();
            let s = std::os::unix::net::UnixListener::bind(&a).unwrap();
            drop(s); // listen していないファイルが残る (ECONNREFUSED)
            assert!(a.exists());
            let mut server = start(&c);
            assert!(send(&c, &json!({"cmd": "activate"})));
            server.close();
            assert!(!a.exists());
        }

        #[test]
        fn non_socket_file_is_not_removed() {
            let f = Fixture::new();
            let c = f.config();
            let a = address(&c).unwrap();
            fs::write(&a, "x").unwrap();
            assert!(Server::start(&c).is_err());
            assert_eq!(fs::read(&a).unwrap(), b"x");
        }

        #[test]
        fn socket_file_is_0600() {
            let f = Fixture::new();
            let c = f.config();
            let server = start(&c);
            let m = fs::metadata(server.address()).unwrap();
            assert_eq!(m.permissions().mode() & 0o777, 0o600);
        }
    }

    #[test]
    fn enabled_flag() {
        assert!(enabled(None));
        assert!(enabled(Some("")));
        assert!(enabled(Some("1")));
        for v in ["0", "false", "OFF", " no "] {
            assert!(!enabled(Some(v)), "{v}");
        }
        let f = Fixture::new();
        let mut c = f.config();
        assert!(c.enabled());
        c.single_instance = Some("0".into());
        assert!(!c.enabled());
    }

    // ---- メッセージ ----
    #[test]
    fn build_message_cases() {
        let cwd = abs("/c");
        let m = build_message(&[local("a.txt"), local(abs("/tmp/b.txt"))], Some(&cwd));
        assert_eq!(m["cmd"], "open");
        let files = m["files"].as_array().unwrap();
        assert!(
            files
                .iter()
                .all(|f| Path::new(f.as_str().unwrap()).is_absolute())
        );
        assert_eq!(m["cwd"], cwd.to_str().unwrap());
        assert_eq!(build_message(&[], None), json!({"cmd": "activate"}));
    }

    fn local(p: impl Into<PathBuf>) -> OpenTarget {
        OpenTarget::Local(p.into())
    }

    fn arg(s: &str) -> OpenTarget {
        OpenTarget::from_arg(Path::new(s))
    }

    /// build_message の結果を JSON の文字列にしてから検査する。
    fn through_json(targets: &[OpenTarget]) -> Option<Request> {
        let text = build_message(targets, Some(&abs("/c"))).to_string();
        validate_message(&serde_json::from_str(&text).unwrap())
    }

    #[test]
    fn open_targets_roundtrip() {
        let targets = vec![
            arg("/ssh:u@h#22:/a b"),
            local(abs("/tmp/x.txt")),
            arg("/ssh:h"),
            arg("/ssh:[::1]:/tmp/a"),
        ];
        assert!(matches!(targets[0], OpenTarget::Remote(_)));
        assert!(matches!(targets[2], OpenTarget::Invalid { .. }));
        assert!(matches!(targets[3], OpenTarget::Remote(_)));
        assert_eq!(through_json(&targets), Some(Request::Open(targets)));
    }

    #[test]
    fn invalid_location_does_not_drop_others() {
        let x = abs("/tmp/x.txt");
        let got =
            validate_message(&json!({"cmd": "open", "files": ["/ssh:", path_s(&x), "/ssh:h:/a"]}));
        assert_eq!(
            got,
            Some(Request::Open(vec![
                arg("/ssh:"),
                local(x),
                arg("/ssh:h:/a")
            ]))
        );
    }

    #[cfg(unix)]
    #[test]
    fn local_path_starting_with_prefix_stays_local() {
        let targets = vec![local("/ssh:h:/a")];
        let m = build_message(&targets, Some(Path::new("/")));
        assert_eq!(m["files"], json!(["/./ssh:h:/a"]));
        assert_eq!(through_json(&targets), Some(Request::Open(targets)));
        // 作業ディレクトリが / のときの相対パスもローカル
        assert_eq!(
            validate_message(&json!({"cmd": "open", "files": ["ssh:h:/a"], "cwd": "/"})),
            Some(Request::Open(vec![local("/ssh:h:/a")]))
        );
    }

    fn path_s(p: &Path) -> String {
        p.to_str().unwrap().to_owned()
    }

    #[test]
    fn validate_rejects() {
        let abs_x = path_s(&abs("/tmp/x.txt"));
        let too_many: Vec<&str> = vec![abs_x.as_str(); MAX_FILES + 1];
        let long = format!("{abs_x}{}", "a".repeat(MAX_PATH_CHARS));
        let nul = format!("{abs_x}\0");
        let cases = [
            Value::Null,
            json!([]),
            json!("open"),
            json!({}),
            json!({"cmd": "rm"}),
            json!({"cmd": 1}),
            json!({"cmd": "open", "files": "x"}),
            json!({"cmd": "open", "files": [1]}),
            json!({"cmd": "open", "files": [""]}),
            json!({"cmd": "open", "files": [nul]}),
            json!({"cmd": "open", "files": ["rel.txt"]}),
            json!({"cmd": "open", "files": ["rel.txt"], "cwd": "rel"}),
            json!({"cmd": "open", "files": too_many}),
            json!({"cmd": "open", "files": [long]}),
            json!({"cmd": "open", "files": [abs_x], "cwd": 5}),
        ];
        for c in cases {
            assert_eq!(validate_message(&c), None, "{c}");
        }
    }

    #[test]
    fn validate_accepts() {
        let x = abs("/tmp/x.txt");
        assert_eq!(
            validate_message(&json!({"cmd": "open", "files": [path_s(&x)]})),
            Some(Request::Open(vec![local(x.clone())]))
        );
        assert_eq!(
            validate_message(&json!({"cmd": "activate", "junk": 1})),
            Some(Request::Activate)
        );
        let cwd = abs("/tmp");
        let got = validate_message(
            &json!({"cmd": "open", "files": ["r.txt", "../q.txt"], "cwd": path_s(&cwd)}),
        );
        assert_eq!(
            got,
            Some(Request::Open(vec![
                local(cwd.join("r.txt")),
                local(abs("/q.txt"))
            ]))
        );
        // 上限ちょうどは通る
        let at_limit: Vec<String> = vec![path_s(&x); MAX_FILES];
        assert!(validate_message(&json!({"cmd": "open", "files": at_limit})).is_some());
    }

    // ---- 認証の部品 ----
    #[test]
    fn hmac_sha256_known_vectors() {
        // RFC 4231 test case 2
        let mac = hmac_sha256(b"Jefe", &[b"what do ya want ", b"for nothing?"]);
        let hex: String = mac.iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(
            hex,
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
        // RFC 4231 test case 6 (鍵がブロック長より長い)
        let mac = hmac_sha256(
            &[0xaa; 131],
            &[b"Test Using Larger Than Block-Size Key - Hash Key First"],
        );
        let hex: String = mac.iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(
            hex,
            "60e431591ee0b67f0d8a26aacbf5b77f8e0bc6213728c5140546040f0ee37f54"
        );
        assert!(ct_eq(&mac, &mac) && !ct_eq(&mac, &mac[..31]));
    }

    // ---- 鍵 ----
    #[test]
    fn key_created_and_stable() {
        let f = Fixture::new();
        let c = f.config();
        let k1 = load_key(&c).unwrap();
        let k2 = load_key(&c).unwrap();
        assert_eq!(k1.len(), KEY_BYTES);
        assert_eq!(k1, k2);
        assert_eq!(fs::read(f.data().join(KEY_NAME)).unwrap(), k1);
        let tmps = fs::read_dir(f.data())
            .unwrap()
            .filter(|e| {
                e.as_ref()
                    .unwrap()
                    .file_name()
                    .to_string_lossy()
                    .ends_with(".tmp")
            })
            .count();
        assert_eq!(tmps, 0);
    }

    #[test]
    fn key_created_in_missing_data_dir() {
        let f = Fixture::new();
        let mut c = f.config();
        c.env = c
            .env
            .with("RMEMO_DIR", f.dir.path().join("new/sub").to_str().unwrap());
        assert_eq!(load_key(&c).unwrap().len(), KEY_BYTES);
    }

    #[cfg(unix)]
    #[test]
    fn key_permissions() {
        use std::os::unix::fs::PermissionsExt;
        let f = Fixture::new();
        let c = f.config();
        load_key(&c).unwrap();
        let p = f.data().join(KEY_NAME);
        let mode = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&p), 0o600);
        fs::set_permissions(&p, fs::Permissions::from_mode(0o644)).unwrap();
        load_key(&c).unwrap();
        assert_eq!(mode(&p), 0o600);
    }

    #[test]
    fn key_corrupt_is_replaced() {
        let f = Fixture::new();
        let c = f.config();
        fs::write(f.data().join(KEY_NAME), b"short").unwrap();
        let k = load_key(&c).unwrap();
        assert_eq!(k.len(), KEY_BYTES);
        assert_eq!(load_key(&c).unwrap(), k);
    }

    #[test]
    fn key_concurrent_creation_agrees() {
        let f = Fixture::new();
        let c = Arc::new(f.config());
        let barrier = Arc::new(std::sync::Barrier::new(6));
        let handles: Vec<_> = (0..6)
            .map(|_| {
                let (c, b) = (Arc::clone(&c), Arc::clone(&barrier));
                thread::spawn(move || {
                    b.wait();
                    load_key(&c).unwrap()
                })
            })
            .collect();
        let keys: Vec<_> = handles.into_iter().map(|h| h.join().unwrap()).collect();
        assert!(keys.windows(2).all(|w| w[0] == w[1]));
    }

    // ---- スレッド内の往復 ----
    #[test]
    fn roundtrip_in_threads() {
        let f = Fixture::new();
        let c = f.config();
        let mut server = start(&c);
        let x = abs("/tmp/x.txt");
        assert!(send(&c, &json!({"cmd": "open", "files": [path_s(&x)]})));
        assert!(send(&c, &json!({"cmd": "activate"})));
        assert_eq!(recv(&server), Some(Request::Open(vec![local(x.clone())])));
        assert_eq!(recv(&server), Some(Request::Activate));
        // 2 つ目の negotiate は渡して終わる
        let m = json!({"cmd": "open", "files": [path_s(&x)]});
        assert!(matches!(
            negotiate(&c, &m, NEGOTIATE_ATTEMPTS),
            Negotiation::Sent
        ));
        assert_eq!(recv(&server), Some(Request::Open(vec![local(x)])));
        server.close();
        assert!(!send(&c, &json!({"cmd": "activate"})));
        assert_eq!(server.try_recv(), None); // 閉じた後は何も受けない
    }

    #[test]
    fn relative_paths_are_absolutized_with_cwd() {
        let f = Fixture::new();
        let c = f.config();
        let server = start(&c);
        let cwd = abs("/work/dir");
        let m = json!({"cmd": "open", "files": ["a.txt", "sub/../b.txt"], "cwd": path_s(&cwd)});
        assert!(send(&c, &m));
        assert_eq!(
            recv(&server),
            Some(Request::Open(vec![
                local(cwd.join("a.txt")),
                local(cwd.join("b.txt"))
            ]))
        );
        // build_message で作った相対パスも絶対になって届く
        let m = build_message(&[local("rel.txt")], Some(&cwd));
        assert!(send(&c, &m));
        let got = recv(&server).unwrap();
        assert!(matches!(
            &got,
            Request::Open(v) if matches!(v.as_slice(), [OpenTarget::Local(p)] if p.is_absolute())
        ));
    }

    #[test]
    fn server_ignores_invalid_message_and_keeps_serving() {
        let f = Fixture::new();
        let c = f.config();
        let server = start(&c);
        let addr = address(&c).unwrap();
        let key = load_key(&c).unwrap();
        for payload in [
            b"not json".to_vec(),
            json!({"cmd": "evil"}).to_string().into_bytes(),
            vec![0xff, 0xfe],
            b"{\"cmd\":\"open\",\"files\":[\"rel\"]}".to_vec(),
        ] {
            assert!(!send_once(&addr, &key, &payload).unwrap_or(false));
        }
        assert!(send(&c, &json!({"cmd": "activate"})));
        assert_eq!(recv(&server), Some(Request::Activate));
        assert_eq!(server.try_recv(), None);
    }

    #[test]
    fn wrong_key_is_rejected_and_server_survives() {
        let f = Fixture::new();
        let c = f.config();
        let server = start(&c);
        let addr = address(&c).unwrap();
        let payload = json!({"cmd": "activate"}).to_string().into_bytes();
        let bad = send_once(&addr, &[b'x'; 32], &payload);
        assert!(!bad.unwrap_or(false));
        assert!(send(&c, &json!({"cmd": "activate"})));
        assert_eq!(recv(&server), Some(Request::Activate));
        assert_eq!(server.try_recv(), None); // 間違った鍵の分は届いていない
    }

    #[test]
    fn oversized_message_is_rejected_and_server_survives() {
        let f = Fixture::new();
        let c = f.config();
        let server = start(&c);
        let addr = address(&c).unwrap();
        let key = load_key(&c).unwrap();
        // 上限を超える長さ (本文は中身が正しい JSON でも受けない)
        let files: Vec<String> = (0..MAX_FILES)
            .map(|i| format!("{}/{i}", path_s(&abs("/t"))))
            .collect();
        let mut big = json!({"cmd": "open", "files": files, "pad": "x".repeat(MAX_MESSAGE_BYTES)})
            .to_string()
            .into_bytes();
        assert!(big.len() > MAX_MESSAGE_BYTES);
        assert!(!send_once(&addr, &key, &big).unwrap_or(false));
        // 上限ちょうどの JSON は通る
        let base = json!({"cmd": "activate", "pad": ""}).to_string().len();
        big = json!({"cmd": "activate", "pad": "x".repeat(MAX_MESSAGE_BYTES - base)})
            .to_string()
            .into_bytes();
        assert_eq!(big.len(), MAX_MESSAGE_BYTES);
        assert!(send_once(&addr, &key, &big).unwrap());
        assert_eq!(recv(&server), Some(Request::Activate));
        assert_eq!(server.try_recv(), None);
    }

    #[test]
    fn live_server_address_in_use() {
        let f = Fixture::new();
        let c = f.config();
        let _server = start(&c);
        assert!(matches!(Server::start(&c), Err(StartError::AddressInUse)));
    }

    /// 別のスレッドで `close` を呼び、時間内に戻ったか。戻らなくても、テストは止まらずに失敗する。
    fn closes_in_time(mut server: Server) -> bool {
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            server.close();
            let _ = tx.send(());
        });
        rx.recv_timeout(Duration::from_secs(5)).is_ok()
    }

    /// 待ち受けのスレッドが `closed` を見た後、`accept` に入る前に `close` を呼んだ状態を、遅れて
    /// `accept` に入るスレッドで作る (#35。Windows では、その間に切れた接続は捨てられる)。
    /// 順序は待ち時間で作るので、`close` が 300ms より遅れると、この状態にならずに成功する。
    #[test]
    fn close_returns_when_accept_starts_late() {
        let f = Fixture::new();
        let addr = address(&f.config()).unwrap();
        let name = addr.as_os_str().to_fs_name::<GenericFilePath>().unwrap();
        let listener = ListenerOptions::new().name(name).create_sync().unwrap();
        let (_tx, rx) = mpsc::channel();
        let (done, accepted) = mpsc::channel();
        let thread = thread::spawn(move || {
            thread::sleep(Duration::from_millis(300));
            let _ = done.send(listener.accept().is_ok());
        });
        assert!(closes_in_time(Server {
            addr,
            rx,
            closed: Arc::new(AtomicBool::new(false)),
            thread: Some(thread),
        }));
        // 上限で諦めたのではなく、スレッドが起きて終わっている
        assert_eq!(accepted.try_recv(), Ok(true));
    }

    /// ソケットのファイルが消えていると、繋いで起こすことができない。それでも `close` は戻る (#35)。
    #[cfg(unix)]
    #[test]
    fn close_returns_when_socket_file_is_gone() {
        let f = Fixture::new();
        let server = start(&f.config());
        thread::sleep(Duration::from_millis(200)); // accept で待つまで
        fs::remove_file(server.address()).unwrap();
        assert!(closes_in_time(server));
    }

    /// ソケットのファイルが消えた後に、別のインスタンスが同じ場所で待ち受けていると、起こすための
    /// 接続はそちらに届く。それでも `close` は戻り、別のインスタンスは使い続けられる (#35)。
    #[cfg(unix)]
    #[test]
    fn close_returns_when_another_server_took_the_path() {
        let f = Fixture::new();
        let c = f.config();
        let old = start(&c);
        thread::sleep(Duration::from_millis(200)); // accept で待つまで
        fs::remove_file(old.address()).unwrap();
        let new = start(&c);
        assert!(closes_in_time(old));
        assert!(send(&c, &json!({"cmd": "activate"})));
        assert_eq!(recv(&new), Some(Request::Activate));
    }

    #[test]
    fn negotiate_without_server_becomes_server() {
        let f = Fixture::new();
        let c = f.config();
        let t0 = Instant::now();
        let n = negotiate(&c, &json!({"cmd": "activate"}), NEGOTIATE_ATTEMPTS);
        assert!(matches!(n, Negotiation::Server(_)));
        assert!(t0.elapsed() < Duration::from_secs(3));
    }

    #[test]
    fn send_without_server_fails_fast() {
        let f = Fixture::new();
        let c = f.config();
        let t0 = Instant::now();
        assert!(!send(&c, &json!({"cmd": "activate"})));
        assert!(t0.elapsed() < Duration::from_secs(3));
    }

    #[test]
    fn two_negotiators_race_exactly_one_server() {
        for _ in 0..5 {
            let f = Fixture::new();
            let c = Arc::new(f.config());
            let barrier = Arc::new(std::sync::Barrier::new(2));
            let x = path_s(&abs("/tmp/x.txt"));
            let handles: Vec<_> = (0..2)
                .map(|_| {
                    let (c, b, x) = (Arc::clone(&c), Arc::clone(&barrier), x.clone());
                    thread::spawn(move || {
                        b.wait();
                        negotiate(
                            &c,
                            &json!({"cmd": "open", "files": [x]}),
                            NEGOTIATE_ATTEMPTS,
                        )
                    })
                })
                .collect();
            let results: Vec<_> = handles.into_iter().map(|h| h.join().unwrap()).collect();
            let servers: Vec<_> = results
                .iter()
                .filter(|r| matches!(r, Negotiation::Server(_)))
                .collect();
            let sent = results
                .iter()
                .filter(|r| matches!(r, Negotiation::Sent))
                .count();
            assert_eq!(servers.len(), 1);
            assert_eq!(sent, 1);
            let Some(Negotiation::Server(s)) = results
                .into_iter()
                .find(|r| matches!(r, Negotiation::Server(_)))
            else {
                unreachable!()
            };
            // 渡した側のファイルが、サーバ側に届いている
            assert_eq!(
                recv(&s),
                Some(Request::Open(vec![local(abs("/tmp/x.txt"))]))
            );
        }
    }

    // ---- 2 プロセス ----
    // 子プロセスは、このテストバイナリ自身を `--exact instance::tests::child_main` で起動し、
    // 環境変数 RMEMO_TEST_ROLE で役割 (server / client) を決める。環境変数が無ければ何もしない。
    #[test]
    fn child_main() {
        let Ok(role) = std::env::var("RMEMO_TEST_ROLE") else {
            return;
        };
        let base = PathBuf::from(std::env::var("RMEMO_TEST_BASE").unwrap());
        let c = config_for(&base);
        match role.as_str() {
            "server" => {
                let server = start(&c);
                fs::write(base.join("ready"), "x").unwrap();
                let mut lines = String::new();
                let end = Instant::now() + Duration::from_secs(30);
                while !base.join("stop").exists() && Instant::now() < end {
                    for r in server.drain() {
                        let v = match r {
                            Request::Open(files) => {
                                let files: Vec<String> = files
                                    .iter()
                                    .map(|f| match f {
                                        OpenTarget::Local(p) => p.display().to_string(),
                                        OpenTarget::Remote(r) => r.to_string(),
                                        OpenTarget::Invalid { text, .. } => text.clone(),
                                    })
                                    .collect();
                                json!({"cmd": "open", "files": files})
                            }
                            Request::Activate => json!({"cmd": "activate"}),
                        };
                        lines.push_str(&format!("{v}\n"));
                        fs::write(base.join("out.jsonl"), &lines).unwrap();
                    }
                    thread::sleep(Duration::from_millis(20));
                }
            }
            "client" => {
                let files: Vec<OpenTarget> = std::env::var("RMEMO_TEST_FILES")
                    .unwrap()
                    .split('|')
                    .filter(|s| !s.is_empty())
                    .map(arg)
                    .collect();
                let m = build_message(&files, Some(&base));
                std::process::exit(if send(&c, &m) { 0 } else { 1 });
            }
            other => panic!("不明な役割 {other}"),
        }
    }

    fn spawn_child(base: &Path, role: &str, files: &str) -> std::process::Child {
        std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "instance::tests::child_main",
                "--nocapture",
                "--test-threads=1",
            ])
            .env("RMEMO_TEST_ROLE", role)
            .env("RMEMO_TEST_BASE", base)
            .env("RMEMO_TEST_FILES", files)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap()
    }

    #[test]
    fn two_process_handoff() {
        let f = Fixture::new();
        let base = f.dir.path().to_path_buf();
        let mut server = spawn_child(&base, "server", "");
        let ok = wait_for(|| base.join("ready").exists(), 20);
        assert!(ok, "子のサーバが起動しなかった");
        let a = base.join("a.txt");
        let b = base.join("sub dir").join("b.txt");
        let t0 = Instant::now();
        let files = format!("{}|{}", a.display(), b.display());
        let mut c1 = spawn_child(&base, "client", &files);
        assert!(c1.wait().unwrap().success());
        assert!(t0.elapsed() < Duration::from_secs(10));
        let mut c2 = spawn_child(&base, "client", "");
        assert!(c2.wait().unwrap().success());
        // 間違った鍵 (このプロセスから) は拒否される
        let c = config_for(&base);
        let addr = address(&c).unwrap();
        assert!(!send_once(&addr, &[1u8; 32], b"{\"cmd\":\"activate\"}").unwrap_or(false));

        assert!(wait_for(
            || fs::read_to_string(base.join("out.jsonl")).is_ok_and(|s| s.lines().count() >= 2),
            10
        ));
        fs::write(base.join("stop"), "x").unwrap();
        let _ = server.wait();
        let out = fs::read_to_string(base.join("out.jsonl")).unwrap();
        let lines: Vec<Value> = out
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert_eq!(lines.len(), 2, "{out}");
        assert_eq!(lines[0], json!({"cmd": "open", "files": [a, b]}));
        assert_eq!(lines[1], json!({"cmd": "activate"}));
    }

    #[test]
    fn client_process_without_server_fails_fast() {
        let f = Fixture::new();
        let base = f.dir.path().to_path_buf();
        let t0 = Instant::now();
        let mut c1 = spawn_child(
            &base,
            "client",
            &format!("{}", base.join("a.txt").display()),
        );
        assert_eq!(c1.wait().unwrap().code(), Some(1));
        assert!(t0.elapsed() < Duration::from_secs(10));
    }
}
