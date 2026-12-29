use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

use crate::error::{Result, WindmError};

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

/// Makes the hidden folder of `output_path` and runs `create`, which puts a file in it. Another download in the same
/// folder removes the folder when it finishes and finds it empty (`remove_work_dir_if_empty`); if that happens between
/// the two steps, `create` finds no folder ("path not found", os error 3, I-10): make it again and try again. Once a
/// file is in it the folder is no longer empty, so it stays.
/// On Windows a folder that was just removed can stay "delete pending" for a moment (while a handle to it is still
/// open): it still looks there, but making it or a file in it answers "access denied" (os error 5, STATUS_DELETE_PENDING
/// underneath). That also means "try again", after a tiny pause; a real "access denied" still fails after ~40 ms with
/// its own error.
/// The cause of both (I-10, third time): a removal can stop half-way, the folder already marked "delete" but not yet
/// gone, for as long as the PC is busy, and every download meanwhile failed (os error 5, or 183 from making the
/// folder). So making the folder plus the first file in it, and removing it, never overlap (`WORK_DIRS`).
pub fn in_work_dir<T>(output_path: &Path, mut create: impl FnMut() -> std::io::Result<T>) -> Result<T> {
    let mut tries = 0;
    loop {
        let made = {
            let _using = WORK_DIRS.read().unwrap_or_else(|e| e.into_inner());
            make_work_dir(output_path).and_then(|_| Ok(create()?))
        };
        match made {
            Err(WindmError::Io(e)) if e.kind() == std::io::ErrorKind::NotFound && tries < 20 => tries += 1,
            Err(WindmError::Io(e)) if delete_pending(&e) && tries < 20 => {
                tries += 1;
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
            r => return r,
        }
    }
}

/// What Windows answers for a folder being deleted ("access denied", os error 5). Never on other systems.
fn delete_pending(e: &std::io::Error) -> bool {
    cfg!(windows) && e.raw_os_error() == Some(5)
}

/// Held while a hidden folder is made and its first file put in (read, many at once) or while one is removed (write,
/// alone): a removal never happens between the two steps, nor a make while a removal is half done (I-10).
static WORK_DIRS: std::sync::RwLock<()> = std::sync::RwLock::new(());

/// Removes the `.windm` folder once nothing is left in it.
pub fn remove_work_dir_if_empty(output_path: &Path) {
    let _removing = WORK_DIRS.write().unwrap_or_else(|e| e.into_inner());
    let _ = std::fs::remove_dir(work_dir_for(output_path)); // fails (and stays) while not empty
}

/// T-16 (d): how often, and how long apart, a finished file another program holds is tried again (a virus scanner
/// checks a new file for a few seconds; ~30 s in all).
const LOCK_TRIES: u32 = if cfg!(test) { 3 } else { 30 };
const LOCK_WAIT: std::time::Duration = std::time::Duration::from_secs(1);

/// Runs `step` again while another program holds the file (`in_use`), [`LOCK_TRIES`] times [`LOCK_WAIT`] apart; then
/// a file still held is [`WindmError::FileLocked`] (T-16 d).
pub fn waiting_for_lock<T>(mut step: impl FnMut() -> std::io::Result<T>) -> Result<T> {
    let mut tries = 0;
    loop {
        match step() {
            Err(e) if in_use(&e) && tries < LOCK_TRIES => {
                tries += 1;
                std::thread::sleep(LOCK_WAIT);
            }
            Err(e) if in_use(&e) => return Err(WindmError::FileLocked),
            r => return Ok(r?),
        }
    }
}

/// Moves the finished half file to `output_path` and drops its state.
pub fn finish_part(output_path: &Path) -> Result<()> {
    let part = part_path_for(output_path);
    if part.exists() {
        // A virus scanner (or a backup / sync tool) may hold the new file without sharing for a moment: wait for it
        // (T-16 d). Only "in use" waits; any other error fails at once as before.
        waiting_for_lock(|| move_part(&part, output_path))?;
    } else if !output_path.exists() {
        // Full test N-8: no half file and no finished file means the file was deleted while it downloaded (its
        // folder was removed). Never call that finished; forget the resume state so Retry starts over.
        let _ = DownloadState::clear(output_path);
        remove_work_dir_if_empty(output_path);
        return Err(crate::WindmError::FileRemoved);
    }
    DownloadState::clear(output_path)
}

/// One try at giving the finished half file `part` its name `output_path`.
fn move_part(part: &Path, output_path: &Path) -> std::io::Result<()> {
        // On the disk before it's called finished: a power cut right after must not leave holes in it (launch
        // review H2).
        std::fs::OpenOptions::new().write(true).open(part)?.sync_all()?;
        if let Err(e) = std::fs::rename(part, output_path) {
            // A player opened the file while it downloaded ("Play", Round E) and holds it without letting it move:
            // give the finished file its real name as a second name (a hard link, same data, no copy) and drop the
            // hidden one once the player lets go.
            if !in_use(&e) || output_path.exists() {
                return Err(e);
            }
            std::fs::hard_link(part, output_path)?;
            let part = part.to_path_buf();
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
    Ok(())
}

/// Windows' "used by another process" (32) or "access denied" (5, a file open without delete sharing).
fn in_use(e: &std::io::Error) -> bool {
    cfg!(windows) && matches!(e.raw_os_error(), Some(32) | Some(5))
}

#[cfg(windows)]
fn hide(dir: &Path) {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{SetFileAttributesW, FILE_ATTRIBUTE_HIDDEN};
    // A folder past Windows' old 260 limit (T-16 b) is only reached through its `\\?\` form.
    let long = (dir.as_os_str().len() >= 248).then(|| std::fs::canonicalize(dir).ok()).flatten();
    let dir = long.as_deref().unwrap_or(dir);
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
            in_work_dir(output_path, || {
                if output_path.exists() {
                    std::fs::rename(output_path, part_path_for(output_path))?;
                }
                std::fs::rename(&legacy, &state_path)
            })?;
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
        in_work_dir(&self.output_path, || std::fs::write(&tmp_path, &bytes))?;
        // Another program (a virus scanner, the search indexer) can hold the state file or the new one open for a
        // moment without letting it be replaced or moved: Windows answers "access denied" (5) or "in use" (32). Try
        // again for up to ~1 s instead of failing the save (a failed save on Pause failed the download).
        let mut tries = 0;
        loop {
            match std::fs::rename(&tmp_path, &state_path) {
                Ok(()) => return Ok(()),
                Err(e) if in_use(&e) && tries < 100 => {
                    tries += 1;
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
                Err(e) => {
                    let _ = std::fs::remove_file(&tmp_path); // unique names would otherwise pile up
                    return Err(e.into());
                }
            }
        }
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
        let dir = crate::test_dir::TempDir::new("windm-held");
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
    }

    // T-16 (d): a virus scanner opens the finished half file with no sharing at all (no read, write or delete for
    // anyone else) for a moment, right when WinDM moves it to its name. Finishing waits and then works.
    #[cfg(windows)]
    #[test]
    fn t16d_a_scanner_holding_the_file_for_a_moment_is_waited_for() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = crate::test_dir::TempDir::new("windm-t16d");
        let out = dir.join("setup.exe");
        make_work_dir(&out).unwrap();
        let part = part_path_for(&out);
        std::fs::write(&part, b"all the bytes").unwrap();
        let scanner = std::fs::OpenOptions::new().read(true).share_mode(0).open(&part).unwrap();
        let release = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(1500));
            drop(scanner);
        });
        finish_part(&out).unwrap();
        release.join().unwrap();
        assert_eq!(std::fs::read(&out).unwrap(), b"all the bytes");
        assert!(!part.exists());
    }

    // T-16 (d): a file that stays locked fails with its own error (plain words in the app); the half file and its
    // state stay, so Retry only has to finish it.
    #[cfg(windows)]
    #[test]
    fn t16d_a_file_that_stays_locked_fails_and_keeps_everything() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = crate::test_dir::TempDir::new("windm-t16d2");
        let out = dir.join("setup.exe");
        make_work_dir(&out).unwrap();
        let part = part_path_for(&out);
        std::fs::write(&part, b"all the bytes").unwrap();
        let state = DownloadState { url: "http://x/setup.exe".into(), output_path: out.clone(), total_size: Some(13), supports_range: true, etag: None, last_modified: None, segments: vec![], active: 0 };
        state.save().unwrap();
        let scanner = std::fs::OpenOptions::new().read(true).share_mode(0).open(&part).unwrap();
        assert!(matches!(finish_part(&out), Err(crate::WindmError::FileLocked)));
        assert!(part.exists() && !out.exists());
        assert!(DownloadState::load(&out).unwrap().is_some());
        drop(scanner);
        finish_part(&out).unwrap();
        assert_eq!(std::fs::read(&out).unwrap(), b"all the bytes");
    }

    // Full test N-8 (2026-12-28): the download's folder was deleted while it downloaded. The pieces kept writing into
    // the deleted half file, and finishing found no half file and said "complete" with no file on the disk.
    #[test]
    fn n8_finish_without_half_file_is_an_error_not_complete() {
        let dir = crate::test_dir::TempDir::new("windm-n8");
        let out = dir.join("gone.bin");
        make_work_dir(&out).unwrap();
        let part = part_path_for(&out);
        std::fs::write(&part, b"bytes").unwrap();
        std::fs::remove_file(&part).unwrap();
        assert!(matches!(finish_part(&out), Err(crate::WindmError::FileRemoved)));
        assert!(!out.exists());
        // The resume state is gone too, so Retry downloads the file again instead of "finishing" it once more.
        assert!(DownloadState::load(&out).unwrap().is_none());
    }

    // An already finished file (its half file renamed before) still finishes fine.
    #[test]
    fn n8_finish_when_the_file_is_already_there_is_fine() {
        let dir = crate::test_dir::TempDir::new("windm-n8b");
        let out = dir.join("done.bin");
        std::fs::write(&out, b"bytes").unwrap();
        finish_part(&out).unwrap();
        assert_eq!(std::fs::read(&out).unwrap(), b"bytes");
    }

    // Fix I-10: many small downloads in one folder. Each one saves its state into the shared hidden `.windm` folder
    // and, when it finishes, removes that folder once it's empty. A finish that removed the folder just after another
    // download made sure it's there made that download's first file fail with "path not found" (os error 3).
    #[test]
    fn fix_i10_parallel_small_downloads_in_one_folder_never_lose_the_work_folder() {
        let dir = crate::test_dir::TempDir::new("windm-i10");
        let handles: Vec<_> = (0..8)
            .map(|t| {
                let dir = dir.to_path_buf();
                std::thread::spawn(move || {
                    let mut errors = Vec::new();
                    for i in 0..200 {
                        let out = dir.join(format!("f{t}-{i}.bin"));
                        let state = DownloadState {
                            url: format!("http://x/f{t}-{i}.bin"),
                            output_path: out.clone(),
                            total_size: Some(10),
                            supports_range: true,
                            etag: None,
                            last_modified: None,
                            segments: vec![Segment { index: 0, start: 0, end: 9, downloaded: 10, finished: true }],
                            active: 0,
                        };
                        // what a small download does: its first file in the work folder, its state, then finish
                        let first = in_work_dir(&out, || std::fs::write(part_path_for(&out), b"0123456789"));
                        if let Err(e) = first.and_then(|_| state.save()).and_then(|_| finish_part(&out)) {
                            errors.push(e.to_string());
                        }
                    }
                    errors
                })
            })
            .collect();
        let errors: Vec<String> = handles.into_iter().flat_map(|h| h.join().unwrap()).collect();
        let files = std::fs::read_dir(&dir).unwrap().count();
        let left = work_dir_for(&dir.join("x")).exists();
        assert!(errors.is_empty(), "{} of 1600 failed, first: {}", errors.len(), errors[0]);
        assert_eq!(files, 1600, "every file is in the folder");
        assert!(!left, "the empty work folder stays after all finished");
    }

    // FEEDBACK #6: the 500 ms checkpoint and the final save on Pause wrote the same
    // `.tmp` file; the loser's rename failed ("cannot find the file") and the
    // download was marked Failed.
    #[test]
    fn concurrent_saves_never_fail() {
        let dir = crate::test_dir::TempDir::new("windm-state");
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
                std::thread::spawn(move || (0..50).filter_map(|_| s.save().err().map(|e| e.to_string())).collect::<Vec<_>>())
            })
            .collect();
        let errors: Vec<String> = handles.into_iter().flat_map(|h| h.join().unwrap()).collect();
        let loaded = DownloadState::load(&state.output_path).unwrap();
        assert!(errors.is_empty(), "{} of 400 saves failed, first: {}", errors.len(), errors[0]);
        assert_eq!(loaded.unwrap().total_downloaded(), 3);
    }

    // `concurrent_saves_never_fail` failed now and then on a very busy PC. WinDM's own saves at once never fail; what
    // does is another program (a virus scanner, the search indexer) holding the state file open for a moment without
    // letting it be replaced: the save's rename got "access denied" (os error 5) and a save on Pause failed the download.
    #[cfg(windows)]
    #[test]
    fn a_save_waits_while_another_program_holds_the_state_file() {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::{FILE_SHARE_READ, FILE_SHARE_WRITE};
        let dir = crate::test_dir::TempDir::new("windm-scanned");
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
        state.save().unwrap();
        let path = DownloadState::state_path_for(&state.output_path);
        let scanner = std::fs::OpenOptions::new().read(true).share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE).open(&path).unwrap();
        let lets_go = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(100));
            drop(scanner);
        });
        let saved = state.save();
        lets_go.join().unwrap();
        let left = std::fs::read_dir(work_dir_for(&state.output_path)).unwrap().count();
        assert!(saved.is_ok(), "the save failed while the file was held for a moment: {saved:?}");
        assert_eq!(left, 1, "only the state file is in the work folder");
    }
}
