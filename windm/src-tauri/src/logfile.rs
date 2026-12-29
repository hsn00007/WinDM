//! Settings › Advanced › Log file (owner, 2026-11-29): a plain text file of what WinDM did, for finding problems.
//! The same lines as the Activity and Error lists. Links keep their path but never a login or anything after "?"
//! (row 15, owner: the full link; `errors::clean_links`). At most 5 files of 5 MB:
//! `windm.log` and older `windm.1.log` … `windm.4.log`. Folder: %APPDATA%\WinDM\logs.
use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;

const MAX_BYTES: u64 = 5 * 1024 * 1024;
const FILES: usize = 5;
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

pub fn folder() -> PathBuf {
    crate::engine::data_dir().join("logs")
}

fn file(n: usize) -> PathBuf {
    folder().join(if n == 0 { "windm.log".to_string() } else { format!("windm.{n}.log") })
}

/// One line: local time, area, site, message.
pub fn line(area: &str, site: &str, message: &str) {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let _ = std::fs::create_dir_all(folder());
    if std::fs::metadata(file(0)).is_ok_and(|m| m.len() >= MAX_BYTES) {
        let _ = std::fs::remove_file(file(FILES - 1));
        for n in (0..FILES - 1).rev() {
            let _ = std::fs::rename(file(n), file(n + 1));
        }
    }
    let when = chrono::Local::now().format("%Y-%m-%d %H:%M:%S");
    let text = format!("{when}  {area:<12} {site}  {}\n", message.replace(['\r', '\n'], " "));
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(file(0)) {
        let _ = f.write_all(text.as_bytes());
    }
}
