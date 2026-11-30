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
                    let _ = if running { self.torrents.start(h).await } else { self.torrents.pause(h).await };
                }
                _ => {
                    // Not in the session (e.g. its state was lost): add it again from the saved link/file.
                    let _ = self.torrents.add(&t.url, None, t.path.parent().map(PathBuf::from).unwrap_or_else(|| t.path.clone()), !running, true).await;
                }
            }
        }
        let mut interval = tokio::time::interval(Duration::from_secs(1));
        loop {
            interval.tick().await;
            // WinDM's list is the truth: a torrent the session brought back running after a restart (it was still
            // checking its files when it was told to pause) is paused again once it's live (FEEDBACK #39).
            for t in self.tasks().into_iter().filter(|t| t.kind == Kind::Torrent && matches!(t.status, Status::Paused | Status::Queued | Status::Completed | Status::Failed)) {
                if let Some(h) = t.info_hash.as_deref().filter(|h| self.torrents.live(h).is_some_and(|l| l.state == "live")) {
                    let _ = self.torrents.pause(h).await;
                }
            }
            let torrents: Vec<Task> = self.tasks().into_iter().filter(|t| t.kind == Kind::Torrent && matches!(t.status, Status::Downloading | Status::Seeding)).collect();
            for t in torrents {
                let Some(hash) = &t.info_hash else { continue };
                let Some(live) = self.torrents.live(hash) else { continue };
                let mut finished_now = None;
                let mut failed_now = None;
                // Asked once per torrent: one with no video / audio isn't asked again every second.
                let playable = t.playable
                    || (!live.finished && !self.no_media.locked().contains(&t.id) && {
                        let media = self.torrents.media_file(hash).is_some();
                        if !media && self.torrents.files(hash).is_ok_and(|f| !f.is_empty()) {
                            self.no_media.locked().insert(t.id.clone());
                        }
                        media
                    });
                let getting_ready = self.play_waiting.locked().contains(&t.id);
                self.update(&t.id, |task| {
                    task.playable = playable;
                    task.downloaded = live.done;
                    task.total = Some(live.total);
                    task.uploaded = live.uploaded;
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
                            failed_now = Some(task.clone());
                        }
                        "initializing" => task.stage = Some("Checking files".into()),
                        "live" => {
                            // After Resume the torrent looks for peers again before it moves; say so (owner, v1.8
                            // test #69).
                            let searching = !live.finished && task.status == Status::Downloading && live.peers + live.seeds == 0;
                            task.stage = if searching {
                                Some(FINDING_PEERS.to_string())
                            } else {
                                getting_ready.then(|| super::play::GETTING_READY.to_string())
                            };
                            if live.finished && task.status == Status::Downloading {
                                task.status = Status::Seeding;
                                task.completed_at = Some(now_ms());
                                task.speed = 0.0;
                                finished_now = Some(task.clone());
                            }
                        }
                        _ => {}
                    }
                });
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
        let hash = self.torrents.add(&src, only_files, dir.clone(), status != Status::Downloading, known).await?;
        if let Some(existing) = self.tasks().into_iter().find(|t| t.info_hash.as_deref() == Some(&hash)) {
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
        let task = Task {
            id: uuid::Uuid::new_v4().to_string(),
            kind: Kind::Torrent,
            quality: None,
            thumbnail: None,
            source: Some("Torrent".into()),
            stage: None,
            items: None,
            info_hash: Some(hash),
            uploaded: 0,
            up_speed: 0.0,
            peers: None,
            seeds: None,
            peers_seen: None,
            url,
            path: dir.join(&file_name),
            file_name,
            category: "torrent".into(),
            status,
            downloaded: 0,
            total: None,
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
            playable: false,
            number: None,
            song: None,
            video_name: None,
            replaces: None,
        };
        self.tasks.locked().push(task.clone());
        self.save();
        if start {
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

fn magnet_hash(src: &str) -> Option<String> {
    let rest = src.strip_prefix("magnet:")?;
    let i = rest.to_ascii_lowercase().find("xt=urn:btih:")?;
    let hash: String = rest[i + 12..].chars().take_while(|c| c.is_ascii_hexdigit()).collect();
    (hash.len() == 40).then(|| hash.to_ascii_lowercase())
}

#[cfg(test)]
mod tests {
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

    #[test]
    fn reads_the_hash_of_a_magnet_link() {
        let h = "c12fe1c06bba254a9dc9f519b335aa7c1367a88a";
        assert_eq!(magnet_hash(&format!("magnet:?xt=urn:btih:{}&dn=x", h.to_uppercase())), Some(h.to_string()));
        assert_eq!(magnet_hash("magnet:?xt=urn:btih:CSX6DQDLXISUVHOJ6UM3GNNKPQJWPKEK"), None); // base32
        assert_eq!(magnet_hash("https://example.com/file.torrent"), None);
    }
}
