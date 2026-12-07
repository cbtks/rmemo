//! known_hosts の照合と追記 (元の `_check_host_key` / `_append_known_host` / `_restrict_key_types`)。
//!
//! - 照合に使う名前は、port 22 なら HostName、それ以外なら `[HostName]:port`。
//! - ハッシュ化した行 (`|1|salt|hash`) も読む。追記は平文。
//! - 同じホストの行が 1 つでもあれば、その鍵の種類だけを受け入れる (OpenSSH と同じ)。

use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::Path;

use russh::keys::known_hosts::known_host_keys_path;
use russh::keys::{Algorithm, HashAlg, PublicKey};

/// 照合と表示に使う名前。
pub(crate) fn host_key_name(host: &str, port: u16) -> String {
    if port == 22 {
        host.to_owned()
    } else {
        format!("[{host}]:{port}")
    }
}

/// OpenSSH と同じ表記の指紋 (`SHA256:` と、末尾の `=` なしの base64)。
pub fn fingerprint_sha256(key: &PublicKey) -> String {
    key.fingerprint(HashAlg::Sha256).to_string()
}

/// そのホストの known_hosts の鍵 (行の順)。読めなければ、その理由 (元の `known_hosts を読めない: {e}`)。
pub(crate) fn lookup(path: &Path, host: &str, port: u16) -> Result<Vec<PublicKey>, String> {
    known_host_keys_path(host, port, path)
        .map(|v| v.into_iter().map(|(_, k)| k).collect())
        .map_err(|e| e.to_string())
}

/// サーバーの鍵と known_hosts の照合の結果。
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Check {
    /// 一致した。
    Known,
    /// そのホストの行が無い。
    Unknown,
    /// 一致しない。`known` は、同じ種類の行 (無ければ最初の行) の指紋。
    Mismatch { known: String },
}

pub(crate) fn check(entries: &[PublicKey], key: &PublicKey) -> Check {
    if entries.is_empty() {
        return Check::Unknown;
    }
    let same: Vec<&PublicKey> = entries
        .iter()
        .filter(|e| e.algorithm() == key.algorithm())
        .collect();
    if same.iter().any(|e| e.key_data() == key.key_data()) {
        return Check::Known;
    }
    let expected = same.first().copied().unwrap_or(&entries[0]);
    Check::Mismatch {
        known: fingerprint_sha256(expected),
    }
}

/// known_hosts にある種類の鍵だけを受け付けるための、ホスト鍵のアルゴリズムの一覧。
/// RSA は sha2 の署名も含める。`defaults` にあるものだけを、その順で残す。
/// 残るものが無ければ None (制限しない)。
pub(crate) fn restrict_algorithms(
    entries: &[PublicKey],
    defaults: &[Algorithm],
) -> Option<Vec<Algorithm>> {
    if entries.is_empty() {
        return None;
    }
    let mut wanted: Vec<Algorithm> = Vec::new();
    for e in entries {
        match e.algorithm() {
            Algorithm::Rsa { .. } => wanted.extend([
                Algorithm::Rsa {
                    hash: Some(HashAlg::Sha512),
                },
                Algorithm::Rsa {
                    hash: Some(HashAlg::Sha256),
                },
                Algorithm::Rsa { hash: None },
            ]),
            other => wanted.push(other),
        }
    }
    let usable: Vec<Algorithm> = defaults
        .iter()
        .filter(|a| wanted.contains(a))
        .cloned()
        .collect();
    if usable.is_empty() {
        None
    } else {
        Some(usable)
    }
}

/// known_hosts に 1 行足す (平文)。ディレクトリは 0700、ファイルは 0600 で作る (Unix)。
/// 末尾に改行が無い既存の行があっても、行が連結しない。
pub(crate) fn append_known_host(path: &Path, name: &str, key: &PublicKey) -> io::Result<()> {
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        let mut b = std::fs::DirBuilder::new();
        b.recursive(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            b.mode(0o700);
        }
        b.create(dir)?;
    }
    let mut opts = std::fs::OpenOptions::new();
    opts.read(true).append(true).create(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut f = opts.open(path)?;
    let mut need_nl = false;
    if f.metadata()?.len() > 0 {
        f.seek(SeekFrom::End(-1))?;
        let mut last = [0u8; 1];
        f.read_exact(&mut last)?;
        need_nl = last[0] != b'\n';
    }
    let line = key
        .to_openssh()
        .map_err(|e| io::Error::other(e.to_string()))?;
    let text = format!(
        "{}{name} {}\n",
        if need_nl { "\n" } else { "" },
        line.trim()
    );
    f.write_all(text.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    use russh::keys::PrivateKey;

    fn key(alg: Algorithm) -> PublicKey {
        PrivateKey::random(&mut rand::rng(), alg)
            .unwrap()
            .public_key()
            .clone()
    }

    #[test]
    fn names_and_fingerprint() {
        assert_eq!(host_key_name("h", 22), "h");
        assert_eq!(host_key_name("h", 2222), "[h]:2222");
        let fp = fingerprint_sha256(&key(Algorithm::Ed25519));
        assert!(fp.starts_with("SHA256:") && !fp.contains('='));
    }

    #[test]
    fn check_cases() {
        let a = key(Algorithm::Ed25519);
        let b = key(Algorithm::Ed25519);
        assert_eq!(check(&[], &a), Check::Unknown);
        assert_eq!(check(std::slice::from_ref(&a), &a), Check::Known);
        assert_eq!(
            check(std::slice::from_ref(&b), &a),
            Check::Mismatch {
                known: fingerprint_sha256(&b)
            }
        );
    }

    #[test]
    fn append_keeps_lines_and_perms() {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("fresh").join(".ssh").join("known_hosts");
        let k = key(Algorithm::Ed25519);
        append_known_host(&path, "x", &k).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(text, format!("x {}\n", k.to_openssh().unwrap().trim()));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let m = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
            assert_eq!(m(&path), 0o600);
            assert_eq!(m(path.parent().unwrap()), 0o700);
        }
        std::fs::write(&path, "other.example ssh-ed25519 AAAA").unwrap();
        append_known_host(&path, "y", &k).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines[0], "other.example ssh-ed25519 AAAA");
        assert!(lines[1].starts_with("y ssh-ed25519 "));
    }

    #[test]
    fn restrict() {
        let defaults = [
            Algorithm::Ed25519,
            Algorithm::Rsa {
                hash: Some(HashAlg::Sha256),
            },
            Algorithm::Rsa { hash: None },
        ];
        assert_eq!(restrict_algorithms(&[], &defaults), None);
        let ed = key(Algorithm::Ed25519);
        assert_eq!(
            restrict_algorithms(&[ed], &defaults),
            Some(vec![Algorithm::Ed25519])
        );
    }
}
