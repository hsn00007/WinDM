//! Automatic app updates (owner, 2026-11-30; plan `docs/plans/app-updates.md`).
//!
//! At start (a few seconds in), once a day, and when "Check for updates" is pressed, WinDM asks the public release page
//! for `latest.json` (Tauri's updater plugin, https://v2.tauri.app/plugin/updater/). A newer version's file is
//! `WinDM-Setup.exe`, signed with WinDM's update key: the plugin's `download` returns it only after checking that
//! signature. Owner, 2026-12-06: nothing downloads until "Update now"; then it downloads, installs and restarts WinDM
//! (once no download is running: "never during a download").
//! - "Tell me about updates" on (default, the setting `app_auto_update`): the update window (what's new + Update now /
//!   Later) shows at every start until WinDM is updated, and once while WinDM runs when the daily check finds one.
//! - Off: no window; the new version only shows in Settings › General.
//!
//! Linux (AppImage): Tauri's updater replaces the AppImage (`latest.json`'s `linux-x86_64` entry), see `launch`.
//!
//! Installing runs WinDM's own setup window (owner: "like our current installation view") with `--update`, and with
//! `--no-start` when WinDM is quitting anyway.
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_updater::{Update, UpdaterExt};

use crate::engine::Shared;

#[derive(Clone, Debug, Default, Serialize, PartialEq)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum UpdateState {
    #[default]
    Idle,
    Checking,
    /// Checked: this is the newest version.
    Latest,
    /// A newer version is out. `versions`: what's new in each version newer than this one, newest first (one when
    /// only the newest is out or latest.json has no `versions` list).
    Available { version: String, versions: Vec<VersionNotes> },
    Downloading { version: String, percent: u8 },
    /// Downloaded and signature-checked; installing now.
    Ready { version: String },
    /// Update now was pressed while downloads were running: installs when they finish.
    Waiting { version: String },
    Failed { message: String },
}

#[derive(Default)]
pub struct AppUpdate {
    state: Mutex<UpdateState>,
    found: Mutex<Option<Update>>,
    ready: Mutex<Option<PathBuf>>,
    launched: AtomicBool,
    busy: AtomicBool,
    /// The update window waiting for the main page (found before the page listened); taken by `app_update_prompt`.
    prompt: Mutex<Option<UpdatePrompt>>,
    /// The version the update window was shown for in this run (shown once per run, plus at every start).
    prompted: Mutex<Option<String>>,
}

/// What the update window shows.
#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct UpdatePrompt {
    pub version: String,
    pub versions: Vec<VersionNotes>,
}

/// One version's what's new (latest.json's `versions` list, owner 2026-12-06: "what happen when there are multiple
/// updates for like 42, 43, 44" → every version you missed is listed, newest first).
#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct VersionNotes {
    pub version: String,
    pub notes: Vec<String>,
}

/// "1.9.44" → [1, 9, 44] (a "-beta" part is left out), to put versions in order.
fn version_key(v: &str) -> Vec<u64> {
    v.trim().trim_start_matches('v').split(['-', '+']).next().unwrap_or("").split('.').map(|p| p.parse().unwrap_or(0)).collect()
}

/// The versions newer than `current` (up to `newest`), newest first, from latest.json's `versions` list
/// (`[{ "version": "1.9.44", "notes": ["…", "…"] }, …]`). Without that list (latest.json of v1.9.42 and older), only
/// the newest version with latest.json's `notes`.
pub fn missed_versions(raw: &serde_json::Value, body: Option<&str>, newest: &str, current: &str) -> Vec<VersionNotes> {
    let (cur, top) = (version_key(current), version_key(newest));
    let mut list: Vec<VersionNotes> = raw
        .get("versions")
        .and_then(|v| v.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|e| {
                    let version = e.get("version")?.as_str()?.trim().trim_start_matches('v').to_string();
                    let text = match e.get("notes")? {
                        serde_json::Value::Array(l) => l.iter().filter_map(|x| x.as_str()).collect::<Vec<_>>().join("
"),
                        serde_json::Value::String(t) => t.clone(),
                        _ => return None,
                    };
                    let k = version_key(&version);
                    (k > cur && k <= top).then(|| VersionNotes { notes: note_lines(Some(&text)), version })
                })
                .collect()
        })
        .unwrap_or_default();
    list.sort_by(|a, b| version_key(&b.version).cmp(&version_key(&a.version)));
    list.dedup_by(|a, b| a.version == b.version);
    if !list.iter().any(|v| version_key(&v.version) == top) {
        list.insert(0, VersionNotes { version: newest.to_string(), notes: note_lines(body) });
    }
    list
}

/// latest.json's notes as short points: one per line, without "-", "*" or "•" in front; at most 8. Notes written as
/// one line (v1.9.42 and older) are split into their sentences and "; " parts (owner, 2026-12-06: "make the text into
/// multiple bullet points").
pub fn note_lines(body: Option<&str>) -> Vec<String> {
    let lines: Vec<&str> = body.unwrap_or("").lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    let parts: Vec<String> = if lines.len() == 1 {
        lines[0].split("; ").flat_map(|p| p.split(". ")).map(str::to_string).collect()
    } else {
        lines.iter().map(|l| l.to_string()).collect()
    };
    parts
        .iter()
        .map(|l| l.trim().trim_start_matches(['-', '*', '•']).trim().trim_end_matches('.').trim())
        .filter(|l| !l.is_empty())
        .map(|l| {
            let mut c = l.chars();
            c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
        })
        .take(8)
        .collect()
}

fn set(app: &AppHandle, s: UpdateState) {
    let u = app.state::<AppUpdate>();
    *u.state.lock().unwrap() = s.clone();
    let _ = app.emit("app-update", s);
}

pub fn state(app: &AppHandle) -> UpdateState {
    app.state::<AppUpdate>().state.lock().unwrap().clone()
}

/// Where the downloaded setup waits (WinDM's own folder in LocalAppData). Emptied at every start: an update that was
/// ready has installed when WinDM quit, and a half-finished one is fetched again.
fn update_dir() -> PathBuf {
    dirs::data_local_dir().unwrap_or_else(std::env::temp_dir).join("WinDM").join("update")
}

/// Checks for a newer version. `user` = the Check for updates button (shows "You have the latest version"; no window,
/// Settings shows the version and what's new).
/// Returns false when the update page couldn't be reached (the PC is offline): the automatic check tries again soon.
pub async fn check(app: AppHandle, user: bool) -> bool {
    let u = app.state::<AppUpdate>();
    if u.busy.swap(true, Ordering::SeqCst) {
        return true;
    }
    // Already downloaded: nothing to check until it's installed.
    if matches!(state(&app), UpdateState::Ready { .. } | UpdateState::Waiting { .. }) {
        u.busy.store(false, Ordering::SeqCst);
        return true;
    }
    set(&app, UpdateState::Checking);
    let found = match app.updater_builder().timeout(Duration::from_secs(30)).build() {
        Ok(up) => up.check().await,
        Err(e) => Err(e),
    };
    match found {
        Ok(Some(update)) => {
            let version = update.version.clone();
            let versions = missed_versions(&update.raw_json, update.body.as_deref(), &update.version, &update.current_version);
            *u.found.lock().unwrap() = Some(update);
            u.busy.store(false, Ordering::SeqCst);
            set(&app, UpdateState::Available { version: version.clone(), versions: versions.clone() });
            let tell = app.state::<Shared>().settings().app_auto_update;
            let first = u.prompted.lock().unwrap().as_deref() != Some(version.as_str());
            if !user && tell && first {
                *u.prompted.lock().unwrap() = Some(version.clone());
                let prompt = UpdatePrompt { version, versions };
                *u.prompt.lock().unwrap() = Some(prompt.clone());
                let _ = app.emit("app-update-prompt", prompt);
            }
            return true;
        }
        Ok(None) => set(&app, if user { UpdateState::Latest } else { UpdateState::Idle }),
        // No connection (offline, just after wake or start): not an error (owner, 2026-12-19: "only check update when
        // pc is online"). Settings says so when the button was clicked; the automatic check tries again later.
        Err(e) if is_offline_error(&e) => {
            set(&app, if user { UpdateState::Failed { message: "No internet connection. Check again when the PC is online.".into() } } else { UpdateState::Idle });
            u.busy.store(false, Ordering::SeqCst);
            return false;
        }
        Err(e) => {
            crate::errors::report(&app, "Updates", "WinDM", &format!("Couldn't check for a new WinDM version: {e}"), false);
            set(&app, if user { UpdateState::Failed { message: "Couldn't reach the update page. Try again later.".into() } } else { UpdateState::Idle });
        }
    }
    u.busy.store(false, Ordering::SeqCst);
    true
}

/// The update page couldn't be reached at all (no connection, name not found, timed out), unlike an answer that
/// was wrong (bad signature, missing file).
fn is_offline_error(e: &tauri_plugin_updater::Error) -> bool {
    match e {
        tauri_plugin_updater::Error::Reqwest(e) => e.is_connect() || e.is_timeout() || (e.is_request() && e.status().is_none()),
        _ => false,
    }
}

/// Whether Windows says the PC is connected to the internet (its network icon; Network List Manager). When Windows
/// can't tell, it counts as online, so the check is never held back for good.
#[cfg(windows)]
fn pc_online() -> bool {
    use windows::Win32::Networking::NetworkListManager::{INetworkListManager, NetworkListManager};
    use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_ALL, COINIT_MULTITHREADED};
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        match CoCreateInstance::<_, INetworkListManager>(&NetworkListManager, None, CLSCTX_ALL) {
            Ok(nlm) => nlm.IsConnectedToInternet().map(|b| b.as_bool()).unwrap_or(true),
            Err(_) => true,
        }
    }
}

/// Linux: what NetworkManager says (the desktop's network icon); without it, online.
#[cfg(target_os = "linux")]
fn pc_online() -> bool {
    crate::sys::linux::pc_online()
}

#[cfg(not(any(windows, target_os = "linux")))]
fn pc_online() -> bool {
    true
}

/// Waits until the PC is online (asks Windows every 30 s).
async fn wait_online() {
    while !tauri::async_runtime::spawn_blocking(pc_online).await.unwrap_or(true) {
        tokio::time::sleep(Duration::from_secs(30)).await;
    }
}

/// Update now: downloads the version `check` found, checks its signature and installs it.
pub async fn download(app: AppHandle) {
    let u = app.state::<AppUpdate>();
    let Some(update) = u.found.lock().unwrap().clone() else { return };
    if u.busy.swap(true, Ordering::SeqCst) {
        return;
    }
    let version = update.version.clone();
    let versions = missed_versions(&update.raw_json, update.body.as_deref(), &update.version, &update.current_version);
    set(&app, UpdateState::Downloading { version: version.clone(), percent: 0 });
    let mut got = 0u64;
    let mut last = 0u8;
    let progress_app = app.clone();
    let v = version.clone();
    let result = update
        .download(
            move |chunk, total| {
                got += chunk as u64;
                let p = total.filter(|t| *t > 0).map(|t| (got * 100 / t).min(100) as u8).unwrap_or(0);
                if p >= last + 5 {
                    last = p;
                    set(&progress_app, UpdateState::Downloading { version: v.clone(), percent: p });
                }
            },
            || {},
        )
        .await;
    let saved = result.map_err(|e| e.to_string()).and_then(|bytes| {
        let dir = update_dir();
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let path = dir.join(if cfg!(windows) { format!("WinDM-Setup-{version}.exe") } else { format!("WinDM-{version}.AppImage") });
        std::fs::write(&path, bytes).map_err(|e| e.to_string())?;
        Ok(path)
    });
    u.busy.store(false, Ordering::SeqCst);
    match saved {
        Ok(path) => {
            *u.ready.lock().unwrap() = Some(path);
            crate::errors::note(&app, "Updates", "WinDM", &format!("WinDM {version} downloaded; installing"));
            set(&app, UpdateState::Ready { version });
            install_now(app);
        }
        Err(e) => {
            crate::errors::report(&app, "Updates", "WinDM", &format!("Couldn't download WinDM {version}: {e}"), false);
            set(&app, UpdateState::Available { version, versions });
        }
    }
}

/// Installs the downloaded update at once, or once no download is running.
pub fn install_now(app: AppHandle) {
    let (UpdateState::Ready { version } | UpdateState::Waiting { version }) = state(&app) else { return };
    if !app.state::<Shared>().downloads_running() {
        launch(&app, false);
        return;
    }
    set(&app, UpdateState::Waiting { version });
    tauri::async_runtime::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(5)).await;
            if !matches!(state(&app), UpdateState::Waiting { .. }) {
                return;
            }
            if !app.state::<Shared>().downloads_running() {
                launch(&app, false);
                return;
            }
        }
    });
}

/// Linux: Tauri's updater puts the downloaded AppImage (its signature was checked by `download`) in place of the one
/// that runs (`$APPIMAGE`), then WinDM starts again from it, unless it is quitting anyway.
#[cfg(target_os = "linux")]
fn launch(app: &AppHandle, quitting: bool) {
    let u = app.state::<AppUpdate>();
    let Some(path) = u.ready.lock().unwrap().clone() else { return };
    let Some(update) = u.found.lock().unwrap().clone() else { return };
    if u.launched.swap(true, Ordering::SeqCst) {
        return;
    }
    let installed = std::fs::read(&path).map_err(|e| e.to_string()).and_then(|bytes| update.install(bytes).map_err(|e| e.to_string()));
    if let Err(e) = installed {
        u.launched.store(false, Ordering::SeqCst);
        crate::errors::report(app, "Updates", "WinDM", &format!("Couldn't install the WinDM update: {e}"), false);
        return;
    }
    let _ = std::fs::remove_file(&path);
    if quitting {
        return;
    }
    app.state::<Shared>().pause_all();
    // The new copy starts a moment after this one has quit, so it doesn't meet this one and hand over to it.
    if let Some(exe) = crate::sys::linux::launch_path() {
        let _ = std::process::Command::new("sh").arg("-c").arg("sleep 2; exec \"$0\"").arg(exe).stdin(std::process::Stdio::null()).spawn();
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_millis(600)).await;
        app.exit(0);
    });
}

#[cfg(not(any(windows, target_os = "linux")))]
fn launch(_app: &AppHandle, _quitting: bool) {}

/// Runs the downloaded setup and quits WinDM. `quitting` = WinDM is closing anyway (don't start it again).
#[cfg(windows)]
fn launch(app: &AppHandle, quitting: bool) {
    use std::os::windows::process::CommandExt;
    let u = app.state::<AppUpdate>();
    let Some(path) = u.ready.lock().unwrap().clone() else { return };
    if u.launched.swap(true, Ordering::SeqCst) {
        return;
    }
    let mut args = vec!["--update"];
    if quitting {
        args.push("--no-start");
    }
    const DETACHED_PROCESS: u32 = 0x0000_0008;
    if let Err(e) = std::process::Command::new(&path).args(&args).creation_flags(DETACHED_PROCESS).spawn() {
        u.launched.store(false, Ordering::SeqCst);
        crate::errors::report(app, "Updates", "WinDM", &format!("Couldn't start the WinDM update: {e}"), false);
        return;
    }
    if !quitting {
        // Same as Quit in the tray: running downloads are saved first (none should be running here).
        app.state::<Shared>().pause_all();
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(Duration::from_millis(600)).await;
            app.exit(0);
        });
    }
}

/// WinDM is quitting while an update waits for downloads to finish: it installs now.
pub fn on_exit(app: &AppHandle) {
    launch(app, true);
}

/// At start: empty the update folder, then check a few seconds after start (the update window shows at every start
/// until WinDM is updated) and once a day while WinDM runs.
pub fn start(app: AppHandle) {
    let _ = std::fs::remove_dir_all(update_dir());
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_secs(4)).await;
        loop {
            // Only when the PC is online (owner, 2026-12-19); a check that still couldn't reach the page (Windows said
            // online too early) tries again in 30 minutes instead of tomorrow.
            wait_online().await;
            let reached = check(app.clone(), false).await;
            tokio::time::sleep(Duration::from_secs(if reached { 24 * 60 * 60 } else { 30 * 60 })).await;
        }
    });
}

#[tauri::command]
pub fn app_update_state(app: AppHandle) -> UpdateState {
    state(&app)
}

/// The update window found before the main page was listening (shown once).
#[tauri::command]
pub fn app_update_prompt(app: AppHandle) -> Option<UpdatePrompt> {
    app.state::<AppUpdate>().prompt.lock().unwrap().take()
}

#[tauri::command]
pub async fn app_update_check(app: AppHandle) {
    check(app, true).await;
}

#[tauri::command]
pub async fn app_update_download(app: AppHandle) {
    download(app).await;
}

#[tauri::command]
pub fn app_update_install(app: AppHandle) {
    install_now(app);
}

#[cfg(test)]
mod tests {
    use super::{missed_versions, note_lines};

    #[test]
    fn notes_become_lines() {
        assert_eq!(note_lines(Some("- Window fits the screen\n\n* Speed keeps its period\n• Fixed a crash")), ["Window fits the screen", "Speed keeps its period", "Fixed a crash"]);
        assert_eq!(note_lines(Some("One line only")), ["One line only"]);
        assert_eq!(
            note_lines(Some("Window opens at a size that fits your screen and remembers it; Speed graph keeps its period. Add-on 1.9.42: press Reload in the extensions page.")),
            ["Window opens at a size that fits your screen and remembers it", "Speed graph keeps its period", "Add-on 1.9.42: press Reload in the extensions page"]
        );
        assert!(note_lines(None).is_empty());
    }

    #[test]
    fn every_missed_version_newest_first() {
        let raw = serde_json::json!({ "versions": [
            { "version": "1.9.42", "notes": ["Window fits", "Speed keeps its period"] },
            { "version": "1.9.44", "notes": ["Torrents start faster"] },
            { "version": "1.9.43", "notes": "Help row gone" },
            { "version": "1.9.41", "notes": ["Old"] }
        ]});
        let v = missed_versions(&raw, Some("x"), "1.9.44", "1.9.41");
        let names: Vec<&str> = v.iter().map(|x| x.version.as_str()).collect();
        assert_eq!(names, ["1.9.44", "1.9.43", "1.9.42"]);
        assert_eq!(v[2].notes, ["Window fits", "Speed keeps its period"]);
        assert_eq!(v[1].notes, ["Help row gone"]);
        // Only newer than yours: on 1.9.43, only 1.9.44.
        assert_eq!(missed_versions(&raw, None, "1.9.44", "1.9.43").len(), 1);
        // An old latest.json (no list): the newest with its notes.
        let old = missed_versions(&serde_json::json!({}), Some("- A
- B"), "1.9.42", "1.9.41");
        assert_eq!(old.len(), 1);
        assert_eq!(old[0].notes, ["A", "B"]);
        // 1.9.10 is newer than 1.9.9.
        let raw2 = serde_json::json!({ "versions": [{ "version": "1.9.10", "notes": ["Ten"] }, { "version": "1.9.9", "notes": ["Nine"] }] });
        assert_eq!(missed_versions(&raw2, None, "1.9.10", "1.9.8").len(), 2);
    }
}
