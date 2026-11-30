//! Settings that act on Windows itself (owner, 2026-11-29 final Settings design):
//! - Start with Windows: a value in the current user's Run key that starts WinDM hidden in the tray (`--tray`).
//!   https://learn.microsoft.com/windows/win32/setupapi/run-and-runonce-registry-keys
//! - Keep the PC awake: while something downloads, a thread of its own tells Windows the system is needed
//!   (SetThreadExecutionState, ES_CONTINUOUS | ES_SYSTEM_REQUIRED; the screen may still turn off), and lets go again
//!   when nothing downloads. https://learn.microsoft.com/windows/win32/api/winbase/nf-winbase-setthreadexecutionstate

const RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_NAME: &str = "WinDM";
/// The argument that starts WinDM hidden (main.rs).
pub const TRAY_ARG: &str = "--tray";

/// Adds or removes the Run value. Called when the setting changes and at every start (the exe may have moved).
pub fn set_start_with_windows(on: bool) {
    if !cfg!(windows) {
        return;
    }
    let Ok(exe) = std::env::current_exe() else { return };
    let mut cmd = std::process::Command::new("reg.exe");
    if on {
        cmd.args(["add", RUN_KEY, "/v", RUN_NAME, "/t", "REG_SZ", "/f", "/d"]).arg(format!("\"{}\" {TRAY_ARG}", exe.display()));
    } else {
        cmd.args(["delete", RUN_KEY, "/v", RUN_NAME, "/f"]);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let _ = cmd.stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status();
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

#[cfg(not(windows))]
fn hold(_on: bool) {}
