//! The proxy's user name and password in Windows' own password store (Credential Manager), owner's choice
//! (Round H, 2026-11-30): never in settings.json. One generic credential, "WinDM proxy", for this Windows user.
//! On Linux: the desktop's Secret Service (`sys::linux`).

#[cfg_attr(not(windows), allow(dead_code))]
const TARGET: &str = "WinDM proxy";

#[cfg(windows)]
mod imp {
    use super::TARGET;
    use windows::core::{HSTRING, PWSTR};
    use windows::Win32::Security::Credentials::{CredDeleteW, CredFree, CredReadW, CredWriteW, CREDENTIALW, CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC};

    pub fn save(user: &str, password: &str) -> Result<(), String> {
        let target = HSTRING::from(TARGET);
        let mut user_w: Vec<u16> = user.encode_utf16().chain(Some(0)).collect();
        let mut blob: Vec<u8> = password.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let cred = CREDENTIALW {
            Type: CRED_TYPE_GENERIC,
            TargetName: PWSTR(target.as_ptr() as *mut u16),
            UserName: PWSTR(user_w.as_mut_ptr()),
            CredentialBlobSize: blob.len() as u32,
            CredentialBlob: blob.as_mut_ptr(),
            Persist: CRED_PERSIST_LOCAL_MACHINE,
            ..Default::default()
        };
        // SAFETY: every pointer in `cred` points into buffers that live until this call returns.
        let r = unsafe { CredWriteW(&cred, 0) };
        blob.iter_mut().for_each(|b| *b = 0);
        r.map_err(|e| format!("Windows couldn't save it: {e}"))
    }

    pub fn load() -> Option<(String, String)> {
        let target = HSTRING::from(TARGET);
        let mut p: *mut CREDENTIALW = std::ptr::null_mut();
        // SAFETY: CredReadW fills `p` with a buffer Windows owns; it is read, then freed with CredFree.
        unsafe {
            CredReadW(&target, CRED_TYPE_GENERIC, None, &mut p).ok()?;
            let c = &*p;
            let user = if c.UserName.is_null() { String::new() } else { c.UserName.to_string().unwrap_or_default() };
            let bytes = std::slice::from_raw_parts(c.CredentialBlob, c.CredentialBlobSize as usize);
            let units: Vec<u16> = bytes.chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]])).collect();
            let password = String::from_utf16_lossy(&units);
            CredFree(p as *const _);
            Some((user, password))
        }
    }

    pub fn delete() {
        let target = HSTRING::from(TARGET);
        // SAFETY: plain call with a NUL-terminated name.
        let _ = unsafe { CredDeleteW(&target, CRED_TYPE_GENERIC, None) };
    }
}

/// Linux: one Secret Service entry (service "WinDM", name "proxy") holding the user name and password.
#[cfg(target_os = "linux")]
mod imp {
    use crate::sys::linux;

    pub fn save(user: &str, password: &str) -> Result<(), String> {
        linux::secret_set("proxy", &serde_json::json!({ "user": user, "password": password }).to_string())
    }

    pub fn load() -> Option<(String, String)> {
        let v: serde_json::Value = serde_json::from_str(&linux::secret_get("proxy")?).ok()?;
        Some((v["user"].as_str()?.to_string(), v["password"].as_str().unwrap_or("").to_string()))
    }

    pub fn delete() {
        linux::secret_delete("proxy");
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
mod imp {
    pub fn save(_: &str, _: &str) -> Result<(), String> {
        Err("Only on Windows".into())
    }
    pub fn load() -> Option<(String, String)> {
        None
    }
    pub fn delete() {}
}

/// 6.13's answer under the password box (not logged, `commands::tasks::engine_words`).
pub const USER_FOR_PASSWORD: &str = "Type the user name for this password too. A password alone isn't saved.";

/// Why a proxy login can't be saved as typed, or None. `typed_password` is the password box as typed (empty = keep
/// the saved one).
pub fn login_problem(user: &str, typed_password: &str) -> Option<&'static str> {
    // 6.13: an empty user name means "remove the login", which dropped a password typed alone without a word.
    (user.trim().is_empty() && !typed_password.is_empty()).then_some(USER_FOR_PASSWORD)
}

#[cfg(test)]
mod login_tests {
    /// 6.13: a password typed without a user name was dropped ("Removed"); now it says what's missing.
    #[test]
    fn fix_6_13_a_password_without_a_user_name_is_refused() {
        assert!(super::login_problem("", "secret").is_some());
        assert!(super::login_problem("   ", "secret").is_some());
        // Unchanged: a user name with or without a new password saves, and both empty removes the login.
        assert_eq!(super::login_problem("me", "secret"), None);
        assert_eq!(super::login_problem("me", ""), None);
        assert_eq!(super::login_problem("", ""), None);
    }
}

/// Saves the proxy login; an empty user name removes it.
pub fn save_proxy_login(user: &str, password: &str) -> Result<(), String> {
    if user.trim().is_empty() {
        imp::delete();
        return Ok(());
    }
    imp::save(user.trim(), password)
}

pub fn proxy_login() -> Option<(String, String)> {
    imp::load().filter(|(u, _)| !u.is_empty())
}
