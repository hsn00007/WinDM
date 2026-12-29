//! Settings that act on Windows itself (owner, 2026-11-29 final Settings design):
//! - Start with Windows: a value in the current user's Run key that starts WinDM hidden in the tray (`--tray`).
//!   https://learn.microsoft.com/windows/win32/setupapi/run-and-runonce-registry-keys
//!   Since #22 (owner, 2026-12-19) the switch follows Windows Settings › Apps › Startup, which keeps its own on/off per
//!   app in `StartupApproved\Run` (first byte even = on, odd = off; a missing value counts as on). WinDM reads it, so
//!   both show the same, and never turns back on what was turned off there. Turning WinDM's switch off keeps WinDM in
//!   Windows' list, as Off (owner's choice), so it can be turned on again in either place.
//! - Keep the PC awake: while something downloads, a thread of its own tells Windows the system is needed
//!   (SetThreadExecutionState, ES_CONTINUOUS | ES_SYSTEM_REQUIRED; the screen may still turn off), and lets go again
//!   when nothing downloads. https://learn.microsoft.com/windows/win32/api/winbase/nf-winbase-setthreadexecutionstate
//! Linux (start at login, keep awake): `sys::linux`.

#[cfg(windows)]
const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
#[cfg(windows)]
const APPROVED_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
#[cfg(windows)]
const RUN_NAME: &str = "WinDM";
/// The argument that starts WinDM hidden (main.rs).
pub const TRAY_ARG: &str = "--tray";

/// Windows' Startup toggle from its `StartupApproved` bytes: none, or a first byte that is even, means on.
#[cfg_attr(not(windows), allow(dead_code))]
fn approved_on(bytes: Option<&[u8]>) -> bool {
    bytes.and_then(|b| b.first()).is_none_or(|b| b & 1 == 0)
}

/// The `StartupApproved` bytes Windows writes itself: 02 = on; 03 and the time it was turned off = off.
#[cfg_attr(not(windows), allow(dead_code))]
fn approved_bytes(on: bool, now_filetime: u64) -> [u8; 12] {
    let mut b = [0u8; 12];
    b[0] = if on { 2 } else { 3 };
    if !on {
        b[4..].copy_from_slice(&now_filetime.to_le_bytes());
    }
    b
}

/// Whether Windows will start WinDM at sign-in: it's in the Run key and on in Settings › Apps › Startup.
/// `None` when it can't be told (not Windows).
pub fn starts_with_windows() -> Option<bool> {
    #[cfg(windows)]
    {
        if reg::get(RUN_KEY, RUN_NAME).is_none() {
            return Some(false);
        }
        Some(approved_on(reg::get(APPROVED_KEY, RUN_NAME).as_deref()))
    }
    #[cfg(target_os = "linux")]
    return Some(crate::sys::linux::starts_at_login());
    #[cfg(not(any(windows, target_os = "linux")))]
    None
}

/// The switch in WinDM's Settings changed: the Run value points at this WinDM, and Windows' Startup toggle is set to
/// match (on, or off with WinDM kept in its list).
pub fn set_start_with_windows(on: bool) {
    #[cfg(windows)]
    {
        write_run_value();
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() / 100).unwrap_or(0) as u64;
        // FILETIME counts 100 ns from 1601; the Unix clock from 1970.
        reg::set_binary(APPROVED_KEY, RUN_NAME, &approved_bytes(on, now + 116_444_736_000_000_000));
    }
    #[cfg(target_os = "linux")]
    crate::sys::linux::set_start_at_login(on);
    #[cfg(not(any(windows, target_os = "linux")))]
    let _ = on;
}

/// At every start: if WinDM is in Windows' Startup list, its Run value points at this WinDM (it may have been installed
/// somewhere else since). The on/off toggle stays as it is.
pub fn refresh_run_value() {
    #[cfg(windows)]
    if reg::get(RUN_KEY, RUN_NAME).is_some() {
        write_run_value();
    }
    #[cfg(target_os = "linux")]
    crate::sys::linux::refresh_autostart();
}

#[cfg(windows)]
fn write_run_value() {
    if let Ok(exe) = std::env::current_exe() {
        reg::set_string(RUN_KEY, RUN_NAME, &format!("\"{}\" {TRAY_ARG}", exe.display()));
    }
}

/// The current user's registry (HKCU), through the Windows API.
#[cfg(windows)]
mod reg {
    use windows::core::{HSTRING, PCWSTR};
    use windows::Win32::System::Registry::{RegGetValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_BINARY, REG_SZ, RRF_RT_ANY};

    /// A value's bytes, or `None` when it (or its key) doesn't exist.
    pub fn get(key: &str, name: &str) -> Option<Vec<u8>> {
        let (k, n) = (HSTRING::from(key), HSTRING::from(name));
        let mut size = 0u32;
        unsafe {
            if RegGetValueW(HKEY_CURRENT_USER, PCWSTR(k.as_ptr()), PCWSTR(n.as_ptr()), RRF_RT_ANY, None, None, Some(&mut size)).is_err() {
                return None;
            }
            let mut buf = vec![0u8; size as usize];
            if RegGetValueW(HKEY_CURRENT_USER, PCWSTR(k.as_ptr()), PCWSTR(n.as_ptr()), RRF_RT_ANY, None, Some(buf.as_mut_ptr().cast()), Some(&mut size)).is_err() {
                return None;
            }
            buf.truncate(size as usize);
            Some(buf)
        }
    }

    pub fn set_string(key: &str, name: &str, value: &str) {
        let wide: Vec<u16> = value.encode_utf16().chain(std::iter::once(0)).collect();
        set(key, name, REG_SZ.0, wide.as_ptr().cast(), (wide.len() * 2) as u32);
    }

    pub fn set_binary(key: &str, name: &str, value: &[u8]) {
        set(key, name, REG_BINARY.0, value.as_ptr().cast(), value.len() as u32);
    }

    fn set(key: &str, name: &str, kind: u32, data: *const core::ffi::c_void, len: u32) {
        let (k, n) = (HSTRING::from(key), HSTRING::from(name));
        let r = unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, PCWSTR(k.as_ptr()), PCWSTR(n.as_ptr()), kind, Some(data), len) };
        if r.is_err() {
            tracing::warn!("couldn't write {key}\\{name}: {r:?}");
        }
    }
}

/// Checks every 20 s whether to keep the PC awake; `busy` says whether something downloads and the setting is on.
pub fn spawn_keep_awake(busy: impl Fn() -> bool + Send + 'static) {
    std::thread::spawn(move || {
        let mut held = false;
        loop {
            let want = busy();
            if want != held {
                hold(want);
                held = want;
            }
            std::thread::sleep(std::time::Duration::from_secs(20));
        }
    });
}

#[cfg(windows)]
fn hold(on: bool) {
    use windows::Win32::System::Power::{SetThreadExecutionState, ES_CONTINUOUS, ES_SYSTEM_REQUIRED};
    unsafe {
        SetThreadExecutionState(if on { ES_CONTINUOUS | ES_SYSTEM_REQUIRED } else { ES_CONTINUOUS });
    }
}

#[cfg(target_os = "linux")]
fn hold(on: bool) {
    crate::sys::linux::keep_awake(on);
}

#[cfg(not(any(windows, target_os = "linux")))]
fn hold(_on: bool) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_windows_startup_toggle() {
        // Values seen on the owner's PC (2026-12-19): 02… = on, 03… + time = off.
        assert!(approved_on(Some(&[2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0])));
        assert!(!approved_on(Some(&[3, 0, 0, 0, 0x31, 0x29, 0xEB, 0xCF, 0xED, 0x11, 0xDD, 0x01])));
        assert!(approved_on(Some(&[6, 0, 0, 0])));
        assert!(approved_on(None));
        assert!(approved_on(Some(&[])));
    }

    #[test]
    fn writes_what_windows_writes() {
        assert_eq!(approved_bytes(true, 123), [2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        let off = approved_bytes(false, 0x01DD_11ED_CFEB_2931);
        assert_eq!(off, [3, 0, 0, 0, 0x31, 0x29, 0xEB, 0xCF, 0xED, 0x11, 0xDD, 0x01]);
        assert!(!approved_on(Some(&off)));
    }
}
