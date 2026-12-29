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
        alt_due(s, now.weekday().num_days_from_monday() as u8, &now.format("%H:%M").to_string())
    }

    /// (download, upload) limits in KB/s now; 0 = none. The speed panel shows the first (S-17: it looked only at the
    /// switch, so the scheduled slower speed showed as the normal limit).
    pub(super) fn limits_kbps(s: &Settings) -> (u64, u64) {
        if Self::alt_active(s) {
            (s.alt_down_kbps, s.alt_up_kbps)
        } else {
            (s.speed_limit_kbps, s.upload_limit_kbps)
        }
    }

    /// (download, upload) limits in bytes/s now; 0 = none.
    pub fn effective_limits(&self) -> (u64, u64) {
        let (down, up) = Self::limits_kbps(&self.settings());
        (down * 1024, up * 1024)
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
            self.update_settings(|s| remember_site_limit(&mut s.site_limits, host, &o));
        }
        self.save();
    }
}

/// Whether the alternative-limit hours cover this minute (weekday 0 = Monday, hm "HH:MM"). Hours that cross midnight
/// count for the day the night began, like queues (`schedule_due`, row 20, owner 2026-12-27): Weekends 22:00–06:00
/// covers Saturday 01:00 (Friday night) no longer, and Monday 01:00 (Sunday night) now does.
pub(super) fn alt_due(s: &Settings, weekday: u8, hm: &str) -> bool {
    let day_ok = |d: u8| match s.alt_days.as_str() {
        "weekdays" => d < 5,
        "weekends" => d >= 5,
        _ => true,
    };
    let (from, to) = (s.alt_from.as_str(), s.alt_to.as_str());
    if from <= to {
        day_ok(weekday) && hm >= from && hm < to
    } else if hm >= from {
        day_ok(weekday)
    } else {
        hm < to && day_ok((weekday + 6) % 7)
    }
}

#[cfg(test)]
mod alt_hours_tests {
    use super::*;

    fn nights(days: &str) -> Settings {
        Settings { alt_schedule_enabled: true, alt_from: "22:00".into(), alt_to: "06:00".into(), alt_days: days.into(), ..Settings::default() }
    }

    /// Row 20: Weekends 22:00–06:00. Saturday 23:00 and Sunday 23:00 are in; the hours after midnight belong to the
    /// night before: Saturday 01:00 (Friday night) is out, Sunday 01:00 and Monday 01:00 (Saturday / Sunday night) in.
    #[test]
    fn row_20_hours_after_midnight_count_for_the_night_before() {
        let s = nights("weekends");
        assert!(alt_due(&s, 5, "23:00") && alt_due(&s, 6, "23:00"));
        assert!(!alt_due(&s, 4, "23:00"), "Friday evening isn't a weekend");
        assert!(!alt_due(&s, 5, "01:00"), "Saturday 01:00 ends Friday night");
        assert!(alt_due(&s, 6, "01:00"), "Sunday 01:00 ends Saturday night");
        assert!(alt_due(&s, 0, "01:00"), "Monday 01:00 ends Sunday night");
        assert!(!alt_due(&s, 0, "06:00"), "the hours end at 06:00");
        let w = nights("weekdays");
        assert!(alt_due(&w, 5, "01:00"), "Saturday 01:00 ends Friday night, a weekday");
        assert!(!alt_due(&w, 0, "01:00"), "Monday 01:00 ends Sunday night");
        assert!(alt_due(&w, 0, "22:30"));
    }

    /// Hours within one day, and Every day, are unchanged.
    #[test]
    fn row_20_hours_within_a_day_are_unchanged() {
        let day = Settings { alt_from: "09:00".into(), alt_to: "17:00".into(), alt_days: "weekends".into(), ..Settings::default() };
        assert!(alt_due(&day, 5, "09:00") && !alt_due(&day, 5, "17:00") && !alt_due(&day, 4, "12:00"));
        let every = nights("every");
        assert!((0..7).all(|d| alt_due(&every, d, "01:00") && alt_due(&every, d, "23:00") && !alt_due(&every, d, "12:00")));
    }
}

/// "Remember for this site" from the download window. Only a window that ticked or unticked it changes the site's
/// limit (fix 18: a change in When done or in the limit alone forgot it).
pub(super) fn remember_site_limit(limits: &mut HashMap<String, u64>, host: String, o: &TaskOptions) {
    match o.remember_for_site {
        Some(true) if o.speed_limit_kbps > 0 => {
            limits.insert(host, o.speed_limit_kbps);
        }
        Some(_) => {
            limits.remove(&host);
        }
        None => {}
    }
}

#[cfg(test)]
mod limit_now_tests {
    use super::*;

    /// S-17: the slower speed on a schedule that covers now is the limit in use, as with its switch.
    #[test]
    fn s17_the_scheduled_slower_speed_is_the_limit_now() {
        let now = chrono::Local::now();
        let at = |m: i64| (now + chrono::Duration::minutes(m)).format("%H:%M").to_string();
        let s = Settings { speed_limit_kbps: 2560, alt_down_kbps: 100, alt_up_kbps: 20, upload_limit_kbps: 50, ..Settings::default() };
        assert_eq!(Engine::limits_kbps(&s), (2560, 50), "no switch, no schedule: the normal limits");
        let switched = Settings { alt_enabled: true, ..s.clone() };
        assert_eq!(Engine::limits_kbps(&switched), (100, 20));
        let scheduled = Settings { alt_schedule_enabled: true, alt_from: at(-5), alt_to: at(5), alt_days: "every".into(), ..s.clone() };
        assert_eq!(Engine::limits_kbps(&scheduled), (100, 20), "the schedule covers now");
        let later = Settings { alt_schedule_enabled: true, alt_from: at(60), alt_to: at(120), alt_days: "every".into(), ..s };
        assert_eq!(Engine::limits_kbps(&later), (2560, 50), "the schedule starts later");
    }
}

#[cfg(test)]
mod site_limit_tests {
    use super::*;

    fn after(saved: Option<u64>, options: serde_json::Value) -> Option<u64> {
        let mut limits: HashMap<String, u64> = saved.map(|k| ("host.test".to_string(), k)).into_iter().collect();
        let o: TaskOptions = serde_json::from_value(options).expect("the download window's options");
        remember_site_limit(&mut limits, "host.test".into(), &o);
        limits.get("host.test").copied()
    }

    /// Fix 18: a change in When done (or a limit change without touching "Remember") keeps the site's limit.
    #[test]
    fn fix_18_a_change_that_leaves_remember_alone_keeps_the_site_limit() {
        let when_done = serde_json::json!({ "speedLimitKbps": 0, "openWhenDone": true, "revealWhenDone": false, "shutdownWhenDone": false });
        assert_eq!(after(Some(250), when_done), Some(250), "When done forgot the site's limit");
        let new_limit = serde_json::json!({ "speedLimitKbps": 100, "openWhenDone": false, "revealWhenDone": false, "shutdownWhenDone": false });
        assert_eq!(after(Some(250), new_limit), Some(250));
    }

    /// Ticking and unticking "Remember for this site" still saves and forgets it.
    #[test]
    fn fix_18_remember_ticked_saves_and_unticked_forgets() {
        let o = |remember: bool, kbps: u64| serde_json::json!({ "speedLimitKbps": kbps, "rememberForSite": remember, "openWhenDone": false, "revealWhenDone": false, "shutdownWhenDone": false });
        assert_eq!(after(None, o(true, 300)), Some(300));
        assert_eq!(after(Some(250), o(true, 300)), Some(300));
        assert_eq!(after(Some(250), o(false, 300)), None);
        assert_eq!(after(Some(250), o(true, 0)), None, "ticked with the limit off: nothing to remember");
    }
}
