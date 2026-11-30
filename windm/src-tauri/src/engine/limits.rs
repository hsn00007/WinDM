//! Speed limits: the alternative hours, per-task limits and how video downloads share them.

use crate::lock::Lock;
use super::*;

impl Engine {
    /// Whether the alternative limits apply right now (switch or schedule).
    pub(super) fn alt_active(s: &Settings) -> bool {
        if s.alt_enabled {
            return true;
        }
        if !s.alt_schedule_enabled {
            return false;
        }
        use chrono::Datelike;
        let now = chrono::Local::now();
        let weekend = matches!(now.weekday(), chrono::Weekday::Sat | chrono::Weekday::Sun);
        let day_ok = match s.alt_days.as_str() {
            "weekdays" => !weekend,
            "weekends" => weekend,
            _ => true,
        };
        let hm = now.format("%H:%M").to_string();
        let (from, to) = (s.alt_from.as_str(), s.alt_to.as_str());
        let in_window = if from <= to { hm.as_str() >= from && hm.as_str() < to } else { hm.as_str() >= from || hm.as_str() < to };
        day_ok && in_window
    }

    /// (download, upload) limits in bytes/s now; 0 = none.
    pub fn effective_limits(&self) -> (u64, u64) {
        let s = self.settings();
        if Self::alt_active(&s) {
            (s.alt_down_kbps * 1024, s.alt_up_kbps * 1024)
        } else {
            (s.speed_limit_kbps * 1024, s.upload_limit_kbps * 1024)
        }
    }

    /// The download limit covers everything together (owner: "set 50, it goes
    /// 60–200"): running videos keep the part they got when they started, and
    /// the rest is split between file downloads and downloading torrents.
    pub(super) fn apply_limits(&self) {
        let (down, up) = self.effective_limits();
        if down == 0 {
            self.limiter.set(0);
            self.torrents.set_limits(0, up);
            return;
        }
        let (files, torrents) = {
            let tasks = self.tasks.locked();
            let running = |k: Kind| tasks.iter().filter(|t| t.kind == k && t.status == Status::Downloading).count() as u64;
            (running(Kind::File), running(Kind::Torrent))
        };
        let videos: u64 = self.video_shares.locked().values().sum();
        // Never 0 here: 0 would mean "no limit".
        let rest = down.saturating_sub(videos).max(512);
        let each = rest / (files + torrents).max(1);
        let file_limit = if torrents == 0 { rest } else { (each * files.max(1)).max(512) };
        let torrent_limit = if files == 0 { rest } else { (each * torrents.max(1)).max(512) };
        self.limiter.set(file_limit);
        self.torrents.set_limits(torrent_limit, up);
    }

    /// A video's part of the download limit, given when yt-dlp starts.
    pub(super) fn video_share(&self, id: &str, own: u64) -> u64 {
        let global = self.effective_limits().0;
        let share = if global == 0 {
            0
        } else {
            let tasks = self.tasks.locked();
            let others = tasks.iter().filter(|t| t.id != id && t.status == Status::Downloading && matches!(t.kind, Kind::File | Kind::Torrent | Kind::Video)).count() as u64;
            (global / (others + 1)).max(512)
        };
        let limit = match (share, own) {
            (0, o) => o,
            (g, 0) => g,
            (g, o) => g.min(o),
        };
        if share > 0 {
            self.video_shares.locked().insert(id.to_string(), limit);
        }
        self.apply_limits();
        limit
    }

    /// The limiter for one file download (created with its own limit).
    pub(super) fn task_limiter(&self, task: &Task) -> Arc<windm_core::RateLimiter> {
        self.task_limiters
            .lock()
            .unwrap()
            .entry(task.id.clone())
            .or_insert_with(|| Arc::new(windm_core::RateLimiter::new(task.speed_limit_kbps * 1024)))
            .clone()
    }

    /// Download-window changes: own speed limit (live), remember it for the
    /// site, and the "when finished" choices.
    pub fn set_task_options(&self, id: &str, o: TaskOptions) {
        let Some(task) = self.task(id) else { return };
        self.update(id, |t| {
            t.speed_limit_kbps = o.speed_limit_kbps;
            t.open_when_done = o.open_when_done;
            t.reveal_when_done = o.reveal_when_done;
            t.shutdown_when_done = o.shutdown_when_done;
        });
        if let Some(l) = self.task_limiters.locked().get(id) {
            l.set(o.speed_limit_kbps * 1024);
        }
        if let Some(host) = host_of(&task.url) {
            self.update_settings(|s| {
                if o.remember_for_site && o.speed_limit_kbps > 0 {
                    s.site_limits.insert(host, o.speed_limit_kbps);
                } else {
                    s.site_limits.remove(&host);
                }
            });
        }
        self.save();
    }
}
