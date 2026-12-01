use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use futures_util::StreamExt;
use reqwest::Client;
use tokio::fs::File;
use tokio::io::{AsyncSeekExt, AsyncWriteExt};
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;

use crate::error::{WindmError, Result};
use crate::probe::probe;
use crate::state::{DownloadState, Segment};

#[derive(Debug, Clone)]
pub struct DownloadOptions {
    /// Max number of concurrent connections for one file.
    pub max_connections: usize,
    /// Don't split a segment smaller than this; avoids opening ten
    /// connections for a 50KB file.
    pub min_segment_size: u64,
    /// Retries per segment before giving up on the whole download.
    pub retries_per_segment: u32,
    /// If no bytes arrive on a segment's connection for this long, treat it
    /// as dead and retry rather than hanging forever. A clean TCP reset
    /// surfaces as an error immediately; a connection that goes silent
    /// without closing (a dead NAT mapping, a stalled proxy) does not, and
    /// needs this to ever be noticed.
    pub idle_timeout: Duration,
    /// Optional shared speed limit (see `RateLimiter`).
    pub rate_limiter: Option<Arc<crate::limit::RateLimiter>>,
    /// Optional limit for this download only, on top of the shared one.
    pub task_limiter: Option<Arc<crate::limit::RateLimiter>>,
    /// When a connection finishes its piece, split the largest piece still
    /// downloading and take its second half (dynamic re-splitting, like
    /// other download managers do), so every connection stays busy to the end.
    pub dynamic_split: bool,
    /// How long a piece keeps retrying after its connection drops (VPN off,
    /// Wi-Fi gone) before the download pauses. Other errors (a 403, a disk
    /// error) still give up after `retries_per_segment` tries (FEEDBACK #11).
    pub retry_for: Duration,
    /// Told when a connection dropped and the next try is in the given time (FEEDBACK #45: "Waiting for the
    /// network… trying again in N s" instead of "Connecting…").
    pub on_wait: Option<OnWait>,
    /// Start-first order ("Play while downloading", Round E): while set, connections fetch the file's last
    /// `PLAY_TAIL` bytes first (players read an MP4's index there), then take `IN_ORDER_CHUNK`-sized pieces from the
    /// front, so the start of the file fills up first. Can be switched on while the download runs.
    pub in_order: Option<Arc<std::sync::atomic::AtomicBool>>,
    /// Connections per server (Round J): every download from one site shares these, and a site that refuses more
    /// gets a lower limit it keeps for a while. None = only `max_connections` counts.
    pub servers: Option<Arc<crate::servers::ServerLimits>>,
    /// Told when this download has no connection and waits for one of its site's to free up.
    pub on_server_busy: Option<OnBusy>,
}

/// Size of one piece in start-first order: small, so the front fills up at the whole download's speed.
pub const IN_ORDER_CHUNK: u64 = 1024 * 1024;
/// How much of the start must be there before a player is opened.
pub const PLAY_HEAD: u64 = 4 * 1024 * 1024;
/// How much of the end is fetched first in start-first order (an MP4's index can sit at the end).
pub const PLAY_TAIL: u64 = 4 * 1024 * 1024;

/// The file's start (`PLAY_HEAD`) and end (`PLAY_TAIL`) are on disk, so a player can start. A size-unknown
/// download is never ready early (nothing says where its end is); one without byte ranges comes in order on one
/// connection and can't fetch its end first, so its start is enough.
pub fn ready_to_play(state: &DownloadState) -> bool {
    let Some(total) = state.total_size else { return false };
    if state.is_complete() {
        return true;
    }
    let mut done: Vec<(u64, u64)> =
        state.segments.iter().filter(|g| g.downloaded > 0).map(|g| (g.start, g.start + g.downloaded.min(g.len()))).collect();
    done.sort_unstable();
    let covered = |from: u64, to: u64| {
        let mut at = from;
        for &(a, b) in &done {
            if a > at {
                break;
            }
            at = at.max(b);
        }
        at >= to
    };
    let head = PLAY_HEAD.min(total);
    let tail = total.saturating_sub(PLAY_TAIL).max(head);
    covered(0, head) && (!state.supports_range || covered(tail, total))
}

/// See `DownloadOptions::on_wait`.
#[derive(Clone)]
pub struct OnWait(pub Arc<dyn Fn(Duration) + Send + Sync>);

/// See `DownloadOptions::on_server_busy`.
#[derive(Clone)]
pub struct OnBusy(pub Arc<dyn Fn() + Send + Sync>);

impl std::fmt::Debug for OnBusy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("OnBusy")
    }
}

impl std::fmt::Debug for OnWait {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("OnWait")
    }
}

impl Default for DownloadOptions {
    fn default() -> Self {
        Self {
            max_connections: 8,
            min_segment_size: 2 * 1024 * 1024, // 2MB
            retries_per_segment: 5,
            idle_timeout: Duration::from_secs(30),
            rate_limiter: None,
            task_limiter: None,
            dynamic_split: true,
            retry_for: Duration::from_secs(5 * 60),
            on_wait: None,
            in_order: None,
            servers: None,
            on_server_busy: None,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum DownloadOutcome {
    Completed,
    /// Cancelled gracefully (e.g. Ctrl+C). State was checkpointed; calling
    /// `download` again with the same url/output_path will resume.
    Paused,
}

/// Live progress: (bytes downloaded so far, total size if known).
pub type ProgressTx = tokio::sync::watch::Sender<(u64, Option<u64>)>;

pub async fn download(
    client: &Client,
    url: &str,
    output_path: &Path,
    opts: &DownloadOptions,
    cancel: CancellationToken,
    progress_tx: Option<ProgressTx>,
) -> Result<DownloadOutcome> {
    // Pause must not wait for a slow server to answer (v1.8 test #57).
    let info = tokio::select! {
        _ = cancel.cancelled() => return Ok(DownloadOutcome::Paused),
        info = probe(client, url) => info?,
    };

    let part = crate::state::part_path_for(output_path);
    let mut existing = DownloadState::load(output_path)?;

    // Owner (FEEDBACK #46): a server that marks the file as a new version (Drive after some hours, a new link) but
    // still has the same size keeps the downloaded bytes. A different size means another file: the caller
    // starts over (ContentChanged).
    if let Some(s) = existing.as_mut() {
        // A download under way that now gets a web page (Drive's "download limit" or virus-scan page, a sign-in
        // page) is not "another file": keep its bytes instead of starting over (FEEDBACK #172). Only when the answer
        // doesn't look like the same file, since some servers label real files text/html.
        let page_now = info.is_html && (info.total_size != s.total_size || !info.supports_range);
        if page_now && !crate::probe::saves_a_page(output_path) {
            return Err(WindmError::WebPage);
        }
        let same_version = s.etag == info.etag && s.last_modified == info.last_modified;
        let same_size = s.total_size.is_some() && s.total_size == info.total_size && s.supports_range && info.supports_range;
        if s.output_path == output_path && (same_version || same_size) {
            if s.url != url || !same_version {
                s.url = url.to_string();
                s.etag = info.etag.clone();
                s.last_modified = info.last_modified.clone();
                s.save()?;
            }
        } else {
            return Err(WindmError::ContentChanged);
        }
    }
    let reuse = existing.is_some();

    crate::state::make_work_dir(output_path)?;
    if info.total_size == Some(0) {
        // Nothing to transfer; an empty Segment (end < start) doesn't fit
        // the inclusive-range model below, so short-circuit here.
        std::fs::File::create(output_path)?;
        let _ = std::fs::remove_file(&part);
        DownloadState::clear(output_path)?;
        if let Some(tx) = &progress_tx {
            let _ = tx.send((0, Some(0)));
        }
        return Ok(DownloadOutcome::Completed);
    }

    let unknown_size = info.total_size.is_none();

    let state = if let (true, Some(mut existing)) = (reuse, existing) {
        // A size-unknown download can't be continued: without a size the server gave no byte ranges, and a resent
        // whole file can't be stitched onto the half file. Start it over (launch review H1).
        if existing.total_size.is_none() {
            for s in &mut existing.segments {
                s.downloaded = 0;
                s.finished = false;
            }
            std::fs::File::create(&part)?;
            existing.save()?;
        }
        // Resuming: give the reserved-but-unwritten parts back to the disk (downloads from before v1.6.1 reserved
        // their full size; FEEDBACK #14).
        if existing.total_size.is_some() {
            if let Ok(f) = std::fs::OpenOptions::new().write(true).open(&part) {
                let holes: Vec<(u64, u64)> = existing.segments.iter().map(|s| (s.start + s.downloaded, s.end.saturating_add(1))).collect();
                crate::sparse::make_sparse(&f, &holes);
            }
        }
        existing
    } else {
        let segments = if unknown_size || !info.supports_range {
            vec![Segment {
                index: 0,
                start: 0,
                end: info.total_size.map(|s| s.saturating_sub(1)).unwrap_or(u64::MAX),
                downloaded: 0,
                finished: false,
            }]
        } else {
            plan_segments(info.total_size.unwrap(), opts)
        };

        // A half file without a resume state is left over: never write into it. It may be a second name (hard link)
        // of a finished file a player held (`state::finish_part`), and truncating it would empty that file.
        if part.exists() {
            std::fs::remove_file(&part)?;
        }
        if let Some(total) = info.total_size {
            let file = std::fs::File::create(&part)?;
            crate::sparse::make_sparse(&file, &[]); // only downloaded parts use disk space (FEEDBACK #14)
            file.set_len(total)?;
        } else if !part.exists() {
            std::fs::File::create(&part)?;
        }

        let state = DownloadState {
            url: url.to_string(),
            output_path: output_path.to_path_buf(),
            total_size: info.total_size,
            supports_range: info.supports_range && !unknown_size,
            etag: info.etag,
            last_modified: info.last_modified,
            segments,
        };
        state.save()?;
        state
    };

    if state.is_complete() {
        crate::state::finish_part(output_path)?;
        return Ok(DownloadOutcome::Completed);
    }

    run_segments(client, &state, opts, cancel, progress_tx).await
}

fn plan_segments(total_size: u64, opts: &DownloadOptions) -> Vec<Segment> {
    let max_by_size = (total_size / opts.min_segment_size.max(1)).max(1) as usize;
    let num_segments = opts.max_connections.max(1).min(max_by_size).max(1);

    let base = total_size / num_segments as u64;
    let remainder = total_size % num_segments as u64;

    let mut segments = Vec::with_capacity(num_segments);
    let mut start = 0u64;
    for i in 0..num_segments {
        let extra = if (i as u64) < remainder { 1 } else { 0 };
        let len = base + extra;
        let end = start + len - 1;
        segments.push(Segment {
            index: i,
            start,
            end,
            downloaded: 0,
            finished: false,
        });
        start = end + 1;
    }
    segments
}

/// A piece of the file being downloaded. `end` can move down while a
/// connection is working on it (when another connection takes over its
/// second half); the worker re-reads it before every write.
struct LiveSegment {
    start: u64,
    end: AtomicU64, // inclusive; u64::MAX = until EOF (unknown size)
    counter: Arc<AtomicU64>,
    claimed: std::sync::atomic::AtomicBool,
    /// Size unknown (`end == u64::MAX`): the server ended the stream cleanly (launch review H1).
    finished: std::sync::atomic::AtomicBool,
}

impl LiveSegment {
    fn pos(&self) -> u64 {
        self.start + self.counter.load(Ordering::Relaxed)
    }
    fn remaining(&self) -> u64 {
        let end = self.end.load(Ordering::Relaxed);
        if end == u64::MAX {
            return if self.finished.load(Ordering::Relaxed) { 0 } else { u64::MAX };
        }
        (end + 1).saturating_sub(self.pos())
    }
}

type LiveSegments = Arc<std::sync::Mutex<Vec<Arc<LiveSegment>>>>;

/// The next piece for a free connection: an unclaimed one, or (when
/// dynamic splitting is on) the second half of the piece with the most
/// bytes left, if that's worth a new connection.
fn next_segment(segs: &LiveSegments, min_split: u64, split: bool, in_order: Option<u64>) -> Option<Arc<LiveSegment>> {
    let mut list = segs.lock().unwrap();
    if let Some(total) = in_order {
        if let Some(seg) = next_in_order(&mut list, total) {
            return Some(seg);
        }
    }
    if let Some(seg) = list.iter().find(|s| !s.claimed.load(Ordering::Relaxed) && s.remaining() > 0) {
        seg.claimed.store(true, Ordering::Relaxed);
        return Some(seg.clone());
    }
    if !split {
        return None;
    }
    let victim = list
        .iter()
        .filter(|s| s.end.load(Ordering::Relaxed) != u64::MAX)
        .max_by_key(|s| s.remaining())?
        .clone();
    let remaining = victim.remaining();
    if remaining < min_split.max(2) * 2 {
        return None;
    }
    Some(cut(&mut list, &victim, victim.pos() + remaining / 2, true))
}

/// A piece nobody works on is left (one given back after "too many requests").
fn has_unclaimed(segs: &LiveSegments) -> bool {
    segs.lock().unwrap().iter().any(|s| !s.claimed.load(Ordering::Relaxed) && s.remaining() > 0)
}

/// `next_segment` would find something: a piece nobody works on, or (splitting on) one big enough to share.
fn has_work(segs: &LiveSegments, min_split: u64, split: bool) -> bool {
    has_unclaimed(segs)
        || (split
            && segs
                .lock()
                .unwrap()
                .iter()
                .filter(|s| s.end.load(Ordering::Relaxed) != u64::MAX)
                .any(|s| s.remaining() >= min_split.max(2) * 2))
}

/// Splits `seg` at `at` (`seg.pos() < at <= seg.end`): `seg` keeps the bytes before `at`, a new piece (claimed or
/// not) gets the rest.
fn cut(list: &mut Vec<Arc<LiveSegment>>, seg: &LiveSegment, at: u64, claimed: bool) -> Arc<LiveSegment> {
    let old_end = seg.end.swap(at - 1, Ordering::SeqCst);
    let new = Arc::new(LiveSegment {
        start: at,
        end: AtomicU64::new(old_end),
        counter: Arc::new(AtomicU64::new(0)),
        claimed: std::sync::atomic::AtomicBool::new(claimed),
        finished: std::sync::atomic::AtomicBool::new(false),
    });
    list.push(new.clone());
    new
}

/// Start-first order: the end of the file first, then the lowest unclaimed bytes, at most `IN_ORDER_CHUNK` per
/// claim (the rest goes back as an unclaimed piece). None when nothing is unclaimed.
fn next_in_order(list: &mut Vec<Arc<LiveSegment>>, total: u64) -> Option<Arc<LiveSegment>> {
    let tail = total.saturating_sub(PLAY_TAIL);
    // An unclaimed piece that runs into the end part is split there, so the end can be taken on its own.
    let spanning: Vec<_> = list
        .iter()
        .filter(|s| !s.claimed.load(Ordering::Relaxed) && s.remaining() > 0 && s.pos() < tail && s.end.load(Ordering::Relaxed) >= tail)
        .cloned()
        .collect();
    for s in spanning {
        cut(list, &s, tail, false);
    }
    let seg = list
        .iter()
        .filter(|s| !s.claimed.load(Ordering::Relaxed) && s.remaining() > 0)
        .min_by_key(|s| (s.pos() < tail, s.pos()))?
        .clone();
    seg.claimed.store(true, Ordering::Relaxed);
    trim(list, &seg);
    Some(seg)
}

/// Gives back what's past the next `IN_ORDER_CHUNK` bytes of `seg` as an unclaimed piece (start-first order).
fn trim(list: &mut Vec<Arc<LiveSegment>>, seg: &LiveSegment) {
    if seg.end.load(Ordering::Relaxed) != u64::MAX && seg.remaining() > IN_ORDER_CHUNK * 2 {
        cut(list, seg, seg.pos() + IN_ORDER_CHUNK, false);
    }
}

async fn run_segments(
    client: &Client,
    state: &DownloadState,
    opts: &DownloadOptions,
    cancel: CancellationToken,
    progress_tx: Option<ProgressTx>,
) -> Result<DownloadOutcome> {
    let segs: LiveSegments = Arc::new(std::sync::Mutex::new(
        state
            .segments
            .iter()
            .map(|s| {
                Arc::new(LiveSegment {
                    start: s.start,
                    end: AtomicU64::new(s.end),
                    counter: Arc::new(AtomicU64::new(s.downloaded)),
                    claimed: std::sync::atomic::AtomicBool::new(false),
                    finished: std::sync::atomic::AtomicBool::new(s.finished),
                })
            })
            .collect(),
    ));

    if let Some(tx) = &progress_tx {
        let snap = snapshot(state, &segs);
        let _ = tx.send((snap.total_downloaded(), state.total_size));
    }

    let checkpoint = spawn_checkpoint_task(state.clone(), segs.clone(), cancel.clone(), progress_tx.clone());

    // Without byte ranges there's exactly one connection and nothing to split.
    let split = opts.dynamic_split && state.supports_range && state.total_size.is_some();
    let workers = if state.supports_range { opts.max_connections.max(1) } else { 1 };
    let min_split = (opts.min_segment_size / 2).max(256 * 1024);
    // Start-first order needs byte ranges and a known size.
    let order_total = state.total_size.filter(|_| state.supports_range);

    // Connections working right now. One that gets "429 Too Many Requests" steps aside (gives its piece back and
    // waits) only while another is still working, so the download goes on with as many as the site allows.
    let active = Arc::new(std::sync::atomic::AtomicUsize::new(workers));
    // Connections per server: the site's shared connections, the ones this download holds, and a stop for workers
    // still waiting for one when nothing is left to fetch.
    let server = opts.servers.clone().zip(crate::servers::server_key(&state.url));
    let held = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let no_work = cancel.child_token();

    let mut tasks = JoinSet::new();
    for _ in 0..workers {
        let (server, held, no_work) = (server.clone(), held.clone(), no_work.clone());
        let active = active.clone();
        let segs = segs.clone();
        let client = client.clone();
        let url = state.url.clone();
        let output_path = crate::state::part_path_for(&state.output_path);
        let opts = opts.clone();
        let cancel = cancel.clone();
        tasks.spawn(async move {
            while !cancel.is_cancelled() {
                let permit = match &server {
                    None => None,
                    Some((pool, host)) => match pool.try_acquire(host) {
                        Some(p) => Some(p),
                        None => {
                            // Don't wait for a connection that wouldn't get anything to do (the download would end
                            // only when another download frees one).
                            if !has_work(&segs, min_split, split) {
                                no_work.cancel();
                                break;
                            }
                            if held.load(Ordering::SeqCst) == 0 {
                                if let Some(b) = &opts.on_server_busy {
                                    (b.0)();
                                }
                            }
                            let wait = pool.acquire(host);
                            tokio::pin!(wait);
                            tokio::select! {
                                p = &mut wait => Some(p),
                                _ = no_work.cancelled() => {
                                    // Nothing left to fetch, unless a piece was given back meanwhile (a connection
                                    // that stepped aside after "too many requests" comes back for it).
                                    if !has_unclaimed(&segs) {
                                        break;
                                    }
                                    // Recheck now and then: the piece may be taken back and finished meanwhile.
                                    let got = loop {
                                        tokio::select! {
                                            _ = cancel.cancelled() => break None,
                                            p = &mut wait => break Some(p),
                                            _ = tokio::time::sleep(Duration::from_millis(500)) => {
                                                if !has_work(&segs, min_split, split) {
                                                    break None;
                                                }
                                            }
                                        }
                                    };
                                    match got {
                                        Some(p) => Some(p),
                                        None => break,
                                    }
                                }
                            }
                        }
                    },
                };
                // The site refused a connection a moment ago: give it a second before asking again.
                if let (Some(_), Some((pool, host))) = (&permit, &server) {
                    if let Some(d) = pool.calm(host) {
                        tokio::select! {
                            _ = cancel.cancelled() => break,
                            _ = tokio::time::sleep(d) => {}
                        }
                    }
                }
                let in_order = order_total.filter(|_| opts.in_order.as_ref().is_some_and(|f| f.load(Ordering::Relaxed)));
                let Some(seg) = next_segment(&segs, min_split, split, in_order) else {
                    no_work.cancel();
                    break;
                };
                let _holding = permit.is_some().then(|| Held::new(&held));
                let step_aside = run_segment(SegmentJob {
                    segs: segs.clone(),
                    in_order: opts.in_order.clone().filter(|_| order_total.is_some()),
                    client: client.clone(),
                    url: url.clone(),
                    output_path: output_path.clone(),
                    seg,
                    retries: opts.retries_per_segment,
                    retry_for: opts.retry_for,
                    on_wait: opts.on_wait.clone(),
                    on_busy: opts.on_server_busy.clone(),
                    idle_timeout: opts.idle_timeout,
                    limiter: opts.rate_limiter.clone(),
                    task_limiter: opts.task_limiter.clone(),
                    cancel: cancel.clone(),
                    active: active.clone(),
                    held: server.as_ref().map(|_| held.clone()),
                    server: server.clone().zip(permit.map(std::sync::Mutex::new)).map(|((pool, host), p)| (pool, host, p)),
                })
                .await?;
                if let Some(wait) = step_aside {
                    tokio::select! {
                        _ = cancel.cancelled() => {}
                        _ = tokio::time::sleep(wait) => {}
                    }
                    active.fetch_add(1, Ordering::SeqCst);
                }
            }
            Ok::<(), WindmError>(())
        });
    }

    let mut first_err: Option<WindmError> = None;
    while let Some(res) = tasks.join_next().await {
        match res {
            Ok(Ok(())) => {}
            Ok(Err(e)) => {
                if first_err.is_none() {
                    first_err = Some(e);
                }
                cancel.cancel();
            }
            Err(join_err) => {
                if first_err.is_none() {
                    first_err = Some(WindmError::Io(std::io::Error::other(join_err)));
                }
                cancel.cancel();
            }
        }
    }

    // Final checkpoint so the on-disk state matches reality exactly.
    checkpoint.abort();
    let _ = checkpoint.await; // a save it was in the middle of must finish first (FEEDBACK #6)
    let final_state = snapshot(state, &segs);
    final_state.save()?;

    match first_err {
        // The network stayed down for `retry_for`: pause, Resume continues (FEEDBACK #11).
        Some(WindmError::ConnectionLost) => return Ok(DownloadOutcome::Paused),
        Some(e) => return Err(e),
        None => {}
    }

    if cancel.is_cancelled() {
        return Ok(DownloadOutcome::Paused);
    }

    if final_state.is_complete() {
        crate::state::finish_part(&state.output_path)?;
        Ok(DownloadOutcome::Completed)
    } else {
        // Cancelled by something other than our own token (shouldn't
        // normally happen), but treat it the same as a graceful pause.
        Ok(DownloadOutcome::Paused)
    }
}

fn snapshot(state: &DownloadState, segs: &LiveSegments) -> DownloadState {
    let mut s = state.clone();
    let list = segs.lock().unwrap();
    let mut out: Vec<Segment> = list
        .iter()
        .map(|g| {
            let end = g.end.load(Ordering::Relaxed);
            let len = if end == u64::MAX { u64::MAX } else { end - g.start + 1 };
            Segment { index: 0, start: g.start, end, downloaded: g.counter.load(Ordering::Relaxed).min(len), finished: g.finished.load(Ordering::Relaxed) }
        })
        .collect();
    drop(list);
    // Start-first order makes a piece per MB: finished neighbours are saved as one, so the resume file stays small.
    // (Normal downloads have few pieces and keep them as they are; the download window shows them.)
    if out.len() > 64 {
        out = merge_finished(out);
    }
    for (i, g) in out.iter_mut().enumerate() {
        g.index = i;
    }
    s.segments = out;
    s
}

/// Sorts the pieces by start and joins finished neighbours.
fn merge_finished(mut list: Vec<Segment>) -> Vec<Segment> {
    list.sort_by_key(|g| g.start);
    let mut merged: Vec<Segment> = Vec::with_capacity(list.len());
    for g in list {
        match merged.last_mut() {
            Some(m) if m.end != u64::MAX && g.end != u64::MAX && m.is_done() && g.is_done() && m.end + 1 == g.start => {
                m.end = g.end;
                m.downloaded = m.len();
            }
            _ => merged.push(g),
        }
    }
    merged
}

fn spawn_checkpoint_task(
    state: DownloadState,
    segs: LiveSegments,
    cancel: CancellationToken,
    progress_tx: Option<ProgressTx>,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_millis(500));
        loop {
            interval.tick().await;
            let snap = snapshot(&state, &segs);
            let _ = snap.save();
            if let Some(tx) = &progress_tx {
                let _ = tx.send((snap.total_downloaded(), snap.total_size));
            }
            if cancel.is_cancelled() {
                // one last tick already captured above; stop.
                break;
            }
        }
    })
}

/// Counts the connections a download holds while alive (see `run_segments`).
struct Held(Arc<std::sync::atomic::AtomicUsize>);

impl Held {
    fn new(n: &Arc<std::sync::atomic::AtomicUsize>) -> Self {
        n.fetch_add(1, Ordering::SeqCst);
        Self(n.clone())
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Marks a connection as getting data until dropped (connections per server learn from it).
struct Streaming<'a>(Option<&'a std::sync::Mutex<crate::servers::ServerPermit>>);

impl<'a> Streaming<'a> {
    fn start(job: &'a SegmentJob) -> Self {
        let p = job.server.as_ref().map(|(_, _, p)| p);
        if let Some(p) = p {
            p.lock().unwrap().streaming(true);
        }
        Self(p)
    }
}

impl Drop for Streaming<'_> {
    fn drop(&mut self) {
        if let Some(p) = self.0 {
            p.lock().unwrap().streaming(false);
        }
    }
}

struct SegmentJob {
    segs: LiveSegments,
    in_order: Option<Arc<std::sync::atomic::AtomicBool>>,
    client: Client,
    url: String,
    output_path: PathBuf,
    seg: Arc<LiveSegment>,
    retries: u32,
    retry_for: Duration,
    on_wait: Option<OnWait>,
    on_busy: Option<OnBusy>,
    idle_timeout: Duration,
    limiter: Option<Arc<crate::limit::RateLimiter>>,
    task_limiter: Option<Arc<crate::limit::RateLimiter>>,
    cancel: CancellationToken,
    active: Arc<std::sync::atomic::AtomicUsize>,
    /// How many of the site's connections this download holds (Round J; None without connections per server).
    held: Option<Arc<std::sync::atomic::AtomicUsize>>,
    /// The site's shared connections, its key and the connection this piece holds (Round J).
    server: Option<(Arc<crate::servers::ServerLimits>, String, std::sync::Mutex<crate::servers::ServerPermit>)>,
}

/// How long a connection that got "429 Too Many Requests" stays aside when the site doesn't say (Retry-After).
const STEP_ASIDE: Duration = Duration::from_secs(30);

pub(crate) fn is_connection_error(e: &WindmError) -> bool {
    match e {
        WindmError::Http(e) => !e.is_builder() && !e.is_status(),
        WindmError::Io(e) => matches!(e.kind(), std::io::ErrorKind::TimedOut | std::io::ErrorKind::UnexpectedEof),
        _ => false,
    }
}

/// Downloads one piece. `Some(wait)`: the site said "too many requests", so this connection gave its piece back and
/// should wait that long before taking work again.
async fn run_segment(job: SegmentJob) -> Result<Option<Duration>> {
    let mut attempt = 0u32; // tries used for errors other than a dropped connection
    let mut drops = 0u32;
    let mut limited = 0u32; // "too many requests" answers while this was the only connection
    let mut progress = (job.seg.pos(), Instant::now());
    loop {
        if job.cancel.is_cancelled() || job.seg.remaining() == 0 {
            return Ok(None);
        }
        let result = match download_range_once(&job).await {
            Ok(()) if job.cancel.is_cancelled() || job.seg.remaining() == 0 => return Ok(None),
            // The server ended the stream cleanly before this part was done (a CDN or proxy closing early): try
            // again like a dropped connection instead of ending as "Paused" with no error (launch review M4).
            Ok(()) => Err(WindmError::Io(std::io::Error::new(std::io::ErrorKind::UnexpectedEof, "the server ended the connection early"))),
            Err(e) => Err(e),
        };
        match result {
            Ok(()) => return Ok(None),
            Err(e) => {
                // A dropped connection (VPN off, Wi-Fi gone) keeps retrying until
                // `retry_for` passes with no new bytes; other errors get the usual tries.
                if job.seg.pos() != progress.0 {
                    progress = (job.seg.pos(), Instant::now());
                }
                // The site limits connections (429): while another connection is working, give this piece back to
                // the others and wait; the last one waits here and asks again, until `retry_for` with no new bytes.
                if let WindmError::TooManyRequests(wait) = e {
                    if let Some((pool, host, _)) = &job.server {
                        pool.too_many(host);
                    }
                    // With connections per server, only connections that hold one of the site's count: workers still
                    // waiting for one would otherwise make the only working connection step aside.
                    let connected_others = job.held.as_ref().is_none_or(|h| h.load(Ordering::SeqCst) > 1);
                    let others = connected_others && job.active.try_update(Ordering::SeqCst, Ordering::SeqCst, |n| (n > 1).then(|| n - 1)).is_ok();
                    if others {
                        job.seg.claimed.store(false, Ordering::SeqCst);
                        return Ok(Some(wait.unwrap_or(STEP_ASIDE)));
                    }
                    if progress.1.elapsed() >= job.retry_for {
                        return Err(WindmError::TooManyRequests(None));
                    }
                    limited += 1;
                    let backoff = wait.unwrap_or(Duration::from_secs(2u64.pow(limited.min(5)).min(30)));
                    // The site is busy, not the network (Round J says so when it knows the site).
                    match (job.on_busy.as_ref(), job.on_wait.as_ref()) {
                        (Some(b), _) => (b.0)(),
                        (None, Some(w)) => (w.0)(backoff),
                        _ => {}
                    }
                    tokio::select! {
                        _ = job.cancel.cancelled() => return Ok(None),
                        _ = tokio::time::sleep(backoff) => {}
                    }
                    continue;
                }
                // A web page won't turn into the file by asking again right away.
                if matches!(e, WindmError::WebPage) {
                    return Err(e);
                }
                if is_connection_error(&e) {
                    if progress.1.elapsed() >= job.retry_for {
                        return Err(WindmError::ConnectionLost);
                    }
                    drops += 1;
                } else if attempt >= job.retries {
                    return Err(e);
                } else {
                    attempt += 1;
                }
                let backoff = Duration::from_millis((250 * 2u64.pow((attempt + drops).min(6))).min(4000));
                if let (true, Some(w)) = (is_connection_error(&e), job.on_wait.as_ref()) {
                    (w.0)(backoff);
                }
                tokio::select! {
                    _ = job.cancel.cancelled() => return Ok(None),
                    _ = tokio::time::sleep(backoff) => {}
                }
            }
        }
    }
}

async fn download_range_once(job: &SegmentJob) -> Result<()> {
    let seg = &job.seg;
    let current_start = seg.pos();
    let seg_end = seg.end.load(Ordering::SeqCst);
    if seg_end != u64::MAX && current_start > seg_end {
        return Ok(());
    }

    // Skip the Range header only when we have neither an offset nor an
    // upper bound to ask for (a brand-new download of unknown size).
    let use_range = current_start > 0 || seg_end != u64::MAX;
    let mut req = job.client.get(&job.url);
    if use_range {
        let range_header = if seg_end == u64::MAX {
            format!("bytes={}-", current_start)
        } else {
            format!("bytes={}-{}", current_start, seg_end)
        };
        req = req.header(reqwest::header::RANGE, range_header);
    }

    // File hosts can take seconds to answer a new range request; Pause doesn't wait for it (v1.8 test #57).
    let resp = tokio::select! {
        _ = job.cancel.cancelled() => return Ok(()),
        resp = req.send() => resp?,
    };
    let status = resp.status();
    let ok_partial = status == reqwest::StatusCode::PARTIAL_CONTENT;
    // A plain 200 is only acceptable starting from byte 0: a server that
    // ignores our Range header and resends the whole file would silently
    // corrupt a resume if we accepted it mid-segment.
    let ok_full = status.is_success() && current_start == 0;
    // The site limits how many connections one PC may open (its answer is a small web page, but not "the file is a
    // page": fewer connections get the file, Round I).
    if status == reqwest::StatusCode::TOO_MANY_REQUESTS {
        let wait = resp
            .headers()
            .get(reqwest::header::RETRY_AFTER)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.trim().parse::<u64>().ok())
            .map(|s| Duration::from_secs(s.clamp(1, 120)));
        return Err(WindmError::TooManyRequests(wait));
    }
    if !(ok_partial || ok_full) {
        // A web page where a part of the file was asked for (Drive's limit page): say so, not "server returned 200".
        if crate::probe::is_html_type(resp.headers()) && !crate::probe::saves_a_page(&job.output_path) {
            return Err(WindmError::WebPage);
        }
        return Err(WindmError::BadStatus(status, job.url.clone()));
    }
    // Never write a web page into the file: it overwrote the start of a film with Drive's warning page and the
    // download ended as "the site sent a web page" (FEEDBACK #175).
    // (Only when its first bytes really are a page: some servers label real files text/html.)
    let mut check_page = crate::probe::is_html_type(resp.headers()) && !crate::probe::saves_a_page(&job.output_path);
    let _streaming = Streaming::start(job);

    let mut file = File::options().write(true).open(&job.output_path).await?;
    file.seek(std::io::SeekFrom::Start(current_start)).await?;

    let mut stream = resp.bytes_stream();
    loop {
        tokio::select! {
            _ = job.cancel.cancelled() => {
                file.flush().await?;
                return Ok(());
            }
            timed = tokio::time::timeout(job.idle_timeout, stream.next()) => {
                let next = match timed {
                    Ok(next) => next,
                    Err(_elapsed) => {
                        return Err(WindmError::Io(std::io::Error::new(
                            std::io::ErrorKind::TimedOut,
                            format!("no data received for {:?}", job.idle_timeout),
                        )));
                    }
                };
                match next {
                    None => {
                        // The server ended the stream cleanly: for a size-unknown download that's the end of the
                        // file (launch review H1).
                        if seg_end == u64::MAX {
                            file.sync_data().await?;
                            seg.finished.store(true, Ordering::SeqCst);
                        }
                        break;
                    }
                    Some(Ok(chunk)) => {
                        if std::mem::take(&mut check_page) && crate::probe::looks_like_page(&chunk) {
                            return Err(WindmError::WebPage);
                        }
                        // Under a speed limit, release the chunk in small slices so the
                        // bytes (and the speed shown) flow evenly instead of in bursts.
                        let slice = crate::limit::slice_size(&[job.limiter.as_deref(), job.task_limiter.as_deref()], chunk.len());
                        let mut off = 0;
                        let mut done = false;
                        while off < chunk.len() {
                            let piece = &chunk[off..(off + slice).min(chunk.len())];
                            // Waiting for the limit must not hold up Pause/Cancel.
                            let wait = async {
                                if let Some(l) = &job.limiter {
                                    l.take(piece.len()).await;
                                }
                                if let Some(l) = &job.task_limiter {
                                    l.take(piece.len()).await;
                                }
                            };
                            tokio::select! {
                                _ = job.cancel.cancelled() => {
                                    file.flush().await?;
                                    return Ok(());
                                }
                                _ = wait => {}
                            }
                            // Start-first order switched on while this connection works far ahead: it gives back
                            // what's past its next MB (Play pressed on a running download).
                            if job.in_order.as_ref().is_some_and(|f| f.load(Ordering::Relaxed)) {
                                trim(&mut job.segs.lock().unwrap(), seg);
                            }
                            // Another connection may have taken over the rest of
                            // this piece: write only up to the current end.
                            let end = seg.end.load(Ordering::SeqCst);
                            let pos = seg.pos();
                            let allowed = if end == u64::MAX { piece.len() as u64 } else { (end + 1).saturating_sub(pos) };
                            let n = (piece.len() as u64).min(allowed) as usize;
                            if n > 0 {
                                file.write_all(&piece[..n]).await?;
                                // tokio hands the write to a background thread; flush waits until Windows has the
                                // bytes. Only then may they count: the saved resume point must never be ahead of the
                                // file, or a crash / forced close leaves zero-filled holes in a "complete" file
                                // (launch review H2).
                                file.flush().await?;
                                seg.counter.fetch_add(n as u64, Ordering::Relaxed);
                            }
                            if n < piece.len() {
                                done = true; // our part is done; the rest belongs to the new piece
                                break;
                            }
                            off += piece.len();
                        }
                        if done {
                            break;
                        }
                    }
                    Some(Err(e)) => return Err(e.into()),
                }
            }
        }
    }
    file.flush().await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opts(max_connections: usize, min_segment_size: u64) -> DownloadOptions {
        DownloadOptions {
            max_connections,
            min_segment_size,
            ..Default::default()
        }
    }

    fn assert_contiguous_cover(segments: &[Segment], total_size: u64) {
        assert!(!segments.is_empty());
        assert_eq!(segments[0].start, 0);
        assert_eq!(segments.last().unwrap().end, total_size - 1);
        for pair in segments.windows(2) {
            assert_eq!(pair[0].end + 1, pair[1].start, "segments must be contiguous with no gap or overlap");
        }
        let covered: u64 = segments.iter().map(|s| s.len()).sum();
        assert_eq!(covered, total_size);
    }

    #[test]
    fn evenly_divisible_size_splits_equally() {
        let segs = plan_segments(100, &opts(4, 1));
        assert_eq!(segs.len(), 4);
        for s in &segs {
            assert_eq!(s.len(), 25);
        }
        assert_contiguous_cover(&segs, 100);
    }

    #[test]
    fn remainder_bytes_go_to_the_first_segments() {
        let segs = plan_segments(10, &opts(3, 1));
        assert_eq!(segs.len(), 3);
        // 10 / 3 = 3 remainder 1: first segment gets the extra byte.
        assert_eq!(segs[0].len(), 4);
        assert_eq!(segs[1].len(), 3);
        assert_eq!(segs[2].len(), 3);
        assert_contiguous_cover(&segs, 10);
    }

    #[test]
    fn min_segment_size_caps_connection_count() {
        // 5MB file, 2MB minimum segment: only 2 segments should be planned
        // even though max_connections asks for 4.
        let segs = plan_segments(5 * 1024 * 1024, &opts(4, 2 * 1024 * 1024));
        assert_eq!(segs.len(), 2);
        assert_contiguous_cover(&segs, 5 * 1024 * 1024);
    }

    #[test]
    fn tiny_file_smaller_than_min_segment_uses_one_segment() {
        let segs = plan_segments(1, &opts(8, 2 * 1024 * 1024));
        assert_eq!(segs.len(), 1);
        assert_eq!(segs[0].start, 0);
        assert_eq!(segs[0].end, 0);
        assert_contiguous_cover(&segs, 1);
    }

    #[test]
    fn single_connection_requested_gives_one_segment() {
        let segs = plan_segments(1000, &opts(1, 1));
        assert_eq!(segs.len(), 1);
        assert_contiguous_cover(&segs, 1000);
    }

    fn live(start: u64, end: u64, done: u64, claimed: bool) -> Arc<LiveSegment> {
        Arc::new(LiveSegment {
            start,
            end: AtomicU64::new(end),
            counter: Arc::new(AtomicU64::new(done)),
            claimed: std::sync::atomic::AtomicBool::new(claimed),
            finished: std::sync::atomic::AtomicBool::new(false),
        })
    }

    #[test]
    fn in_order_takes_the_end_first_then_one_mb_from_the_front() {
        const MB: u64 = 1024 * 1024;
        let total = 100 * MB;
        let segs: LiveSegments = Arc::new(std::sync::Mutex::new(vec![live(0, total - 1, 0, false)]));
        let first = next_segment(&segs, MB, true, Some(total)).unwrap();
        assert_eq!(first.start, total - PLAY_TAIL);
        assert_eq!(first.end.load(Ordering::Relaxed), total - PLAY_TAIL + IN_ORDER_CHUNK - 1);
        // the rest of the end part, then the front
        let mut starts = vec![];
        for _ in 0..5 {
            starts.push(next_segment(&segs, MB, true, Some(total)).unwrap().start);
        }
        assert_eq!(starts, vec![total - 3 * MB, total - 2 * MB, 0, MB, 2 * MB]);
        // every byte still belongs to exactly one piece
        let mut cover: Vec<(u64, u64)> = segs.lock().unwrap().iter().map(|s| (s.start, s.end.load(Ordering::Relaxed))).collect();
        cover.sort_unstable();
        assert_eq!(cover[0].0, 0);
        assert_eq!(cover.last().unwrap().1, total - 1);
        for w in cover.windows(2) {
            assert_eq!(w[0].1 + 1, w[1].0);
        }
    }

    #[test]
    fn a_running_piece_gives_back_its_rest_in_order() {
        const MB: u64 = 1024 * 1024;
        let seg = live(50 * MB, 99 * MB, 3 * MB, true);
        let mut list = vec![seg.clone()];
        trim(&mut list, &seg);
        assert_eq!(seg.end.load(Ordering::Relaxed), 54 * MB - 1);
        assert_eq!(list.len(), 2);
        assert_eq!(list[1].start, 54 * MB);
        assert!(!list[1].claimed.load(Ordering::Relaxed));
    }

    #[test]
    fn ready_to_play_needs_the_start_and_the_end() {
        const MB: u64 = 1024 * 1024;
        let total = 100 * MB;
        let seg = |start: u64, end: u64, downloaded: u64| Segment { index: 0, start, end, downloaded, finished: false };
        let state = |segments| DownloadState { url: String::new(), output_path: PathBuf::new(), total_size: Some(total), supports_range: true, etag: None, last_modified: None, segments };
        assert!(!ready_to_play(&state(vec![seg(0, total - 1, 10 * MB)])));
        assert!(ready_to_play(&state(vec![seg(0, 2 * MB - 1, 2 * MB), seg(2 * MB, 96 * MB - 1, 2 * MB), seg(96 * MB, total - 1, 4 * MB)])));
        assert!(!ready_to_play(&state(vec![seg(0, 2 * MB - 1, 2 * MB), seg(2 * MB, 96 * MB - 1, MB), seg(96 * MB, total - 1, 4 * MB)])));
        // no byte ranges: one connection from the start, the start is enough
        let mut one = state(vec![seg(0, total - 1, 5 * MB)]);
        one.supports_range = false;
        assert!(ready_to_play(&one));
    }

    #[test]
    fn merge_joins_only_finished_neighbours() {
        let seg = |start: u64, end: u64, downloaded: u64| Segment { index: 0, start, end, downloaded, finished: false };
        let m = merge_finished(vec![seg(20, 29, 10), seg(0, 9, 10), seg(10, 19, 10), seg(30, 39, 5), seg(40, 49, 10)]);
        assert_eq!(m.len(), 3);
        assert_eq!((m[0].start, m[0].end, m[0].downloaded), (0, 29, 30));
        assert_eq!((m[1].start, m[1].downloaded), (30, 5));
    }

    #[test]
    fn segment_remaining_and_is_done_track_progress() {
        let mut seg = Segment { index: 0, start: 10, end: 19, downloaded: 0, finished: false };
        assert_eq!(seg.len(), 10);
        assert_eq!(seg.remaining(), 10);
        assert!(!seg.is_done());
        seg.downloaded = 10;
        assert_eq!(seg.remaining(), 0);
        assert!(seg.is_done());
    }
}
