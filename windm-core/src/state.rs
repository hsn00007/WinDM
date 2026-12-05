use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

use crate::error::Result;

/// One contiguous byte range of the target file, and how much of it we've
/// already written. `downloaded` is relative to `start`: the next request
/// for this segment resumes at `start + downloaded`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Segment {
    pub index: usize,
    pub start: u64,
    pub end: u64, // inclusive; u64::MAX = until the server ends the stream (size unknown)
    pub downloaded: u64,
    /// Only for a size-unknown segment (`end == u64::MAX`): the server ended the stream cleanly, so it's done.
    /// Its length can't say that (launch review H1: `u64::MAX + 1` wrapped to 0, so a paused half file counted as
    /// complete on resume).
    #[serde(default)]
    pub finished: bool,
}

impl Segment {
    /// The segment's size; `u64::MAX` when the size is unknown.
    #[allow(clippy::len_without_is_empty)] // a segment is never empty: end >= start
    pub fn len(&self) -> u64 {
        self.end.saturating_sub(self.start).saturating_add(1)
    }

    pub fn remaining(&self) -> u64 {
        self.len().saturating_sub(self.downloaded)
    }

    pub fn is_done(&self) -> bool {
        if self.end == u64::MAX {
            return self.finished;
        }
        self.downloaded >= self.len()
    }
}

/// Everything needed to resume a download later. Unfinished downloads live in a hidden `.windm` folder inside the
/// save folder (owner, FEEDBACK #42): the half file as `.windm/<name>` and this state as `.windm/<name>.windm.json`;
/// the finished file is moved out to `<output>` (a rename, same drive).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DownloadState {
    pub url: String,
    pub output_path: PathBuf,
    pub total_size: Option<u64>,
    pub supports_range: bool,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
    pub segments: Vec<Segment>,
    /// Connections working at the last save (only shown while downloading). Pieces outnumber connections: a
    /// connection that finishes early takes half of another piece, so the piece count only grows.
    #[serde(default)]
    pub active: usize,
}

/// The hidden folder unfinished downloads of `output_path`'s folder live in.
pub fn work_dir_for(output_path: &Path) -> PathBuf {
    output_path.parent().unwrap_or(Path::new(".")).join(".windm")
}

/// Where the half-done file of `output_path` is written.
pub fn part_path_for(output_path: &Path) -> PathBuf {
    work_dir_for(output_path).join(output_path.file_name().unwrap_or_default())
}

/// Creates the hidden `.windm` folder for `output_path` and returns it.
pub fn make_work_dir(output_path: &Path) -> Result<PathBuf> {
    work_dir_in(output_path.parent().unwrap_or(Path::new(".")))
}

/// Creates the hidden `.windm` folder inside `folder` (hidden in Explorer on Windows) and returns it.
pub fn work_dir_in(folder: &Path) -> Result<PathBuf> {
    let dir = folder.join(".windm");
    if !dir.is_dir() {
        std::fs::create_dir_all(&dir)?;
        hide(&dir);
    }
    Ok(dir)
}

/// Removes the `.windm` folder once nothing is left in it.
pub fn remove_work_dir_if_empty(output_path: &Path) {
    let _ = std::fs::remove_dir(work_dir_for(output_path)); // fails (and stays) while not empty
}

/// Moves the finished half file to `output_path` and drops its state.
pub fn finish_part(output_path: &Path) -> Result<()> {
    let part = part_path_for(output_path);
    if part.exists() {
        // On the disk before it's called finished: a power cut right after must not leave holes in it (launch
        // review H2).
        std::fs::OpenOptions::new().write(true).open(&part)?.sync_all()?;
        if let Err(e) = std::fs::rename(&part, output_path) {
            // A player opened the file while it downloaded ("Play", Round E) and holds it without letting it move:
            // give the finished file its real name as a second name (a hard link, same data, no copy) and drop the
            // hidden one once the player lets go.
            if !in_use(&e) || output_path.exists() {
                return Err(e.into());
            }
            std::fs::hard_link(&part, output_path)?;
            let out = output_path.to_path_buf();
            std::thread::spawn(move || {
                for _ in 0..(12 * 360) {
                    if std::fs::remove_file(&part).is_ok() || !part.exists() {
                        remove_work_dir_if_empty(&out);
                        return;
                    }
                    std::thread::sleep(std::time::Duration::from_secs(10));
                }
            });
        }
    }
    DownloadState::clear(output_path)
}

/// Windows' "used by another process" (32) or "access denied" (5, a file open without delete sharing).
fn in_use(e: &std::io::Error) -> bool {
    cfg!(windows) && matches!(e.raw_os_error(), Some(32) | Some(5))
}

#[cfg(windows)]
fn hide(dir: &Path) {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{SetFileAttributesW, FILE_ATTRIBUTE_HIDDEN};
    let wide: Vec<u16> = dir.as_os_str().encode_wide().chain(Some(0)).collect();
    // SAFETY: `wide` is a NUL-terminated path that lives for the call.
    unsafe { SetFileAttributesW(wide.as_ptr(), FILE_ATTRIBUTE_HIDDEN) };
}

#[cfg(not(windows))]
fn hide(_dir: &Path) {}

/// The state file's ending, and the one it had before the rename (v1.9.13, phase 8). The old name is still read so
/// downloads paused under it resume. shortcut: kept while the owner still has downloads paused before v1.9.13
/// (6 such files on 2026-11-30); drop `OLD_STATE_EXT` once they are finished or removed.
const STATE_EXT: &str = ".windm.json";
const OLD_STATE_EXT: &str = ".oxidm.json";

fn with_ext(path: &Path, ext: &str) -> PathBuf {
    let mut p = path.as_os_str().to_owned();
    p.push(ext);
    PathBuf::from(p)
}

impl DownloadState {
    pub fn state_path_for(output_path: &Path) -> PathBuf {
        with_ext(&part_path_for(output_path), STATE_EXT)
    }

    /// Where a download paused before the rename keeps its state.
    fn old_state_path_for(output_path: &Path) -> PathBuf {
        with_ext(&part_path_for(output_path), OLD_STATE_EXT)
    }

    pub fn load(output_path: &Path) -> Result<Option<Self>> {
        let state_path = Self::state_path_for(output_path);
        let old = Self::old_state_path_for(output_path);
        if !state_path.exists() && old.exists() {
            // Paused before the rename (v1.9.13): same folder, new name.
            std::fs::rename(&old, &state_path)?;
        }
        if !state_path.exists() {
            // A download started before the hidden folder (v1.7): move its half file and state in.
            let legacy = with_ext(output_path, OLD_STATE_EXT);
            if !legacy.exists() {
                return Ok(None);
            }
            make_work_dir(output_path)?;
            if output_path.exists() {
                std::fs::rename(output_path, part_path_for(output_path))?;
            }
            std::fs::rename(&legacy, &state_path)?;
        }
        let bytes = std::fs::read(&state_path)?;
        let state: DownloadState = serde_json::from_slice(&bytes)?;
        Ok(Some(state))
    }

    pub fn save(&self) -> Result<()> {
        let state_path = Self::state_path_for(&self.output_path);
        // A tmp name of its own per save: the checkpoint task and the final save on
        // Pause can overlap, and a shared name made one rename fail (FEEDBACK #6).
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let tmp_path = {
            let mut p = state_path.as_os_str().to_owned();
            p.push(format!(".{}.{n}.tmp", std::process::id()));
            PathBuf::from(p)
        };
        let bytes = serde_json::to_vec_pretty(self)?;
        make_work_dir(&self.output_path)?;
        std::fs::write(&tmp_path, bytes)?;
        if let Err(e) = std::fs::rename(&tmp_path, &state_path) {
            let _ = std::fs::remove_file(&tmp_path); // unique names would otherwise pile up
            return Err(e.into());
        }
        Ok(())
    }

    pub fn clear(output_path: &Path) -> Result<()> {
        let state_path = Self::state_path_for(output_path);
        if state_path.exists() {
            std::fs::remove_file(state_path)?;
        }
        let _ = std::fs::remove_file(Self::old_state_path_for(output_path)); // one left from before the rename
        remove_work_dir_if_empty(output_path);
        Ok(())
    }

    pub fn total_downloaded(&self) -> u64 {
        self.segments.iter().map(|s| s.downloaded).sum()
    }

    pub fn is_complete(&self) -> bool {
        self.segments.iter().all(|s| s.is_done())
    }

    /// True if this saved state can be reused for `url`/`output_path` as-is.
    pub fn matches(&self, url: &str, output_path: &Path) -> bool {
        self.url == url && self.output_path == output_path
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Round E: a player opened the half file without delete sharing; finishing must still give the file its name.
    #[cfg(windows)]
    #[test]
    fn finishing_while_a_player_holds_the_file_links_it() {
        use std::io::Read;
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::{FILE_SHARE_READ, FILE_SHARE_WRITE};
        let dir = std::env::temp_dir().join(format!("windm-held-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let out = dir.join("film.mp4");
        make_work_dir(&out).unwrap();
        let part = part_path_for(&out);
        std::fs::write(&part, b"all the bytes").unwrap();
        let mut player = std::fs::OpenOptions::new().read(true).share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE).open(&part).unwrap();
        finish_part(&out).unwrap();
        assert_eq!(std::fs::read(&out).unwrap(), b"all the bytes");
        let mut seen = String::new();
        player.read_to_string(&mut seen).unwrap();
        assert_eq!(seen, "all the bytes");
        drop(player);
        for _ in 0..30 {
            if !part.exists() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(500));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    // FEEDBACK #6: the 500 ms checkpoint and the final save on Pause wrote the same
    // `.tmp` file; the loser's rename failed ("cannot find the file") and the
    // download was marked Failed.
    #[test]
    fn concurrent_saves_never_fail() {
        let dir = std::env::temp_dir().join(format!("windm-state-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let state = DownloadState {
            url: "http://x/f".into(),
            output_path: dir.join("f.bin"),
            total_size: Some(10),
            supports_range: true,
            etag: None,
            last_modified: None,
            segments: vec![Segment { index: 0, start: 0, end: 9, downloaded: 3, finished: false }],
            active: 0,
        };
        let handles: Vec<_> = (0..8)
            .map(|_| {
                let s = state.clone();
                std::thread::spawn(move || (0..50).map(|_| s.save()).filter(|r| r.is_err()).count())
            })
            .collect();
        let failures: usize = handles.into_iter().map(|h| h.join().unwrap()).sum();
        let loaded = DownloadState::load(&state.output_path).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(failures, 0);
        assert_eq!(loaded.unwrap().total_downloaded(), 3);
    }
}
