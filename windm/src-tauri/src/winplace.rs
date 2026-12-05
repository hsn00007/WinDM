//! The main window's size and place (owner, 2026-12-05/06). The first start opens in the middle of the screen at
//! 1280 × 820 on a laptop (a scaled screen under 1800 px wide: "old size is perfect on laptop") and at 1152 × 720 on a
//! big desktop monitor (1800 px or wider), where 1280 × 820 was much bigger than other download managers; never bigger
//! than the screen's work area. After that WinDM opens the way it was left: size, place and maximized, kept in
//! %APPDATA%\WinDM\window.json. A saved place that is no longer on any screen (a monitor was unplugged) is not used.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use tauri::{AppHandle, Manager, WebviewWindow};

const LAPTOP: (f64, f64) = (1280.0, 820.0);
const DESKTOP: (f64, f64) = (1152.0, 720.0);
/// Work areas at least this wide (logical px) are big desktop monitors.
const DESKTOP_FROM: f64 = 1800.0;
/// The window's own smallest size (tauri.conf.json minWidth / minHeight).
const MIN_W: f64 = 840.0;
const MIN_H: f64 = 600.0;

/// Logical pixels: the window's place and inner size when it was last not maximized.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    #[serde(default)]
    pub maximized: bool,
}

fn file() -> PathBuf {
    dirs::data_dir().unwrap_or_else(std::env::temp_dir).join("WinDM").join("window.json")
}

fn load() -> Option<Place> {
    let p: Place = serde_json::from_str(&std::fs::read_to_string(file()).ok()?).ok()?;
    (p.w.is_finite() && p.h.is_finite() && p.x.is_finite() && p.y.is_finite() && p.w >= 200.0 && p.h >= 150.0).then_some(p)
}

/// The first-start size on a screen with this work area (logical): laptop or desktop size, never bigger than the
/// work area, never under the window's smallest size unless the screen itself is smaller.
pub fn default_size(area_w: f64, area_h: f64) -> (f64, f64) {
    let (w, h) = if area_w >= DESKTOP_FROM { DESKTOP } else { LAPTOP };
    let fit = |want: f64, min: f64, area: f64| want.min(area).max(min.min(area));
    (fit(w, MIN_W, area_w), fit(h, MIN_H, area_h))
}

/// A screen's work area in logical pixels (x, y, w, h).
type Area = (f64, f64, f64, f64);

/// Whether a saved place can be used: its title bar (the top 40 px, at least 100 px of it) is on one of the screens.
pub fn on_screen(p: &Place, areas: &[Area]) -> bool {
    areas.iter().any(|&(ax, ay, aw, ah)| {
        let left = p.x.max(ax);
        let right = (p.x + p.w).min(ax + aw);
        right - left >= 100.0 && p.y >= ay - 8.0 && p.y + 40.0 <= ay + ah
    })
}

/// A saved place made to fit the screen its title bar is on: never bigger than it, and moved back inside it.
pub fn fit(mut p: Place, areas: &[Area]) -> Place {
    if let Some(&(ax, ay, aw, ah)) = areas.iter().find(|&&a| on_screen(&p, &[a])) {
        p.w = p.w.min(aw);
        p.h = p.h.min(ah);
        p.x = p.x.clamp(ax, ax + aw - p.w);
        p.y = p.y.clamp(ay, ay + ah - p.h);
    }
    p
}

/// Builds the main window (tauri.conf.json has it with `create: false`) at its saved place or the first-start size.
pub fn create_main(app: &AppHandle, visible: bool) -> tauri::Result<WebviewWindow> {
    let mut config = app.config().app.windows.iter().find(|w| w.label == "main").cloned().expect("main window in tauri.conf.json");
    let monitors = app.available_monitors().unwrap_or_default();
    let areas: Vec<Area> = monitors
        .iter()
        .map(|m| {
            let s = m.scale_factor();
            let a = m.work_area();
            (a.position.x as f64 / s, a.position.y as f64 / s, a.size.width as f64 / s, a.size.height as f64 / s)
        })
        .collect();
    let saved = load().filter(|p| on_screen(p, &areas)).map(|p| fit(p, &areas));
    // tauri.conf.json's `center: true` would move a saved window back to the middle (it wins over `position`).
    config.center = saved.is_none();
    config.create = true;
    let mut builder = tauri::WebviewWindowBuilder::from_config(app, &config)?.visible(false);
    match saved {
        Some(p) => {
            builder = builder.inner_size(p.w, p.h).position(p.x, p.y);
            *LAST.lock().unwrap() = Some(p);
        }
        None => {
            let primary = app.primary_monitor().ok().flatten().map(|m| {
                let s = m.scale_factor();
                (m.work_area().size.width as f64 / s, m.work_area().size.height as f64 / s)
            });
            let (w, h) = primary.map_or(LAPTOP, |(aw, ah)| default_size(aw, ah));
            builder = builder.inner_size(w, h);
        }
    }
    let window = builder.build()?;
    if LAST.lock().unwrap().is_none() {
        let sf = window.scale_factor().unwrap_or(1.0);
        if let (Ok(pos), Ok(size)) = (window.outer_position(), window.inner_size()) {
            let (pos, size) = (pos.to_logical::<f64>(sf), size.to_logical::<f64>(sf));
            *LAST.lock().unwrap() = Some(Place { x: pos.x, y: pos.y, w: size.width, h: size.height, maximized: false });
        }
    }
    if visible {
        window.show()?;
        // Maximized only once shown, like the title bar's Maximize: a window built maximized while hidden covered the
        // taskbar and its page thought it was not maximized (test 2026-12-06).
        if saved.is_some_and(|p| p.maximized) {
            window.maximize()?;
        }
    } else if saved.is_some_and(|p| p.maximized) {
        MAXIMIZE_ON_SHOW.store(true, Ordering::SeqCst);
    }
    READY.store(true, Ordering::SeqCst);
    Ok(window)
}

static LAST: Mutex<Option<Place>> = Mutex::new(None);
static READY: AtomicBool = AtomicBool::new(false);
static PENDING: AtomicBool = AtomicBool::new(false);
static MAXIMIZE_ON_SHOW: AtomicBool = AtomicBool::new(false);

/// WinDM started in the tray and its window opens for the first time: maximized if it was left that way.
pub fn shown(window: &WebviewWindow) {
    if MAXIMIZE_ON_SHOW.swap(false, Ordering::SeqCst) {
        let _ = window.maximize();
    }
}

/// The main window moved or changed size: remember it (written half a second after the last change).
pub fn changed(window: &tauri::Window) {
    if !READY.load(Ordering::SeqCst) || window.is_minimized().unwrap_or(true) || !window.is_visible().unwrap_or(false) {
        return;
    }
    let maximized = window.is_maximized().unwrap_or(false);
    let s = window.scale_factor().unwrap_or(1.0);
    {
        let mut last = LAST.lock().unwrap();
        if maximized {
            // Keep the size and place it had before; only note that it is maximized.
            match last.as_mut() {
                Some(p) => p.maximized = true,
                None => return,
            }
        } else {
            let (Ok(pos), Ok(size)) = (window.outer_position(), window.inner_size()) else { return };
            let pos = pos.to_logical::<f64>(s);
            let size = size.to_logical::<f64>(s);
            *last = Some(Place { x: pos.x, y: pos.y, w: size.width, h: size.height, maximized: false });
        }
    }
    if !PENDING.swap(true, Ordering::SeqCst) {
        std::thread::spawn(|| {
            std::thread::sleep(std::time::Duration::from_millis(500));
            PENDING.store(false, Ordering::SeqCst);
            if let Some(p) = *LAST.lock().unwrap() {
                let path = file();
                if let Some(dir) = path.parent() {
                    let _ = std::fs::create_dir_all(dir);
                }
                if let Ok(json) = serde_json::to_string(&p) {
                    let _ = std::fs::write(path, json);
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_start_size() {
        assert_eq!(default_size(1920.0, 1032.0), (1152.0, 720.0)); // desktop 1920 × 1080 at 100 %
        assert_eq!(default_size(2560.0, 1392.0), (1152.0, 720.0)); // 4K at 150 %
        assert_eq!(default_size(1536.0, 864.0), (1280.0, 820.0)); // laptop 1920 × 1080 at 125 %
        assert_eq!(default_size(1536.0, 816.0), (1280.0, 816.0)); // same with the taskbar: fits the work area
        assert_eq!(default_size(1280.0, 680.0), (1280.0, 680.0));
        assert_eq!(default_size(800.0, 560.0), (800.0, 560.0)); // a screen smaller than the smallest window
    }

    #[test]
    fn saved_place_must_be_on_a_screen() {
        let screen = [(0.0, 0.0, 1920.0, 1040.0)];
        let p = |x, y| Place { x, y, w: 960.0, h: 640.0, maximized: false };
        assert!(on_screen(&p(100.0, 100.0), &screen));
        assert!(on_screen(&p(-800.0, 100.0), &screen)); // 160 px still on the screen: fine
        assert!(!on_screen(&p(-900.0, 100.0), &screen)); // only 60 px left on the screen
        assert!(!on_screen(&p(2000.0, 100.0), &screen)); // the second monitor is gone
        assert!(!on_screen(&p(100.0, 1030.0), &screen)); // title bar below the screen
        assert!(!on_screen(&p(100.0, -300.0), &screen)); // title bar above the screen
        let big = Place { x: 200.0, y: 100.0, w: 3000.0, h: 50000.0, maximized: false };
        assert_eq!(fit(big, &screen), Place { x: 0.0, y: 0.0, w: 1920.0, h: 1040.0, maximized: false });
        assert_eq!(fit(p(-800.0, 100.0), &screen), p(0.0, 100.0));
    }
}
