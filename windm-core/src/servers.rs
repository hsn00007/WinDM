//! Connections per server (Round J): every download from one site shares one number of connections, and a site that
//! answers "429 Too Many Requests" gets a lower limit that is remembered for a while (also after a restart).
//!
//! A connection holds a `ServerPermit` while it works on a piece. Downloads from one site share its connections
//! (owner, 2026-12-28): each gets about the site's number divided by the downloads using it (`fair_share`); a free
//! connection goes to the waiting download that holds the fewest, and a download holding more than its share gives
//! one back while another is below its share (`should_give_back`). Each download's own setting stays its top.

use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use tokio::sync::oneshot;

/// The key for a link: its host (lower case) and the port when the link names one. None for a link without a host.
pub fn server_key(url: &str) -> Option<String> {
    let u = reqwest::Url::parse(url).ok()?;
    let host = u.host_str()?.to_ascii_lowercase();
    Some(match u.port() {
        Some(p) => format!("{host}:{p}"),
        None => host,
    })
}

#[derive(Default)]
struct Host {
    /// Permits handed out.
    in_use: usize,
    /// Connections of this site receiving data right now (a site that refuses one more allows about this many).
    streaming: usize,
    /// The most connections getting data at once lately, and when (a site counts a connection that just ended for
    /// a moment longer, so the count at a refusal can be one too low).
    peak: (usize, Option<std::time::Instant>),
    /// After a refusal, no new request to the site before this (it may still count a connection that just ended).
    calm_until: Option<std::time::Instant>,
    /// The last refusal: a limit is learned only from a second one within `PEAK_FOR` (one stray "too many requests"
    /// from a site that limits how often it's asked mustn't slow it down for a day).
    refused_at: Option<std::time::Instant>,
    /// Waiting connections, with the download each belongs to (`ServerLimits::member`).
    waiters: VecDeque<(u64, oneshot::Sender<ServerPermit>)>,
    /// Connections each download holds now.
    held: HashMap<u64, usize>,
}

/// How long `Host::peak` counts.
const PEAK_FOR: Duration = Duration::from_secs(30);

/// How long a site is left alone after it refused a connection.
const CALM: Duration = Duration::from_secs(1);

impl Host {
    fn calm(&self) -> Option<Duration> {
        self.calm_until.and_then(|t| t.checked_duration_since(std::time::Instant::now())).filter(|d| !d.is_zero())
    }

    fn held_by(&self, member: u64) -> usize {
        self.held.get(&member).copied().unwrap_or(0)
    }

    /// Downloads using this site now: holding a connection or waiting for one.
    fn downloads(&self) -> usize {
        let mut ids: std::collections::HashSet<u64> = self.held.iter().filter(|(_, n)| **n > 0).map(|(m, _)| *m).collect();
        ids.extend(self.waiters.iter().filter(|(_, tx)| !tx.is_closed()).map(|(m, _)| *m));
        ids.len()
    }

    fn forget_gone_waiters(&mut self) {
        self.waiters.retain(|(_, tx)| !tx.is_closed());
    }

    fn take(&mut self, member: u64) {
        self.in_use += 1;
        *self.held.entry(member).or_default() += 1;
    }

    fn give(&mut self, member: u64) {
        self.in_use = self.in_use.saturating_sub(1);
        if let Some(n) = self.held.get_mut(&member) {
            *n = n.saturating_sub(1);
            if *n == 0 {
                self.held.remove(&member);
            }
        }
    }

    fn recent_peak(&self) -> usize {
        match self.peak {
            (n, Some(at)) if at.elapsed() < PEAK_FOR => n,
            _ => 0,
        }
    }
}

/// Each download's share of a site's `limit` connections while `downloads` use it (owner, 2026-12-28: 16 for 4 = 4
/// each, for 3 = about 5, for 2 = 8). At least 1; usize::MAX when the site has no limit.
pub fn fair_share(limit: usize, downloads: usize) -> usize {
    if limit == usize::MAX {
        return usize::MAX;
    }
    (limit / downloads.max(1)).max(1)
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
struct Learned {
    limit: usize,
    /// Seconds since 1970 when it's forgotten.
    until: u64,
}

pub struct ServerLimits {
    /// The setting (Settings › Downloads › Connections per server); 0 = no shared limit.
    default_limit: AtomicUsize,
    hosts: Mutex<HashMap<String, Host>>,
    learned: Mutex<HashMap<String, Learned>>,
    /// Where learned limits are kept (WinDM's folder); None = memory only (tests, the command-line tool).
    file: Option<PathBuf>,
    remember: Duration,
    /// Held while the file is written, so two saves never share the temp file and the newest list is the one kept.
    saving: Mutex<()>,
    /// Itself, for the permits handed to waiting downloads.
    me: std::sync::Weak<ServerLimits>,
    /// The next download number (`member`); 0 is the one `acquire` / `try_acquire` use.
    next_member: AtomicU64,
}

impl std::fmt::Debug for ServerLimits {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ServerLimits").field("default_limit", &self.default_limit).finish_non_exhaustive()
    }
}

fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

impl ServerLimits {
    /// `file`: learned limits are read from it (the expired ones dropped) and saved to it.
    pub fn new(default_limit: usize, file: Option<PathBuf>, remember: Duration) -> Arc<Self> {
        let now = now_secs();
        let learned: HashMap<String, Learned> = file
            .as_ref()
            .and_then(|f| std::fs::read(f).ok())
            .and_then(|b| serde_json::from_slice::<HashMap<String, Learned>>(&b).ok())
            .unwrap_or_default()
            .into_iter()
            .filter(|(_, l)| l.until > now && l.limit > 0)
            .collect();
        Arc::new_cyclic(|me| Self {
            default_limit: AtomicUsize::new(default_limit),
            hosts: Mutex::new(HashMap::new()),
            learned: Mutex::new(learned),
            file,
            remember,
            saving: Mutex::new(()),
            me: me.clone(),
            next_member: AtomicU64::new(1),
        })
    }

    /// Changes the setting; downloads waiting for a connection start at once when it went up.
    pub fn set_default(&self, limit: usize) {
        if self.default_limit.swap(limit, Ordering::SeqCst) != limit {
            let mut hosts = self.hosts.lock().unwrap();
            let keys: Vec<String> = hosts.keys().cloned().collect();
            for k in keys {
                self.wake(&mut hosts, &k);
            }
        }
    }

    /// How many connections this site gets now: the setting, or the lower limit learned from it. usize::MAX = none.
    pub fn limit(&self, host: &str) -> usize {
        let base = match self.default_limit.load(Ordering::SeqCst) {
            0 => usize::MAX,
            n => n,
        };
        let mut learned = self.learned.lock().unwrap();
        match learned.get(host) {
            Some(l) if l.until > now_secs() => base.min(l.limit),
            Some(_) => {
                learned.remove(host); // a day has passed: try the full number again
                base
            }
            None => base,
        }
    }

    /// The limit learned from this site, while it's remembered.
    pub fn learned_limit(&self, host: &str) -> Option<usize> {
        self.learned.lock().unwrap().get(host).filter(|l| l.until > now_secs()).map(|l| l.limit)
    }

    /// A number for one download, so the site's connections are shared between downloads (`acquire_for`).
    pub fn member(&self) -> u64 {
        self.next_member.fetch_add(1, Ordering::SeqCst)
    }

    /// Waits for a free connection to `host`.
    pub async fn acquire(self: &Arc<Self>, host: &str) -> ServerPermit {
        self.acquire_for(host, 0).await
    }

    /// Waits for a free connection to `host` for download `member`.
    pub async fn acquire_for(self: &Arc<Self>, host: &str, member: u64) -> ServerPermit {
        loop {
            let rx = {
                let mut hosts = self.hosts.lock().unwrap();
                let limit = self.limit(host);
                let h = hosts.entry(host.to_string()).or_default();
                h.forget_gone_waiters();
                if h.waiters.is_empty() && h.in_use < limit {
                    h.take(member);
                    return ServerPermit { pool: Some(self.clone()), host: host.to_string(), member, streaming: false };
                }
                let (tx, rx) = oneshot::channel();
                h.waiters.push_back((member, tx));
                self.wake(&mut hosts, host);
                rx
            };
            if let Ok(p) = rx.await {
                return p;
            }
        }
    }

    /// A free connection to `host` right now, without waiting (None when the site's connections are all in use or
    /// others are waiting first).
    pub fn try_acquire(self: &Arc<Self>, host: &str) -> Option<ServerPermit> {
        self.try_acquire_for(host, 0)
    }

    /// `try_acquire` for download `member`.
    pub fn try_acquire_for(self: &Arc<Self>, host: &str, member: u64) -> Option<ServerPermit> {
        let mut hosts = self.hosts.lock().unwrap();
        let limit = self.limit(host);
        let h = hosts.entry(host.to_string()).or_default();
        h.forget_gone_waiters();
        if h.waiters.is_empty() && h.in_use < limit {
            h.take(member);
            return Some(ServerPermit { pool: Some(self.clone()), host: host.to_string(), member, streaming: false });
        }
        None
    }

    /// Download `member` holds more than its share of `host`'s connections while another download waits below its
    /// share: one of its connections should give its piece back (the rest of that piece stays for its other
    /// connections), so the free connection goes to the other download.
    pub fn should_give_back(&self, host: &str, member: u64) -> bool {
        let limit = self.limit(host);
        if limit == usize::MAX {
            return false;
        }
        let hosts = self.hosts.lock().unwrap();
        let Some(h) = hosts.get(host) else { return false };
        let fair = fair_share(limit, h.downloads());
        h.held_by(member) > fair && h.waiters.iter().any(|(m, tx)| *m != member && !tx.is_closed() && h.held_by(*m) < fair)
    }

    /// Connections download `member` holds on `host` (tests).
    pub fn held_by(&self, host: &str, member: u64) -> usize {
        self.hosts.lock().unwrap().get(host).map_or(0, |h| h.held_by(member))
    }

    /// How long to wait before asking `host` again (it refused a connection a moment ago).
    pub fn calm(&self, host: &str) -> Option<Duration> {
        self.hosts.lock().unwrap().get(host).and_then(Host::calm)
    }

    /// Connections to `host` in use (for tests and the download window).
    pub fn in_use(&self, host: &str) -> usize {
        self.hosts.lock().unwrap().get(host).map_or(0, |h| h.in_use)
    }

    /// The site said "too many requests" while `streaming` of its connections were getting data (or did in the last
    /// half minute): it allows about that many. Only ever lowers the limit; kept for `remember`. Nothing is learned
    /// while none is getting data: that's a site limiting how often it's asked, not how many connections.
    pub fn too_many(&self, host: &str) {
        let streaming = {
            let mut hosts = self.hosts.lock().unwrap();
            let h = hosts.entry(host.to_string()).or_default();
            let now = std::time::Instant::now();
            h.calm_until = Some(now + CALM);
            let again = h.refused_at.is_some_and(|t| now.duration_since(t) < PEAK_FOR);
            h.refused_at = Some(now);
            if again { h.streaming.max(h.recent_peak()) } else { 0 }
        };
        if streaming == 0 {
            return;
        }
        let new = streaming.max(1);
        let current = self.limit(host);
        if new >= current {
            return;
        }
        self.remember_limit(host, new);
    }

    /// Keeps `limit` for `host` for `remember` and saves the list.
    fn remember_limit(&self, host: &str, limit: usize) {
        self.learned.lock().unwrap().insert(host.to_string(), Learned { limit, until: now_secs() + self.remember.as_secs() });
        tracing::info!(host, limit, "site limits connections");
        if let Some(f) = &self.file {
            let _saving = self.saving.lock().unwrap_or_else(|e| e.into_inner());
            let snapshot = self.learned.lock().unwrap().clone(); // taken now: it holds every save before this one
            if let Ok(json) = serde_json::to_vec_pretty(&snapshot) {
                let tmp = f.with_extension("json.tmp");
                if std::fs::write(&tmp, json).is_ok() {
                    let _ = std::fs::rename(&tmp, f);
                }
            }
        }
    }

    /// Hands free connections to the waiting downloads that hold the fewest (first come, first served among them).
    fn wake(&self, hosts: &mut HashMap<String, Host>, host: &str) {
        let limit = self.limit(host);
        let Some(h) = hosts.get_mut(host) else { return };
        h.forget_gone_waiters();
        while h.in_use < limit {
            let Some(i) = (0..h.waiters.len()).min_by_key(|&i| (h.held_by(h.waiters[i].0), i)) else { break };
            let Some((member, tx)) = h.waiters.remove(i) else { break };
            h.take(member);
            let permit = ServerPermit { pool: self.me.upgrade(), host: host.to_string(), member, streaming: false };
            if let Err(mut p) = tx.send(permit) {
                // Nobody waits for it any more: give it back here (its Drop would lock `hosts` again).
                p.pool = None;
                h.give(member);
            }
        }
        if h.in_use == 0 && h.waiters.is_empty() && h.streaming == 0 && h.recent_peak() == 0 && h.calm().is_none() {
            hosts.remove(host);
        }
    }

    fn release(&self, host: &str, member: u64, streaming: bool) {
        let mut hosts = self.hosts.lock().unwrap();
        if let Some(h) = hosts.get_mut(host) {
            h.give(member);
            if streaming {
                h.streaming = h.streaming.saturating_sub(1);
            }
        }
        self.wake(&mut hosts, host);
    }

    fn set_streaming(&self, host: &str, on: bool) {
        let mut raise = None;
        let mut hosts = self.hosts.lock().unwrap();
        if let Some(h) = hosts.get_mut(host) {
            if on {
                h.streaming += 1;
                // The site serves more at once than learned (connections answered at the same moment as a refused
                // one): it allows at least that many.
                let n = h.streaming;
                if n >= h.recent_peak() {
                    h.peak = (n, Some(std::time::Instant::now()));
                }
                if self.learned_limit(host).is_some_and(|l| n > l) {
                    raise = Some(n);
                }
            } else {
                h.streaming = h.streaming.saturating_sub(1);
            }
        }
        drop(hosts); // saving writes a file: not while every download waits for this lock
        if let Some(n) = raise {
            self.remember_limit(host, n);
        }
    }
}

/// One connection to a site; given back when dropped.
pub struct ServerPermit {
    pool: Option<Arc<ServerLimits>>,
    host: String,
    /// The download it belongs to (`ServerLimits::member`).
    member: u64,
    streaming: bool,
}

impl ServerPermit {
    /// This connection is getting data (true) or stopped (false).
    pub fn streaming(&mut self, on: bool) {
        if self.streaming == on {
            return;
        }
        self.streaming = on;
        if let Some(p) = &self.pool {
            p.set_streaming(&self.host, on);
        }
    }
}

impl Drop for ServerPermit {
    fn drop(&mut self) {
        if let Some(p) = self.pool.take() {
            p.release(&self.host, self.member, self.streaming);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_is_host_and_named_port() {
        assert_eq!(server_key("https://Files.Example.com/a.zip").as_deref(), Some("files.example.com"));
        assert_eq!(server_key("http://127.0.0.1:8080/a").as_deref(), Some("127.0.0.1:8080"));
        assert_eq!(server_key("not a link"), None);
    }

    #[tokio::test]
    async fn shared_limit_and_first_come_first_served() {
        let pool = ServerLimits::new(2, None, Duration::from_secs(60));
        let a = pool.acquire("h").await;
        let _b = pool.acquire("h").await;
        assert!(pool.try_acquire("h").is_none());
        assert_eq!(pool.in_use("h"), 2);
        let p2 = pool.clone();
        let waiting = tokio::spawn(async move { p2.acquire("h").await });
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert!(!waiting.is_finished());
        drop(a);
        let c = tokio::time::timeout(Duration::from_secs(1), waiting).await.unwrap().unwrap();
        assert_eq!(pool.in_use("h"), 2);
        drop(c);
        assert_eq!(pool.in_use("h"), 1);
        // Another site has its own number.
        let _other = pool.try_acquire("other").unwrap();
    }

    #[tokio::test]
    async fn a_waiter_that_left_doesnt_keep_a_connection() {
        let pool = ServerLimits::new(1, None, Duration::from_secs(60));
        let a = pool.acquire("h").await;
        let p2 = pool.clone();
        let gone = tokio::spawn(async move { p2.acquire("h").await });
        tokio::time::sleep(Duration::from_millis(20)).await;
        gone.abort();
        let _ = gone.await;
        drop(a);
        assert_eq!(pool.in_use("h"), 0);
        assert!(pool.try_acquire("h").is_some());
    }

    #[tokio::test]
    async fn raising_the_setting_starts_waiting_downloads() {
        let pool = ServerLimits::new(1, None, Duration::from_secs(60));
        let _a = pool.acquire("h").await;
        let p2 = pool.clone();
        let waiting = tokio::spawn(async move { p2.acquire("h").await });
        tokio::time::sleep(Duration::from_millis(20)).await;
        pool.set_default(2);
        let _b = tokio::time::timeout(Duration::from_secs(1), waiting).await.unwrap().unwrap();
        assert_eq!(pool.in_use("h"), 2);
    }

    #[tokio::test]
    async fn learns_from_too_many_requests_and_remembers_it() {
        let dir = crate::test_dir::TempDir::new("windm-servers");
        let file = dir.join("server-limits.json");
        let pool = ServerLimits::new(16, Some(file.clone()), Duration::from_secs(3600));
        let mut a = pool.acquire("h").await;
        let mut b = pool.acquire("h").await;
        let _c = pool.acquire("h").await;
        // Two connecting, one refused: nothing to learn yet.
        pool.too_many("h");
        assert_eq!(pool.limit("h"), 16);
        a.streaming(true);
        b.streaming(true);
        pool.too_many("h");
        assert_eq!(pool.limit("h"), 2);
        assert_eq!(pool.learned_limit("h"), Some(2));
        // A refusal right after two were served still counts the two (the site may count a closed one a bit longer).
        drop(a);
        drop(b);
        pool.too_many("h");
        assert_eq!(pool.limit("h"), 2);
        // After a restart.
        let again = ServerLimits::new(16, Some(file.clone()), Duration::from_secs(3600));
        assert_eq!(again.limit("h"), 2);
        assert_eq!(again.limit("other"), 16);
        // A lower setting still wins.
        again.set_default(0);
        assert_eq!(again.limit("other"), usize::MAX);
        assert_eq!(again.limit("h"), 2);
    }

    #[test]
    fn fair_share_of_a_sites_connections() {
        // Owner, 2026-12-28: a site's 16 for 4 downloads = 4 each, 3 = about 5, 2 = 8, 1 = 16 (the download's own
        // setting stays its top, outside this sum).
        assert_eq!(fair_share(16, 4), 4);
        assert_eq!(fair_share(16, 3), 5);
        assert_eq!(fair_share(16, 2), 8);
        assert_eq!(fair_share(16, 1), 16);
        assert_eq!(fair_share(16, 0), 16);
        assert_eq!(fair_share(2, 5), 1, "never 0");
        assert_eq!(fair_share(usize::MAX, 4), usize::MAX);
    }

    /// Takes `n` connections for download `m` right now.
    fn take(pool: &Arc<ServerLimits>, m: u64, n: usize) -> Vec<ServerPermit> {
        (0..n).map(|_| pool.try_acquire_for("h", m).expect("a free connection")).collect()
    }

    /// Starts `n` waiting connections for download `m`.
    fn wait(pool: &Arc<ServerLimits>, m: u64, n: usize) -> Vec<tokio::task::JoinHandle<ServerPermit>> {
        (0..n)
            .map(|_| {
                let p = pool.clone();
                tokio::spawn(async move { p.acquire_for("h", m).await })
            })
            .collect()
    }

    #[tokio::test]
    async fn downloads_from_one_site_share_its_connections() {
        let pool = ServerLimits::new(16, None, Duration::from_secs(60));
        let (a, b, c) = (pool.member(), pool.member(), pool.member());
        let mut a_held = take(&pool, a, 8);
        let mut b_held = take(&pool, b, 8);
        // Two downloads, 8 each, nothing waiting: nobody gives back.
        assert!(!pool.should_give_back("h", a));
        // A third starts and waits: the share is 5, so A and B (8 each) give back, C doesn't.
        let c_wait = wait(&pool, c, 8);
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert!(pool.should_give_back("h", a) && pool.should_give_back("h", b));
        assert!(!pool.should_give_back("h", c));
        // A and B give back 3 each (down to 5): C gets them.
        for _ in 0..3 {
            drop(a_held.pop());
            drop(b_held.pop());
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert_eq!(pool.held_by("h", c), 6);
        assert_eq!(pool.in_use("h"), 16);
        // 5, 5, 6: nobody is below the share of 5, so nobody gives back (no back and forth).
        assert!(!pool.should_give_back("h", a) && !pool.should_give_back("h", b) && !pool.should_give_back("h", c));
        // A finishes: its 5 go to B and C (the one holding fewer first), up to 8 each.
        drop(a_held);
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert_eq!(pool.held_by("h", a), 0);
        assert_eq!(pool.held_by("h", c), 8, "C had 8 connections waiting");
        assert_eq!(pool.held_by("h", b), 5, "B's waiting connections weren't asked for here (its download asks again)");
        // B asks again: it gets the free 3 (16 - 13).
        let mut more = wait(&pool, b, 3);
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert_eq!(pool.held_by("h", b), 8);
        for h in more.drain(..).chain(c_wait) {
            h.abort();
        }
        drop(b_held);
    }

    #[tokio::test]
    async fn a_free_connection_goes_to_the_download_holding_the_fewest() {
        let pool = ServerLimits::new(4, None, Duration::from_secs(60));
        let (a, b, c) = (pool.member(), pool.member(), pool.member());
        let mut a_held = take(&pool, a, 3);
        let _b_held = take(&pool, b, 1);
        // A waits first for a fourth, then C for its first: C gets the free one.
        let a_wait = wait(&pool, a, 1);
        tokio::time::sleep(Duration::from_millis(20)).await;
        let c_wait = wait(&pool, c, 1);
        tokio::time::sleep(Duration::from_millis(20)).await;
        drop(a_held.pop());
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert_eq!(pool.held_by("h", c), 1);
        assert_eq!(pool.held_by("h", a), 2);
        a_wait.into_iter().chain(c_wait).for_each(|h| h.abort());
    }

    #[test]
    fn expired_limits_are_forgotten() {
        let dir = crate::test_dir::TempDir::new("windm-servers-old");
        let file = dir.join("server-limits.json");
        std::fs::write(&file, r#"{"old":{"limit":2,"until":1},"new":{"limit":3,"until":99999999999}}"#).unwrap();
        let pool = ServerLimits::new(16, Some(file), Duration::from_secs(3600));
        assert_eq!(pool.limit("old"), 16);
        assert_eq!(pool.limit("new"), 3);
    }

    // Sites learned at the same moment are all in the saved file: two saves used one fixed `.json.tmp`, outside the
    // lock, so an older list could replace a newer one (or a rename found no file) and a learned limit was lost.
    #[test]
    fn limits_learned_at_once_are_all_saved() {
        let dir = crate::test_dir::TempDir::new("windm-servers-at-once");
        let file = dir.join("server-limits.json");
        let pool = ServerLimits::new(16, Some(file.clone()), Duration::from_secs(3600));
        let handles: Vec<_> = (0..8)
            .map(|t| {
                let pool = pool.clone();
                std::thread::spawn(move || (0..40).for_each(|i| pool.remember_limit(&format!("h{t}-{i}"), 2)))
            })
            .collect();
        handles.into_iter().for_each(|h| h.join().unwrap());
        let again = ServerLimits::new(16, Some(file), Duration::from_secs(3600));
        let lost = (0..8).flat_map(|t| (0..40).map(move |i| format!("h{t}-{i}"))).filter(|h| again.learned_limit(h).is_none()).count();
        assert_eq!(lost, 0, "{lost} of 320 learned limits are missing from the file");
    }
}
