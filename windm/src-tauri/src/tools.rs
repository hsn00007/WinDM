//! External tools for video downloads, fetched on first use
//! from their official release pages (PRD §7):
//! - yt-dlp: https://github.com/yt-dlp/yt-dlp/releases
//! - FFmpeg (build recommended by yt-dlp): https://github.com/yt-dlp/FFmpeg-Builds/releases
//! - Deno, the JavaScript runtime yt-dlp needs for YouTube (yt-dlp's EJS guide:
//!   https://github.com/yt-dlp/yt-dlp/wiki/EJS): https://github.com/denoland/deno/releases
//! On Windows they live in %LOCALAPPDATA%\WinDM\tools, on Linux in ~/.local/share/WinDM/tools (each tool's Linux
//! build: yt-dlp_linux, FFmpeg-Builds' linux64 tarball, Deno's x86_64-unknown-linux-gnu zip). On other systems
//! (used for development only) they're taken from PATH.
//! Each download is checked against the SHA-256 its project publishes, extracted through a `.part` file and
//! test-started before WinDM uses it (launch review M3).

use std::path::{Path, PathBuf};

use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    YtDlp,
    Ffmpeg,
    Deno,
}

impl Tool {
    pub fn name(self) -> &'static str {
        match self {
            Tool::YtDlp => "yt-dlp",
            Tool::Ffmpeg => "ffmpeg",
            Tool::Deno => "deno",
        }
    }

    /// The name people see ("Getting FFmpeg…").
    pub fn label(self) -> &'static str {
        match self {
            Tool::YtDlp => "yt-dlp",
            Tool::Ffmpeg => "FFmpeg",
            Tool::Deno => "Deno",
        }
    }
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct ToolsStatus {
    pub yt_dlp: bool,
    pub ffmpeg: bool,
    pub deno: bool,
    pub folder: String,
    /// The day the yt-dlp program in use was written (fetched or updated), "YYYY-MM-DD" (S-21: Settings showed the
    /// day of the last update check instead, also when it found nothing new).
    pub yt_dlp_date: Option<String>,
}

pub fn dir() -> PathBuf {
    dirs::data_local_dir().unwrap_or_else(std::env::temp_dir).join("WinDM").join("tools")
}

/// WinDM fetches and updates the tools itself on Windows and Linux; elsewhere they come from PATH.
pub const MANAGED: bool = cfg!(any(windows, target_os = "linux"));

/// A program's file name on this system: "ffprobe.exe" on Windows, "ffprobe" elsewhere.
pub fn file_name(name: &str) -> String {
    if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_string()
    }
}

/// Where the old copy goes while a tool updates ("yt-dlp.old.exe" on Windows, "yt-dlp.old" on Linux).
pub fn backup_of(path: &Path) -> PathBuf {
    if cfg!(windows) {
        path.with_extension("old.exe")
    } else {
        let mut name = path.as_os_str().to_owned();
        name.push(".old");
        PathBuf::from(name)
    }
}

/// Where Check now moves a tool while it fetches it again ("yt-dlp.checking.exe"). Not `backup_of`: that is the copy
/// yt-dlp's own update keeps, and Check now used to overwrite it and then move it back (part B, row 7 note).
fn aside_of(path: &Path) -> PathBuf {
    if cfg!(windows) {
        path.with_extension("checking.exe")
    } else {
        let mut name = path.as_os_str().to_owned();
        name.push(".checking");
        PathBuf::from(name)
    }
}

/// Settings › Video tools › Check now: get the tools `names` in `dir` again through `install`. Fix 7: the old ones are
/// only moved aside (`aside_of`) and come back when the new one isn't there (no internet); deleted once replaced.
pub async fn reinstall(dir: &Path, names: &[&str], install: impl std::future::Future<Output = Result<(), String>>) -> Result<(), String> {
    let mut moved = Vec::new();
    for name in names {
        let path = dir.join(file_name(name));
        let backup = aside_of(&path);
        if path.is_file() && std::fs::rename(&path, &backup).is_ok() {
            moved.push((path, backup));
        }
    }
    let result = install.await;
    for (path, backup) in moved {
        if path.is_file() {
            let _ = std::fs::remove_file(&backup);
        } else {
            let _ = std::fs::rename(&backup, &path);
        }
    }
    result
}

/// Linux: the tools must be executable after download.
#[cfg(unix)]
fn make_executable(path: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).map_err(|e| e.to_string())
}

fn in_path(name: &str) -> Option<PathBuf> {
    std::env::var_os("PATH").and_then(|p| std::env::split_paths(&p).map(|d| d.join(name)).find(|f| f.is_file()))
}

pub fn exe(tool: Tool) -> Option<PathBuf> {
    if MANAGED {
        let p = dir().join(file_name(tool.name()));
        p.is_file().then_some(p)
    } else {
        in_path(tool.name())
    }
}

pub fn status() -> ToolsStatus {
    ToolsStatus {
        yt_dlp: exe(Tool::YtDlp).is_some(),
        ffmpeg: exe(Tool::Ffmpeg).is_some(),
        deno: exe(Tool::Deno).is_some(),
        folder: dir().display().to_string(),
        yt_dlp_date: exe(Tool::YtDlp).and_then(|p| file_day(&p)),
    }
}

/// The local day a file was last written, "YYYY-MM-DD".
fn file_day(path: &Path) -> Option<String> {
    let at = std::fs::metadata(path).and_then(|m| m.modified()).ok()?;
    Some(chrono::DateTime::<chrono::Local>::from(at).format("%Y-%m-%d").to_string())
}

/// A command for a tool with no console window on Windows.
pub fn command(path: &Path) -> tokio::process::Command {
    let mut cmd = tokio::process::Command::new(path);
    cmd.env("PYTHONIOENCODING", "utf-8").kill_on_drop(true).stdin(std::process::Stdio::null());
    // A folder the tool may write in: started by the browser helper, WinDM's own folder is C:\Windows\System32, where
    // yt-dlp's temporary files failed ("Permission denied: C:\WINDOWS\system32\tmp….tmp", add-on test 2026-12-02).
    cmd.current_dir(std::env::temp_dir());
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    // Linux: yt-dlp is a one-file bundle whose starter runs the real yt-dlp as a child (and that one FFmpeg). A tool
    // gets its own process group, so stopping it can end all of them (`sys::linux::kill_group`), not only the starter.
    #[cfg(target_os = "linux")]
    cmd.process_group(0);
    cmd
}

/// The SHA-256 the project publishes for `asset` (launch review M3). Each project writes its list its own way
/// (yt-dlp `SHA2-256SUMS`, FFmpeg-Builds `checksums.sha256`: "<hash>  <name>" lines; Deno's `.sha256sum`: one hash),
/// so take the 64-hex word on the asset's line, or the only one in the file.
async fn published_sha256(list_url: &str, asset: &str) -> Result<String, String> {
    let resp = crate::engine::tools_client().get(list_url).send().await.map_err(|e| format!("Couldn't read the checksum list: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("{list_url} returned {}", resp.status()));
    }
    let text = resp.text().await.map_err(|e| e.to_string())?;
    sha256_from_list(&text, asset).ok_or_else(|| format!("No checksum for {asset} in {list_url}"))
}

pub(crate) fn sha256_from_list(text: &str, asset: &str) -> Option<String> {
    let hex = |w: &&str| w.len() == 64 && w.chars().all(|c| c.is_ascii_hexdigit());
    let on_line = text.lines().filter(|l| l.split_whitespace().any(|w| w.trim_start_matches('*') == asset || w.ends_with(&format!("\\{asset}")))).flat_map(|l| l.split_whitespace()).find(hex);
    let all: Vec<&str> = text.split_whitespace().filter(hex).collect();
    on_line.or(if all.len() == 1 { Some(all[0]) } else { None }).map(|h| h.to_ascii_lowercase())
}

/// Download `url` to `dest` with WinDM's own engine (several connections; a dropped connection is retried for a few
/// minutes, and what's downloaded stays in the tools folder's `.windm` work folder, so the next try continues instead
/// of starting over: Sandbox test 2026-12-01, a slow line to GitHub restarted FFmpeg from zero after each drop). The
/// finished file is checked against `sha256`; a damaged one is deleted so the next try starts clean.
async fn fetch(url: &str, dest: &Path, sha256: &str, opts: &windm_core::DownloadOptions, on_progress: &(dyn Fn(u64, Option<u64>) + Sync)) -> Result<(), String> {
    // Downloaded under another name and renamed only after the checksum: a half or damaged `yt-dlp.exe` never looks
    // installed (`exe`).
    let got = dest.with_extension("download");
    let client = crate::engine::tools_client();
    let (tx, mut rx) = tokio::sync::watch::channel((0u64, None::<u64>));
    let run = windm_core::download(&client, url, &got, opts, tokio_util::sync::CancellationToken::new(), Some(tx));
    tokio::pin!(run);
    let outcome = loop {
        tokio::select! {
            r = &mut run => break r,
            changed = rx.changed() => {
                if changed.is_err() {
                    break (&mut run).await;
                }
                let (done, total) = *rx.borrow_and_update();
                on_progress(done, total);
            }
        }
    };
    match outcome {
        Ok(windm_core::DownloadOutcome::Completed) => {}
        Ok(windm_core::DownloadOutcome::Paused) => return Err("The download was stopped".into()),
        Err(windm_core::WindmError::ContentChanged) => {
            // A newer release replaced the file: drop the half file, the next try fetches the new one.
            let _ = windm_core::DownloadState::clear(&got);
            let _ = std::fs::remove_file(windm_core::state::part_path_for(&got));
            return Err("The tool was updated on GitHub while downloading. Try again".into());
        }
        Err(e) => return Err(format!("The download stopped: {e}. Try again: it continues where it stopped")),
    }
    let file = got.clone();
    let hash = tokio::task::spawn_blocking(move || -> std::io::Result<String> {
        use sha2::Digest;
        let mut hasher = sha2::Sha256::new();
        std::io::copy(&mut std::fs::File::open(&file)?, &mut hasher)?;
        Ok(format!("{:x}", hasher.finalize()))
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())?;
    if hash != sha256 {
        let _ = std::fs::remove_file(&got);
        return Err(format!("The download of {} was damaged (its checksum didn't match). Try again", dest.file_name().unwrap_or_default().to_string_lossy()));
    }
    std::fs::rename(&got, dest).map_err(|e| e.to_string())
}

/// Copy one zip entry to `dest` through a `.part` file, so a broken extract never looks installed.
fn extract(src: &mut impl std::io::Read, dest: &Path) -> Result<(), String> {
    let tmp = dest.with_extension("part");
    let r = (|| {
        let mut out = std::fs::File::create(&tmp)?;
        std::io::copy(src, &mut out)?;
        out.sync_all()
    })();
    if let Err(e) = r {
        let _ = std::fs::remove_file(&tmp);
        return Err(e.to_string());
    }
    std::fs::rename(&tmp, dest).map_err(|e| e.to_string())
}

/// After installing, the tool must start (`--version` / `-version`); if it starts and fails, it's removed so WinDM
/// fetches it again next time instead of failing every video. A slow first start (Defender scanning a new exe) isn't
/// a failure: on a timeout the tool is kept.
async fn check_runs(tool: Tool) -> Result<(), String> {
    let Some(path) = exe(tool) else { return Err(format!("{} is missing after the download", tool.name())) };
    let flag = if tool == Tool::Ffmpeg { "-version" } else { "--version" };
    let failed = match tokio::time::timeout(std::time::Duration::from_secs(90), command(&path).arg(flag).output()).await {
        Err(_) => false, // still starting: keep it
        Ok(Ok(o)) => !o.status.success(),
        Ok(Err(_)) => true, // Windows couldn't start it (a broken exe)
    };
    if !failed {
        return Ok(());
    }
    let _ = std::fs::remove_file(&path);
    if tool == Tool::Ffmpeg {
        let _ = std::fs::remove_file(dir().join(file_name("ffprobe")));
    }
    Err(format!("The downloaded {} doesn't start. Try again", tool.name()))
}

/// Download one tool into the tools folder with `opts` (the engine's connections per file / per server, like file
/// downloads). `on_progress(done, total)`.
pub async fn install(tool: Tool, opts: &windm_core::DownloadOptions, on_progress: &(dyn Fn(u64, Option<u64>) + Sync)) -> Result<(), String> {
    if !MANAGED {
        return if exe(tool).is_some() { Ok(()) } else { Err(format!("Install {} and put it on PATH", tool.name())) };
    }
    let dir = dir();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    #[cfg(target_os = "linux")]
    {
        install_linux(tool, &dir, opts, on_progress).await?;
        return check_runs(tool).await;
    }
    #[cfg_attr(target_os = "linux", allow(unreachable_code))]
    match tool {
        Tool::YtDlp => {
            let base = "https://github.com/yt-dlp/yt-dlp/releases/latest/download";
            let sum = published_sha256(&format!("{base}/SHA2-256SUMS"), "yt-dlp.exe").await?;
            fetch(&format!("{base}/yt-dlp.exe"), &dir.join("yt-dlp.exe"), &sum, opts, on_progress).await?;
        }
        Tool::Ffmpeg => {
            let base = "https://github.com/yt-dlp/FFmpeg-Builds/releases/download/latest";
            let asset = "ffmpeg-master-latest-win64-gpl.zip";
            let sum = published_sha256(&format!("{base}/checksums.sha256"), asset).await?;
            let zip_path = dir.join("ffmpeg.zip");
            fetch(&format!("{base}/{asset}"), &zip_path, &sum, opts, on_progress).await?;
            let result = (|| -> Result<(), String> {
                let mut zip = zip::ZipArchive::new(std::fs::File::open(&zip_path).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
                for name in ["ffmpeg.exe", "ffprobe.exe"] {
                    let entry = (0..zip.len())
                        .find(|&i| zip.by_index(i).map(|f| f.name().map(|n| n.ends_with(&format!("/bin/{name}"))).unwrap_or(false)).unwrap_or(false))
                        .ok_or(format!("{name} not found in the FFmpeg download"))?;
                    let mut src = zip.by_index(entry).map_err(|e| e.to_string())?;
                    extract(&mut src, &dir.join(name))?;
                }
                Ok(())
            })();
            let _ = std::fs::remove_file(&zip_path);
            result?;
        }
        Tool::Deno => {
            let base = "https://github.com/denoland/deno/releases/latest/download";
            let asset = "deno-x86_64-pc-windows-msvc.zip";
            let sum = published_sha256(&format!("{base}/{asset}.sha256sum"), asset).await?;
            let zip_path = dir.join("deno.zip");
            fetch(&format!("{base}/{asset}"), &zip_path, &sum, opts, on_progress).await?;
            let result = (|| -> Result<(), String> {
                let mut zip = zip::ZipArchive::new(std::fs::File::open(&zip_path).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
                let mut src = zip.by_name("deno.exe").map_err(|_| "deno.exe not found in the Deno download".to_string())?;
                extract(&mut src, &dir.join("deno.exe"))
            })();
            let _ = std::fs::remove_file(&zip_path);
            result?;
        }
    }
    check_runs(tool).await
}

/// Linux builds of the three tools, from the same projects and checked the same way as on Windows.
#[cfg(target_os = "linux")]
async fn install_linux(tool: Tool, dir: &Path, opts: &windm_core::DownloadOptions, on_progress: &(dyn Fn(u64, Option<u64>) + Sync)) -> Result<(), String> {
    match tool {
        Tool::YtDlp => {
            // yt-dlp's standalone Linux build (no Python needed); `yt-dlp -U` updates it in place like the .exe.
            let base = "https://github.com/yt-dlp/yt-dlp/releases/latest/download";
            let sum = published_sha256(&format!("{base}/SHA2-256SUMS"), "yt-dlp_linux").await?;
            let dest = dir.join("yt-dlp");
            fetch(&format!("{base}/yt-dlp_linux"), &dest, &sum, opts, on_progress).await?;
            make_executable(&dest)?;
        }
        Tool::Ffmpeg => {
            let base = "https://github.com/yt-dlp/FFmpeg-Builds/releases/download/latest";
            let asset = "ffmpeg-master-latest-linux64-gpl.tar.xz";
            let sum = published_sha256(&format!("{base}/checksums.sha256"), asset).await?;
            let archive = dir.join("ffmpeg.tar.xz");
            fetch(&format!("{base}/{asset}"), &archive, &sum, opts, on_progress).await?;
            // Unpacked with the system's tar (xz is on every desktop Linux), into a folder of its own.
            let work = dir.join("ffmpeg-unpack");
            let _ = std::fs::remove_dir_all(&work);
            std::fs::create_dir_all(&work).map_err(|e| e.to_string())?;
            let out = tokio::process::Command::new("tar").arg("-xJf").arg(&archive).arg("-C").arg(&work).arg("--wildcards").arg("*/bin/ffmpeg").arg("*/bin/ffprobe").output().await;
            let result = (|| -> Result<(), String> {
                match out {
                    Ok(o) if o.status.success() => {}
                    Ok(o) => return Err(format!("Couldn't unpack FFmpeg: {}", String::from_utf8_lossy(&o.stderr).trim())),
                    Err(e) => return Err(format!("Couldn't unpack FFmpeg (tar: {e})")),
                }
                let bin = std::fs::read_dir(&work).map_err(|e| e.to_string())?.flatten().map(|e| e.path().join("bin")).find(|p| p.is_dir()).ok_or("FFmpeg's bin folder not found in the download")?;
                for name in ["ffmpeg", "ffprobe"] {
                    let mut src = std::fs::File::open(bin.join(name)).map_err(|_| format!("{name} not found in the FFmpeg download"))?;
                    extract(&mut src, &dir.join(name))?;
                    make_executable(&dir.join(name))?;
                }
                Ok(())
            })();
            let _ = std::fs::remove_dir_all(&work);
            let _ = std::fs::remove_file(&archive);
            result?;
        }
        Tool::Deno => {
            let base = "https://github.com/denoland/deno/releases/latest/download";
            let asset = "deno-x86_64-unknown-linux-gnu.zip";
            let sum = published_sha256(&format!("{base}/{asset}.sha256sum"), asset).await?;
            let zip_path = dir.join("deno.zip");
            fetch(&format!("{base}/{asset}"), &zip_path, &sum, opts, on_progress).await?;
            let result = (|| -> Result<(), String> {
                let mut zip = zip::ZipArchive::new(std::fs::File::open(&zip_path).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
                let mut src = zip.by_name("deno").map_err(|_| "deno not found in the Deno download".to_string())?;
                extract(&mut src, &dir.join("deno"))?;
                make_executable(&dir.join("deno"))
            })();
            let _ = std::fs::remove_file(&zip_path);
            result?;
        }
    }
    Ok(())
}

/// What `<tool> --version` says, in short (Settings › Video tools › Check tools). An error is the reason in plain words.
pub async fn version(tool: Tool) -> Result<String, String> {
    let path = exe(tool).ok_or_else(|| "Not installed yet".to_string())?;
    let flag = if tool == Tool::Ffmpeg { "-version" } else { "--version" };
    // 90 s like check_runs: a first start can be slow while Defender scans the exe.
    let out = tokio::time::timeout(std::time::Duration::from_secs(90), command(&path).arg(flag).output())
        .await
        .map_err(|_| "It didn't answer within 90 seconds".to_string())?
        .map_err(|e| format!("Windows couldn't start it ({e})"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(err.lines().next().filter(|l| !l.trim().is_empty()).map(|l| format!("It stopped with an error: {}", l.trim())).unwrap_or_else(|| "It stopped with an error".into()));
    }
    let text = String::from_utf8_lossy(&out.stdout);
    short_version(tool, text.lines().next().unwrap_or("")).ok_or_else(|| "It started but didn't say its version".into())
}

/// "2025.10.22" (yt-dlp), "deno 2.5.4 (stable, …)" → "2.5.4", "ffmpeg version N-121583-g4348bde2d2-20251031 …" →
/// "N-121583 (2025-10-31)".
pub(crate) fn short_version(tool: Tool, line: &str) -> Option<String> {
    let word = match tool {
        Tool::YtDlp => line.split_whitespace().next(),
        Tool::Deno => line.split_whitespace().nth(1),
        Tool::Ffmpeg => line.split_whitespace().nth(2),
    }?;
    if tool == Tool::Ffmpeg {
        let parts: Vec<&str> = word.split('-').collect();
        if let (Some(date), true) = (parts.last(), parts.len() >= 4 && parts[0] == "N") {
            if date.len() == 8 && date.chars().all(|c| c.is_ascii_digit()) {
                return Some(format!("N-{} ({}-{}-{})", parts[1], &date[..4], &date[4..6], &date[6..]));
            }
        }
    }
    Some(word.to_string())
}

/// Deno updates itself once a day like yt-dlp (owner, 2026-11-30): only when GitHub's latest release is newer than
/// the one here, the old copy kept and put back when the new one doesn't start. `Ok(true)` = a new Deno is in place.
pub async fn update_deno(opts: &windm_core::DownloadOptions) -> Result<bool, String> {
    let Some(path) = exe(Tool::Deno) else { return Ok(false) };
    let have = version(Tool::Deno).await.map_err(|e| format!("Couldn't read this Deno's version: {e}"))?;
    // GitHub answers /releases/latest with a redirect to /releases/tag/v2.x.y.
    let resp = crate::engine::tools_client().head("https://github.com/denoland/deno/releases/latest").send().await.map_err(|e| e.to_string())?;
    let latest = resp.url().path().rsplit('/').next().unwrap_or("").trim_start_matches('v').to_string();
    if latest.is_empty() || !latest.starts_with(|c: char| c.is_ascii_digit()) {
        return Err("Couldn't read Deno's latest version".into());
    }
    if latest == have {
        return Ok(false);
    }
    let backup = backup_of(&path);
    std::fs::copy(&path, &backup).map_err(|e| format!("Couldn't keep the old Deno: {e}"))?;
    if let Err(e) = install(Tool::Deno, opts, &|_, _| {}).await {
        if version(Tool::Deno).await.is_err() {
            let _ = std::fs::copy(&backup, &path);
        }
        return Err(format!("The new Deno didn't work, so the old one stays ({e})"));
    }
    Ok(true)
}

#[cfg(test)]
mod file_day_tests {
    /// S-21: the date shown is the yt-dlp program's own: a check that finds nothing new leaves the file, so the day
    /// stays the one it was written.
    #[test]
    fn s21_the_shown_day_is_the_files() {
        let d = crate::test_dir::TempDir::new("WinDM-file-day-test");
        let p = d.join("yt-dlp.exe");
        std::fs::write(&p, b"x").unwrap();
        let old = chrono::NaiveDate::from_ymd_opt(2026, 12, 14).unwrap().and_hms_opt(12, 0, 0).unwrap().and_local_timezone(chrono::Local).unwrap();
        std::fs::File::options().write(true).open(&p).unwrap().set_modified(old.into()).unwrap();
        assert_eq!(super::file_day(&p).as_deref(), Some("2026-12-14"));
        assert_eq!(super::file_day(&d.join("missing.exe")), None);
    }
}

#[cfg(test)]
mod reinstall_tests {
    use super::{backup_of, file_name, reinstall};

    fn folder(name: &str) -> crate::test_dir::TempDir {
        let d = crate::test_dir::TempDir::new(&format!("WinDM-tools-test-{name}"));
        for n in ["yt-dlp", "ffmpeg"] {
            std::fs::write(d.join(file_name(n)), "old").unwrap();
        }
        d
    }

    fn files(d: &std::path::Path) -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(d).unwrap().flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect();
        v.sort();
        v
    }

    /// Fix 7: "Check now" without internet keeps the tools that were there.
    #[tokio::test]
    async fn fix_7_a_failed_check_now_keeps_the_old_tools() {
        let d = folder("failed");
        let before = files(&d);
        let r = reinstall(&d, &["yt-dlp", "ffmpeg", "deno"], async { Err("no internet".to_string()) }).await;
        assert!(r.is_err());
        assert_eq!(files(&d), before, "the old tools must stay, nothing else left behind");
        assert_eq!(std::fs::read_to_string(d.join(file_name("yt-dlp"))).unwrap(), "old");
    }

    /// A working "Check now" puts the new tools in place and leaves no old copies.
    #[tokio::test]
    async fn fix_7_a_good_check_now_replaces_the_tools() {
        let d = folder("good");
        let dd = d.to_path_buf();
        let r = reinstall(&d, &["yt-dlp", "ffmpeg", "deno"], async move {
            for n in ["yt-dlp", "ffmpeg"] {
                assert!(!dd.join(file_name(n)).exists(), "missing tools are what the install fetches");
                std::fs::write(dd.join(file_name(n)), "new").unwrap();
            }
            Ok(())
        })
        .await;
        assert!(r.is_ok());
        assert_eq!(std::fs::read_to_string(d.join(file_name("ffmpeg"))).unwrap(), "new");
        assert!(!super::aside_of(&d.join(file_name("ffmpeg"))).exists());
    }

    /// Part B (row 7 note): a failed Check now took away the copies yt-dlp's own update keeps (yt-dlp.old.exe): it
    /// moved each tool aside under that same name and back. They stay now, whether Check now fails or works.
    #[tokio::test]
    async fn fix_7_check_now_leaves_the_kept_old_copies() {
        for works in [false, true] {
            let d = folder(if works { "kept-good" } else { "kept-failed" });
            let kept = backup_of(&d.join(file_name("yt-dlp")));
            std::fs::write(&kept, "kept").unwrap();
            let dd = d.to_path_buf();
            let _ = reinstall(&d, &["yt-dlp", "ffmpeg"], async move {
                if !works {
                    return Err("no internet".to_string());
                }
                for n in ["yt-dlp", "ffmpeg"] {
                    std::fs::write(dd.join(file_name(n)), "new").unwrap();
                }
                Ok(())
            })
            .await;
            assert_eq!(std::fs::read_to_string(&kept).ok().as_deref(), Some("kept"), "works: {works}");
            let tool = std::fs::read_to_string(d.join(file_name("yt-dlp"))).unwrap();
            assert_eq!(tool, if works { "new" } else { "old" });
            assert_eq!(files(&d).len(), 3, "the two tools and the kept copy, nothing else: {:?}", files(&d));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{sha256_from_list, short_version, Tool};

    #[test]
    fn reads_each_projects_checksum_list() {
        let a = "a".repeat(64);
        let b = "B".repeat(64);
        // yt-dlp / FFmpeg-Builds: "<hash>  <name>" per line
        let sums = format!("{a}  yt-dlp\n{b}  yt-dlp.exe\n");
        assert_eq!(sha256_from_list(&sums, "yt-dlp.exe"), Some(b.to_ascii_lowercase()));
        assert_eq!(sha256_from_list(&sums, "yt-dlp"), Some(a.clone()));
        // Deno: PowerShell Get-FileHash output, one hash
        let deno = format!("\nAlgorithm : SHA256\nHash      : {b}\nPath      : C:\\a\\deno-x86_64-pc-windows-msvc.zip\n");
        assert_eq!(sha256_from_list(&deno, "deno-x86_64-pc-windows-msvc.zip"), Some(b.to_ascii_lowercase()));
        assert_eq!(sha256_from_list("nothing here", "x.zip"), None);
    }

    #[test]
    fn reads_each_tools_version() {
        assert_eq!(short_version(Tool::YtDlp, "2025.10.22").as_deref(), Some("2025.10.22"));
        assert_eq!(short_version(Tool::Deno, "deno 2.5.4 (stable, release, x86_64-pc-windows-msvc)").as_deref(), Some("2.5.4"));
        assert_eq!(short_version(Tool::Ffmpeg, "ffmpeg version N-121583-g4348bde2d2-20251031 Copyright (c) 2000-2025").as_deref(), Some("N-121583 (2025-10-31)"));
        assert_eq!(short_version(Tool::Ffmpeg, "ffmpeg version 7.1 Copyright").as_deref(), Some("7.1"));
        assert_eq!(short_version(Tool::Deno, ""), None);
    }
}
