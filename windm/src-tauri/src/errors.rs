//! The Error log (owner, V2_UI_CHANGES Â§4): every error WinDM shows is kept in `errors.json`, so the owner can copy
//! them all after testing. Errors of an older version move to "Solved" when a newer WinDM starts; one that happens
//! again is marked "Seen again" (same area + same message, numbers ignored â€” owner, 2026-11-25).
use crate::lock::Lock;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::Mutex;
use tauri::{AppHandle, Emitter};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
const KEEP: usize = 500;
const REPEAT_MS: u64 = 60_000;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ErrorEntry {
    pub id: u64,
    pub at: u64,
    pub version: String,
    /// Downloader, Video, Torrents, Site grabber, Browser, Music, WinDM
    pub area: String,
    /// File name, site or link.
    pub place: String,
    pub message: String,
    /// The version in which it didn't happen again (Solved tab).
    #[serde(default)]
    pub solved_in: Option<String>,
    /// It was solved in this version and came back.
    #[serde(default)]
    pub seen_again: Option<String>,
}

/// "Same error" key: area + message with every run of digits replaced, so sizes, seconds and ports don't matter.
pub fn key(area: &str, message: &str) -> String {
    let mut out = String::with_capacity(area.len() + message.len() + 1);
    out.push_str(area);
    out.push('|');
    let mut in_digits = false;
    for ch in message.chars() {
        if ch.is_ascii_digit() {
            if !in_digits {
                out.push('#');
            }
            in_digits = true;
        } else {
            in_digits = false;
            out.push(ch);
        }
    }
    out
}

/// A link in "Where" without "https://", its login and everything after "?" (signed links carry access keys there).
pub fn clean_place(place: &str) -> String {
    let place = clean_links(place);
    place.strip_prefix("https://").or_else(|| place.strip_prefix("http://")).unwrap_or(&place).to_string()
}

/// Every link in `text` without its user name, password and everything after "?" (fixes 15, 16): `windm.log`, the
/// Error and Activity lists, Copy and Export are made for sharing, and a failed download's text holds its whole link.
pub fn clean_links(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(i) = rest.find("://") {
        // The scheme: the letters right before "://".
        let start = rest[..i].char_indices().rev().take_while(|(_, c)| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.')).last().map_or(i, |(j, _)| j);
        if start == i {
            out.push_str(&rest[..i + 3]);
            rest = &rest[i + 3..];
            continue;
        }
        // The link ends at a space or quote; closing marks right after it, like "(link)." , stay outside it.
        let mut end = rest[i + 3..].find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '<' | '>' | '`')).map_or(rest.len(), |j| i + 3 + j);
        let full_end = end;
        while end > i + 3 && rest[..end].ends_with([')', ']', '}', ',', '.', ';', ':', '!']) {
            end -= 1;
        }
        let after = &rest[i + 3..end];
        let after = after.split('?').next().unwrap_or_default();
        let host_end = after.find('/').unwrap_or(after.len());
        let after = after[..host_end].rfind('@').map_or(after, |at| &after[at + 1..]);
        out.push_str(&rest[..i + 3]);
        out.push_str(after);
        out.push_str(&rest[end..full_end]);
        rest = &rest[full_end..];
    }
    out.push_str(rest);
    out
}

/// What an error or Activity line keeps of its place and message (fixes 15, 16).
fn cleaned(place: &str, message: &str) -> (String, String) {
    (clean_place(place), clean_links(message.trim()))
}

/// Cleans entries saved before fixes 15 / 16, when the list is read.
fn clean_entries(entries: &mut [ErrorEntry]) {
    for e in entries {
        e.place = clean_place(&e.place);
        e.message = clean_links(&e.message);
    }
}

/// A newer WinDM started: open errors of older versions are solved in `version`.
pub fn roll(entries: &mut [ErrorEntry], version: &str) {
    for e in entries.iter_mut().filter(|e| e.solved_in.is_none() && e.version != version) {
        e.solved_in = Some(version.to_string());
    }
}

/// Adds `e` (newest first). Returns false when the same error at the same place was logged less than a minute ago.
pub fn add(entries: &mut Vec<ErrorEntry>, mut e: ErrorEntry) -> bool {
    let repeat = entries.iter().any(|x| {
        x.solved_in.is_none() && x.area == e.area && x.place == e.place && x.message == e.message && e.at.saturating_sub(x.at) < REPEAT_MS
    });
    if repeat {
        return false;
    }
    let k = key(&e.area, &e.message);
    if let Some(old) = entries.iter().find(|x| x.solved_in.is_some() && key(&x.area, &x.message) == k) {
        e.seen_again = old.solved_in.clone();
    }
    entries.insert(0, e);
    entries.truncate(KEEP);
    true
}

static LOG: Mutex<Option<Vec<ErrorEntry>>> = Mutex::new(None);

fn file() -> PathBuf {
    crate::engine::data_dir().join("errors.json")
}

fn with<R>(f: impl FnOnce(&mut Vec<ErrorEntry>) -> R) -> R {
    let mut guard = LOG.locked();
    let entries = guard.get_or_insert_with(|| {
        let mut v: Vec<ErrorEntry> = std::fs::read(file()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        roll(&mut v, VERSION);
        clean_entries(&mut v);
        v
    });
    f(entries)
}

fn save(entries: &[ErrorEntry]) {
    if let Ok(json) = serde_json::to_vec_pretty(entries) {
        let path = file();
        let tmp = path.with_extension("json.tmp");
        if std::fs::write(&tmp, json).is_ok() {
            let _ = std::fs::rename(&tmp, &path);
        }
    }
}

/// Logs an error and tells the window. `toast`: background errors show the bottom-right toast; errors the open
/// dialog already shows are only logged (owner, 2026-11-25).
pub fn report(app: &AppHandle, area: &str, place: &str, message: &str, toast: bool) {
    report_as(app, area, place, message, toast, None);
}

/// Like `report` with a toast whose title is `title` instead of "Download failed" (S-15: "Couldn't unpack <file>").
pub fn report_titled(app: &AppHandle, area: &str, place: &str, message: &str, title: &str) {
    report_as(app, area, place, message, true, Some(title.to_string()));
}

fn report_as(app: &AppHandle, area: &str, place: &str, message: &str, toast: bool, title: Option<String>) {
    let (place_shown, message) = cleaned(place, message);
    if message.is_empty() {
        return;
    }
    let at = crate::engine::now_ms_pub();
    let entry = ErrorEntry { id: at, at, version: VERSION.into(), area: area.into(), place: place_shown, message: message.clone(), solved_in: None, seen_again: None };
    crate::logfile::line(area, &site_only(place), &format!("ERROR {message}"));
    let added = with(|v| {
        // ids must stay unique when two errors arrive in the same millisecond
        let mut e = entry.clone();
        while v.iter().any(|x| x.id == e.id) {
            e.id += 1;
        }
        let ok = add(v, e.clone());
        if ok {
            save(v);
        }
        ok.then_some(e)
    });
    tracing::warn!(area, place = %entry.place, message, "error");
    if let Some(e) = added {
        #[derive(Clone, Serialize)]
        struct Logged {
            entry: ErrorEntry,
            toast: bool,
            title: Option<String>,
        }
        let _ = app.emit("error-logged", Logged { entry: e, toast, title });
    }
}

/// Starts the log at launch (moves older versions to Solved and saves).
pub fn init() {
    with(|v| save(v));
}

#[tauri::command]
pub fn error_log() -> Vec<ErrorEntry> {
    with(|v| v.clone())
}

#[tauri::command]
pub fn log_error(app: AppHandle, area: String, place: String, message: String) {
    report(&app, &area, &place, &message, false);
}

/// Clears the Open list, or the Solved list when `solved`.
#[tauri::command]
pub fn clear_errors(solved: bool) {
    with(|v| {
        v.retain(|e| e.solved_in.is_some() != solved);
        save(v);
    });
}

/// Deletes single entries, e.g. ones a tester doesn't want to share (owner, #145). `activity`: from the Activity list.
#[tauri::command]
pub fn delete_log_entries(ids: Vec<u64>, activity: bool) {
    let drop = |v: &mut Vec<ErrorEntry>| v.retain(|e| !ids.contains(&e.id));
    if activity {
        with_activity(|v| {
            drop(v);
            save_to(&activity_file(), v);
        });
    } else {
        with(|v| {
            drop(v);
            save(v);
        });
    }
}

// --- Activity: what happened, not only errors (owner, #144 / Q14) -----------------------------------------------
// App start (WinDM and Windows versions, tools), each download started / finished / failed with its site, and the
// browser extension's requests. Links are shortened to the site name. Kept in `activity.json`, newest first.

const KEEP_ACTIVITY: usize = 1000;
static ACTIVITY: Mutex<Option<Vec<ErrorEntry>>> = Mutex::new(None);

fn activity_file() -> PathBuf {
    crate::engine::data_dir().join("activity.json")
}

fn with_activity<R>(f: impl FnOnce(&mut Vec<ErrorEntry>) -> R) -> R {
    let mut guard = ACTIVITY.locked();
    let entries = guard.get_or_insert_with(|| {
        let mut v: Vec<ErrorEntry> = std::fs::read(activity_file()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        clean_entries(&mut v); // fixes 15, 16: lines saved before
        v
    });
    f(entries)
}

fn save_to(path: &std::path::Path, entries: &[ErrorEntry]) {
    if let Ok(json) = serde_json::to_vec_pretty(entries) {
        let tmp = path.with_extension("json.tmp");
        if std::fs::write(&tmp, json).is_ok() {
            let _ = std::fs::rename(&tmp, path);
        }
    }
}

/// A link becomes its site's name ("www.youtube.com/watch?v=…" → "youtube.com"); anything else stays.
pub fn site_only(place: &str) -> String {
    match url::Url::parse(place) {
        Ok(u) if matches!(u.scheme(), "http" | "https") => u.host_str().map(|h| h.trim_start_matches("www.").to_string()).unwrap_or_default(),
        Ok(u) if u.scheme() == "magnet" => "magnet link".into(),
        _ => clean_links(place), // fix 16: an FTP / SFTP link's login
    }
}

/// Adds one line to the Activity list and tells the window.
pub fn note(app: &AppHandle, area: &str, place: &str, message: &str) {
    let at = crate::engine::now_ms_pub();
    let mut e = ErrorEntry { id: at, at, version: VERSION.into(), area: area.into(), place: site_only(place), message: clean_links(message.trim()), solved_in: None, seen_again: None };
    crate::logfile::line(area, &e.place, &e.message);
    with_activity(|v| {
        while v.iter().any(|x| x.id == e.id) {
            e.id += 1;
        }
        v.insert(0, e.clone());
        v.truncate(KEEP_ACTIVITY);
        save_to(&activity_file(), v);
    });
    let _ = app.emit("activity-logged", e);
}

/// The start line: WinDM's and Windows' versions, then one line per tool that is installed (with its version).
pub async fn note_start(app: AppHandle) {
    let windows = windows_version().await.unwrap_or_else(|| if cfg!(windows) { "Windows" } else { "Linux" }.into());
    note(&app, "WinDM", "", &format!("WinDM {VERSION} started on {windows}"));
    for tool in [crate::tools::Tool::YtDlp, crate::tools::Tool::Ffmpeg, crate::tools::Tool::Deno] {
        let Some(path) = crate::tools::exe(tool) else { continue };
        let flag = if tool == crate::tools::Tool::Ffmpeg { "-version" } else { "--version" };
        let out = tokio::time::timeout(std::time::Duration::from_secs(30), crate::tools::command(&path).arg(flag).output()).await;
        let version = match out {
            Ok(Ok(o)) => String::from_utf8_lossy(&o.stdout).lines().next().unwrap_or_default().trim().to_string(),
            _ => "didn't answer".into(),
        };
        note(&app, "Tools", tool.name(), &version);
    }
}

/// "Windows 10.0.26300" from `cmd /c ver`.
async fn windows_version() -> Option<String> {
    #[cfg(target_os = "linux")]
    return crate::sys::linux::os_name();
    #[cfg_attr(target_os = "linux", allow(unreachable_code))]
    if !cfg!(windows) {
        return None;
    }
    let mut cmd = tokio::process::Command::new("cmd");
    cmd.args(["/c", "ver"]);
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000); // no console window
    let o = tokio::time::timeout(std::time::Duration::from_secs(10), cmd.output()).await.ok()?.ok()?;
    let text = String::from_utf8_lossy(&o.stdout);
    let v = text.split("Version").nth(1)?.trim().trim_end_matches(']').trim().to_string();
    Some(format!("Windows {v}"))
}

#[tauri::command]
pub fn activity_log() -> Vec<ErrorEntry> {
    with_activity(|v| v.clone())
}

#[tauri::command]
pub fn clear_activity() {
    with_activity(|v| {
        v.clear();
        save_to(&activity_file(), v);
    });
}

/// One plain-text line per entry, like the window's Copy.
fn line(e: &ErrorEntry) -> String {
    let when = chrono::DateTime::from_timestamp_millis(e.at as i64).map(|d| d.with_timezone(&chrono::Local).format("%Y-%m-%d %H:%M:%S").to_string()).unwrap_or_default();
    let mut parts = vec![when, format!("WinDM {}", e.version), e.area.clone()];
    if !e.place.is_empty() {
        parts.push(e.place.clone());
    }
    // A message's technical lines under its first one (#162) join it on the same line (fix 7.14).
    parts.push(e.message.lines().map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join(" · "));
    if let Some(v) = &e.solved_in {
        parts.push(format!("solved in {v}"));
    }
    parts.join(" · ")
}

/// Saves everything (open and solved errors, activity) as one text file in the download folder (owner, Q15).
#[tauri::command]
pub fn export_log(engine: tauri::State<'_, crate::engine::Shared>) -> Result<String, String> {
    let errors = with(|v| v.clone());
    let activity = with_activity(|v| v.clone());
    let mut text = format!("WinDM {VERSION} log, exported {}\n\n", chrono::Local::now().format("%Y-%m-%d %H:%M"));
    for (title, list) in [
        ("Errors (open)", errors.iter().filter(|e| e.solved_in.is_none()).collect::<Vec<_>>()),
        ("Errors (solved)", errors.iter().filter(|e| e.solved_in.is_some()).collect()),
        ("Activity", activity.iter().collect()),
    ] {
        text.push_str(&format!("== {title} ({}) ==\n", list.len()));
        for e in list {
            text.push_str(&line(e));
            text.push('\n');
        }
        text.push('\n');
    }
    let dir = engine.settings().download_dir;
    std::fs::create_dir_all(&dir).map_err(|e| format!("Couldn't save the log: {e}"))?;
    let path = dir.join(format!("WinDM log {}.txt", chrono::Local::now().format("%Y-%m-%d %H-%M")));
    std::fs::write(&path, text).map_err(|e| format!("Couldn't save the log: {e}"))?;
    Ok(path.display().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn e(at: u64, version: &str, area: &str, place: &str, message: &str) -> ErrorEntry {
        ErrorEntry { id: at, at, version: version.into(), area: area.into(), place: place.into(), message: message.into(), solved_in: None, seen_again: None }
    }

    #[test]
    fn numbers_are_ignored_in_the_key() {
        assert_eq!(key("Video", "timed out after 30 s"), key("Video", "timed out after 120 s"));
        assert_ne!(key("Video", "timed out"), key("Torrents", "timed out"));
    }

    #[test]
    fn links_lose_their_keys() {
        assert_eq!(clean_place("https://cdn.example.com/a.zip?X-Amz-Signature=abc&token=x"), "cdn.example.com/a.zip");
        // Fix 16: everything after "?" goes, YouTube's v= too.
        assert_eq!(clean_place("https://www.youtube.com/watch?list=L&v=abc123"), "www.youtube.com/watch");
        assert_eq!(clean_place("Big Buck Bunny?.mp4"), "Big Buck Bunny?.mp4");
        assert_eq!(clean_place("magnet:?xt=urn:btih:aa"), "magnet:?xt=urn:btih:aa");
    }

    // Fix 15 / 16: a failed download's text (reqwest, yt-dlp) holds its whole link.
    const FAILED: &str = "Couldn't reach the site (no connection).\nerror sending request for url (https://me:pa55@cdn.example.com/dl/a.zip?X-Amz-Signature=SECRET&token=T0K)";

    #[test]
    fn fix_16_links_lose_login_and_everything_after_the_question_mark() {
        assert_eq!(
            clean_links(FAILED),
            "Couldn't reach the site (no connection).\nerror sending request for url (https://cdn.example.com/dl/a.zip)"
        );
        assert_eq!(clean_links("ftp://user:pw@files.example.org/x.iso failed"), "ftp://files.example.org/x.iso failed");
        assert_eq!(clean_links("ü \"https://a.example/p?k=1\" and http://b.example?x=2, done"), "ü \"https://a.example/p\" and http://b.example, done");
        assert_eq!(clean_links("http://u@h.example/a@b"), "http://h.example/a@b");
        assert_eq!(clean_links("(https://h.example/a(1),b.zip?t=SECRET)."), "(https://h.example/a(1),b.zip).");
        for same in ["No connection for 5 minutes", "a :// b", "Big Buck Bunny?.mp4", "magnet:?xt=urn:btih:aa", ""] {
            assert_eq!(clean_links(same), same);
        }
    }

    #[test]
    fn fix_16_where_line_loses_login_too() {
        assert_eq!(clean_place("https://me:pw@cdn.example.com/a.zip"), "cdn.example.com/a.zip");
        assert_eq!(clean_place("ftp://me:pw@h.example/a.zip?x=1"), "ftp://h.example/a.zip");
        assert!(!site_only("sftp://me:pw@h.example/a.zip").contains("pw"));
    }

    #[test]
    fn fix_15_log_file_and_lists_get_no_secret_link_parts() {
        let (place, message) = cleaned("https://me:pa55@cdn.example.com/dl/a.zip?token=T0K", FAILED);
        for secret in ["pa55", "SECRET", "T0K", "me:"] {
            assert!(!place.contains(secret) && !message.contains(secret), "{secret} in {place:?} / {message:?}");
        }
        // Entries saved before this fix are cleaned when the log is read (page, Copy, Export, errors.json).
        let mut old = vec![e(1, "1.9.44", "Downloader", "https://x.example/a?token=T0K", FAILED)];
        clean_entries(&mut old);
        assert!(!format!("{old:?}").contains("T0K") && !format!("{old:?}").contains("pa55"), "{old:?}");
    }

    #[test]
    fn older_version_moves_to_solved_once() {
        let mut v = vec![e(1, "1.5", "Downloader", "a.zip", "403"), e(2, "1.6", "Downloader", "b.zip", "404")];
        roll(&mut v, "1.6");
        assert_eq!(v[0].solved_in.as_deref(), Some("1.6"));
        assert_eq!(v[1].solved_in, None);
        roll(&mut v, "1.7");
        assert_eq!(v[0].solved_in.as_deref(), Some("1.6"), "solved stays solved in the first newer version");
        assert_eq!(v[1].solved_in.as_deref(), Some("1.7"));
    }

    #[test]
    fn match_is_marked_seen_again() {
        let mut v = vec![e(1, "1.5", "Video", "youtube.com", "yt-dlp timed out after 30 s")];
        roll(&mut v, "1.6");
        assert!(add(&mut v, e(100_000, "1.6", "Video", "youtube.com/x", "yt-dlp timed out after 45 s")));
        assert_eq!(v[0].seen_again.as_deref(), Some("1.6"));
        assert!(add(&mut v, e(200_000, "1.6", "Downloader", "a.zip", "yt-dlp timed out after 45 s")));
        assert_eq!(v[0].seen_again, None, "another area is another error");
    }

    #[test]
    fn same_error_within_60s_is_skipped() {
        let mut v = Vec::new();
        assert!(add(&mut v, e(1_000, "1.6", "WinDM", "get_state", "boom")));
        assert!(!add(&mut v, e(30_000, "1.6", "WinDM", "get_state", "boom")));
        assert!(add(&mut v, e(30_000, "1.6", "WinDM", "other", "boom")));
        assert!(add(&mut v, e(62_000, "1.6", "WinDM", "get_state", "boom")));
        assert_eq!(v.len(), 3);
    }

    #[test]
    fn log_is_capped() {
        let mut v = Vec::new();
        for i in 0..(KEEP as u64 + 20) {
            add(&mut v, e(i * REPEAT_MS, "1.6", "Downloader", "f", &format!("error {i}")));
        }
        assert_eq!(v.len(), KEEP);
        assert_eq!(v[0].message, format!("error {}", KEEP + 19), "newest first");
    }

    /// Fix 7.14: an error with a plain first line and technical lines under it (#162) is still one line in Copy and
    /// Export (Copy of one entry said "2 lines on the clipboard").
    #[test]
    fn fix_7_14_an_entry_is_one_line() {
        let entry = e(1_700_000_000_000, "1.9.44", "Torrents", "x.torrent", "Couldn't open this torrent link.\n  error decoding response body\n");
        let l = line(&entry);
        assert!(!l.contains('\n'), "more than one line: {l:?}");
        assert!(l.ends_with("Couldn't open this torrent link. · error decoding response body"), "{l:?}");
    }
}
