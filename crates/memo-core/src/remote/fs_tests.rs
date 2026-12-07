//! ファイル操作のテスト (元の `tests/test_remote.py` の読み書き、保存、一覧、実パス、stamp)。
//! 試験用のサーバーは `remote::testkit`。本物の `~/.ssh` と `SSH_AUTH_SOCK` には触れない。

use std::fs as lfs;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::fs as rfs;
use super::testkit::{self, FileAttributes, SftpEnv};
use super::*;
use crate::osdep::Os;
use crate::textio::{AUTO_ENCODINGS, DiskStamp, Document, Newline, TextEncoding};

struct T {
    env: Arc<SftpEnv>,
    mgr: RemoteManager,
    logs: Arc<Mutex<Vec<String>>>,
}

impl T {
    fn new() -> T {
        let env = SftpEnv::new();
        env.write_config(&env.default_config());
        env.trust();
        let logs = Arc::new(Mutex::new(Vec::new()));
        let l = logs.clone();
        let logger: Logger = Arc::new(move |s: &str| l.lock().unwrap().push(s.to_owned()));
        let mut o = RemoteOptions::new(Os::current(), env.env().with("USER", "user"));
        o.use_agent = false;
        o.connect_timeout = Duration::from_secs(5);
        T {
            env: Arc::new(env),
            mgr: RemoteManager::new(o, None, Some(logger)),
            logs,
        }
    }
    fn home(&self) -> PathBuf {
        self.env.local_path(&self.env.remote_home())
    }
    /// ローカルのパス (home の下) に当たる場所。
    fn loc(&self, p: &Path) -> RemoteLocation {
        let rel = p.strip_prefix(self.env.root()).unwrap();
        let v: Vec<String> = rel
            .components()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect();
        RemoteLocation::new(None, "test", None, &format!("/{}", v.join("/"))).unwrap()
    }
    fn rpath(&self, p: &Path) -> String {
        self.loc(p).path
    }
    fn knobs(&self) -> testkit::KnobsHandle {
        self.env.knobs()
    }
    fn logged(&self, needle: &str) -> bool {
        self.logs.lock().unwrap().iter().any(|l| l.contains(needle))
    }
    fn posix_flag(&self, loc: &RemoteLocation) -> bool {
        // 接続を得て、そのフラグを見る
        let slot = self.mgr.slot(loc);
        let live = slot.live.try_lock().unwrap();
        live.as_ref()
            .unwrap()
            .conn
            .posix_rename
            .load(Ordering::SeqCst)
    }
}

fn names(p: &Path) -> Vec<String> {
    let mut v: Vec<String> = lfs::read_dir(p)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    v.sort();
    v
}

#[cfg(unix)]
fn mode_of(p: &Path) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    lfs::metadata(p).unwrap().permissions().mode() & 0o7777
}

#[cfg(unix)]
fn chmod(p: &Path, m: u32) {
    use std::os::unix::fs::PermissionsExt;
    lfs::set_permissions(p, lfs::Permissions::from_mode(m)).unwrap();
}

fn base(path: &str) -> &str {
    path.rsplit('/').next().unwrap()
}

fn stamp_of(p: &Path) -> DiskStamp {
    let m = lfs::metadata(p).unwrap();
    let secs = m
        .modified()
        .unwrap()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    DiskStamp::from_secs(secs as i64, m.len())
}

// ---- 読み書き ----

#[tokio::test]
async fn read_write_roundtrip() {
    let t = T::new();
    let p = t.home().join("a.txt");
    let loc = t.loc(&p);
    let text = "日本語のテスト\n二行目\n";
    let fin = rfs::write_document(&t.mgr, &loc, text, Newline::Crlf, true, TextEncoding::Utf8)
        .await
        .unwrap();
    assert_eq!(fin, loc);
    let mut want = b"\xef\xbb\xbf".to_vec();
    want.extend(text.replace('\n', "\r\n").as_bytes());
    assert_eq!(lfs::read(&p).unwrap(), want);
    let doc = rfs::read(&t.mgr, &loc).await.unwrap();
    assert_eq!(
        (doc.text.as_str(), doc.newline, doc.bom),
        (text, Newline::Crlf, true)
    );
    rfs::write_document(
        &t.mgr,
        &loc,
        "plain\n",
        Newline::Lf,
        false,
        TextEncoding::Utf8,
    )
    .await
    .unwrap();
    assert_eq!(lfs::read(&p).unwrap(), b"plain\n");
    assert_eq!(
        rfs::read(&t.mgr, &loc).await.unwrap(),
        Document::new("plain\n")
    );
    assert_eq!(names(&t.home()), ["a.txt"]);
    assert!(t.logged("保存: test 6 バイト"));
    assert!(t.logged("読み込み: test 6 バイト"));
}

#[tokio::test]
async fn read_cp932() {
    let t = T::new();
    let p = t.home().join("sjis.txt");
    let (b, _, _) = encoding_rs::SHIFT_JIS.encode("日本語ｶﾅ\r\n二行目\r\n");
    lfs::write(&p, &b).unwrap();
    let doc = rfs::read(&t.mgr, &t.loc(&p)).await.unwrap();
    assert_eq!(
        doc,
        Document {
            text: "日本語ｶﾅ\n二行目\n".into(),
            newline: Newline::Crlf,
            bom: false,
            encoding: TextEncoding::Cp932,
        }
    );
}

#[tokio::test]
async fn read_cp932_with_utf8_only_is_decode_error() {
    let t = T::new();
    let p = t.home().join("sjis.txt");
    let (b, _, _) = encoding_rs::SHIFT_JIS.encode("日本語");
    lfs::write(&p, &b).unwrap();
    let e = rfs::read_with(&t.mgr, &t.loc(&p), &[TextEncoding::Utf8])
        .await
        .unwrap_err();
    assert!(matches!(e, RemoteError::Decode(_)), "{e:?}");
    assert_eq!(e.kind_name(), "DecodeError");
}

#[tokio::test]
async fn read_undecodable_is_decode_error() {
    let t = T::new();
    let p = t.home().join("bad.txt");
    lfs::write(&p, b"abc\x80def").unwrap();
    let e = rfs::read(&t.mgr, &t.loc(&p)).await.unwrap_err();
    let RemoteError::Decode(d) = &e else {
        panic!("{e:?}")
    };
    assert_eq!(d.encodings, AUTO_ENCODINGS);
    assert_eq!(e.to_string(), d.to_string());
}

#[tokio::test]
async fn write_cp932() {
    let t = T::new();
    let p = t.home().join("sjis.txt");
    let loc = t.loc(&p);
    let fin = rfs::write_document(
        &t.mgr,
        &loc,
        "日本語ｶﾅ\n二行目😀\n",
        Newline::Crlf,
        false,
        TextEncoding::Cp932,
    )
    .await
    .unwrap();
    assert_eq!(fin, loc);
    let (want, _, _) = encoding_rs::SHIFT_JIS.encode("日本語ｶﾅ\r\n二行目＿\r\n");
    assert_eq!(lfs::read(&p).unwrap(), want.as_ref());
    // bom=true を渡しても CP932 では BOM を付けない
    rfs::write_document(
        &t.mgr,
        &loc,
        "日本\n",
        Newline::Lf,
        true,
        TextEncoding::Cp932,
    )
    .await
    .unwrap();
    let (want, _, _) = encoding_rs::SHIFT_JIS.encode("日本\n");
    assert_eq!(lfs::read(&p).unwrap(), want.as_ref());
    let doc = rfs::read(&t.mgr, &loc).await.unwrap();
    assert_eq!(
        (doc.text.as_str(), doc.bom, doc.encoding),
        ("日本\n", false, TextEncoding::Cp932)
    );
    assert_eq!(names(&t.home()), ["sjis.txt"]);
}

#[tokio::test]
async fn read_too_large_by_stat() {
    let t = T::new();
    let p = t.home().join("big.txt");
    let limit = MAX_READ_BYTES as usize;
    lfs::write(&p, vec![b'x'; limit + 1]).unwrap();
    let e = rfs::read(&t.mgr, &t.loc(&p)).await.unwrap_err();
    assert_eq!(
        e,
        RemoteError::TooLarge {
            size: MAX_READ_BYTES + 1,
            limit: MAX_READ_BYTES
        }
    );
    assert_eq!(
        e.to_string(),
        "ファイルが大きすぎるため開けません (20.0 MB。上限は 20 MB)"
    );
    // ちょうど上限は読める
    lfs::write(&p, vec![b'x'; limit]).unwrap();
    let doc = rfs::read(&t.mgr, &t.loc(&p)).await.unwrap();
    assert_eq!(doc.text.len(), limit);
}

#[tokio::test]
async fn read_too_large_when_stat_lies() {
    let t = T::new();
    let p = t.home().join("big.txt");
    lfs::write(&p, vec![b'x'; MAX_READ_BYTES as usize + 5]).unwrap();
    t.knobs().lock().unwrap().stat_hook = Some(Arc::new(|_, a: &mut FileAttributes| {
        a.size = Some(10);
    }));
    let e = rfs::read(&t.mgr, &t.loc(&p)).await.unwrap_err();
    assert_eq!(
        e,
        RemoteError::TooLarge {
            size: MAX_READ_BYTES + 1,
            limit: MAX_READ_BYTES
        }
    );
}

#[tokio::test]
async fn read_missing_and_directory() {
    let t = T::new();
    let h = t.home();
    let e = rfs::read(&t.mgr, &t.loc(&h.join("nope")))
        .await
        .unwrap_err();
    assert_eq!(e, RemoteError::NotFound(t.rpath(&h.join("nope"))));
    let e = rfs::read(&t.mgr, &t.loc(&h)).await.unwrap_err();
    assert_eq!(
        e.to_string(),
        format!("ディレクトリは開けません: {}", t.rpath(&h))
    );
    let e = rfs::write(&t.mgr, &t.loc(&h), b"x").await.unwrap_err();
    assert_eq!(
        e.to_string(),
        format!("ディレクトリには保存できません: {}", t.rpath(&h))
    );
    assert!(names(&h).is_empty());
}

#[tokio::test]
async fn write_into_missing_directory() {
    let t = T::new();
    let h = t.home();
    let e = rfs::write(&t.mgr, &t.loc(&h.join("no/dir/f.txt")), b"x")
        .await
        .unwrap_err();
    assert!(matches!(e, RemoteError::NotFound(_)), "{e:?}");
    assert!(names(&h).is_empty());
}

#[cfg(unix)]
#[tokio::test]
async fn permissions_preserved_and_new_file_0644() {
    let t = T::new();
    let p = t.home().join("perm.txt");
    lfs::write(&p, "old").unwrap();
    chmod(&p, 0o640);
    rfs::write(&t.mgr, &t.loc(&p), b"new\n").await.unwrap();
    assert_eq!(mode_of(&p), 0o640);
    let q = t.home().join("created.txt");
    rfs::write(&t.mgr, &t.loc(&q), b"new\n").await.unwrap();
    assert_eq!(mode_of(&q), 0o644);
}

#[cfg(unix)]
#[tokio::test]
async fn temp_file_private_while_writing() {
    for final_mode in [0o600, 0o644] {
        let t = T::new();
        let modes = Arc::new(Mutex::new(Vec::new()));
        let (m2, root) = (modes.clone(), t.env.root().to_path_buf());
        t.knobs().lock().unwrap().on_write = Some(Arc::new(move |virt: &str| {
            let mut lp = root.clone();
            lp.extend(virt.split('/').filter(|c| !c.is_empty()));
            m2.lock().unwrap().push((virt.to_owned(), mode_of(&lp)));
        }));
        let p = t.home().join("secret.txt");
        lfs::write(&p, "old").unwrap();
        chmod(&p, final_mode);
        rfs::write(&t.mgr, &t.loc(&p), b"new\n").await.unwrap();
        {
            let m = modes.lock().unwrap();
            assert!(!m.is_empty());
            assert!(
                m.iter()
                    .all(|(v, x)| base(v).starts_with(".tmp-") && x & 0o077 == 0)
            );
        }
        assert_eq!(mode_of(&p), final_mode);
        modes.lock().unwrap().clear();
        let q = t.home().join("fresh.txt");
        rfs::write(&t.mgr, &t.loc(&q), b"new\n").await.unwrap();
        assert!(!modes.lock().unwrap().is_empty());
        assert!(modes.lock().unwrap().iter().all(|(_, x)| x & 0o077 == 0));
        assert_eq!(mode_of(&q), 0o644);
    }
}

#[cfg(unix)]
#[tokio::test]
async fn symlink_kept_and_target_updated() {
    let t = T::new();
    let real = t.home().join("real.txt");
    lfs::write(&real, "old").unwrap();
    let link = t.home().join("link.txt");
    std::os::unix::fs::symlink("real.txt", &link).unwrap();
    let fin = rfs::write(&t.mgr, &t.loc(&link), b"via link\n")
        .await
        .unwrap();
    assert!(lfs::symlink_metadata(&link).unwrap().is_symlink());
    assert_eq!(lfs::read_to_string(&real).unwrap(), "via link\n");
    assert_eq!(fin.path, t.rpath(&real));
    assert_eq!(names(&t.home()), ["link.txt", "real.txt"]);
}

// ---- posix-rename が無いサーバー ----

type Seen = Arc<Mutex<Vec<(String, String)>>>;

fn watch_renames(t: &T) -> Seen {
    let seen: Seen = Arc::new(Mutex::new(Vec::new()));
    let s = seen.clone();
    t.knobs().lock().unwrap().fail_rename = Some(Arc::new(move |a: &str, b: &str| {
        s.lock()
            .unwrap()
            .push((base(a).to_owned(), base(b).to_owned()));
        false
    }));
    seen
}

#[tokio::test]
async fn no_posix_rename_existing_file_replaced_via_backup() {
    let t = T::new();
    t.knobs().lock().unwrap().posix_rename = false;
    let seen = watch_renames(&t);
    let p = t.home().join("a.txt");
    lfs::write(&p, "old").unwrap();
    #[cfg(unix)]
    chmod(&p, 0o640);
    let loc = t.loc(&p);
    rfs::write(&t.mgr, &loc, b"new\n").await.unwrap();
    assert_eq!(lfs::read_to_string(&p).unwrap(), "new\n");
    #[cfg(unix)]
    assert_eq!(mode_of(&p), 0o640);
    assert_eq!(names(&t.home()), ["a.txt"]); // 退避も一時ファイルも残らない
    assert!(
        seen.lock()
            .unwrap()
            .iter()
            .any(|(_, n)| n.starts_with(".bak-"))
    );
    // 接続のフラグは落ち、ログに残る。サーバーは拡張を広告していないので、呼ばれない
    assert!(!t.posix_flag(&loc));
    assert!(t.logged("posix-rename が使えない: test"));
    rfs::write(&t.mgr, &loc, b"again\n").await.unwrap();
    assert_eq!(lfs::read_to_string(&p).unwrap(), "again\n");
}

#[tokio::test]
async fn no_posix_rename_new_file_uses_plain_rename() {
    let t = T::new();
    t.knobs().lock().unwrap().posix_rename = false;
    let seen = watch_renames(&t);
    let p = t.home().join("new.txt");
    rfs::write(&t.mgr, &t.loc(&p), b"hello\n").await.unwrap();
    assert_eq!(lfs::read_to_string(&p).unwrap(), "hello\n");
    assert_eq!(names(&t.home()), ["new.txt"]);
    let s = seen.lock().unwrap();
    assert_eq!(s.len(), 1); // rename は 1 回だけ (退避なし)
    assert_eq!(s[0].1, "new.txt");
}

#[tokio::test]
async fn posix_rename_flag_is_per_connection() {
    // 拡張の広告が無い (クライアントが Ok(false) を返す) 場合で、フラグが接続ごとなことを確かめる。
    // (広告しているのに OP_UNSUPPORTED を返すサーバーは testkit では作れない。コードは同じ分岐。)
    let t = T::new();
    t.knobs().lock().unwrap().posix_rename = false;
    let p = t.home().join("a.txt");
    lfs::write(&p, "old").unwrap();
    let loc = t.loc(&p);
    rfs::write(&t.mgr, &loc, b"new\n").await.unwrap();
    assert_eq!(lfs::read_to_string(&p).unwrap(), "new\n");
    assert!(!t.posix_flag(&loc));
    // 接続を張り直すと true に戻る
    t.mgr.disconnect(&loc);
    t.knobs().lock().unwrap().posix_rename = true;
    let before = t.knobs().lock().unwrap().posix_rename_calls;
    rfs::write(&t.mgr, &loc, b"again\n").await.unwrap();
    assert!(t.posix_flag(&loc));
    assert_eq!(t.knobs().lock().unwrap().posix_rename_calls, before + 1);
}

#[tokio::test]
async fn failure_mid_replace_keeps_original_no_posix_rename() {
    let t = T::new();
    t.knobs().lock().unwrap().posix_rename = false;
    // 退避した後の「一時ファイル → 元の名前」の rename だけを失敗させる
    t.knobs().lock().unwrap().fail_rename =
        Some(Arc::new(|a: &str, _| base(a).starts_with(".tmp-")));
    let p = t.home().join("a.txt");
    lfs::write(&p, "original").unwrap();
    let e = rfs::write(&t.mgr, &t.loc(&p), b"new\n").await.unwrap_err();
    assert_eq!(e, RemoteError::PermissionDenied(t.rpath(&p)));
    assert_eq!(lfs::read_to_string(&p).unwrap(), "original");
    assert_eq!(names(&t.home()), ["a.txt"]); // 退避は戻り、一時ファイルも消えている
}

#[tokio::test]
async fn failure_with_posix_rename_keeps_original() {
    let t = T::new();
    t.knobs().lock().unwrap().fail_rename =
        Some(Arc::new(|a: &str, _| base(a).starts_with(".tmp-")));
    let p = t.home().join("a.txt");
    lfs::write(&p, "original").unwrap();
    let loc = t.loc(&p);
    let e = rfs::write(&t.mgr, &loc, b"new\n").await.unwrap_err();
    assert!(matches!(e, RemoteError::PermissionDenied(_)));
    assert_eq!(lfs::read_to_string(&p).unwrap(), "original");
    assert_eq!(names(&t.home()), ["a.txt"]);
    // 失敗したあとも、同じ接続でそのまま保存できる
    t.knobs().lock().unwrap().fail_rename = None;
    rfs::write(&t.mgr, &loc, b"ok\n").await.unwrap();
    assert_eq!(lfs::read_to_string(&p).unwrap(), "ok\n");
    assert_eq!(t.knobs().lock().unwrap().connections, 1);
}

#[tokio::test]
async fn posix_rename_generic_failure_is_an_error_and_keeps_posix_rename() {
    let t = T::new();
    let p = t.home().join("a.txt");
    lfs::write(&p, "original").unwrap();
    let loc = t.loc(&p);
    t.knobs().lock().unwrap().posix_rename_failure = true;
    let e = rfs::write(&t.mgr, &loc, b"new\n").await.unwrap_err();
    assert!(matches!(e, RemoteError::Other(_)), "{e:?}");
    assert!(
        e.to_string()
            .starts_with(&format!("リモートの操作に失敗しました: {}", loc.path))
    );
    assert_eq!(lfs::read_to_string(&p).unwrap(), "original");
    assert_eq!(names(&t.home()), ["a.txt"]); // 一時ファイルは消えている
    assert!(t.posix_flag(&loc));
    assert!(!t.logged("posix-rename が使えない"));
    t.knobs().lock().unwrap().posix_rename_failure = false;
    let calls = t.knobs().lock().unwrap().posix_rename_calls;
    rfs::write(&t.mgr, &loc, b"ok\n").await.unwrap();
    assert_eq!(lfs::read_to_string(&p).unwrap(), "ok\n");
    assert_eq!(t.knobs().lock().unwrap().posix_rename_calls, calls + 1);
    assert!(t.posix_flag(&loc));
}

// ---- 読み取り専用のファイル ----

/// 接続したユーザー (一時ファイルの所有者) を `uid/gid`、既存のファイルを `file_uid/file_gid/mode` に見せる。
fn fake_ids(t: &T, uid: u32, gid: u32, mode: Option<u32>, file_uid: u32, file_gid: u32) {
    t.knobs().lock().unwrap().stat_hook =
        Some(Arc::new(move |name: &str, a: &mut FileAttributes| {
            if base(name).starts_with(".tmp-") {
                a.uid = Some(uid);
                a.gid = Some(gid);
            } else {
                a.uid = Some(file_uid);
                a.gid = Some(file_gid);
                if let Some(m) = mode {
                    a.permissions = Some(0o100000 | m);
                }
            }
        }));
}

async fn write_ro(
    t: &T,
    mode: u32,
    uid: u32,
    gid: u32,
    file_uid: u32,
    file_gid: u32,
) -> Result<PathBuf, RemoteError> {
    fake_ids(t, uid, gid, Some(mode), file_uid, file_gid);
    let p = t.home().join("ro.txt");
    lfs::write(&p, "original").unwrap();
    rfs::write(&t.mgr, &t.loc(&p), b"new\n").await?;
    Ok(p)
}

async fn assert_refused(t: &T, r: Result<PathBuf, RemoteError>) {
    let p = t.home().join("ro.txt");
    assert_eq!(r.unwrap_err(), RemoteError::PermissionDenied(t.rpath(&p)));
    assert_eq!(lfs::read_to_string(&p).unwrap(), "original");
    assert_eq!(names(&t.home()), ["ro.txt"]); // 一時ファイルも退避も残らない
}

#[tokio::test]
async fn readonly_owner_refused() {
    let t = T::new();
    let r = write_ro(&t, 0o444, 1000, 1000, 1000, 1000).await;
    assert_refused(&t, r).await;
}

#[tokio::test]
async fn readonly_refused_without_posix_rename() {
    let t = T::new();
    t.knobs().lock().unwrap().posix_rename = false;
    let r = write_ro(&t, 0o444, 1000, 1000, 1000, 1000).await;
    assert_refused(&t, r).await;
}

#[tokio::test]
async fn owner_writable_allowed() {
    let t = T::new();
    let p = write_ro(&t, 0o644, 1000, 1000, 1000, 1000).await.unwrap();
    assert_eq!(lfs::read_to_string(p).unwrap(), "new\n");
}

#[tokio::test]
async fn not_owner_group_writable_allowed() {
    let t = T::new();
    let p = write_ro(&t, 0o464, 1000, 1000, 2000, 3000).await.unwrap();
    assert_eq!(lfs::read_to_string(p).unwrap(), "new\n");
}

#[tokio::test]
async fn not_owner_without_group_other_write_refused() {
    let t = T::new();
    let r = write_ro(&t, 0o644, 1000, 1000, 2000, 1000).await;
    assert_refused(&t, r).await;
}

#[tokio::test]
async fn root_may_write_readonly() {
    let t = T::new();
    let p = write_ro(&t, 0o444, 0, 0, 1000, 1000).await.unwrap();
    assert_eq!(lfs::read_to_string(p).unwrap(), "new\n");
}

#[tokio::test]
async fn server_without_uid_info_allowed() {
    let t = T::new();
    t.knobs().lock().unwrap().stat_hook = Some(Arc::new(|name: &str, a: &mut FileAttributes| {
        a.uid = None;
        a.gid = None;
        if !base(name).starts_with(".tmp-") {
            a.permissions = Some(0o100444);
        }
    }));
    let p = t.home().join("ro.txt");
    lfs::write(&p, "original").unwrap();
    rfs::write(&t.mgr, &t.loc(&p), b"new\n").await.unwrap();
    assert_eq!(lfs::read_to_string(&p).unwrap(), "new\n");
}

#[tokio::test]
async fn new_file_unaffected_by_check() {
    let t = T::new();
    fake_ids(&t, 1000, 1000, Some(0o444), 1000, 1000);
    let p = t.home().join("fresh.txt");
    rfs::write(&t.mgr, &t.loc(&p), b"x\n").await.unwrap();
    assert_eq!(lfs::read_to_string(&p).unwrap(), "x\n");
}

// ---- 一覧、情報、実パス ----

#[cfg(unix)]
#[tokio::test]
async fn listdir_order_and_stat() {
    let t = T::new();
    let h = t.home();
    lfs::write(h.join("b.txt"), "bb").unwrap();
    lfs::write(h.join("A.txt"), "a").unwrap();
    lfs::create_dir(h.join("zdir")).unwrap();
    lfs::create_dir(h.join("Adir")).unwrap();
    lfs::write(h.join(".hidden"), "").unwrap();
    std::os::unix::fs::symlink("zdir", h.join("linkdir")).unwrap();
    std::os::unix::fs::symlink("nowhere", h.join("broken")).unwrap();
    let es = rfs::listdir(&t.mgr, &t.loc(&h)).await.unwrap();
    let n: Vec<&str> = es.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(
        n,
        [
            "Adir", "linkdir", "zdir", ".hidden", "A.txt", "b.txt", "broken"
        ]
    );
    let d: Vec<bool> = es.iter().map(|e| e.is_dir).collect();
    assert_eq!(d, [true, true, true, false, false, false, false]);
    let b = es.iter().find(|e| e.name == "b.txt").unwrap();
    assert_eq!(b.size, 2);
    assert!(b.mtime > 0);
    assert_eq!(b.mode & 0o170000, 0o100000);
    let st = rfs::stat(&t.mgr, &t.loc(&h.join("b.txt"))).await.unwrap();
    assert!(st.size == 2 && !st.is_dir);
    assert!(
        rfs::stat(&t.mgr, &t.loc(&h.join("zdir")))
            .await
            .unwrap()
            .is_dir
    );
    assert_eq!(
        rfs::stat_kind(&t.mgr, &t.loc(&h.join("b.txt")))
            .await
            .unwrap(),
        rfs::PathKind::File
    );
    assert_eq!(
        rfs::stat_kind(&t.mgr, &t.loc(&h.join("linkdir")))
            .await
            .unwrap(),
        rfs::PathKind::Dir
    );
    assert_eq!(
        rfs::stat_kind(&t.mgr, &t.loc(&h.join("none")))
            .await
            .unwrap(),
        rfs::PathKind::Missing
    );
    let e = rfs::listdir(&t.mgr, &t.loc(&h.join("none")))
        .await
        .unwrap_err();
    assert!(matches!(e, RemoteError::NotFound(_)));
}

#[tokio::test]
async fn home_is_the_users_home() {
    let t = T::new();
    let loc = t.loc(&t.home());
    assert_eq!(rfs::home(&t.mgr, &loc).await.unwrap(), t.env.remote_home());
}

#[cfg(unix)]
#[tokio::test]
async fn resolve_follows_symlinks() {
    let t = T::new();
    let h = t.home();
    lfs::create_dir(h.join("real")).unwrap();
    lfs::write(h.join("real/f.txt"), "x").unwrap();
    std::os::unix::fs::symlink("real", h.join("dirlink")).unwrap();
    let mut loc = t.loc(&h.join("dirlink/f.txt"));
    loc.user = Some("user".into());
    let r = rfs::resolve(&t.mgr, &loc).await.unwrap();
    assert_eq!(r.path, t.rpath(&h.join("real/f.txt")));
    assert_eq!(r.user.as_deref(), Some("user"));
    // まだ無いファイルでも、親の解決と合わせて求める
    let r = rfs::resolve(&t.mgr, &t.loc(&h.join("dirlink/new.txt")))
        .await
        .unwrap();
    assert_eq!(r.path, t.rpath(&h.join("real/new.txt")));
}

// ---- stamp ----

#[test]
fn stamp_truncates_mtime_to_seconds() {
    let st = rfs::RemoteStat {
        size: 5,
        mtime: 12,
        mode: 0o100644,
        is_dir: false,
    };
    assert_eq!(
        st.stamp(),
        DiskStamp {
            mtime_ns: 12_000_000_000,
            size: 5
        }
    );
}

fn bump(p: &Path, text: &str) {
    lfs::write(p, text).unwrap();
    let f = lfs::OpenOptions::new().write(true).open(p).unwrap();
    f.set_modified(std::time::SystemTime::now() + Duration::from_secs(5))
        .unwrap();
}

#[tokio::test]
async fn disk_stamp_and_missing() {
    let t = T::new();
    let p = t.home().join("a.txt");
    lfs::write(&p, "abc\n").unwrap();
    let loc = t.loc(&p);
    assert_eq!(
        rfs::disk_stamp(&t.mgr, &loc).await.unwrap(),
        Some(stamp_of(&p))
    );
    bump(&p, "longer text\n");
    assert_eq!(
        rfs::disk_stamp(&t.mgr, &loc).await.unwrap(),
        Some(stamp_of(&p))
    );
    let none = t.loc(&t.home().join("nope.txt"));
    assert_eq!(rfs::disk_stamp(&t.mgr, &none).await.unwrap(), None);
}

#[tokio::test]
async fn read_with_stamp_takes_stamp_before_reading() {
    let t = T::new();
    let p = t.home().join("a.txt");
    lfs::write(&p, "one\n").unwrap();
    let before = stamp_of(&p);
    let (doc, stamp) = rfs::read_with_stamp(&t.mgr, &t.loc(&p)).await.unwrap();
    assert_eq!((doc.text.as_str(), stamp), ("one\n", Some(before)));
    // stamp の stat の後、読む stat の前に、外で書き換えられる (2 回目の stat で書き換える)
    let calls = Arc::new(Mutex::new(0));
    let p2 = p.clone();
    t.knobs().lock().unwrap().stat_hook = Some(Arc::new(move |_, _: &mut FileAttributes| {
        let mut n = calls.lock().unwrap();
        *n += 1;
        if *n == 2 {
            bump(&p2, "changed in between\n");
        }
    }));
    let (doc, stamp) = rfs::read_with_stamp(&t.mgr, &t.loc(&p)).await.unwrap();
    assert_eq!(doc.text, "changed in between\n");
    assert_eq!(stamp, Some(before));
    assert_ne!(stamp, Some(stamp_of(&p)));
}

#[tokio::test]
async fn read_with_stamp_missing_is_not_found() {
    let t = T::new();
    let e = rfs::read_with_stamp(&t.mgr, &t.loc(&t.home().join("nope.txt")))
        .await
        .unwrap_err();
    assert!(matches!(e, RemoteError::NotFound(_)));
}

#[tokio::test]
async fn write_with_stamp_returns_stamp_after_writing() {
    let t = T::new();
    let p = t.home().join("a.txt");
    lfs::write(&p, "one\n").unwrap();
    let loc = t.loc(&p);
    let before = rfs::disk_stamp(&t.mgr, &loc).await.unwrap().unwrap();
    let (fin, stamp) = rfs::write_document_with_stamp(
        &t.mgr,
        &loc,
        "two lines\nhere\n",
        Newline::Crlf,
        false,
        TextEncoding::Utf8,
    )
    .await
    .unwrap();
    assert_eq!(fin, loc);
    assert_eq!(lfs::read(&p).unwrap(), b"two lines\r\nhere\r\n");
    let stamp = stamp.unwrap();
    assert_eq!(stamp, stamp_of(&p));
    assert_eq!(stamp.size, 17);
    assert_ne!(stamp, before);
    assert_eq!(rfs::disk_stamp(&t.mgr, &loc).await.unwrap(), Some(stamp));
}
