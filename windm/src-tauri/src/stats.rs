//! Speed panel numbers (owner's request: chart of the last hour, now / peak /
//! average, data used this hour and today, activity). Measured once a second
//! from every download, video and torrent together; "today" is kept in
//! stats.json so it survives a restart.

use std::collections::VecDeque;
use std::path::Path;

use serde::{Deserialize, Serialize};

/// One point of the chart: 5-second average speeds.
#[derive(Clone, Copy, Serialize)]
pub struct Sample {
    pub t: u64,
    pub down: f64,
    pub up: f64,
}

/// v1.4 file: today only. Still read, so the day's total carries over.
#[derive(Default, Serialize, Deserialize)]
struct Today {
    date: String,
    down: f64,
    up: f64,
}

/// v1.5 file: a total per day (owner: data used today, this week, this month), the last 62 days.
#[derive(Default, Serialize, Deserialize)]
struct Days {
    days: std::collections::BTreeMap<String, (f64, f64)>,
}

#[derive(Default)]
pub struct Stats {
    samples: VecDeque<Sample>,
    acc: (f64, f64, u32),
    days: Days,
    ticks: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SpeedStats {
    pub samples: Vec<Sample>,
    pub down_now: f64,
    pub up_now: f64,
    pub peak_down: f64,
    pub peak_up: f64,
    pub avg_down: f64,
    pub avg_up: f64,
    pub hour_down: f64,
    pub hour_up: f64,
    pub today_down: f64,
    pub today_up: f64,
    pub week_down: f64,
    pub week_up: f64,
    pub month_down: f64,
    pub month_up: f64,
    pub downloads_running: usize,
    pub torrents_running: usize,
    pub connections: usize,
    pub free_space: Option<u64>,
    pub download_dir: String,
    /// The download limit in use now, in KB/s (0 = none): the slower speed while its switch or schedule applies.
    pub limit_kbps: u64,
}

const KEEP_MS: u64 = 3600 * 1000;

fn today() -> String {
    chrono::Local::now().format("%Y-%m-%d").to_string()
}

impl Stats {
    pub fn load(file: &Path) -> Self {
        let bytes = std::fs::read(file).unwrap_or_default();
        let days = match serde_json::from_slice::<Days>(&bytes) {
            Ok(d) => d,
            Err(_) => {
                let mut d = Days::default();
                if let Ok(t) = serde_json::from_slice::<Today>(&bytes) {
                    if !t.date.is_empty() {
                        d.days.insert(t.date, (t.down, t.up));
                    }
                }
                d
            }
        };
        Self { days, ..Default::default() }
    }

    /// Totals from `first` (a date, "YYYY-MM-DD") up to today.
    fn since(&self, first: &str) -> (f64, f64) {
        self.days.days.range(first.to_string()..).fold((0.0, 0.0), |a, (_, v)| (a.0 + v.0, a.1 + v.1))
    }

    /// Called once a second with the total speeds right now (the chart) and the bytes that came and went in that
    /// second (data used; S-18: adding the speeds missed short downloads, whose speed was never measured). Returns
    /// true when "today" should be saved (once a minute).
    pub fn tick(&mut self, now_ms: u64, down: f64, up: f64, used: (f64, f64)) -> bool {
        let d = today();
        let day = self.days.days.entry(d).or_insert((0.0, 0.0));
        day.0 += used.0;
        day.1 += used.1;
        while self.days.days.len() > 62 {
            let first = self.days.days.keys().next().cloned().unwrap_or_default();
            self.days.days.remove(&first);
        }
        self.acc = (self.acc.0 + down, self.acc.1 + up, self.acc.2 + 1);
        if self.acc.2 >= 5 {
            let n = self.acc.2 as f64;
            self.samples.push_back(Sample { t: now_ms, down: self.acc.0 / n, up: self.acc.1 / n });
            self.acc = (0.0, 0.0, 0);
            while self.samples.front().is_some_and(|s| now_ms.saturating_sub(s.t) > KEEP_MS) {
                self.samples.pop_front();
            }
        }
        self.ticks += 1;
        self.ticks % 60 == 0
    }

    pub fn save(&self, file: &Path) {
        if let Ok(b) = serde_json::to_vec(&self.days) {
            let _ = std::fs::write(file, b);
        }
    }

    pub fn snapshot(&self, down_now: f64, up_now: f64) -> SpeedStats {
        let n = self.samples.len().max(1) as f64;
        let sum = |f: fn(&Sample) -> f64| self.samples.iter().map(f).sum::<f64>();
        let peak = |f: fn(&Sample) -> f64| self.samples.iter().map(f).fold(0.0, f64::max);
        // This week starts on Monday; this month on the 1st (local time).
        let now = chrono::Local::now().date_naive();
        use chrono::Datelike;
        let monday = now - chrono::Duration::days(now.weekday().num_days_from_monday() as i64);
        let week = self.since(&monday.format("%Y-%m-%d").to_string());
        let month = self.since(&now.with_day(1).unwrap_or(now).format("%Y-%m-%d").to_string());
        SpeedStats {
            samples: self.samples.iter().copied().collect(),
            down_now,
            up_now,
            peak_down: peak(|s| s.down).max(down_now),
            peak_up: peak(|s| s.up).max(up_now),
            avg_down: sum(|s| s.down) / n,
            avg_up: sum(|s| s.up) / n,
            // each sample stands for 5 seconds
            hour_down: sum(|s| s.down) * 5.0,
            hour_up: sum(|s| s.up) * 5.0,
            today_down: self.since(&today()).0,
            today_up: self.since(&today()).1,
            week_down: week.0,
            week_up: week.1,
            month_down: month.0,
            month_up: month.1,
            downloads_running: 0,
            torrents_running: 0,
            connections: 0,
            free_space: None,
            download_dir: String::new(),
            limit_kbps: 0,
        }
    }
}

/// The bytes the downloads got since the last call (S-18), from each download's "downloaded" count; `seen` keeps
/// the counts of the last call. A download first seen now counts from 0 (one that started and finished between two
/// calls still counts); a count that went down (started over) counts again from there; downloads no longer in the
/// list are forgotten.
pub fn new_bytes(seen: &mut std::collections::HashMap<String, u64>, now: impl IntoIterator<Item = (String, u64)>) -> u64 {
    let mut got = 0;
    let mut next = std::collections::HashMap::new();
    for (id, done) in now {
        let before = seen.get(&id).copied().unwrap_or(0);
        got += if done >= before { done - before } else { done };
        next.insert(id, done);
    }
    *seen = next;
    got
}

#[cfg(test)]
mod data_used_tests {
    use super::new_bytes;
    use std::collections::HashMap;

    /// S-18: a short download that comes and finishes between two ticks (its speed was never measured) still counts,
    /// a running one counts what arrived since, and nothing is counted twice.
    #[test]
    fn s18_every_byte_counts_once() {
        let mut seen: HashMap<String, u64> = [("old".to_string(), 500)].into();
        assert_eq!(new_bytes(&mut seen, [("old".to_string(), 800), ("short".to_string(), 3_000_000)]), 300 + 3_000_000);
        assert_eq!(new_bytes(&mut seen, [("old".to_string(), 800), ("short".to_string(), 3_000_000)]), 0, "nothing new");
        assert_eq!(new_bytes(&mut seen, [("old".to_string(), 100)]), 100, "started over: counts from the new start");
        assert_eq!(new_bytes(&mut seen, [("short".to_string(), 3_000_000)]), 3_000_000, "a forgotten id counts like a new one");
    }
}

/// Free space on the drive of `dir`.
pub fn free_space(dir: &Path) -> Option<u64> {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        let wide: Vec<u16> = dir.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
        let mut free = 0u64;
        // GetDiskFreeSpaceExW: bytes available to this user on the volume.
        let ok = unsafe { windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(windows::core::PCWSTR(wide.as_ptr()), Some(&mut free), None, None) };
        ok.is_ok().then_some(free)
    }
    #[cfg(not(windows))]
    {
        let out = std::process::Command::new("df").arg("-Pk").arg(dir).output().ok()?;
        let text = String::from_utf8_lossy(&out.stdout);
        let kb: u64 = text.lines().nth(1)?.split_whitespace().nth(3)?.parse().ok()?;
        Some(kb * 1024)
    }
}
