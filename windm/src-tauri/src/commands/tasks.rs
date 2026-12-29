//! Commands for downloads, queues and settings.

use crate::lock::Lock;
use std::path::PathBuf;

use serde::Serialize;
use tauri::State;

use crate::engine::{self, Settings, Shared, Task};
use crate::*;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    tasks: Vec<Task>,
    settings: Settings,
    accent: Option<Vec<String>>,
    tools: tools::ToolsStatus,
    queues: Vec<engine::Queue>,
    platform: &'static str,
}

#[tauri::command]
pub fn get_state(engine: State<Shared>) -> Snapshot {
    Snapshot {
        tasks: engine.visible_tasks(),
        settings: engine.settings(),
        accent: accent::palette(),
        tools: tools::status(),
        queues: engine.queues(),
        platform: std::env::consts::OS,
    }
}

#[tauri::command]
pub fn rename_task(engine: State<Shared>, id: String, name: String) -> Result<(), String> {
    engine.rename_task(&id, &name)
}

/// Numbers for the speed panel in the title bar.
#[tauri::command]
pub fn speed_stats(engine: State<Shared>) -> stats::SpeedStats {
    engine.speed_stats()
}

/// Answer from the "Download file info" window for a browser download.
#[tauri::command]
pub fn confirm_download(engine: State<Shared>, id: String, task_id: Option<String>, started: bool) {
    if let Some(tx) = engine.confirms.locked().remove(&id) {
        let _ = tx.send(task_id.map(|t| (t, started)));
    }
}

#[tauri::command]
pub fn add_task(
    engine: State<Shared>,
    url: String,
    file_name: Option<String>,
    directory: Option<String>,
    connections: Option<usize>,
    start: bool,
    queue: Option<String>,
    checksum: Option<String>,
    confirm_id: Option<String>,
    overwrite: Option<bool>,
    grabber: Option<bool>,
) -> Result<Task, String> {
    let directory = directory.filter(|d| !d.trim().is_empty()).map(PathBuf::from);
    let url = links::unwrap_or_same(&url);
    // Fix 3.08: Start download with "abc" added a download that could only fail.
    links::check_file_link(&url)?;
    // File already exists → "Overwrite the old file" (pop-ups plan part 4): replaced when the new one is done.
    let old = (overwrite == Some(true)).then(|| engine.existing_file(file_name.clone(), &url, directory.clone())).flatten().map(|(old, _)| old);
    // From a "Download file" window: keep the browser's session with the download.
    let task = match confirm_id.and_then(|c| engine.pending_sessions.locked().remove(&c)) {
        Some(session) => engine.add_with_session(url, file_name, directory, start, queue, Some(session)),
        None => engine.add_marked(url, file_name, directory, connections, start, queue, checksum, grabber == Some(true)),
    };
    engine.replace_when_done(&task.id, old);
    Ok(engine.task(&task.id).unwrap_or(task))
}

/// The file a new download would replace (File already exists, pop-ups plan part 4): its name, folder and the
/// "name (1)" a rename would use; None when the name is free.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Existing {
    name: String,
    folder: String,
    renamed: String,
    /// The file's type, for its icon (fix 3.13: the question always showed the plain "other file" icon).
    category: &'static str,
}

fn existing(engine: &Shared, url: &str, file_name: Option<String>, directory: Option<PathBuf>, except: Option<&str>) -> Option<Existing> {
    let (old, free) = engine.existing_file_except(file_name, url, directory, except)?;
    let name = |p: &std::path::Path| p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    Some(Existing { category: engine::category_of(&name(&old)), name: name(&old), folder: old.parent().map(|p| p.display().to_string()).unwrap_or_default(), renamed: name(&free) })
}

#[tauri::command]
pub fn file_exists(engine: State<Shared>, url: String, file_name: Option<String>, directory: Option<String>, except: Option<String>, nth: Option<u32>) -> Option<Existing> {
    let url = links::unwrap_or_same(&url);
    let file_name = nth_name(file_name, &url, nth.unwrap_or(0));
    existing(&engine, &url, file_name, directory.filter(|d| !d.trim().is_empty()).map(PathBuf::from), except.as_deref())
}

/// Fix 5 (part B): the `nth` link of one Site grabber download with the same name stands for "name (n)", the file the
/// first download of that grab gave it, so Overwrite on a repeat replaces "photo (1).png" instead of adding
/// "photo (3).png". 0 = the name itself.
fn nth_name(file_name: Option<String>, url: &str, nth: u32) -> Option<String> {
    if nth == 0 {
        return file_name;
    }
    let (url, file_name) = crate::site::gif_version(url, file_name);
    let name = windm_core::ipc::clean_file_name(&file_name.filter(|n| !n.trim().is_empty()).unwrap_or_else(|| windm_core::guess_filename(&url)));
    Some(windm_core::ipc::numbered_name(&name, nth))
}

/// A video or song's name before it's added (pop-ups plan part 4): the name WinDM will give it and, when that's
/// already in the folder, the File already exists details ("name (1)" for Rename).
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VideoTarget {
    base: String,
    renamed: String,
    existing: Option<Existing>,
}

#[tauri::command]
pub async fn video_target(engine: State<'_, Shared>, url: String, quality: String, directory: Option<String>, extras: Option<crate::media::VideoExtras>, except: Option<String>) -> Result<Option<VideoTarget>, String> {
    let extras = engine.music_default(&quality, extras.unwrap_or_default());
    let directory = directory.filter(|d| !d.trim().is_empty()).map(PathBuf::from);
    let Some((dir, base, ext)) = engine.video_target(&url, &quality, &extras, directory).await else { return Ok(None) };
    // Rename's name: the one the early start already uses ("name (1)"), not the next free one after it.
    let own = except.as_deref().and_then(|id| engine.task(id)).and_then(|t| {
        if t.path == dir { t.video_name.clone() } else if t.path.parent() == Some(dir.as_path()) { t.path.file_stem().map(|s| s.to_string_lossy().to_string()) } else { None }
    });
    let renamed = own.filter(|s| s.starts_with(base.as_str())).unwrap_or_else(|| crate::media::free_stem(&dir, &base, &ext));
    let file = dir.join(format!("{base}.{ext}"));
    // An unfinished download writing this name, or the one this window already started in the background
    // (`except`, finished or not), is not "already there" (Edge add-on test 2026-11-29).
    let busy = engine.tasks().iter().any(|t| {
        let same = (t.path == dir && t.video_name.as_deref() == Some(base.as_str())) || t.path == file;
        same && (t.status != crate::engine::Status::Completed || except.as_deref() == Some(t.id.as_str()))
    });
    let existing = (file.is_file() && !busy).then(|| Existing { category: engine::category_of(&format!("{base}.{ext}")), name: format!("{base}.{ext}"), folder: dir.display().to_string(), renamed: format!("{renamed}.{ext}") });
    Ok(Some(VideoTarget { base, renamed, existing }))
}

/// The answer of the File already exists window a browser download opened (no start window).
#[tauri::command]
pub fn answer_exists(engine: State<Shared>, id: String, choice: String) {
    if let Some(tx) = engine.exists_asks.locked().remove(&id) {
        let _ = tx.send(choice);
    }
}

/// The Download file window's answer for a download already started in the background (FEEDBACK #2).
#[tauri::command]
pub fn answer_prestarted(engine: State<Shared>, id: String, action: String, file_name: Option<String>, directory: Option<String>, queue: Option<String>) -> Result<Task, String> {
    engine.answer_prestarted(&id, &action, file_name, directory.filter(|d| !d.trim().is_empty()).map(PathBuf::from), queue)
}

/// 8.01: a download that started in the background while its Download file / video window still asks (hidden from
/// the lists, so the window can't see it in `get_state`): the window reads it once when it opens, in case it already
/// finished before the window could follow "task-finished".
#[tauri::command]
pub fn prestarted_task(engine: State<Shared>, id: String) -> Option<Task> {
    engine.task(&id)
}

/// NEXT_CHANGES 22: "Also download the transcript" for a download that started early (hidden).
#[tauri::command]
pub fn set_task_transcript(engine: State<Shared>, id: String, on: bool) {
    engine.set_transcript(&id, on)
}

#[tauri::command]
pub fn set_task_url(engine: State<Shared>, id: String, url: String) -> Result<(), String> {
    engine.set_url(&id, &url)
}

#[tauri::command]
pub fn put_queue(engine: State<Shared>, queue: engine::Queue) -> Result<engine::Queue, String> {
    engine.put_queue(queue)
}

#[tauri::command]
pub fn delete_queue(engine: State<Shared>, id: String) {
    engine.delete_queue(&id)
}

#[tauri::command]
pub fn start_queue(engine: State<Shared>, id: String) -> bool {
    engine.start_queue(&id)
}

#[tauri::command]
pub fn stop_queue(engine: State<Shared>, id: String) {
    engine.stop_queue(&id)
}

#[tauri::command]
pub fn set_task_queue(engine: State<Shared>, ids: Vec<String>, queue: Option<String>) {
    engine.set_task_queue(&ids, queue)
}

#[tauri::command]
pub fn move_task(engine: State<Shared>, id: String, delta: i32) {
    engine.move_task(&id, delta)
}

/// Repeating queues that started again by themselves after the restart (row 19), each given once.
#[tauri::command]
pub fn take_resumed_queues(engine: State<Shared>) -> Vec<String> {
    engine.take_resumed_queues()
}

#[tauri::command]
pub fn cancel_queue_action(engine: State<Shared>) {
    engine.cancel_queue_action()
}

#[tauri::command]
pub fn pause_task(engine: State<Shared>, id: String) {
    engine.pause(&id)
}

#[tauri::command]
pub fn resume_task(engine: State<Shared>, id: String) {
    engine.resume(&id)
}

#[tauri::command]
pub fn remove_task(engine: State<Shared>, id: String, delete_file: bool) {
    engine.remove(&id, delete_file)
}

#[tauri::command]
pub fn pause_all(engine: State<Shared>) {
    engine.pause_all()
}

#[tauri::command]
pub fn resume_all(engine: State<Shared>) {
    engine.resume_all()
}

#[tauri::command]
pub fn set_settings(engine: State<Shared>, window: tauri::Window, settings: serde_json::Value) {
    let mut settings = engine::settings_from_json(settings, &engine.settings()); // fix 17
    // Browser › Only these file types: plain extensions, the same rule as the add-on's (control.rs).
    settings.browser_types = crate::control::clean_types(settings.browser_types);
    settings.clipboard_ignore = crate::control::clean_sites(settings.clipboard_ignore);
    // aria2: a secret code the first time it's switched on (other apps must send it).
    if settings.rpc_enabled && settings.rpc_secret.trim().is_empty() {
        settings.rpc_secret = uuid::Uuid::new_v4().simple().to_string();
    }
    engine.set_settings(settings);
    let settings = engine.settings();
    // Every other open window follows at once (owner, 2026-12-20: a download window stayed dark after the theme went
    // Light). Not the window that saved it: it already has them, and an echo could undo a field being typed in.
    use tauri::Emitter;
    let from = window.label().to_string();
    let _ = window.app_handle().emit_filter("settings-changed", &settings, |t| match t {
        tauri::EventTarget::Window { label } | tauri::EventTarget::WebviewWindow { label } | tauri::EventTarget::Webview { label } => *label != from,
        _ => true,
    });
}

/// Settings › Advanced › Proxy: why the typed proxy address can't be used, or None (A-3: the page asks the engine's
/// own check instead of keeping a copy of it).
#[tauri::command]
pub fn proxy_problem(url: String) -> Option<&'static str> {
    engine::proxy_url_problem(&url)
}

/// The engine's words the screen needs to know (A-3: one place per rule; api.ts loads them before the first screen).
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EngineWords {
    not_a_link: &'static str,
    web_page: &'static str,
    torrent: &'static str,
    /// Q-3: Show in folder / Open of a download whose folder is gone (its message's title says "Folder not found").
    missing_folder: &'static str,
    /// Answers to what was typed, shown in that window: not errors, so never in the Error log (fix 2.07).
    typed_answers: &'static [&'static str],
}

/// Every answer to what was typed (refused links 3.07 / 3.08, a link with no files 4.09, Rename, Scheduler 7.10 /
/// 7.11, the proxy login 6.13).
pub const TYPED_ANSWERS: &[&str] = &[
    crate::links::NOT_A_LINK,
    crate::links::IS_WEB_PAGE,
    crate::links::IS_TORRENT,
    crate::grabber::NOT_HTTP,
    engine::torrents::NO_FILES_FOUND,
    engine::NO_FILE_NAME,
    engine::NAME_TAKEN,
    engine::SAME_TIMES,
    engine::QUEUE_NAME_TAKEN,
    crate::credentials::USER_FOR_PASSWORD,
];

#[cfg(test)]
mod engine_words_tests {
    /// A-3: no answer twice, none empty (the screen compares with these exact words).
    #[test]
    fn typed_answers_are_known_once() {
        let mut seen = std::collections::HashSet::new();
        for a in super::TYPED_ANSWERS {
            assert!(!a.trim().is_empty());
            assert!(seen.insert(*a), "{a:?} twice");
        }
        assert!(seen.contains(crate::links::NOT_A_LINK) && seen.contains(crate::links::IS_WEB_PAGE) && seen.contains(crate::links::IS_TORRENT));
    }
}

#[tauri::command]
pub fn engine_words() -> EngineWords {
    EngineWords { not_a_link: crate::links::NOT_A_LINK, web_page: crate::links::IS_WEB_PAGE, torrent: crate::links::IS_TORRENT, missing_folder: MISSING_FOLDER, typed_answers: TYPED_ANSWERS }
}

/// Settings › General › Download folder: why WinDM can't save downloads in `path`, or None (6.03).
#[tauri::command]
pub fn download_dir_problem(path: String) -> Option<String> {
    engine::download_dir_problem(std::path::Path::new(path.trim()))
}

/// Settings › Advanced › Let other apps send downloads (aria2): "Ready on port 6800" or why it isn't.
#[tauri::command]
pub fn rpc_state() -> String {
    crate::aria2::state()
}

/// Settings › Advanced › Proxy: the saved user name (never the password) and whether a password is saved.
#[tauri::command]
pub fn proxy_login() -> Option<(String, bool)> {
    crate::credentials::proxy_login().map(|(u, p)| (u, !p.is_empty()))
}

/// Saves the proxy's login in Windows' password store (empty user name = remove) and applies it.
#[tauri::command]
pub fn set_proxy_login(engine: State<Shared>, user: String, password: String) -> Result<(), String> {
    if let Some(why) = crate::credentials::login_problem(&user, &password) {
        return Err(why.into());
    }
    // An empty password box keeps the saved password (the box never shows it).
    let password = match (password.is_empty(), crate::credentials::proxy_login()) {
        (true, Some((_, old))) => old,
        _ => password,
    };
    crate::credentials::save_proxy_login(&user, &password)?;
    engine.reapply_settings();
    Ok(())
}

/// The file-type icon Windows shows for a download (see icon.rs).
#[tauri::command]
pub async fn file_icon(path: String) -> Option<String> {
    // A fresh thread each time: Windows' shell needs COM in single-threaded mode, and a shared worker thread may
    // already have COM in the other mode, which made some icons fail after a restart (FEEDBACK #44).
    tauri::async_runtime::spawn_blocking(move || std::thread::spawn(move || icon::data_url(&path)).join().ok().flatten()).await.ok().flatten()
}

/// The Sign in window's answer (Round G): see `engine::login`.
#[tauri::command]
pub fn sign_in(engine: State<Shared>, id: String, user: String, password: String) -> Result<(), String> {
    engine.sign_in(&id, user, password)
}

/// Opens the file with its default app, or selects it in File Explorer.
#[tauri::command]
pub fn open_task(engine: State<Shared>, id: String, reveal: bool) -> Result<(), String> {
    let task = engine.task(&id).ok_or("Download not found")?;
    // A finished file that was moved or deleted: say so instead of opening the folder (FEEDBACK #15).
    let Some(path) = on_disk(&task) else {
        if task.status == engine::Status::Completed {
            return Err(MISSING_FILE.into());
        }
        // Full test N-2: a download whose folder doesn't exist (removed, or a folder on a drive that isn't there):
        // File Explorer opened the Documents folder instead. Say it.
        if folder_missing(&task.path) {
            return Err(MISSING_FOLDER.into());
        }
        engine::open_path(&task.path, reveal);
        return Ok(());
    };
    engine::open_path(&path, reveal);
    Ok(())
}

/// Where a download is on disk, if it is. A torrent's path is `<its folder>\<torrent name>`; a torrent whose files
/// have no common folder (they sit straight in its folder) is there when that folder still has files in it (owner,
/// 2026-11-28: such torrents showed as missing).
fn on_disk(task: &engine::Task) -> Option<std::path::PathBuf> {
    if task.path.exists() {
        return Some(task.path.clone());
    }
    if task.kind != engine::Kind::Torrent {
        return None;
    }
    let folder = task.path.parent()?;
    std::fs::read_dir(folder).ok()?.flatten().next().map(|_| folder.to_path_buf())
}

pub const MISSING_FOLDER: &str = "This download's folder isn't there any more (it was removed, or its drive isn't connected).";

/// True when neither the download's file nor its folder exists (full test N-2).
pub fn folder_missing(path: &std::path::Path) -> bool {
    !path.exists() && !path.parent().is_some_and(|d| d.is_dir())
}

pub const MISSING_FILE: &str = "This file isn't on your PC any more. It was moved or deleted.";

/// Finished downloads whose file is gone (moved or deleted outside WinDM).
#[tauri::command]
pub fn missing_files(engine: State<Shared>) -> Vec<String> {
    engine.tasks().into_iter().filter(|t| t.status == engine::Status::Completed && on_disk(t).is_none()).map(|t| t.id).collect()
}

#[tauri::command]
pub fn task_segments(engine: State<Shared>, id: String) -> Option<engine::Segments> {
    engine.segments(&id)
}

#[tauri::command]
pub fn set_task_options(engine: State<Shared>, id: String, options: engine::TaskOptions) {
    engine.set_task_options(&id, options)
}

/// Settings › Browser: the browser the add-on last asked from, and how many seconds ago (None = never since start).
#[tauri::command]
pub fn addon_status() -> Option<(String, u64)> {
    crate::control::ADDON_SEEN.locked().clone().map(|(b, at)| (b, crate::engine::now_ms_pub().saturating_sub(at) / 1000))
}

/// Settings › Advanced › Log file › Open folder.
#[tauri::command]
pub fn open_log_folder() {
    let dir = crate::logfile::folder();
    let _ = std::fs::create_dir_all(&dir);
    engine::open_path(&dir, false);
}

/// Settings › Advanced › Backup. One JSON file: WinDM's settings plus the window's own choices kept in localStorage
/// (`local`: sounds, animated icons, shortcuts…), so an import brings everything back.
#[tauri::command]
pub fn export_settings(engine: State<Shared>, path: String, local: serde_json::Value) -> Result<(), String> {
    let doc = export_doc(engine.settings(), local);
    std::fs::write(&path, serde_json::to_vec_pretty(&doc).map_err(|e| e.to_string())?).map_err(|e| format!("Couldn't save the file: {e}"))
}

/// Reads an exported file; returns the window's own choices (`local`) for the window to put back.
#[tauri::command]
pub fn import_settings(engine: State<Shared>, app: tauri::AppHandle, path: String) -> Result<serde_json::Value, String> {
    let bytes = std::fs::read(&path).map_err(|e| format!("Couldn't read the file: {e}"))?;
    let doc: serde_json::Value = serde_json::from_slice(&bytes).map_err(|_| "This isn't a WinDM settings file".to_string())?;
    if doc["windm"] != "settings" {
        return Err("This isn't a WinDM settings file".into());
    }
    let settings: Settings = serde_json::from_value(doc["settings"].clone()).map_err(|e| format!("The settings in this file can't be read: {e}"))?;
    let settings = imported_settings(settings, &engine.settings());
    engine.set_settings(settings.clone());
    use tauri::Emitter;
    let _ = app.emit("settings-changed", &settings);
    Ok(doc["local"].clone())
}

/// Settings › Advanced › Reset all settings: every setting back to how WinDM comes, except the download folder (the
/// list and the files stay where they are).
#[tauri::command]
pub fn reset_settings(engine: State<Shared>, app: tauri::AppHandle) -> Settings {
    let old = engine.settings();
    let fresh = Settings { download_dir: old.download_dir, ytdlp_updated: old.ytdlp_updated, ytdlp_fix_updated: old.ytdlp_fix_updated, deno_updated: old.deno_updated, connections_version: old.connections_version, welcome_done: old.welcome_done, ..Settings::default() };
    engine.set_settings(fresh.clone());
    use tauri::Emitter;
    let _ = app.emit("settings-changed", &fresh);
    fresh
}

/// What Export writes: WinDM's settings and the window's own choices (`local`). Not the secret code for other apps
/// (6.04): it stays on this PC.
fn export_doc(mut settings: Settings, local: serde_json::Value) -> serde_json::Value {
    settings.rpc_secret = String::new();
    serde_json::json!({ "windm": "settings", "version": crate::errors::VERSION, "settings": settings, "local": local })
}

/// The settings an import puts in place, from the file's and this PC's current ones.
fn imported_settings(mut file: Settings, current: &Settings) -> Settings {
    // A file without the secret code (6.04) keeps this PC's; other apps on and still none: a new one, as switching
    // them on makes (an empty code would let any app in).
    if file.rpc_secret.trim().is_empty() {
        file.rpc_secret = current.rpc_secret.clone();
    }
    if file.rpc_enabled && file.rpc_secret.trim().is_empty() {
        file.rpc_secret = uuid::Uuid::new_v4().simple().to_string();
    }
    file
}

#[cfg(test)]
mod nth_name_tests {
    use super::nth_name;

    /// Fix 5 (part B): with Replace the old file, a repeat Download of a grab with /one/photo.png and /two/photo.png
    /// made photo (3).png, photo (4).png: the second link was only ever compared with photo.png. It now stands for
    /// photo (1).png, the name the first Download gave it.
    #[test]
    fn fix_5_the_second_same_named_link_stands_for_name_1() {
        assert_eq!(nth_name(None, "http://127.0.0.1/two/photo.png", 1).as_deref(), Some("photo (1).png"));
        assert_eq!(nth_name(None, "http://127.0.0.1/three/photo.png", 2).as_deref(), Some("photo (2).png"));
        assert_eq!(nth_name(None, "http://127.0.0.1/a.tar.gz", 1).as_deref(), Some("a (1).tar.gz"));
        assert_eq!(nth_name(None, "http://127.0.0.1/one/photo.png", 0), None, "the first link keeps the plain name");
        assert_eq!(nth_name(Some("x.bin".into()), "http://127.0.0.1/y", 1).as_deref(), Some("x (1).bin"));
    }
}

#[cfg(test)]
mod backup_tests {
    use super::{export_doc, imported_settings};
    use crate::engine::Settings;

    /// 6.04: the exported file held the other-apps secret code in plain text. It stays on this PC: an import keeps
    /// this PC's code, and makes one when other apps are on and there is none.
    #[test]
    fn fix_6_04_the_secret_code_stays_out_of_the_exported_file() {
        let mine = Settings { rpc_enabled: true, rpc_secret: "this-pc-secret".into(), ..Settings::default() };
        let doc = export_doc(mine.clone(), serde_json::json!({}));
        assert!(!doc.to_string().contains("this-pc-secret"), "the secret code is in the file");
        let file: Settings = serde_json::from_value(doc["settings"].clone()).unwrap();
        assert_eq!(imported_settings(file.clone(), &mine).rpc_secret, "this-pc-secret");
        let none = Settings { rpc_secret: String::new(), ..Settings::default() };
        let made = imported_settings(file, &none).rpc_secret;
        assert_eq!(made.len(), 32, "other apps are on: they need a code");
        // A file from before still brings its own code.
        let old = Settings { rpc_secret: "old-file-secret".into(), ..Settings::default() };
        assert_eq!(imported_settings(old, &mine).rpc_secret, "old-file-secret");
    }
}

#[cfg(test)]
mod n2_tests {
    // Full test N-2: Show in folder of a download whose folder doesn't exist is refused with plain words.
    #[test]
    fn n2_missing_folder_is_seen() {
        let dir = std::env::temp_dir().join(format!("windm-n2-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(!super::folder_missing(&dir.join("not-yet.bin")), "folder there, file not yet: fine");
        assert!(super::folder_missing(&dir.join("gone").join("file.bin")), "folder gone");
        assert!(super::folder_missing(std::path::Path::new("Q:\\nope\\here\\file.bin")) || cfg!(not(windows)));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
