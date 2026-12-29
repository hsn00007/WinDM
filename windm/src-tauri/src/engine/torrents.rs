//! Torrents: the session loop, limits and adding torrents.

use crate::lock::Lock;
use super::*;

/// The stage of a downloading torrent with no peer connected yet.
pub const FINDING_PEERS: &str = "Finding peers";

impl Engine {
    pub(super) fn torrents_dir() -> PathBuf {
        data_dir().join("torrents").join("files")
    }

    /// Start the torrent engine, put the session in line with the task
    /// list, then mirror each torrent's progress into its task every second.
    pub(super) async fn torrent_loop(self: Arc<Self>) {
        if let Err(e) = self.torrent_api().await {
            tracing::warn!("{e}");
            return;
        }
        // Keep the public tracker lists fresh (checked hourly, downloaded at most daily).
        let refresher = self.clone();
        tauri::async_runtime::spawn(async move {
            let mut interval = tokio::time::interval(Duration::from_secs(3600));
            loop {
                interval.tick().await;
                if refresher.settings().public_trackers {
                    crate::torrent::refresh_trackers(false).await;
                }
            }
        });
        for t in self.tasks().into_iter().filter(|t| t.kind == Kind::Torrent) {
            let running = matches!(t.status, Status::Downloading | Status::Seeding);
            match &t.info_hash {
                Some(h) if self.torrents.exists(h) => {
                    // Both systems check a torrent's files at start (no fast resume, full test N-7): pausing it now
                    // stops that check halfway, and its details then show only the pieces checked so far (T-17: a
                    // finished, stopped torrent showed 0 % and 0 B on Windows after a restart). The loop below pauses
                    // it once the check is done and it's live.
                    if running {
                        let _ = self.torrents.start(h).await;
                    }
                }
                _ => {
                    // Not in the session (e.g. its state was lost): add it again from the saved link/file.
                    let _ = self.torrents.add(&t.url, None, t.path.parent().map(PathBuf::from).unwrap_or_else(|| t.path.clone()), !running, true).await;
                }
            }
        }
        let mut interval = tokio::time::interval(Duration::from_secs(1));
        // Each running torrent's upload count last second (S-42, `upload_total`).
        let mut up_seen: std::collections::HashMap<String, u64> = std::collections::HashMap::new();
        loop {
            interval.tick().await;
            // WinDM's list is the truth: a torrent the session brought back running after a restart (it was still
            // checking its files when it was told to pause) is paused again once it's live (FEEDBACK #39).
            for t in self.tasks().into_iter().filter(|t| t.kind == Kind::Torrent && matches!(t.status, Status::Paused | Status::Queued | Status::Completed | Status::Failed)) {
                let Some(h) = t.info_hash.as_deref() else { continue };
                let Some(live) = self.torrents.live(h) else { continue };
                if live.state == "live" {
                    let _ = self.torrents.pause(h).await;
                } else if let Some((done, total)) = resting_numbers(&live.state, live.done, live.total, (t.downloaded, t.total)) {
                    self.update(&t.id, |x| {
                        x.downloaded = done;
                        x.total = Some(total);
                    });
                    self.save();
                }
            }
            let torrents: Vec<Task> = self.tasks().into_iter().filter(|t| t.kind == Kind::Torrent && matches!(t.status, Status::Downloading | Status::Seeding)).collect();
            up_seen.retain(|h, _| torrents.iter().any(|t| t.info_hash.as_deref() == Some(h.as_str())));
            for t in torrents {
                let Some(hash) = &t.info_hash else { continue };
                let Some(live) = self.torrents.live(hash) else { continue };
                let mut finished_now = None;
                let mut failed_now = None;
                self.update(&t.id, |task| {
                    task.downloaded = live.done;
                    task.total = Some(live.total);
                    task.uploaded = upload_total(task.uploaded, live.uploaded, up_seen.get(hash).copied());
                    task.speed = live.down_bps;
                    task.up_speed = live.up_bps;
                    task.peers = Some(live.peers);
                    task.seeds = Some(live.seeds);
                    task.peers_seen = Some(live.peers_seen);
                    if let Some(name) = &live.name {
                        task.file_name = name.clone();
                        task.path = live.folder.join(name);
                    }
                    match live.state.as_str() {
                        "error" => {
                            task.status = Status::Failed;
                            task.error = live.error.clone();
                            task.stage = None;
                            torrent_at_rest(task); // fix 4.06
                            failed_now = Some(task.clone());
                        }
                        "initializing" => task.stage = Some("Checking files".into()),
                        "live" => {
                            // After Resume the torrent looks for peers again before it moves; say so (owner, v1.8
                            // test #69).
                            let next = live_status(task.status, live.finished);
                            if next == Status::Downloading && task.status == Status::Seeding {
                                // A file was ticked in its Content: it downloads that file, then finishes again.
                                task.status = Status::Downloading;
                                task.completed_at = None;
                            }
                            let searching = !live.finished && task.status == Status::Downloading && live.peers + live.seeds == 0;
                            task.stage = searching.then(|| FINDING_PEERS.to_string());
                            if next == Status::Seeding && task.status == Status::Downloading {
                                task.status = Status::Seeding;
                                task.completed_at = Some(now_ms());
                                task.speed = 0.0;
                                finished_now = Some(task.clone());
                            }
                        }
                        _ => {}
                    }
                });
                up_seen.insert(hash.clone(), live.uploaded);
                // A torrent that just finished downloading or failed frees a slot: the next waiting download (or the
                // queue's next item) may start.
                let freed = finished_now.is_some() || failed_now.is_some();
                if let Some(f) = failed_now {
                    self.report_error(&f, f.error.as_deref().unwrap_or("Torrent error"));
                    crate::notify::send(&self.app, &self.settings(), crate::notify::Event::Failed, &f.file_name);
                }
                if freed {
                    if let Some(q) = &t.queue {
                        self.check_queue_done(q);
                    }
                    self.schedule();
                    self.check_all_done();
                }
                if let Some(done) = finished_now {
                    let mut toast = done.clone();
                    toast.status = Status::Completed; // the toast says "Download complete"
                    let _ = self.app.emit("task-finished", &toast);
                    crate::notify::send(&self.app, &self.settings(), crate::notify::Event::TorrentFinished, &done.file_name);
                    self.save();
                    if self.settings().seed_after != "seed" {
                        self.pause(&done.id); // Seeding -> Completed: no seeding by default
                    }
                }
            }
            self.torrent_limits().await;
            // A torrent removed while downloading frees a slot without telling anyone: give waiting downloads a turn.
            self.schedule();
        }
    }

    /// qBittorrent-style seeding limits and torrent queueing, checked every second.
    pub(super) async fn torrent_limits(self: &Arc<Self>) {
        let s = self.settings();
        let mut reached = Vec::new();
        let mut save = false;
        {
            let mut tasks = self.tasks.locked();
            for t in tasks.iter_mut().filter(|t| t.kind == Kind::Torrent && t.status == Status::Seeding) {
                t.seed_secs += 1;
                save |= t.seed_secs % 60 == 0;
                let ratio = t.total.filter(|&n| n > 0).map(|n| t.uploaded as f64 / n as f64).unwrap_or(0.0);
                if (s.seed_ratio_enabled && ratio >= s.seed_ratio) || (s.seed_time_enabled && t.seed_secs >= s.seed_minutes * 60) {
                    reached.push(t.id.clone());
                }
            }
        }
        for id in reached {
            if s.seed_action == "remove" {
                self.remove(&id, false);
            } else {
                self.pause(&id); // Seeding -> Completed ("Stop seeding")
            }
            save = true;
        }

        // Waiting torrents start in `schedule`, under the one "Downloads at the same time" limit (owner, 2026-11-28).
        if save {
            self.save();
        }
    }

    /// After Content › Save selection: a finished torrent downloads the newly ticked files that aren't there yet,
    /// like Resume on a stopped one (fix 24).
    pub async fn torrent_files_changed(self: &Arc<Self>, id: &str) {
        let Some(t) = self.task(id) else { return };
        let Some(hash) = &t.info_hash else { return };
        let finished = self.torrents.live(hash).map_or(true, |l| l.finished);
        if downloads_after_selection(t.status, finished) {
            self.update(id, |t| t.status = Status::Paused);
            self.resume(id);
        }
    }

    /// Copy magnet link: one magnet link per torrent (fix 25).
    pub fn torrent_magnets(&self, ids: &[String]) -> Vec<String> {
        ids.iter()
            .filter_map(|id| self.task(id))
            .map(|t| {
                let own: Vec<String> = t
                    .info_hash
                    .as_deref()
                    .and_then(|h| self.torrents.details(h).ok())
                    .map(|d| d.trackers.into_iter().filter(|x| !x.public).map(|x| x.url).collect())
                    .unwrap_or_default();
                magnet_link(&t.url, t.info_hash.as_deref(), &t.file_name, &own)
            })
            .collect()
    }

    /// The status a started torrent gets: Waiting (Queued) when "Downloads at the same time" is full.
    pub(super) fn torrent_start_status(&self) -> Status {
        if self.busy_outside_queues() >= self.settings().max_concurrent.max(1) { Status::Queued } else { Status::Downloading }
    }

    pub(super) async fn torrent_start(self: &Arc<Self>, t: &Task) {
        let result = match &t.info_hash {
            Some(h) if self.torrents.exists(h) => self.torrents.start(h).await,
            _ => self.torrents.add(&t.url, None, t.path.parent().map(PathBuf::from).unwrap_or_else(|| t.path.clone()), false, true).await.map(|_| ()),
        };
        if let Err(e) = result {
            self.report_error(t, &e);
            self.update(&t.id, |task| {
                task.status = Status::Failed;
                task.error = Some(e);
            });
            self.save();
            // A torrent that couldn't start: the next waiting download gets its slot; a queue goes on (or ends) like
            // after any failed item.
            if let Some(q) = &t.queue {
                self.check_queue_done(q);
            }
            self.schedule();
        }
    }

    /// Error log + toast for a download that failed in the background (errors.rs).
    pub(super) fn report_error(&self, t: &Task, message: &str) {
        let area = match t.kind {
            Kind::Torrent => "Torrents",
            Kind::Video | Kind::Social => "Video",
            Kind::File => "Downloader",
        };
        crate::errors::report(&self.app, area, &t.file_name, message, true);
    }

    /// Add a magnet link, .torrent URL or .torrent file. A local file is
    /// copied into WinDM's data folder so the torrent can be re-added later.
    pub async fn add_torrent(
        self: &Arc<Self>,
        src: String,
        name: Option<String>,
        only_files: Option<Vec<usize>>,
        directory: Option<PathBuf>,
        start: bool,
    ) -> Result<Task, String> {
        self.torrent_api().await?;
        // Each torrent in a folder of its own (owner, 2026-11-28): WinDM\Torrents\<torrent name>.
        let dir = directory.unwrap_or_else(|| self.sorted_dir("Torrents", &src).join(torrent_folder(name.as_deref(), &src)));
        let status = if start { self.torrent_start_status() } else { Status::Paused };
        // Overwrite only for a torrent that's already in the list (a re-add, v1.8 test #67); see `Torrents::add`.
        let known = magnet_hash(&src).is_some_and(|h| self.tasks().iter().any(|t| t.info_hash.as_deref().is_some_and(|x| x.eq_ignore_ascii_case(&h))));
        let picked = only_files.clone();
        let hash = self.torrents.add(&src, only_files, dir.clone(), status != Status::Downloading, known).await?;
        if let Some(existing) = self.tasks().into_iter().find(|t| t.info_hash.as_deref() == Some(&hash)) {
            // The files picked this time count (S-33: the window closed as if it worked, and the old pick stayed). The
            // torrent library keeps the old pick for a torrent it already has, so it's changed as Content › Save does.
            let files: Vec<(usize, bool)> = self.torrents.files(&hash).unwrap_or_default().iter().map(|f| (f.index, f.included)).collect();
            if let Some(files) = repicked(picked.as_deref(), &files) {
                self.torrents.set_files(&hash, files).await?;
                self.torrent_files_changed(&existing.id).await;
            }
            // The same torrent added again (owner, v1.8 test #67): no second copy; a failed or stopped one takes
            // the new add as "go" and continues from where it was.
            if start && matches!(existing.status, Status::Failed | Status::Paused) {
                self.resume(&existing.id);
            }
            return Ok(self.task(&existing.id).unwrap_or(existing));
        }
        let url = if src.starts_with("magnet:") || src.starts_with("http") {
            src
        } else {
            let saved = Self::torrents_dir().join(format!("{hash}.torrent"));
            let _ = std::fs::create_dir_all(Self::torrents_dir());
            std::fs::copy(&src, &saved).map_err(|e| e.to_string())?;
            saved.display().to_string()
        };
        let file_name = name.filter(|n| !n.trim().is_empty()).unwrap_or_else(|| hash.clone());
        // Known as soon as it's added: a torrent that doesn't start now (Download later, waiting) shows its size too
        // (fix 4.13: the list's Size stayed empty, the loop fills it only while it runs).
        let total = self.torrents.picked_total(&hash).filter(|&n| n > 0);
        let task = torrent_task(url, dir.join(&file_name), file_name, Some(hash), status, total);
        self.tasks.locked().push(task.clone());
        self.save();
        if start {
            self.download_started();
            self.limit_check(&task.id);
        }
        Ok(task)
    }

    /// Start (once) the torrent session with the current limits/trackers.
    pub async fn torrent_api(&self) -> Result<(), String> {
        let s = self.settings();
        let (down, up) = self.effective_limits();
        let net = crate::torrent::Net {
            upnp: s.upnp,
            port: if s.torrent_fixed_port { s.torrent_port } else { 0 },
            utp: s.torrent_utp,
            dht: s.torrent_dht,
            lsd: s.torrent_lsd,
            peer_limit: s.torrent_peer_limit,
        };
        let r = self.torrents.api(s.download_dir.clone(), down, up, s.public_trackers, net).await.map(|_| ());
        if let Some(note) = self.torrents.port_note.locked().take() {
            crate::errors::note(&self.app, "Torrent", "Fixed port", &note);
        }
        r
    }
}

/// Fix 4.09 (owner, 2026-12-28): how long Add torrent waits for a link's file list.
pub const FILE_LIST_WAIT_SECS: u64 = 30;
/// Fix 4.09: Add torrent's answer when no file list came in `FILE_LIST_WAIT_SECS`; nothing is added.
pub const NO_FILES_FOUND: &str = "This link isn't working: no files were found in 30 seconds. Nobody may be sharing it right now; try again later.";

/// A row left by the build of 2026-12-27 for a torrent nobody shared ("No one sharing"): such links are no longer
/// added (4.09), so these rows are dropped when the list is read.
pub fn is_old_unshared_row(t: &Task) -> bool {
    t.kind == Kind::Torrent && t.status == Status::Paused && t.error.as_deref() == Some("No one sharing")
}

/// A new torrent row of WinDM's list.
fn torrent_task(url: String, path: PathBuf, file_name: String, hash: Option<String>, status: Status, total: Option<u64>) -> Task {
    Task {
        id: uuid::Uuid::new_v4().to_string(),
        kind: Kind::Torrent,
        quality: None,
        thumbnail: None,
        source: Some("Torrent".into()),
        stage: None,
        items: None,
        info_hash: hash,
        uploaded: 0,
        up_speed: 0.0,
        peers: None,
        seeds: None,
        peers_seen: None,
        url,
        path,
        file_name,
        category: "torrent".into(),
        status,
        downloaded: 0,
        total,
        speed: 0.0,
        error: None,
        connections: 0,
        added_at: now_ms(),
        completed_at: None,
        queue: None,
        speed_limit_kbps: 0,
        open_when_done: false,
        reveal_when_done: false,
        shutdown_when_done: false,
        clip: None,
        subs: None,
        format: None,
        checksum: None,
        post: None,
        seed_secs: 0,
        streams: None,
        hidden: false,
        number: None,
        song: None,
        video_name: None,
        replaces: None,
        transcript: false,
        grabber: false,
    }
}

/// A torrent's uploaded bytes, all sessions together (S-42). The torrent library counts only while a torrent runs, from 0
/// each time it starts (librqbit 9.1.0: `uploaded_bytes` is 0 when paused), so WinDM adds what its counter grew since
/// the last second to what it had. `prev` is the counter last second (None: the torrent just started running).
fn upload_total(had: u64, counter: u64, prev: Option<u64>) -> u64 {
    let grew = match prev {
        Some(p) if counter >= p => counter - p,
        _ => counter,
    };
    had + grew
}

/// A stopped torrent's numbers from the torrent library (S-34): after a crash the list had 0 bytes and no size (they are
/// saved with the list, the last time it was written), and a stopped torrent's numbers were only read while it ran.
/// Only once the library has checked its files ("paused"), so a file check counting up isn't shown; None when nothing
/// changed. `done`, `total` are the library's; `had` the list's (downloaded, total).
fn resting_numbers(state: &str, done: u64, total: u64, had: (u64, Option<u64>)) -> Option<(u64, u64)> {
    (state == "paused" && total > 0 && (done, Some(total)) != had).then_some((done, total))
}

/// A torrent added again with files picked (S-33): the files to keep, or None when the pick is what it already has.
/// `only` is the Add torrent window's pick (all its ticked files); None (a magnet from the browser, aria2) keeps the old
/// pick. `files` is the torrent's (index, included).
fn repicked(only: Option<&[usize]>, files: &[(usize, bool)]) -> Option<Vec<usize>> {
    let have: Vec<usize> = files.iter().map(|f| f.0).collect();
    let mut want: Vec<usize> = only?.iter().copied().filter(|i| have.contains(i)).collect();
    want.sort_unstable();
    want.dedup();
    let mut now: Vec<usize> = files.iter().filter(|f| f.1).map(|f| f.0).collect();
    now.sort_unstable();
    (!want.is_empty() && want != now).then_some(want)
}

/// The status a live torrent moves to: a downloading torrent whose wanted files are all there seeds.
/// After Content › Save selection: a finished, stopped torrent with a newly ticked file that isn't there yet starts
/// downloading again (fix 24). A seeding one is live and starts by itself (`live_status`).
fn downloads_after_selection(status: Status, finished: bool) -> bool {
    status == Status::Completed && !finished
}

/// The status a live torrent moves to: a downloading torrent whose wanted files are all there seeds; a seeding one
/// with a newly ticked file to get downloads again (fix 24).
fn live_status(status: Status, finished: bool) -> Status {
    match status {
        Status::Downloading if finished => Status::Seeding,
        Status::Seeding if !finished => Status::Downloading,
        s => s,
    }
}

/// The info hash in a magnet link (`xt=urn:btih:<hex>`), lower-case; `None` for other links or a base32 hash.
/// The folder name for a torrent: its name (read before adding), else the magnet's `dn=`, else its hash; a single
/// file's extension is left off ("movie.mp4" → "movie"). Characters Windows doesn't allow become "_".
fn torrent_folder(name: Option<&str>, src: &str) -> String {
    let dn = || {
        let rest = src.strip_prefix("magnet:?")?;
        url::form_urlencoded::parse(rest.as_bytes()).find(|(k, _)| k == "dn").map(|(_, v)| v.into_owned())
    };
    let raw = name.map(str::to_string).filter(|n| !n.trim().is_empty()).or_else(dn).or_else(|| magnet_hash(src)).unwrap_or_else(|| "Torrent".into());
    let stem = match raw.rsplit_once('.') {
        Some((a, ext)) if !a.is_empty() && (1..=4).contains(&ext.len()) && ext.chars().all(|c| c.is_ascii_alphanumeric()) && ext.chars().any(|c| c.is_ascii_alphabetic()) => a.to_string(),
        _ => raw,
    };
    let clean: String = stem.chars().map(|c| if r#"<>:"/\|?*"#.contains(c) || c.is_control() { '_' } else { c }).collect();
    let clean = clean.trim().trim_end_matches('.').to_string();
    if clean.is_empty() { "Torrent".into() } else { clean.chars().take(120).collect() }
}

/// The magnet link "Copy magnet link" copies (fix 25: it copied the source, a file path or web link for a torrent
/// added from a .torrent). A magnet link stays as added; else one is made from the info hash, the name and the
/// torrent's own trackers. With no hash yet the source is all there is.
fn magnet_link(src: &str, hash: Option<&str>, name: &str, trackers: &[String]) -> String {
    let Some(hash) = hash.filter(|_| !src.trim().to_ascii_lowercase().starts_with("magnet:")) else { return src.to_string() };
    let enc = |v: &str| url::form_urlencoded::byte_serialize(v.as_bytes()).collect::<String>();
    let mut link = format!("magnet:?xt=urn:btih:{hash}");
    if !name.is_empty() {
        link.push_str(&format!("&dn={}", enc(name)));
    }
    for t in trackers {
        link.push_str(&format!("&tr={}", enc(t)));
    }
    link
}

fn magnet_hash(src: &str) -> Option<String> {
    let rest = src.strip_prefix("magnet:")?;
    let i = rest.to_ascii_lowercase().find("xt=urn:btih:")?;
    let hash: String = rest[i + 12..].chars().take_while(|c| c.is_ascii_hexdigit()).collect();
    (hash.len() == 40).then(|| hash.to_ascii_lowercase())
}

#[cfg(test)]
mod tests {
    #[test]
    fn s42_uploads_add_up_over_sessions() {
        use super::upload_total;
        assert_eq!(upload_total(5_000, 300, None), 5_300, "started again: its new count is added to what it had");
        assert_eq!(upload_total(5_300, 900, Some(300)), 5_900, "600 more this second");
        assert_eq!(upload_total(5_900, 900, Some(900)), 5_900, "nothing new");
        assert_eq!(upload_total(5_900, 100, Some(900)), 6_000, "the count began again (a new session) between two seconds");
        assert_eq!(upload_total(0, 0, None), 0);
    }
    #[test]
    fn s34_a_stopped_torrent_shows_what_is_on_the_disk() {
        use super::resting_numbers;
        assert_eq!(resting_numbers("paused", 600, 1000, (0, None)), Some((600, 1000)), "after a crash: 0 bytes, no size");
        assert_eq!(resting_numbers("paused", 600, 1000, (600, Some(1000))), None, "nothing changed");
        assert_eq!(resting_numbers("initializing", 200, 1000, (0, None)), None, "files still being checked");
        assert_eq!(resting_numbers("error", 600, 1000, (0, None)), None);
        assert_eq!(resting_numbers("paused", 0, 0, (0, None)), None, "no file list yet (a magnet without its details)");
    }
    #[test]
    fn s33_adding_a_torrent_again_takes_the_new_pick() {
        use super::repicked;
        let one_of_three = [(0, true), (1, false), (2, false)];
        assert_eq!(repicked(Some(&[0, 1, 2]), &one_of_three), Some(vec![0, 1, 2]), "all three picked this time");
        assert_eq!(repicked(None, &one_of_three), None, "no pick (browser, aria2): the old pick stays");
        assert_eq!(repicked(Some(&[1, 2]), &one_of_three), Some(vec![1, 2]), "another pick");
        assert_eq!(repicked(Some(&[0]), &one_of_three), None, "the same pick: nothing to change");
        assert_eq!(repicked(Some(&[0, 1]), &[(0, true), (1, true)]), None, "already every file");
        assert_eq!(repicked(Some(&[2, 0, 2]), &[(0, true), (1, true), (2, false)]), Some(vec![0, 2]), "order and repeats don't matter");
        assert_eq!(repicked(Some(&[5]), &one_of_three), None, "a file the torrent doesn't have is left out");
    }
    #[test]
    fn fix_4_09_old_unshared_rows_are_known_and_the_wait_is_30_seconds() {
        use crate::engine::Status;
        assert_eq!(super::FILE_LIST_WAIT_SECS, 30);
        assert!(super::NO_FILES_FOUND.contains("30 seconds"));
        let mut t = super::torrent_task("magnet:?xt=urn:btih:60DDCB34E80238043651459E5E31D8C56ACCC495".into(), "x".into(), "x".into(), None, Status::Paused, None);
        assert!(!super::is_old_unshared_row(&t));
        t.error = Some("No one sharing".into());
        assert!(super::is_old_unshared_row(&t));
        t.status = Status::Failed;
        assert!(!super::is_old_unshared_row(&t));
    }

    #[test]
    fn torrent_folder_names() {
        use super::torrent_folder;
        assert_eq!(torrent_folder(Some("Movie (2019) [720p]"), ""), "Movie (2019) [720p]");
        assert_eq!(torrent_folder(Some("film.mp4"), ""), "film");
        assert_eq!(torrent_folder(None, "magnet:?xt=urn:btih:60DDCB34E80238043651459E5E31D8C56ACCC495&dn=Some+Show%3A+One"), "Some Show_ One");
        assert_eq!(torrent_folder(None, "magnet:?xt=urn:btih:60DDCB34E80238043651459E5E31D8C56ACCC495"), "60ddcb34e80238043651459e5e31d8c56accc495");
        assert_eq!(torrent_folder(Some("v1.2"), ""), "v1.2");
    }

    use super::magnet_hash;

    /// Fix 25: Copy magnet link copies a magnet link, also for a torrent added from a .torrent file or web link.
    #[test]
    fn fix_25_copy_magnet_link_gives_a_magnet_link() {
        use super::magnet_link;
        let h = "c12fe1c06bba254a9dc9f519b335aa7c1367a88a";
        let tr = vec!["udp://tracker.example.org:1337/announce".to_string()];
        assert_eq!(
            magnet_link(r"C:\Users\me\Downloads\Some Show.torrent", Some(h), "Some Show & More", &tr),
            format!("magnet:?xt=urn:btih:{h}&dn=Some+Show+%26+More&tr=udp%3A%2F%2Ftracker.example.org%3A1337%2Fannounce")
        );
        assert_eq!(magnet_link("https://example.com/files/x.torrent", Some(h), "x", &[]), format!("magnet:?xt=urn:btih:{h}&dn=x"));
        // A magnet link stays as it was added (its own trackers and name).
        let m = format!("magnet:?xt=urn:btih:{h}&dn=a&tr=udp%3A%2F%2Fx");
        assert_eq!(magnet_link(&m, Some(h), "other", &tr), m);
        // No hash yet (not read): nothing better than the source.
        assert_eq!(magnet_link("https://example.com/x.torrent", None, "x", &[]), "https://example.com/x.torrent");
    }

    /// Fix 24: a file ticked in a seeding torrent's Content makes it download again; it isn't "Seeding" meanwhile.
    #[test]
    fn fix_24_a_seeding_torrent_with_new_files_to_get_is_downloading() {
        use super::{live_status, Status};
        assert_eq!(live_status(Status::Downloading, true), Status::Seeding);
        assert_eq!(live_status(Status::Downloading, false), Status::Downloading);
        assert_eq!(live_status(Status::Seeding, true), Status::Seeding);
        assert_eq!(live_status(Status::Seeding, false), Status::Downloading);
    }

    /// Fix 24: a file ticked in a finished (stopped) torrent's Content gets downloaded; an untick or a file that's
    /// already there changes nothing.
    #[test]
    fn fix_24_a_finished_torrent_with_a_new_file_ticked_downloads_it() {
        use super::{downloads_after_selection, Status};
        assert!(downloads_after_selection(Status::Completed, false));
        assert!(!downloads_after_selection(Status::Completed, true));
        for s in [Status::Downloading, Status::Seeding, Status::Paused, Status::Queued, Status::Failed] {
            assert!(!downloads_after_selection(s, false), "{s:?}");
        }
    }

    #[test]
    fn reads_the_hash_of_a_magnet_link() {
        let h = "c12fe1c06bba254a9dc9f519b335aa7c1367a88a";
        assert_eq!(magnet_hash(&format!("magnet:?xt=urn:btih:{}&dn=x", h.to_uppercase())), Some(h.to_string()));
        assert_eq!(magnet_hash("magnet:?xt=urn:btih:CSX6DQDLXISUVHOJ6UM3GNNKPQJWPKEK"), None); // base32
        assert_eq!(magnet_hash("https://example.com/file.torrent"), None);
    }
}
