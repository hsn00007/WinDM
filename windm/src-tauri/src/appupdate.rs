//! Automatic app updates (owner, 2026-11-30; plan `docs/plans/app-updates.md`).
//!
//! Once a day (and when "Check for updates" is pressed) WinDM asks the public release page for `latest.json`
//! (Tauri's updater plugin, https://v2.tauri.app/plugin/updater/). A newer version's file is `WinDM-Setup.exe`, signed
//! with WinDM's update key: the plugin's `download` returns it only after checking that signature.
//! - "Update automatically" on (default): it downloads in the background; "Update ready · Restart now" appears.
//!   Restart now installs at once, or as soon as no download is running ("never during a download").
//!   Otherwise ("Later") it installs when WinDM quits.
//! - Off: WinDM only says a new version is out; Download (Settings › General) fetches it, then the same as above.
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
    /// A newer version is out (Update automatically is off, or its download failed).
    Available { version: String },
    Downloading { version: String, percent: u8 },
    /// Downloaded and signature-checked; installs on Restart now or when WinDM quits.
    Ready { version: String },
    /// Restart now was pressed while downloads were running: installs when they finish.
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

/// Checks for a newer version. `user` = the Check for updates button (shows "You have the latest version").
pub async fn check(app: AppHandle, user: bool) {
    let u = app.state::<AppUpdate>();
    if u.busy.swap(true, Ordering::SeqCst) {
        return;
    }
    // Already downloaded: nothing to check until it's installed.
    if matches!(state(&app), UpdateState::Ready { .. } | UpdateState::Waiting { .. }) {
        u.busy.store(false, Ordering::SeqCst);
        return;
    }
    set(&app, UpdateState::Checking);
    let found = match app.updater_builder().timeout(Duration::from_secs(30)).build() {
        Ok(up) => up.check().await,
        Err(e) => Err(e),
    };
    match found {
        Ok(Some(update)) => {
            let version = update.version.clone();
            *u.found.lock().unwrap() = Some(update);
            let auto = app.state::<Shared>().settings().app_auto_update;
            u.busy.store(false, Ordering::SeqCst);
            if auto {
                download(app).await;
            } else {
                set(&app, UpdateState::Available { version });
            }
            return;
        }
        Ok(None) => set(&app, if user { UpdateState::Latest } else { UpdateState::Idle }),
        Err(e) => {
            crate::errors::report(&app, "Updates", "WinDM", &format!("Couldn't check for a new WinDM version: {e}"), false);
            set(&app, if user { UpdateState::Failed { message: "Couldn't reach the update page. Try again later.".into() } } else { UpdateState::Idle });
        }
    }
    u.busy.store(false, Ordering::SeqCst);
}

/// Downloads the version `check` found and checks its signature.
pub async fn download(app: AppHandle) {
    let u = app.state::<AppUpdate>();
    let Some(update) = u.found.lock().unwrap().clone() else { return };
    if u.busy.swap(true, Ordering::SeqCst) {
        return;
    }
    let version = update.version.clone();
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
        let path = dir.join(format!("WinDM-Setup-{version}.exe"));
        std::fs::write(&path, bytes).map_err(|e| e.to_string())?;
        Ok(path)
    });
    u.busy.store(false, Ordering::SeqCst);
    match saved {
        Ok(path) => {
            *u.ready.lock().unwrap() = Some(path);
            crate::errors::note(&app, "Updates", "WinDM", &format!("WinDM {version} downloaded; it installs on Restart now or when WinDM quits"));
            set(&app, UpdateState::Ready { version });
        }
        Err(e) => {
            crate::errors::report(&app, "Updates", "WinDM", &format!("Couldn't download WinDM {version}: {e}"), false);
            set(&app, UpdateState::Available { version });
        }
    }
}

/// Restart now: installs at once, or once no download is running.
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

/// Runs the downloaded setup and quits WinDM. `quitting` = WinDM is closing anyway (don't start it again).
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

/// WinDM is quitting: a downloaded update installs now (owner: "Later" = install when I quit).
pub fn on_exit(app: &AppHandle) {
    launch(app, true);
}

/// At start: empty the update folder, then check a minute after start and once a day while WinDM runs.
pub fn start(app: AppHandle) {
    let _ = std::fs::remove_dir_all(update_dir());
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_secs(60)).await;
        loop {
            check(app.clone(), false).await;
            tokio::time::sleep(Duration::from_secs(24 * 60 * 60)).await;
        }
    });
}

#[tauri::command]
pub fn app_update_state(app: AppHandle) -> UpdateState {
    state(&app)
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
