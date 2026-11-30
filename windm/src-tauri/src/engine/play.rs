//! "Play while downloading" (Round E, owner's answers 2026-11-30): Play switches a file download to start-first
//! order (or makes the torrent fetch its video in order) and opens the half-downloaded file in the default player
//! once its start (and end) are on disk. The player gets the file itself, like qBittorrent's sequential download;
//! a player that reads past what's there may stop (owner's choice over a local link).
//! Video-site downloads can't: yt-dlp joins picture and sound only at the end, so Play isn't offered for them.

use crate::lock::Lock;
use super::*;
use windm_core::download::{PLAY_HEAD, PLAY_TAIL};

/// Shown in the list while Play waits for the start of the file.
pub const GETTING_READY: &str = "Getting the start ready to play";

/// Video or audio, by the file name.
pub fn playable_name(name: &str) -> bool {
    matches!(category_of(name), "video" | "music")
}

/// The waiting text, unless the row already says something more useful (waiting for the network…).
fn show_getting_ready(t: &mut Task) {
    if t.stage.as_deref().is_none_or(|s| s == "Connecting") {
        t.stage = Some(GETTING_READY.into());
    }
}

fn clear_getting_ready(t: &mut Task) {
    if t.stage.as_deref() == Some(GETTING_READY) {
        t.stage = None;
    }
}

impl Engine {
    /// The start-first switch of a file download (shared with its running download, see `runners::run`).
    pub(super) fn order_flag(&self, id: &str) -> Arc<AtomicBool> {
        self.in_order.locked().entry(id.to_string()).or_insert_with(|| Arc::new(AtomicBool::new(false))).clone()
    }

    /// Play pressed (row menu, info panel, download window).
    pub fn play(self: &Arc<Self>, id: &str) -> Result<(), String> {
        let t = self.task(id).ok_or("Download not found")?;
        match t.kind {
            Kind::File => self.play_file(t),
            Kind::Torrent => self.play_torrent(t),
            _ => Err("Video-site downloads can be played once they finish: picture and sound become one file at the end.".into()),
        }
    }

    fn play_file(self: &Arc<Self>, t: Task) -> Result<(), String> {
        if !playable_name(&t.file_name) {
            return Err("Only video and audio files can be played while they download.".into());
        }
        if t.status == Status::Completed {
            open_path(&t.path, false);
            return Ok(());
        }
        self.order_flag(&t.id).store(true, Ordering::Relaxed);
        if matches!(t.status, Status::Paused | Status::Failed) {
            self.resume(&t.id);
        }
        if !self.play_waiting.locked().insert(t.id.clone()) {
            return Ok(()); // already waiting for this one
        }
        self.update(&t.id, show_getting_ready);
        let engine = self.clone();
        tauri::async_runtime::spawn(async move {
            let id = t.id.clone();
            loop {
                tokio::time::sleep(Duration::from_secs(1)).await;
                let Some(now) = engine.task(&id) else { break };
                match now.status {
                    Status::Completed => {
                        open_path(&now.path, false);
                        break;
                    }
                    Status::Paused | Status::Failed => break,
                    Status::Queued | Status::Seeding => continue,
                    Status::Downloading => {
                        // Starting ("Connecting") and the first bytes replace the status text; put it back.
                        engine.update(&id, |t| {
                            if t.stage.is_none() {
                                t.stage = Some(GETTING_READY.into());
                            }
                        });
                        let ready = DownloadState::load(&now.path).ok().flatten().is_some_and(|s| windm_core::ready_to_play(&s));
                        if ready {
                            tracing::info!("play: file's start and end are there, opening the player");
                            open_path(&windm_core::state::part_path_for(&now.path), false);
                            break;
                        }
                    }
                }
            }
            engine.play_waiting.locked().remove(&id);
            engine.update(&id, clear_getting_ready);
        });
        Ok(())
    }

    fn play_torrent(self: &Arc<Self>, t: Task) -> Result<(), String> {
        let hash = t.info_hash.clone().ok_or("Not a torrent")?;
        let (file, path, len, done) = self.torrents.media_file(&hash).ok_or("This torrent has no video or audio file to play.")?;
        if done >= len || matches!(t.status, Status::Completed | Status::Seeding) {
            open_path(&path, false);
            return Ok(());
        }
        if matches!(t.status, Status::Paused | Status::Failed) {
            self.resume(&t.id);
        }
        // One torrent plays early at a time: each one holds one of librqbit's 8 disk workers while it runs.
        if self.torrent_play.locked().as_ref().is_some_and(|(i, k)| *i == t.id && !k.is_cancelled()) {
            return Ok(()); // already reading this one
        }
        let token = CancellationToken::new();
        if let Some((old, old_token)) = self.torrent_play.locked().replace((t.id.clone(), token.clone())) {
            old_token.cancel();
            if old != t.id {
                self.play_waiting.locked().remove(&old);
                self.update(&old, clear_getting_ready);
            }
        }
        self.play_waiting.locked().insert(t.id.clone());
        self.update(&t.id, show_getting_ready);
        let engine = self.clone();
        tauri::async_runtime::spawn(async move {
            let id = t.id.clone();
            let r = engine.clone().read_in_order(&id, &hash, file, len, &path, &token).await;
            if let Err(e) = r {
                // Said in the Error log, so a Play that does nothing has a reason.
                engine.report_error(&t, &format!("Couldn't play it while it downloads: {e}"));
            }
            // A later Play cancels this token and takes the slot; otherwise the slot is still this one.
            if !token.is_cancelled() {
                *engine.torrent_play.locked() = None;
            }
            engine.play_waiting.locked().remove(&id);
            engine.update(&id, clear_getting_ready);
        });
        Ok(())
    }

    /// Reads the torrent's file through librqbit's stream, which fetches the pieces just ahead of where it reads:
    /// the end first (an MP4's index), then from the start on. Opens the player once the start is there; keeps
    /// reading (so the rest also comes in order) until the file is done, the torrent stops or another Play takes over.
    async fn read_in_order(self: Arc<Self>, id: &str, hash: &str, file: usize, len: u64, path: &Path, token: &CancellationToken) -> Result<(), String> {
        use tokio::io::{AsyncReadExt, AsyncSeekExt};
        let started = Instant::now();
        let mut stream = self.torrents.stream(hash, file).await?;
        tracing::info!("play: torrent stream ready after {:?}", started.elapsed());
        let mut buf = vec![0u8; 256 * 1024];
        let head = PLAY_HEAD.min(len);
        let tail = len.saturating_sub(PLAY_TAIL).max(head);
        let mut opened = false;
        let mut tail_done = tail >= len; // a small file has no separate end part
        let mut pos = if tail_done { 0 } else { tail };
        stream.seek(std::io::SeekFrom::Start(pos)).await.map_err(|e| e.to_string())?;
        loop {
            if tail_done && pos >= len {
                break; // the whole file has been read in order
            }
            let read = tokio::select! {
                _ = token.cancelled() => return Ok(()),
                r = stream.read(&mut buf) => Some(r.map_err(|e| e.to_string())?),
                _ = tokio::time::sleep(Duration::from_secs(2)) => None,
            };
            match read {
                Some(0) if !tail_done => {
                    tail_done = true;
                    tracing::info!("play: torrent file's end read after {:?}", started.elapsed());
                    pos = 0;
                    stream.seek(std::io::SeekFrom::Start(0)).await.map_err(|e| e.to_string())?;
                }
                Some(0) => break,
                Some(n) => pos += n as u64,
                // Nothing for 2 s: stop when the torrent was stopped or removed.
                None => {
                    let running = self.task(id).is_some_and(|t| matches!(t.status, Status::Downloading | Status::Queued));
                    if !running {
                        return Ok(());
                    }
                }
            }
            if !opened && tail_done && pos >= head {
                opened = true;
                tracing::info!("play: torrent file's start read after {:?}, opening the player", started.elapsed());
                open_path(path, false);
                self.play_waiting.locked().remove(id);
                self.update(id, clear_getting_ready);
            }
        }
        if !opened {
            open_path(path, false);
        }
        Ok(())
    }
}
