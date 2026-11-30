//! Windows notifications (Settings › Notifications & sounds, owner 2026-11-29): only while WinDM isn't on screen (in
//! the tray or minimized), only for the events the owner left on. Tauri's notification plugin
//! (https://v2.tauri.app/plugin/notification/) shows them as Windows toasts.

use crate::engine::Settings;
use tauri::{AppHandle, Manager};
use tauri_plugin_notification::NotificationExt;

#[derive(Clone, Copy)]
pub enum Event {
    Finished,
    Failed,
    TorrentFinished,
    QueueFinished,
    NeedsYou,
}

/// Title for each event (the body says which file, torrent or queue).
fn title(e: Event) -> &'static str {
    match e {
        Event::Finished => "Download finished",
        Event::Failed => "Download failed",
        Event::TorrentFinished => "Torrent finished",
        Event::QueueFinished => "Queue finished",
        Event::NeedsYou => "WinDM needs you",
    }
}

fn wanted(s: &Settings, e: Event) -> bool {
    s.notify_windows
        && match e {
            Event::Finished => s.notify_finished,
            Event::Failed => s.notify_failed,
            Event::TorrentFinished => s.notify_torrent,
            Event::QueueFinished => s.notify_queue,
            Event::NeedsYou => s.notify_needs_you,
        }
}

/// The main window is showing (not hidden in the tray, not minimized): WinDM's own toasts cover it then.
fn on_screen(app: &AppHandle) -> bool {
    app.get_webview_window("main").is_some_and(|w| w.is_visible().unwrap_or(false) && !w.is_minimized().unwrap_or(false))
}

pub fn send(app: &AppHandle, settings: &Settings, e: Event, body: &str) {
    if !wanted(settings, e) || on_screen(app) {
        return;
    }
    let _ = app.notification().builder().title(title(e)).body(body).show();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn main_switch_and_each_event_choice_both_count() {
        let mut s = Settings::default();
        assert!(wanted(&s, Event::Finished));
        s.notify_failed = false;
        assert!(!wanted(&s, Event::Failed));
        assert!(wanted(&s, Event::QueueFinished));
        s.notify_windows = false;
        assert!(!wanted(&s, Event::QueueFinished));
    }
}
