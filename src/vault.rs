//! At-rest encryption of the schedule options blob (v0.12).
//!
//! schedules.json carries the IMAP passwords of every schedule in plaintext;
//! on disk they are now XChaCha20-Poly1305 ciphertext under a 32-byte key
//! file next to it (mode 0600, created on first use). In memory and over the
//! API the options stay plaintext - the API is TLS and authed; this layer only
//! protects the file on disk. Legacy plaintext entries still load (rollback
//! and migration path) and get re-saved encrypted on the next persist.
//!
//! Not a post-quantum statement: symmetric crypto at rest is Grover-resistant
//! at these key sizes; the quantum-relevant part of the mail path is the TLS
//! key exchange (see src/imap.rs pq_tests and the aws-lc-rs provider).

use base64::Engine;
use chacha20poly1305::{
    aead::{Aead, KeyInit, Payload},
    XChaCha20Poly1305, XNonce,
};

pub const KEY_LEN: usize = 32;
const NONCE_LEN: usize = 24;

/// 32 random bytes straight from the OS (keeps the dep tree flat)
fn urandom(n: usize) -> std::io::Result<Vec<u8>> {
    use std::io::Read;
    let mut f = std::fs::File::open("/dev/urandom")?;
    let mut buf = vec![0u8; n];
    f.read_exact(&mut buf)?;
    Ok(buf)
}

fn write_0600(path: &str, buf: &[u8]) -> std::io::Result<()> {
    let mut opts = std::fs::OpenOptions::new();
    opts.create(true).write(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut opts, 0o600);
    let mut f = opts.open(path)?;
    std::io::Write::write_all(&mut f, buf)?;
    std::io::Write::flush(&mut f)?;
    drop(f);
    Ok(())
}

/// read the key file or create it (0600) on first use
pub fn load_or_create_key(path: &str) -> std::io::Result<Vec<u8>> {
    match std::fs::read(path) {
        Ok(b) if b.len() == KEY_LEN => Ok(b),
        Ok(b) => Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("key file {path}: {} bytes, expected {KEY_LEN}", b.len()),
        )),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let key = urandom(KEY_LEN)?;
            write_0600(path, &key)?;
            Ok(key)
        }
        Err(e) => Err(e),
    }
}

fn cipher(key: &[u8]) -> XChaCha20Poly1305 {
    XChaCha20Poly1305::new_from_slice(key).expect("key length checked by caller")
}

/// the associated data binds a ciphertext to its schedule id: a blob copied
/// from one schedule row onto another does not decrypt
fn aad(id: u64) -> [u8; 8] {
    id.to_le_bytes()
}

/// nonce || ciphertext, base64 - what schedules.json stores
pub fn encrypt_blob(key: &[u8], id: u64, json: &str) -> String {
    let mut nonce = urandom(NONCE_LEN).expect("/dev/urandom");
    let ct = cipher(key)
        .encrypt(
            XNonce::from_slice(&nonce),
            Payload {
                msg: json.as_bytes(),
                aad: &aad(id),
            },
        )
        .expect("xchacha20poly1305 encrypt");
    nonce.extend(ct);
    base64::engine::general_purpose::STANDARD.encode(nonce)
}

pub fn decrypt_blob(key: &[u8], id: u64, b64: &str) -> Result<String, String> {
    let raw = base64::engine::general_purpose::STANDARD
        .decode(b64.trim())
        .map_err(|e| format!("bad base64: {e}"))?;
    if raw.len() <= NONCE_LEN {
        return Err("ciphertext too short".into());
    }
    let (nonce, ct) = raw.split_at(NONCE_LEN);
    cipher(key)
        .decrypt(
            XNonce::from_slice(nonce),
            Payload {
                msg: ct,
                aad: &aad(id),
            },
        )
        .map_err(|_| "decrypt failed (wrong key or tampered file)".to_string())
        .and_then(|pt| {
            String::from_utf8(pt).map_err(|_| "decrypted plaintext not utf-8".to_string())
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> String {
        std::env::temp_dir()
            .join(format!("ismail-vault-{name}-{}", std::process::id()))
            .to_str()
            .unwrap()
            .to_string()
    }

    #[test]
    fn roundtrip_and_key_mode() {
        let p = tmp("key");
        let key = load_or_create_key(&p).unwrap();
        assert_eq!(key.len(), KEY_LEN);
        // second load returns the same key, never rotates it
        assert_eq!(load_or_create_key(&p).unwrap(), key);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&p).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
        let json = r#"{"host1":"imap.example.org","password1":"hunter2"}"#;
        let blob = encrypt_blob(&key, 7, json);
        assert!(!blob.contains("hunter2"));
        assert_eq!(decrypt_blob(&key, 7, &blob).unwrap(), json);
        std::fs::remove_file(&p).ok();
    }

    #[test]
    fn tamper_and_wrong_key_and_wrong_id_fail() {
        let key = load_or_create_key(&tmp("k2")).unwrap();
        let blob = encrypt_blob(&key, 1, r#"{"a":1}"#);
        let other = load_or_create_key(&tmp("k3")).unwrap();
        assert!(decrypt_blob(&other, 1, &blob).is_err());
        assert!(decrypt_blob(&key, 2, &blob).is_err());
        // flip one base64 char in the ciphertext
        let mut bad = blob.clone();
        let c = bad.as_bytes()[30];
        let rep = if c == b'A' { 'B' } else { 'A' };
        bad.replace_range(30..31, &rep.to_string());
        assert!(decrypt_blob(&key, 1, &bad).is_err());
        std::fs::remove_file(tmp("k2")).ok();
        std::fs::remove_file(tmp("k3")).ok();
    }
}
