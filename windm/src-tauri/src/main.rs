#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use crate::lock::Lock;
mod keepactive;
mod accent;
mod appupdate;
mod aria2;
mod cdp;
mod commands;
mod credentials;
mod control;
mod engine;
mod fonts;
mod notify;
mod pcside;
mod logfile;
mod errors;
mod grabber;
mod links;
mod lock;
mod stats;
mod sys;
mod icon;
mod media;
mod post;
mod secure;
mod site;
mod spotify;
mod streamproxy;
mod tools;
mod remote;
mod torrent;
mod winplace;

/// A test's own folder under the temp folder, removed when the test ends (the same file windm-core's tests use).
#[cfg(test)]
#[path = "../../../windm-core/tests/common/mod.rs"]
mod test_dir;

use engine::Shared;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, State, WindowEvent};

/// A small window of its own (owner, v1.4 "dialogs first"): Download file / Download video /
/// download progress. Windows' own title bar gives Minimize and Close; it can't be maximized.
pub fn open_small_window(app: &AppHandle, kind: &str, id: &str, title: &str, width: f64, height: f64) {
    // Window labels allow letters, digits, '-' and '_' (the extension's ids use '_').
    let safe: String = id.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').take(64).collect();
    let label = format!("{kind}-{safe}");
    if let Some(w) = app.get_webview_window(&label) {
        let _ = w.unminimize();
        let _ = w.show();
        bring_to_front(w);
        return;
    }
    // Two quick double-clicks asked at the same moment, before the first window existed, and two windows opened for one
    // download (owner, 2026-12-20). The second ask now leaves it to the first; it shows itself when it's ready.
    static OPENING: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
    {
        use crate::lock::Lock;
        let mut opening = OPENING.locked();
        if opening.contains(&label) {
            return;
        }
        opening.push(label.clone());
    }
    struct Done(String);
    impl Drop for Done {
        fn drop(&mut self) {
            use crate::lock::Lock;
            OPENING.locked().retain(|l| *l != self.0);
        }
    }
    let _done = Done(label.clone());
    let settings = app.state::<Shared>().settings();
    let theme = match settings.theme.as_str() {
        "light" => Some(tauri::Theme::Light),
        "system" => None,
        // A Custom theme is light when its background is light (same rule as the page, theme.ts `customTheme`).
        "custom" if light_color(&settings.custom_background) => Some(tauri::Theme::Light),
        _ => Some(tauri::Theme::Dark),
    };
    let url = tauri::WebviewUrl::App(format!("index.html?w={kind}&id={safe}").into());
    let builder = tauri::WebviewWindowBuilder::new(app, &label, url)
        .title(title)
        .inner_size(width, height)
        .resizable(false)
        .maximizable(false)
        .theme(theme)
        .center()
        .focused(true)
        .always_on_top(true);
    // Small windows are solid in every theme (owner, 2026-11-28). Painted in the theme's base color from the first frame, so no see-through strip shows
    // before the page draws.
    let builder = builder.background_color(base_color(&settings));
    // Hidden until its page has drawn and sized itself (owner, 2026-11-28: Add download flashed a faint outline, then a
    // big empty box, then shrank). The page calls `window_ready`; if it can't, the window shows anyway after 2.5 s
    // (the Download video window waits up to 1.2 s for its qualities after its page has loaded).
    let builder = builder.visible(false);
    if let Ok(w) = builder.build() {
        title_bar(&w, &format!("#{:02X}{:02X}{:02X}", base_color(&settings).0, base_color(&settings).1, base_color(&settings).2));
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(2500)).await;
            if w.is_visible().is_ok_and(|v| !v) {
                place(&w);
                let _ = w.show();
                bring_to_front(w);
            }
        });
    }
}

/// WinDM's main window with Settings open at `page` (the limit dialog's "Change download limit": "downloads").
#[tauri::command]
fn open_settings_page(app: AppHandle, page: String) {
    let _ = show_main(&app);
    let _ = tauri::Emitter::emit(&app, "open-settings", page);
}

/// The owner's link rule: a small window's "Open in Site grabber" / "Open in Torrents" shows the main window on that
/// page with the link (the same events the browser add-on uses).
#[tauri::command]
fn open_link_in_main(app: AppHandle, page: String, url: String) -> Result<(), String> {
    let event = match page.as_str() {
        "site" => "open-grab",
        "torrents" => "open-torrent",
        _ => return Err("Unknown page".into()),
    };
    let _ = show_main(&app);
    tauri::Emitter::emit(&app, event, url).map_err(|e| e.to_string())
}

/// A small window's page has drawn itself at its size: show it, in front (see `open_small_window`).
// async: it waits for the size below; a sync command runs on the main thread, which is the one that applies it.
#[tauri::command]
async fn window_ready(window: tauri::WebviewWindow, width: Option<f64>, height: Option<f64>) {
    if window.is_visible().is_ok_and(|v| !v) {
        // Windows applies a size change later (tao posts it: SWP_ASYNCWINDOWPOS), so the page's own setSize could still
        // be waiting when the window showed: it opened at its first size, then shrank (owner, 2026-12-03: empty space at
        // the bottom for a moment). Wait until Windows has the page's size (at most ~0.3 s).
        if let (Some(w), Some(h)) = (width, height) {
            let want = tauri::LogicalSize::new(w, h).to_physical::<i32>(window.scale_factor().unwrap_or(1.0));
            let _ = window.set_size(tauri::LogicalSize::new(w, h));
            for _ in 0..30 {
                if window.inner_size().is_ok_and(|s| (s.width as i32 - want.width).abs() <= 2 && (s.height as i32 - want.height).abs() <= 2) {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
        }
        // Centered at its final size here, right before it shows (owner, 2026-11-28 late: the download window showed,
        // then jumped to the middle: the page's own center() ran ~0.6 s after the window was shown).
        place(&window);
        let _ = window.show();
        bring_to_front(window);
    }
}

/// The small windows that open in the middle of the screen (not the main window, not the flyouts under a button).
const PLACED_KINDS: [&str; 9] = ["add", "login", "exists", "limit", "confirm", "video", "dl", "playlist", "spotify"];

/// Centers a small window; when another visible one already sits there, it opens a step lower and to the right, as
/// Windows cascades its windows (owner, 2026-12-03: windows exactly on top of each other couldn't be told apart).
fn place(w: &tauri::WebviewWindow) {
    let _ = w.center();
    let (Ok(mut pos), Ok(size)) = (w.outer_position(), w.outer_size()) else { return };
    let small = |label: &str| PLACED_KINDS.iter().any(|k| label.strip_prefix(k).is_some_and(|r| r.starts_with('-')));
    let taken: Vec<tauri::PhysicalPosition<i32>> = w
        .app_handle()
        .webview_windows()
        .values()
        .filter(|o| o.label() != w.label() && small(o.label()))
        .filter(|o| o.is_visible().unwrap_or(false) && !o.is_minimized().unwrap_or(false))
        .filter_map(|o| o.outer_position().ok())
        .collect();
    let step = (32.0 * w.scale_factor().unwrap_or(1.0)).round() as i32;
    // The work area's bottom right: a step that would push the window off the screen isn't taken.
    let edge = w.current_monitor().ok().flatten().map(|m| {
        let (p, s) = (m.work_area().position, m.work_area().size);
        (p.x + s.width as i32, p.y + s.height as i32)
    });
    let near = |a: &tauri::PhysicalPosition<i32>| taken.iter().any(|t| (t.x - a.x).abs() < step / 2 && (t.y - a.y).abs() < step / 2);
    let mut moved = false;
    for _ in 0..10 {
        if !near(&pos) {
            break;
        }
        let next = tauri::PhysicalPosition::new(pos.x + step, pos.y + step);
        if edge.is_some_and(|(r, b)| next.x + size.width as i32 > r || next.y + size.height as i32 > b) {
            break;
        }
        pos = next;
        moved = true;
    }
    if moved {
        let _ = w.set_position(pos);
    }
}

/// FEEDBACK #9 / #20: Windows keeps a window that another program (the browser) is using in front of a new one.
/// The small window opens "always on top", takes the focus, then becomes a normal window again.
/// Windows' own title bar on a small window: the window's own base color, active or not (owner, 2026-12-20: newer
/// Windows drew its Mica backdrop there while the window was active, which looked frosted; with no backdrop it was
/// near-black, "too dark"). DWMSBT_NONE = no system backdrop; DWMWA_CAPTION_COLOR = the bar's color (COLORREF 0x00BBGGRR).
/// https://learn.microsoft.com/windows/win32/api/dwmapi/ne-dwmapi-dwmwindowattribute
fn title_bar(w: &tauri::WebviewWindow, hex: &str) {
    #[cfg(windows)]
    if let Ok(hwnd) = w.hwnd() {
        use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMSBT_NONE, DWMWA_CAPTION_COLOR, DWMWA_SYSTEMBACKDROP_TYPE};
        let hwnd = windows::Win32::Foundation::HWND(hwnd.0);
        let none = DWMSBT_NONE;
        unsafe {
            let _ = DwmSetWindowAttribute(hwnd, DWMWA_SYSTEMBACKDROP_TYPE, &none as *const _ as *const core::ffi::c_void, std::mem::size_of_val(&none) as u32);
        }
        let h = hex.trim_start_matches('#');
        if let Ok(rgb) = u32::from_str_radix(h.get(..6).unwrap_or(""), 16) {
            let colorref: u32 = ((rgb & 0xFF) << 16) | (rgb & 0xFF00) | ((rgb >> 16) & 0xFF);
            unsafe {
                let _ = DwmSetWindowAttribute(hwnd, DWMWA_CAPTION_COLOR, &colorref as *const _ as *const core::ffi::c_void, 4);
            }
        }
    }
    #[cfg(not(windows))]
    let _ = (w, hex);
}

/// A small window's page tells its title bar color after a theme change (smallwindow.tsx).
#[tauri::command]
fn title_bar_color(window: tauri::WebviewWindow, color: String) {
    title_bar(&window, &color);
}

fn bring_to_front(w: tauri::WebviewWindow) {
    let _ = w.set_always_on_top(true);
    let _ = w.set_focus();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(600)).await;
        let _ = w.set_focus();
        let _ = w.set_always_on_top(false);
    });
}

/// What a small window shows (kept until the window is done).
#[tauri::command]
fn window_payload(engine: State<Shared>, id: String) -> Option<serde_json::Value> {
    engine.window_payloads.locked().get(&id).cloned()
}

/// The Download audio window for a Spotify link (Figma 175043-10489 / -10614).
// async: opening a window from a sync command deadlocks on Windows (Tauri docs, WebviewWindowBuilder::new;
// v1.8 test #64: white window, app frozen).
#[tauri::command]
async fn open_spotify_window(app: AppHandle, engine: State<'_, Shared>, url: String) -> Result<(), String> {
    let id = uuid::Uuid::new_v4().to_string();
    let folder = engine.sorted_dir("Music", &url);
    engine.window_payloads.locked().insert(id.clone(), serde_json::json!({ "id": id, "url": url, "folder": folder }));
    open_small_window(&app, "spotify", &id, "Download audio · WinDM", 580.0, 480.0);
    Ok(())
}

/// The Download playlist window (Figma 175043-10780): a playlist link pasted in WinDM.
// async: opening a window from a sync command deadlocks on Windows (Tauri docs, WebviewWindowBuilder::new;
// v1.8 test #64: white window, app frozen).
#[tauri::command]
async fn open_playlist_window(app: AppHandle, engine: State<'_, Shared>, url: String) -> Result<(), String> {
    let id = uuid::Uuid::new_v4().to_string();
    let folder = engine.sorted_dir("Video", &url);
    let music = engine.sorted_dir("Music", &url);
    engine.window_payloads.locked().insert(id.clone(), serde_json::json!({ "id": id, "url": url, "folder": folder, "musicFolder": music }));
    open_small_window(&app, "playlist", &id, "Download playlist · WinDM", 640.0, 600.0);
    Ok(())
}

/// The Download video window (Figma picker) for a video link pasted in WinDM (FEEDBACK #32).
// async: opening a window from a sync command deadlocks on Windows (Tauri docs, WebviewWindowBuilder::new;
// v1.8 test #64: white window, app frozen).
#[tauri::command]
async fn open_video_window(app: AppHandle, engine: State<'_, Shared>, url: String) -> Result<(), String> {
    let id = uuid::Uuid::new_v4().to_string();
    let folder = engine.sorted_dir("Video", &url);
    engine.window_payloads.locked().insert(id.clone(), serde_json::json!({ "id": id, "url": url, "quality": "best", "title": null, "thumbnail": null, "site": null, "label": null, "size": null, "folder": folder }));
    open_small_window(&app, "video", &id, "Download video · WinDM", 580.0, 360.0);
    Ok(())
}

/// The Add download window (owner, 2026-11-28, pop-ups plan part 1): a file link pasted in WinDM or + Add opens the
/// same movable small window the browser's downloads use, instead of a dialog inside the main window.
// async: opening a window from a sync command deadlocks on Windows (see open_spotify_window).
#[tauri::command]
async fn open_add_window(app: AppHandle, engine: State<'_, Shared>, url: String) -> Result<(), String> {
    // + Add (no link) has one window only: clicking it again brings that window to the front (owner, 2026-11-28).
    // A pasted link still opens a window of its own, like the browser's downloads.
    let id = if url.is_empty() { "plus".to_string() } else { uuid::Uuid::new_v4().to_string() };
    if url.is_empty() && app.get_webview_window("add-plus").is_some() {
        open_small_window(&app, "add", &id, "Add download · WinDM", 580.0, 300.0);
        return Ok(());
    }
    engine.window_payloads.locked().insert(id.clone(), serde_json::json!({ "id": id, "url": url }));
    open_small_window(&app, "add", &id, "Add download · WinDM", 580.0, 300.0);
    Ok(())
}

#[tauri::command]
async fn open_download_window(app: AppHandle, engine: State<'_, Shared>, id: String) -> Result<(), String> {
    let name = engine.task(&id).map(|t| t.file_name).unwrap_or_default();
    open_small_window(&app, "dl", &id, &format!("{name} · WinDM"), 460.0, 440.0);
    Ok(())
}

/// A flyout of a small window (the download window's Speed) as a window of its own, so it can reach past the
/// window's edges (owner, v1.8 test #55; Figma 175012-4758: under the button). Borderless, with Windows' Acrylic
/// behind it; it closes itself when it loses the focus. A second call while it's open closes it.
/// `x`, `y`: its top-left corner on the screen, in logical pixels. Async: building a window from a sync command
/// deadlocks on Windows (v1.8 test #64).
#[tauri::command]
async fn open_flyout(app: AppHandle, window: tauri::WebviewWindow, kind: String, id: String, x: f64, y: f64, width: f64, height: f64, show: Option<bool>, top: Option<f64>) -> Result<bool, String> {
    // show = false: build it hidden ahead of time, so a click only has to show it (owner, 2026-11-28: it was slow and
    // sometimes needed two clicks, because every click built a new window).
    let show = show.unwrap_or(true);
    // Speed (#55), When done (owner, v1.9.2 #102) and the Download later queue list (owner, 2026-11-28 late: it was cut
    // by the window's edge) open under their buttons as windows of their own.
    let title = match kind.as_str() {
        "speed" | "prespeed" => "Speed · WinDM",
        "when" => "When done · WinDM",
        "queues" => "Queues · WinDM",
        _ => return Err("Unknown flyout".into()),
    };
    let safe: String = id.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').take(64).collect();
    let label = format!("fly-{kind}-{safe}");
    if let Some(w) = app.get_webview_window(&label) {
        if !show {
            return Ok(false);
        }
        // One click closes an open flyout (owner, 2026-11-28: it took two). Clicking its button first takes the focus
        // from the flyout, which hides it; that same click must not show it again.
        if w.is_visible().unwrap_or(false) || hidden_just_now(&label) {
            hide_flyout(&app, &w);
            return Ok(false);
        }
        // Only one flyout per window: Speed closes when When done opens (owner, 2026-11-28).
        hide_flyouts_of(&app, &safe);
        // Built already: move it under the button (or wherever it fits whole, `flyout_pos`) and show it.
        let (fw, fh) = w.outer_size().ok().zip(w.scale_factor().ok()).map(|(s, f)| (s.width as f64 / f, s.height as f64 / f)).unwrap_or((width, height));
        let (px, py) = flyout_pos(&window, x, y, fw, fh, top);
        let _ = w.set_position(tauri::LogicalPosition::new(px, py));
        keepactive::hold(&window);
        let _ = w.show();
        let _ = w.set_focus();
        return Ok(true);
    }
    if show {
        hide_flyouts_of(&app, &safe);
    }
    // Linux: building a window takes longer, and the page's second "build it hidden" came while the first was still
    // building ("a webview with label … already exists" in the Error log). A second hidden build leaves it to the first.
    #[cfg(target_os = "linux")]
    let _building = {
        static BUILDING: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
        struct Building(String);
        impl Drop for Building {
            fn drop(&mut self) {
                BUILDING.locked().retain(|l| *l != self.0);
            }
        }
        let mut list = BUILDING.locked();
        if list.contains(&label) {
            if !show {
                return Ok(false);
            }
            None
        } else {
            list.push(label.clone());
            Some(Building(label.clone()))
        }
    };
    let url = tauri::WebviewUrl::App(format!("index.html?w={kind}&id={safe}{}", if show { "&show=1" } else { "" }).into());
    let builder = tauri::WebviewWindowBuilder::new(&app, &label, url)
        .title(title)
        .decorations(false)
        .resizable(false)
        .maximizable(false)
        .minimizable(false)
        .skip_taskbar(true)
        .always_on_top(true)
        .shadow(true)
        .focused(true)
        // Hidden until the page has drawn itself at its real size with the right theme (launch review M7: it used to
        // show an empty Acrylic box, a spinner, then jump to its size).
        .visible(false)
        .inner_size(width, height)
        .position(flyout_pos(&window, x, y, width, height, top).0, flyout_pos(&window, x, y, width, height, top).1)
        .parent(&window)
        .map_err(|e| e.to_string())?;
    // Solid like every pop-up (owner, 2026-12-20: no frosted pop-ups), painted in the theme's base from the first frame.
    #[cfg(not(target_os = "linux"))]
    let builder = builder.background_color(base_color(&app.state::<Shared>().settings()));
    // 3.04 (owner, 2026-12-27): Windows 11 rounds these windows and draws their thin line itself; a Linux desktop
    // doesn't, so there the window is see-through and the page draws the rounded box with its 1 px line
    // (smallwindow.tsx), like WinDM's other menus.
    #[cfg(target_os = "linux")]
    let builder = builder.transparent(true).background_color(tauri::window::Color(0, 0, 0, 0));
    let fly = builder.build().map_err(|e| e.to_string())?;
    // The download window keeps looking active while the flyout has the focus (#101).
    keepactive::track(&window, &fly);
    if !show {
        return Ok(false);
    }
    keepactive::hold(&window);
    // If the page can't show itself (an error in it), show it anyway after a moment, never an invisible window.
    let late = fly.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(1500)).await;
        if late.is_visible().is_ok_and(|v| !v) {
            let _ = late.show();
            let _ = late.set_focus();
        }
    });
    Ok(true)
}

/// Where a flyout goes, so it's always whole on the screen, like Windows' own menus (owner, 2026-11-28 late: Speed
/// was cut off at the bottom, then at the right edge, "for all the corners"): under its button (`below`), or above it
/// (`top` = the button's top edge) when there's no room under it; if neither fits, as low as still fits. Left / right:
/// moved in so it doesn't pass the screen's sides. Logical pixels; the work area (without the taskbar) of the screen
/// the window is on.
fn flyout_pos(owner: &tauri::WebviewWindow, x: f64, below: f64, width: f64, height: f64, top: Option<f64>) -> (f64, f64) {
    let Ok(Some(m)) = owner.current_monitor() else { return (x, below) };
    let f = m.scale_factor();
    let a = m.work_area();
    let (left, top_edge) = (a.position.x as f64 / f, a.position.y as f64 / f);
    let (right, bottom) = (left + a.size.width as f64 / f, top_edge + a.size.height as f64 / f);
    let y = if below + height <= bottom {
        below
    } else if let Some(t) = top.map(|t| t - 4.0 - height).filter(|&above| above >= top_edge) {
        t
    } else {
        (bottom - height).max(top_edge)
    };
    let x = x.min(right - width).max(left);
    (x, y)
}

/// When each flyout last hid itself (label → time), so the click on its button that caused it doesn't reopen it.
static FLY_HIDDEN: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<String, std::time::Instant>>> = std::sync::OnceLock::new();

fn hidden_just_now(label: &str) -> bool {
    FLY_HIDDEN.get_or_init(Default::default).lock().map(|m| m.get(label).is_some_and(|t| t.elapsed() < std::time::Duration::from_millis(350))).unwrap_or(false)
}

/// Hides a flyout and tells its window (the button shows it closed): `flyout-hidden` with the flyout's label.
fn hide_flyout(app: &AppHandle, w: &tauri::WebviewWindow) {
    use tauri::Emitter;
    if w.is_visible().unwrap_or(false) {
        if let Ok(mut m) = FLY_HIDDEN.get_or_init(Default::default).lock() {
            m.insert(w.label().to_string(), std::time::Instant::now());
        }
    }
    let _ = w.hide();
    let _ = app.emit("flyout-hidden", w.label().to_string());
}

/// Hides every flyout that belongs to the window with this id (Speed, When done, Speed before the start).
fn hide_flyouts_of(app: &AppHandle, safe: &str) {
    let end = format!("-{safe}");
    for (label, w) in app.webview_windows() {
        if label.starts_with("fly-") && label.ends_with(&end) && w.is_visible().unwrap_or(false) {
            hide_flyout(app, &w);
        }
    }
}

/// A flyout lost the focus or got Esc: it hides (the flyout page calls this).
#[tauri::command]
fn flyout_done(app: AppHandle, window: tauri::WebviewWindow) {
    hide_flyout(&app, &window);
}

/// A click anywhere else in the window closes its flyouts (owner, 2026-11-28).
#[tauri::command]
fn hide_flyouts(app: AppHandle, id: String) {
    let safe: String = id.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').take(64).collect();
    hide_flyouts_of(&app, &safe);
}

pub fn show_main(app: &AppHandle) -> tauri::Result<()> {
    if let Some(w) = app.get_webview_window("main") {
        w.unminimize()?;
        w.show()?;
        winplace::shown(&w);
        // Fix 1.12: raised before the focus is asked for, not after (see `raise`).
        #[cfg(target_os = "linux")]
        sys::linux::raise(&w);
        w.set_focus()?;
    }
    Ok(())
}

/// Opens the browser-extension folder the installer puts next to WinDM
/// (for "Load unpacked" in Edge or Chrome) and returns its path.
#[tauri::command]
fn open_extension_folder(app: tauri::AppHandle) -> Result<String, String> {
    use tauri::Manager;
    let dir = app.path().resource_dir().map_err(|e| e.to_string())?.join("browser-extension");
    // Linux: the AppImage's own folder goes away when WinDM quits, so the browser loads the copy WinDM keeps.
    #[cfg(target_os = "linux")]
    let dir = if sys::linux::extension_dir().is_dir() { sys::linux::extension_dir() } else { dir };
    if !dir.is_dir() {
        return Err("The extension folder wasn't found next to WinDM.".into());
    }
    let _ = std::process::Command::new(if cfg!(windows) { "explorer.exe" } else { "xdg-open" }).arg(&dir).spawn();
    Ok(dir.display().to_string())
}

/// Settings › Browser › Firefox: opens the signed add-on the installer puts next to WinDM in Firefox, which asks
/// "Add WinDM Integration?" (docs/plans/firefox-addon.md). Firefox is found where its installer registers it
/// (App Paths) or in its usual folders.
#[tauri::command]
fn install_firefox_addon(app: tauri::AppHandle) -> Result<(), String> {
    use tauri::Manager;
    let xpi = app.path().resource_dir().map_err(|e| e.to_string())?.join("browser-extension-firefox").join("windm-firefox.xpi");
    if !xpi.is_file() {
        return Err("The Firefox add-on wasn't found next to WinDM.".into());
    }
    let firefox = firefox_exe().ok_or("Firefox isn't installed on this PC.")?;
    let url = tauri::Url::from_file_path(&xpi).map_err(|_| "The add-on's path can't be opened.".to_string())?;
    std::process::Command::new(firefox).arg(url.as_str()).spawn().map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(windows)]
fn firefox_exe() -> Option<std::path::PathBuf> {
    use windows::core::{HSTRING, PCWSTR};
    use windows::Win32::System::Registry::{RegGetValueW, HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ};
    let app_path = |root: HKEY| -> Option<std::path::PathBuf> {
        let key = HSTRING::from(r"Software\Microsoft\Windows\CurrentVersion\App Paths\firefox.exe");
        let mut buf = vec![0u16; 1024];
        let mut size = (buf.len() * 2) as u32;
        unsafe { RegGetValueW(root, PCWSTR(key.as_ptr()), PCWSTR::null(), RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr().cast()), Some(&mut size)) }.ok().ok()?;
        let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        Some(std::path::PathBuf::from(String::from_utf16_lossy(&buf[..end]).trim_matches('"')))
    };
    let usual = ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"]
        .iter()
        .filter_map(|v| std::env::var_os(v))
        .map(|d| std::path::PathBuf::from(d).join("Mozilla Firefox").join("firefox.exe"));
    [app_path(HKEY_CURRENT_USER), app_path(HKEY_LOCAL_MACHINE)].into_iter().flatten().chain(usual).find(|p| p.is_file())
}

#[cfg(target_os = "linux")]
fn firefox_exe() -> Option<std::path::PathBuf> {
    sys::linux::firefox()
}

#[cfg(not(any(windows, target_os = "linux")))]
fn firefox_exe() -> Option<std::path::PathBuf> {
    Some("firefox".into())
}

// ------------------------------------------------------------ queues (scheduler)

/// Windows Settings > Apps > Default apps > WinDM (magnet links, .torrent files).
/// Linux: makes WinDM the default app for magnet links and .torrent files (`xdg-mime`).
#[tauri::command]
fn open_default_apps() -> Result<(), String> {
    if cfg!(windows) {
        let _ = std::process::Command::new("explorer.exe").arg("ms-settings:defaultapps?registeredAppUser=WinDM").spawn();
    }
    #[cfg(target_os = "linux")]
    sys::linux::set_default_torrent_app()?;
    Ok(())
}

/// A magnet link or .torrent file WinDM was started with (Windows "Open with"
/// / protocol handler), handed to the window to open in Add torrent.
fn torrent_arg(args: &[String]) -> Option<String> {
    let found = args.iter().skip(1).find(|a| a.starts_with("magnet:") || a.to_ascii_lowercase().ends_with(".torrent")).cloned();
    // Linux file managers hand a file over as a file:// link (the `.desktop` file's %u).
    #[cfg(target_os = "linux")]
    let found = found.map(|a| if a.starts_with("file://") { url::Url::parse(&a).ok().and_then(|u| u.to_file_path().ok()).map(|p| p.display().to_string()).unwrap_or(a) } else { a });
    found
}

fn main() {
    #[cfg(target_os = "linux")]
    sys::linux::prefer_x11();
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "windm=info".into()))
        .init();

    tauri::Builder::default()
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(appupdate::AppUpdate::default())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
            // A second start from the browser helper (`--tray`, while this WinDM was still starting) stays in the tray
            // (#22); a click on WinDM's own icon opens the window.
            if !args.iter().any(|a| a == pcside::TRAY_ARG) {
                let _ = show_main(app);
            }
            if let Some(t) = torrent_arg(&args) {
                use tauri::Emitter;
                let _ = app.emit("open-torrent", t);
            }
        }))
        .setup(|app| {
            // The main window at its saved size and place, or the first-start size (winplace.rs). Started by Windows at
            // sign-in (Settings › Start with Windows): stay in the tray.
            winplace::create_main(app.handle(), !std::env::args().any(|a| a == pcside::TRAY_ARG))?;
            errors::init();
            let engine = engine::Engine::new(app.handle().clone());
            // Activity (owner, #144): WinDM and Windows versions and the tools, once at start.
            tauri::async_runtime::spawn(errors::note_start(app.handle().clone()));
            appupdate::start(app.handle().clone());
            control::spawn(engine.clone());
            // Started by a magnet link / .torrent file: open it once the window is ready.
            if let Some(t) = torrent_arg(&std::env::args().collect::<Vec<_>>()) {
                let handle = app.handle().clone();
                tauri::async_runtime::spawn(async move {
                    tokio::time::sleep(std::time::Duration::from_secs(2)).await;
                    use tauri::Emitter;
                    let _ = handle.emit("open-torrent", t);
                });
            }
            // Keep the Run value pointing at this WinDM (it may have been installed somewhere else since), and show in
            // Settings what Windows' Startup list says (#22).
            pcside::refresh_run_value();
            engine.follow_windows_startup();
            // Linux has no installer for an AppImage: menu entry, browser helper and add-on folder are set up here.
            #[cfg(target_os = "linux")]
            {
                let res = app.path().resource_dir().ok();
                std::thread::spawn(move || sys::linux::integrate(res));
                // Logout / shutdown: do what the tray's Quit does (save running downloads), then exit.
                let saver = engine.clone();
                sys::linux::on_quit_signal(app.handle().clone(), move || saver.pause_all());
            }
            let busy = engine.clone();
            pcside::spawn_keep_awake(move || busy.settings().keep_awake && busy.tasks().iter().any(|t| t.status == engine::Status::Downloading));
            let sweeper = engine.clone();
            tauri::async_runtime::spawn(async move {
                loop {
                    sweeper.sweep_finished();
                    tokio::time::sleep(std::time::Duration::from_secs(60)).await;
                }
            });
            app.manage(engine);
            aria2::apply(app.handle()); // aria2 RPC, when switched on (Round H); needs the engine managed

            let show = MenuItem::with_id(app, "show", "Open WinDM", true, None::<&str>)?;
            // "Stop all", the word the app uses (owner, v1.9.9: Stop instead of Pause everywhere; S-27).
            let pause = MenuItem::with_id(app, "pause_all", "Stop all", true, None::<&str>)?;
            let resume = MenuItem::with_id(app, "resume_all", "Resume all", true, None::<&str>)?;
            let quit = MenuItem::with_id(app, "quit", "Quit WinDM", true, None::<&str>)?;
            let sep = PredefinedMenuItem::separator(app)?;
            let menu = Menu::with_items(app, &[&show, &sep, &pause, &resume, &sep, &quit])?;
            let mut tray = TrayIconBuilder::with_id("main").tooltip("WinDM").menu(&menu).show_menu_on_left_click(false);
            if let Some(icon) = app.default_window_icon() {
                tray = tray.icon(icon.clone());
            }
            tray.on_menu_event(|app, event| {
                let engine = app.state::<Shared>();
                match event.id().as_ref() {
                    "show" => {
                        let _ = show_main(app);
                    }
                    "pause_all" => engine.pause_all(),
                    "resume_all" => engine.resume_all(),
                    "quit" => {
                        engine.pause_all(); // checkpoints running downloads so they resume next time
                        let app = app.clone();
                        tauri::async_runtime::spawn(async move {
                            tokio::time::sleep(std::time::Duration::from_millis(600)).await;
                            app.exit(0);
                        });
                    }
                    _ => {}
                }
            })
            .on_tray_icon_event(|tray, event| {
                if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
                    let _ = show_main(tray.app_handle());
                }
            })
            .build(app)?;
            Ok(())
        })
        .on_window_event(|window, event| {
            // Back in WinDM (maybe after Windows › Settings › Apps › Startup): its Start with Windows switch follows (#22).
            if let WindowEvent::Focused(true) = event {
                if window.label() == "main" {
                    if let Some(s) = window.app_handle().try_state::<engine::Shared>().and_then(|e| e.follow_windows_startup()) {
                        use tauri::Emitter;
                        let _ = window.app_handle().emit("settings-changed", &s);
                    }
                }
            }
            // Closing the window keeps WinDM running in the tray (PRD §4).
            // Small windows (Download file, download progress…) really close.
            if let WindowEvent::CloseRequested { api, .. } = event {
                if window.label() == "main" {
                    // Settings › When you close the window: keep running in the tray (default) or exit.
                    let exit = window.app_handle().try_state::<engine::Shared>().is_some_and(|e| e.settings().close_action == "exit");
                    if exit {
                        window.app_handle().exit(0);
                    } else {
                        api.prevent_close();
                        let _ = window.hide();
                    }
                }
            }
            // A window that moves takes no open flyout along, so its flyout closes, like Windows' menus (owner,
            // 2026-11-29: the When done flyout stayed behind where it had opened).
            if window.label() == "main" && matches!(event, WindowEvent::Moved(_) | WindowEvent::Resized(_)) {
                winplace::changed(window);
            }
            if let WindowEvent::Moved(_) = event {
                if !window.label().starts_with("fly-") {
                    let app = window.app_handle();
                    for (label, w) in app.webview_windows() {
                        if label.starts_with("fly-") && w.is_visible().unwrap_or(false) {
                            hide_flyout(app, &w);
                        }
                    }
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            errors::error_log,
            appupdate::app_update_state, appupdate::app_update_prompt, appupdate::app_update_check, appupdate::app_update_download, appupdate::app_update_install,
            commands::tasks::missing_files,
            errors::log_error,
            errors::clear_errors, errors::delete_log_entries, errors::activity_log, errors::clear_activity, errors::export_log,
            commands::tasks::set_task_url,
            commands::media::analyze_playlist,
            commands::site::grab_page,
            commands::site::stop_grab,
            commands::tasks::confirm_download,
            commands::tasks::answer_prestarted,
            commands::tasks::prestarted_task,
            commands::tasks::set_task_transcript,
            open_playlist_window,
            open_spotify_window, open_video_window, open_add_window, commands::media::open_in_browser,
            commands::media::spotify_read,
            commands::media::spotify_find,
            commands::tasks::speed_stats,
            commands::site::last_svgs,
            commands::site::list_svg_grabs,
            commands::tasks::rename_task,
            window_payload,
            open_download_window,
            open_flyout,
            flyout_done,
            window_ready,
            title_bar_color,
            open_settings_page,
            hide_flyouts,
            commands::site::list_folder_grabs,
            commands::site::list_grab_files,
            commands::site::get_svg_grab,
            commands::site::delete_svg_grab,
            commands::site::save_page,
            commands::site::copy_files,
            commands::site::copy_files_to,
            commands::site::save_files,
            commands::site::existing_names,
            commands::site::grab_folder, commands::site::save_to_problem,
            commands::site::open_folder,
            commands::site::list_gifs,
            commands::site::read_media,
            commands::site::describe_links,
            open_default_apps,
            fonts::list_fonts,
            commands::tasks::addon_status,
            commands::tasks::open_log_folder,
            commands::tasks::export_settings,
            commands::tasks::import_settings,
            commands::tasks::reset_settings,
            commands::tasks::task_segments, commands::tasks::set_task_options,
            open_extension_folder,
            install_firefox_addon,
            commands::tasks::put_queue, commands::tasks::delete_queue, commands::tasks::start_queue, commands::tasks::stop_queue, commands::tasks::set_task_queue, commands::tasks::move_task, commands::tasks::cancel_queue_action, commands::tasks::take_resumed_queues,
            commands::tasks::file_icon,
            commands::tasks::get_state, commands::media::analyze_url, commands::media::resolve_link, commands::media::link_route, open_link_in_main, commands::site::page_shot, commands::site::grab_svgs, commands::site::saved_sites, commands::site::site_files, commands::site::hide_site, commands::tasks::add_task, commands::tasks::file_exists, commands::tasks::answer_exists, commands::tasks::video_target, commands::tasks::pause_task, commands::tasks::resume_task, commands::tasks::remove_task, commands::tasks::pause_all, commands::tasks::resume_all, commands::tasks::set_settings, commands::tasks::open_task, commands::tasks::sign_in, commands::tasks::proxy_login, commands::tasks::set_proxy_login, commands::tasks::download_dir_problem, commands::tasks::proxy_problem, commands::tasks::engine_words, commands::tasks::rpc_state, commands::media::analyze_video, commands::media::add_media, commands::media::install_tools, commands::media::check_tools, commands::torrents::torrent_inspect, commands::torrents::add_torrent, commands::torrents::torrent_files, commands::torrents::torrent_set_files, commands::torrents::torrent_details, commands::torrents::torrent_magnets
        ])
        .build(tauri::generate_context!())
        .expect("error while running WinDM")
        .run(|app, event| {
            // A downloaded update installs as WinDM quits (owner: "Later" = install when I quit).
            if let tauri::RunEvent::Exit = event {
                appupdate::on_exit(app);
            }
        });
}

/// A #RRGGBB color that reads as light (relative luminance above 0.4).
/// The page's base color for a new window (theme.ts: v2 base; Custom: its background). "System" uses the dark one.
fn base_color(settings: &engine::Settings) -> tauri::window::Color {
    let hex = match settings.theme.as_str() {
        "light" => "#F9F8F9",
        "custom" => settings.custom_background.as_str(),
        _ => "#202020",
    };
    let h = hex.trim_start_matches('#');
    let ch = |i: usize| u8::from_str_radix(h.get(i..i + 2).unwrap_or("20"), 16).unwrap_or(0x20);
    tauri::window::Color(ch(0), ch(2), ch(4), 255)
}

fn light_color(hex: &str) -> bool {
    let h = hex.trim_start_matches('#');
    let ch = |i: usize| u8::from_str_radix(h.get(i..i + 2).unwrap_or("00"), 16).unwrap_or(0) as f64 / 255.0;
    let lin = |v: f64| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
    0.2126 * lin(ch(0)) + 0.7152 * lin(ch(2)) + 0.0722 * lin(ch(4)) > 0.4
}
