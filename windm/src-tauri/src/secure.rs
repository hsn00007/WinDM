//! Small secrets kept on disk (a download's browser cookies, owner's §21): encrypted with
//! Windows' own per-user protection (DPAPI, `CryptProtectData`): only this Windows user on
//! this PC can read them back. https://learn.microsoft.com/windows/win32/api/dpapi/nf-dpapi-cryptprotectdata
//! On Linux: encrypted with a key kept in the Secret Service (below). Elsewhere: readable only by its owner.

#[cfg(windows)]
pub fn protect(data: &[u8]) -> Option<Vec<u8>> {
    use windows::Win32::Foundation::{LocalFree, HLOCAL};
    use windows::Win32::Security::Cryptography::{CryptProtectData, CRYPT_INTEGER_BLOB};
    let input = CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_ptr() as *mut u8 };
    let mut out = CRYPT_INTEGER_BLOB::default();
    unsafe {
        CryptProtectData(&input, windows::core::PCWSTR::null(), None, None, None, 0, &mut out).ok()?;
        let bytes = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        LocalFree(Some(HLOCAL(out.pbData as _)));
        Some(bytes)
    }
}

#[cfg(windows)]
pub fn unprotect(data: &[u8]) -> Option<Vec<u8>> {
    use windows::Win32::Foundation::{LocalFree, HLOCAL};
    use windows::Win32::Security::Cryptography::{CryptUnprotectData, CRYPT_INTEGER_BLOB};
    let input = CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_ptr() as *mut u8 };
    let mut out = CRYPT_INTEGER_BLOB::default();
    unsafe {
        CryptUnprotectData(&input, None, None, None, None, 0, &mut out).ok()?;
        let bytes = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        LocalFree(Some(HLOCAL(out.pbData as _)));
        Some(bytes)
    }
}

/// Linux: encrypted (ChaCha20-Poly1305, https://datatracker.ietf.org/doc/html/rfc8439) with a key of WinDM's own kept
/// in the desktop's Secret Service, so, like DPAPI, only this user's unlocked session can read the files back. Without
/// a Secret Service (a bare window manager) the file is written readable only by its owner, as before.
#[cfg(target_os = "linux")]
mod linux_key {
    use chacha20poly1305::aead::{Aead, AeadCore, KeyInit, OsRng};
    use chacha20poly1305::{ChaCha20Poly1305, Key, Nonce};
    use std::sync::OnceLock;

    /// Start of an encrypted file: "WDMK1", then a 12-byte nonce, then the sealed data.
    pub const MAGIC: &[u8] = b"WDMK1";
    static KEY: OnceLock<[u8; 32]> = OnceLock::new();

    fn key() -> Option<[u8; 32]> {
        use base64::Engine as _;
        if let Some(k) = KEY.get() {
            return Some(*k);
        }
        let b64 = base64::engine::general_purpose::STANDARD;
        let k: [u8; 32] = match crate::sys::linux::secret_get("file-key") {
            Some(s) => b64.decode(s.trim()).ok()?.try_into().ok()?,
            None => {
                let k: [u8; 32] = ChaCha20Poly1305::generate_key(&mut OsRng).into();
                crate::sys::linux::secret_set("file-key", &b64.encode(k)).map_err(|e| tracing::warn!("cookies key: {e}")).ok()?;
                k
            }
        };
        Some(*KEY.get_or_init(|| k))
    }

    pub fn seal(data: &[u8]) -> Option<Vec<u8>> {
        let cipher = ChaCha20Poly1305::new(Key::from_slice(&key()?));
        let nonce = ChaCha20Poly1305::generate_nonce(&mut OsRng);
        let sealed = cipher.encrypt(&nonce, data).ok()?;
        Some([MAGIC, nonce.as_slice(), &sealed].concat())
    }

    pub fn open(data: &[u8]) -> Option<Vec<u8>> {
        let rest = data.strip_prefix(MAGIC)?;
        if rest.len() < 12 {
            return None;
        }
        let cipher = ChaCha20Poly1305::new(Key::from_slice(&key()?));
        cipher.decrypt(Nonce::from_slice(&rest[..12]), &rest[12..]).ok()
    }
}

#[cfg(target_os = "linux")]
pub fn protect(data: &[u8]) -> Option<Vec<u8>> {
    Some(linux_key::seal(data).unwrap_or_else(|| data.to_vec()))
}

#[cfg(target_os = "linux")]
pub fn unprotect(data: &[u8]) -> Option<Vec<u8>> {
    if data.starts_with(linux_key::MAGIC) {
        linux_key::open(data)
    } else {
        Some(data.to_vec())
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
pub fn protect(data: &[u8]) -> Option<Vec<u8>> {
    Some(data.to_vec())
}

#[cfg(not(any(windows, target_os = "linux")))]
pub fn unprotect(data: &[u8]) -> Option<Vec<u8>> {
    Some(data.to_vec())
}

/// Write a secret to `path` (encrypted on Windows; owner-only permissions elsewhere).
pub fn save(path: &std::path::Path, data: &[u8]) -> Option<()> {
    std::fs::create_dir_all(path.parent()?).ok()?;
    std::fs::write(path, protect(data)?).ok()?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).ok()?;
    }
    Some(())
}

pub fn load(path: &std::path::Path) -> Option<Vec<u8>> {
    unprotect(&std::fs::read(path).ok()?)
}

#[cfg(all(test, target_os = "linux"))]
mod linux_tests {
    /// Needs a running Secret Service (GNOME Keyring / KWallet): `cargo test -p windm secure -- --ignored`.
    #[test]
    #[ignore]
    fn a_secret_file_is_encrypted_and_reads_back() {
        let path = std::env::temp_dir().join(format!("windm-secure-{}.bin", std::process::id()));
        super::save(&path, b"cookie: sessionid=secret-123").unwrap();
        let raw = std::fs::read(&path).unwrap();
        assert!(raw.starts_with(b"WDMK1"), "not encrypted");
        assert!(!raw.windows(10).any(|w| w == b"secret-123"));
        assert_eq!(super::load(&path).unwrap(), b"cookie: sessionid=secret-123");
        let _ = std::fs::remove_file(path);
    }

    #[test]
    #[ignore]
    fn the_proxy_login_is_kept_in_the_keyring() {
        crate::credentials::save_proxy_login("me", "pa55").unwrap();
        assert_eq!(crate::credentials::proxy_login(), Some(("me".to_string(), "pa55".to_string())));
        crate::credentials::save_proxy_login("", "").unwrap();
        assert_eq!(crate::credentials::proxy_login(), None);
    }
}
