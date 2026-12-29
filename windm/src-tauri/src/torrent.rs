//! Torrents with librqbit (https://github.com/ikatson/rqbit), running inside
//! WinDM. The session remembers its torrents itself (JSON persistence +
//! fast resume in %APPDATA%\WinDM\torrents), and WinDM's task list mirrors
//! them by info hash.

use crate::lock::Lock;
use std::collections::HashSet;
use std::num::NonZeroU32;
use std::path::PathBuf;
use std::sync::Arc;

use librqbit::api::{Api, TorrentIdOrHash};
use librqbit::{AddTorrent, AddTorrentOptions, ConnectionOptions, ListenerMode, ListenerOptions, PeerConnectionOptions, Session, SessionOptions, SessionPersistenceConfig};
use serde::Serialize;
use tokio::sync::OnceCell;

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct TorrentFile {
    pub index: usize,
    pub name: String,
    pub length: u64,
    pub included: bool,
    pub progress: u64,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct TorrentInfo {
    pub info_hash: String,
    pub name: String,
    pub total: u64,
    pub files: Vec<TorrentFile>,
}

/// What the task list needs from one torrent each tick.
pub struct Live {
    pub state: String,
    pub finished: bool,
    pub error: Option<String>,
    pub done: u64,
    pub total: u64,
    pub uploaded: u64,
    pub down_bps: f64,
    pub up_bps: f64,
    pub peers: u32,
    pub seeds: u32,
    pub peers_seen: u32,
    pub name: Option<String>,
    pub folder: PathBuf,
}

/// Settings › Torrents › Connection (read once, when the session starts).
#[derive(Clone, Copy)]
pub struct Net {
    pub upnp: bool,
    /// 0 = the system picks a free port each start.
    pub port: u16,
    pub utp: bool,
    pub dht: bool,
    pub lsd: bool,
    pub peer_limit: usize,
}

pub struct Torrents {
    api: OnceCell<Api>,
    /// The limits last given to librqbit. librqbit rebuilds its limiter (with a
    /// full one-second burst) on every set, so they're passed on only when they change.
    last_limits: std::sync::Mutex<Option<(u64, u64)>>,
    /// Why the engine couldn't start, shown instead of "still starting".
    init_error: std::sync::Mutex<Option<String>>,
    /// Set once when the fixed port was taken and another port was used (the engine puts it in Activity).
    pub port_note: std::sync::Mutex<Option<String>>,
}

fn data_dir() -> PathBuf {
    dirs::data_dir().unwrap_or_else(std::env::temp_dir).join("WinDM").join("torrents")
}

fn nz(bps: u64) -> Option<NonZeroU32> {
    NonZeroU32::new(bps.min(u32::MAX as u64) as u32)
}

fn limits(down_bps: u64, up_bps: u64) -> librqbit::limits::LimitsConfig {
    librqbit::limits::LimitsConfig { download_bps: nz(down_bps), upload_bps: nz(up_bps) }
}

// ---- Public tracker lists (4 well-known public sources).
pub const TRACKER_SOURCES: [&str; 4] = [
    "https://trackerslist.com/best.txt",
    "https://cdn.jsdelivr.net/gh/XIU2/TrackersListCollection/best.txt",
    "https://ngosang.github.io/trackerslist/trackers_best.txt",
    "https://newtrackon.com/api/stable",
];

fn trackers_cache() -> PathBuf {
    data_dir().join("public-trackers.txt")
}

fn parse_trackers(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for t in text.split(|c: char| c.is_whitespace() || c == ',') {
        let t = t.trim();
        let ok = ["udp://", "http://", "https://", "wss://"].iter().any(|p| t.starts_with(p));
        if ok && url::Url::parse(t).is_ok() && !out.iter().any(|x| x == t) {
            out.push(t.to_string());
        }
    }
    out
}

/// Cached list (may be empty on first run).
pub fn cached_trackers() -> Vec<String> {
    std::fs::read_to_string(trackers_cache()).map(|t| parse_trackers(&t)).unwrap_or_default()
}

/// Download the 4 lists again if the cache is older than a day (or `force`).
pub async fn refresh_trackers(force: bool) -> Vec<String> {
    let fresh = std::fs::metadata(trackers_cache())
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.elapsed().ok())
        .is_some_and(|age| age < std::time::Duration::from_secs(24 * 3600));
    if fresh && !force {
        return cached_trackers();
    }
    let client = crate::engine::client();
    // All 4 lists at once, 10 s timeout each.
    let fetches = TRACKER_SOURCES.map(|src| {
        let req = client.get(src).timeout(std::time::Duration::from_secs(10));
        tokio::spawn(async move {
            match req.send().await {
                Ok(resp) => resp.text().await.unwrap_or_default(),
                Err(_) => String::new(),
            }
        })
    });
    let mut all = String::new();
    for f in fetches {
        all.push_str(&f.await.unwrap_or_default());
        all.push('\n');
    }
    let list = parse_trackers(&all);
    if !list.is_empty() {
        let _ = std::fs::create_dir_all(data_dir());
        let _ = std::fs::write(trackers_cache(), list.join("\n"));
        list
    } else {
        cached_trackers()
    }
}

fn id(hash: &str) -> Result<TorrentIdOrHash, String> {
    TorrentIdOrHash::parse(hash).map_err(|e| e.to_string())
}

/// A magnet link, an http(s) link to a .torrent, or a local .torrent file path.
fn source(src: &str) -> Result<AddTorrent<'static>, String> {
    let s = src.trim();
    if s.starts_with("magnet:") || s.starts_with("http://") || s.starts_with("https://") {
        Ok(AddTorrent::from_url(s.to_string()))
    } else {
        let bytes = std::fs::read(s).map_err(|e| format!("Couldn't read {s}: {e}"))?;
        Ok(AddTorrent::from_bytes(bytes))
    }
}

/// The picked files' size and how much of them is there, as (done, total) (fix 4.12: librqbit counts whole pieces, so
/// a picked 59.2 KB file whose pieces it shares with other files showed as 191.9 KB). `files`: each file's length and
/// whether it's picked; `have`: the bytes of each file that are there. `None` until the file list is known.
fn picked_bytes(files: &[(u64, bool)], have: &[u64]) -> Option<(u64, u64)> {
    if files.is_empty() || have.len() != files.len() {
        return None;
    }
    let picked = || files.iter().zip(have).filter(|((_, on), _)| *on);
    Some((picked().map(|((len, _), h)| (*h).min(*len)).sum(), picked().map(|((len, _), _)| len).sum()))
}

/// What the Add torrent dialog says about a link it can't read (fix 4.08: it showed the system's or librqbit's own
/// text, such as "error decoding torrent: invalid value"). A plain first line for the dialog; the technical text
/// under it goes to the Error log only (#162). Anything else stays as it was.
fn plain_link_error(src: &str, technical: &str) -> String {
    let s = src.trim().to_ascii_lowercase();
    let web = s.starts_with("http://") || s.starts_with("https://");
    let plain = if technical.starts_with("Couldn't read ") {
        "This isn't a magnet link, a link to a .torrent file or a .torrent file on this PC."
    } else if technical.contains("not a valid magnet URL") {
        "This magnet link isn't complete or isn't right. Copy the whole link again."
    } else if technical.contains("didn't contain a BTv1 infohash") {
        "WinDM can't read this magnet link: it has no BitTorrent v1 info hash."
    } else if technical.contains("error downloading torrent metadata") || (web && technical.contains("GET ")) {
        "Couldn't get the .torrent file from this link."
    } else if technical.contains("error decoding torrent") {
        if web { "This link doesn't lead to a .torrent file." } else { "This file isn't a .torrent file, or it's damaged." }
    } else {
        return technical.to_string();
    };
    format!("{plain}\n{technical}")
}

/// Check a torrent's files when it starts instead of trusting librqbit's saved piece list. librqbit 9.1.0 writes that
/// list only every 16 MB, when a torrent finishes, or when its state is dropped; pausing doesn't write it, and a closed
/// or crashed WinDM never drops it. So a restart lost every piece since the last write, showed 0 % and downloaded
/// everything again (full test N-7 on Windows, 88 % and 38 % lost; Linux had this switched off already). Costs a file
/// check at start; nothing is downloaded twice.
const FASTRESUME: bool = false;

impl Torrents {
    pub fn new() -> Arc<Self> {
        Arc::new(Self { api: OnceCell::new(), init_error: std::sync::Mutex::new(None), last_limits: std::sync::Mutex::new(None), port_note: std::sync::Mutex::new(None) })
    }

    /// Start (once) or get the torrent session. Settings:
    /// uTP + TCP, UPnP, 1500 outstanding requests per peer, 500 peers,
    /// and the public tracker lists (librqbit adds session trackers to every
    /// non-private torrent; it doesn't for private ones).
    /// `net`: Settings › Torrents › Connection, read when the session starts, so a change applies after a restart
    /// (docs/plans/torrent-settings.md).
    pub async fn api(&self, default_dir: PathBuf, down_bps: u64, up_bps: u64, public_trackers: bool, net: Net) -> Result<&Api, String> {
        let r = self
            .api
            .get_or_try_init(|| async move {
                let trackers: HashSet<url::Url> = if public_trackers {
                    let mut list = cached_trackers();
                    if list.is_empty() {
                        list = refresh_trackers(true).await;
                    }
                    list.iter().filter_map(|t| url::Url::parse(t).ok()).collect()
                } else {
                    HashSet::new()
                };
                // Linux PCs with IPv6 switched off can't open an IPv6 socket: listen and look for peers on IPv4.
                #[cfg(target_os = "linux")]
                let v4 = crate::sys::linux::ipv6_off();
                #[cfg(not(target_os = "linux"))]
                let v4 = false;
                let opts = |port: u16| SessionOptions {
                    fastresume: FASTRESUME,
                    persistence: Some(SessionPersistenceConfig::Json { folder: Some(data_dir()) }),
                    listen: Some(ListenerOptions {
                        mode: if net.utp { ListenerMode::TcpAndUtp } else { ListenerMode::TcpOnly },
                        listen_addr: (std::net::Ipv6Addr::UNSPECIFIED, port).into(),
                        ipv4_only: v4,
                        enable_upnp_port_forwarding: net.upnp,
                        ..Default::default()
                    }),
                    connect: Some(ConnectionOptions {
                        peer_opts: Some(PeerConnectionOptions { max_request_window: Some(1500), ..Default::default() }),
                        ..Default::default()
                    }),
                    dht: if net.dht { Some(Default::default()) } else { None },
                    disable_local_service_discovery: !net.lsd,
                    peer_limit: Some(net.peer_limit),
                    trackers: trackers.clone(),
                    ratelimits: limits(down_bps, up_bps),
                    ipv4_only: v4,
                    ..Default::default()
                };
                let start = |port: u16| Session::new_with_opts(default_dir.clone(), opts(port));
                let session: Arc<Session> = match start(net.port).await {
                    Ok(s) => Ok(s),
                    // The fixed port is taken (another torrent app?): librqbit then starts no torrents at all, so
                    // take a free port this time instead (and say so in Activity). If that fails too, the first
                    // reason is the one shown.
                    Err(first) if net.port != 0 => match start(0).await {
                        Ok(s) => {
                            *self.port_note.locked() = Some(format!("Port {} couldn't be used ({first:#}), so torrents use port {} this time", net.port, s.listen_addr().map(|a| a.port()).unwrap_or(0)));
                            Ok(s)
                        }
                        Err(_) => Err(first),
                    },
                    Err(e) => Err(e),
                }
                .map_err(|e| format!("Torrent engine didn't start: {e:#}"))?;
                Ok::<Api, String>(Api::new(session, None))
            })
            .await;
        *self.init_error.locked() = r.as_ref().err().cloned();
        r
    }

    pub fn ready(&self) -> Option<&Api> {
        self.api.get()
    }

    pub fn set_limits(&self, down_bps: u64, up_bps: u64) {
        // librqbit asks its limiter for 16 KiB blocks and fails when one second's
        // allowance is smaller than that, so a torrent limit is never below 32 KiB/s.
        let floor = |b: u64| if b == 0 { 0 } else { b.max(32 * 1024) };
        let (down_bps, up_bps) = (floor(down_bps), floor(up_bps));
        {
            let mut last = self.last_limits.locked();
            if *last == Some((down_bps, up_bps)) {
                return;
            }
            if self.ready().is_some() {
                *last = Some((down_bps, up_bps));
            }
        }
        if let Some(api) = self.ready() {
            api.session().ratelimits.set_download_bps(nz(down_bps));
            api.session().ratelimits.set_upload_bps(nz(up_bps));
        }
        self.drain_burst();
    }

    /// librqbit's limiter starts (and refills while idle) with a whole second's worth of bytes, so a torrent ran
    /// at about twice the limit for 1–2 s after a change or a Resume (v1.8 test #68). Taking three quarters of it
    /// right away leaves a quarter-second burst, like WinDM's own limiter.
    fn drain_burst(&self) {
        let Some(api) = self.ready() else { return };
        let Some(bps) = api.session().ratelimits.get_download_bps() else { return };
        let Some(n) = NonZeroU32::new(bps.get() / 4 * 3) else { return };
        let session = api.session().clone();
        tauri::async_runtime::spawn(async move {
            let _ = session.ratelimits.prepare_for_download(n).await;
        });
    }

    /// Read a torrent's name and files without starting it (for the Add dialog).
    fn need(&self) -> Result<&Api, String> {
        self.ready().ok_or_else(|| self.init_error.locked().clone().unwrap_or_else(|| "The torrent engine is still starting".to_string()))
    }

    pub async fn inspect(&self, src: &str) -> Result<TorrentInfo, String> {
        let api = self.need()?;
        let opts = AddTorrentOptions { list_only: true, ..Default::default() };
        let add = source(src).map_err(|e| plain_link_error(src, &e))?;
        let r = api.api_add_torrent(add, Some(opts)).await.map_err(|e| plain_link_error(src, &format!("{e:#}")))?;
        let files: Vec<TorrentFile> = r
            .details
            .files
            .unwrap_or_default()
            .into_iter()
            .enumerate()
            .map(|(index, f)| TorrentFile { index, name: f.name, length: f.length, included: true, progress: 0 })
            .collect();
        Ok(TorrentInfo {
            info_hash: r.details.info_hash,
            name: r.details.name.unwrap_or_else(|| "Torrent".into()),
            total: files.iter().map(|f| f.length).sum(),
            files,
        })
    }

    /// `overwrite`: only for a torrent WinDM already has (its files are its own, so a re-add picks them up). A new
    /// torrent never writes over a file that's already in the folder: librqbit then refuses to add it (launch review
    /// H3: a page could otherwise make WinDM overwrite a same-named file).
    pub async fn add(&self, src: &str, only_files: Option<Vec<usize>>, folder: PathBuf, paused: bool, overwrite: bool) -> Result<String, String> {
        let api = self.need()?;
        let opts = AddTorrentOptions {
            only_files,
            output_folder: Some(folder.to_string_lossy().into_owned()),
            paused,
            overwrite,
            ..Default::default()
        };
        let r = api.api_add_torrent(source(src)?, Some(opts)).await.map_err(|e| format!("{e:#}"))?;
        Ok(r.details.info_hash)
    }

    pub fn exists(&self, hash: &str) -> bool {
        let Some(api) = self.ready() else { return false };
        id(hash).ok().and_then(|i| api.session().get(i)).is_some()
    }

    pub async fn pause(&self, hash: &str) -> Result<(), String> {
        let api = self.need()?;
        api.api_torrent_action_pause(id(hash)?).await.map(|_| ()).map_err(|e| format!("{e:#}"))
    }

    pub async fn start(&self, hash: &str) -> Result<(), String> {
        let api = self.need()?;
        self.drain_burst();
        match api.api_torrent_action_start(id(hash)?).await {
            Ok(_) => Ok(()),
            // Already running (the session brought it back running after a restart): that's what Resume wants
            // (FEEDBACK #39).
            Err(e) if format!("{e:#}").contains("already live") => Ok(()),
            Err(e) => Err(format!("{e:#}")),
        }
    }

    pub async fn remove(&self, hash: &str, delete_files: bool) -> Result<(), String> {
        let api = self.need()?;
        let i = id(hash)?;
        let r = if delete_files { api.api_torrent_action_delete(i).await } else { api.api_torrent_action_forget(i).await };
        r.map(|_| ()).map_err(|e| format!("{e:#}"))
    }

    pub async fn set_files(&self, hash: &str, files: Vec<usize>) -> Result<(), String> {
        let api = self.need()?;
        let set: HashSet<usize> = files.into_iter().collect();
        api.api_torrent_action_update_only_files(id(hash)?, &set).await.map(|_| ()).map_err(|e| format!("{e:#}"))
    }

    pub fn files(&self, hash: &str) -> Result<Vec<TorrentFile>, String> {
        let api = self.need()?;
        let i = id(hash)?;
        let details = api.api_torrent_details(i).map_err(|e| format!("{e:#}"))?;
        let progress = api.api_stats_v1(i).map(|s| s.file_progress).unwrap_or_default();
        Ok(details
            .files
            .unwrap_or_default()
            .into_iter()
            .enumerate()
            .map(|(index, f)| TorrentFile {
                index,
                name: f.name,
                length: f.length,
                included: f.included,
                progress: progress.get(index).copied().unwrap_or(0),
            })
            .collect())
    }

    /// The size of the picked files, known once the torrent is added (fix 4.13).
    pub fn picked_total(&self, hash: &str) -> Option<u64> {
        Some(self.files(hash).ok()?.iter().filter(|f| f.included).map(|f| f.length).sum())
    }

    pub fn live(&self, hash: &str) -> Option<Live> {
        let api = self.ready()?;
        let i = id(hash).ok()?;
        let handle = api.session().get(i)?;
        let s = handle.stats();
        let details = api.api_torrent_details(i).ok();
        let files: Vec<(u64, bool)> = details.as_ref().and_then(|d| d.files.as_ref()).map(|f| f.iter().map(|f| (f.length, f.included)).collect()).unwrap_or_default();
        let (done, total) = picked_bytes(&files, &s.file_progress).unwrap_or((s.progress_bytes, s.total_bytes));
        let agg = s.live.as_ref().map(|l| &l.snapshot.peer_stats);
        let seeds = agg.map(|a| a.live_seeders).unwrap_or(0);
        let peers = agg.map(|a| a.live.saturating_sub(a.live_seeders)).unwrap_or(0);
        let peers_seen = agg.map(|a| a.seen).unwrap_or(0);
        let (down_bps, up_bps) = s
            .live
            .as_ref()
            .map(|l| (l.download_speed.as_bytes() as f64, l.upload_speed.as_bytes() as f64))
            .unwrap_or((0.0, 0.0));
        Some(Live {
            state: s.state.to_string(),
            finished: s.finished,
            error: s.error.clone(),
            done,
            total,
            uploaded: s.uploaded_bytes,
            down_bps,
            up_bps,
            peers,
            seeds,
            peers_seen,
            name: handle.name(),
            folder: details.map(|d| PathBuf::from(d.output_folder)).unwrap_or_default(),
        })
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PeerInfo {
    pub addr: String,
    pub client: Option<String>,
    pub kind: Option<String>,
    pub state: String,
    pub downloaded: u64,
    pub uploaded: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackerInfo {
    pub url: String,
    /// From the public tracker lists (not from the torrent itself).
    pub public: bool,
}

/// Everything the Torrents page details panel shows for one torrent.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Details {
    pub info_hash: String,
    pub save_path: String,
    pub state: String,
    pub error: Option<String>,
    pub total: u64,
    pub downloaded: u64,
    pub uploaded: u64,
    pub down_bps: f64,
    pub up_bps: f64,
    pub seeds: u32,
    pub peers: u32,
    pub peers_seen: u32,
    pub connecting: u32,
    pub pieces: u32,
    pub piece_size: u32,
    pub have_pieces: u32,
    /// Share of pieces we have, in up to 400 equal slices (for the piece bar).
    pub piece_map: Vec<f32>,
    pub private: bool,
    pub comment: Option<String>,
    pub created_by: Option<String>,
    pub creation_date: Option<u64>,
    pub trackers: Vec<TrackerInfo>,
    pub peer_list: Vec<PeerInfo>,
    pub files: Vec<TorrentFile>,
}

impl Torrents {
    pub fn details(&self, hash: &str) -> Result<Details, String> {
        let api = self.need()?;
        let i = id(hash)?;
        let handle = api.session().get(i).ok_or("Torrent not found")?;
        let s = handle.stats();
        let agg = s.live.as_ref().map(|l| &l.snapshot.peer_stats);
        let (down_bps, up_bps) = s
            .live
            .as_ref()
            .map(|l| (l.download_speed.as_bytes() as f64, l.upload_speed.as_bytes() as f64))
            .unwrap_or((0.0, 0.0));

        let meta = handle.metadata.load();
        let (pieces, piece_size, private) = meta
            .as_ref()
            .map(|m| (m.info.lengths().total_pieces(), m.info.lengths().default_piece_length(), m.info.info().private))
            .unwrap_or((0, 0, false));
        let parsed = meta.as_ref().and_then(|m| librqbit::torrent_from_bytes(&m.torrent_bytes).ok().map(|t| {
            let text = |b: &Option<librqbit::ByteBuf<'_>>| b.as_ref().map(|x| String::from_utf8_lossy(x.as_ref()).to_string());
            (text(&t.comment), text(&t.created_by), t.creation_date.map(|d| d as u64), {
                let mut own: Vec<String> = t.announce.iter().map(|a| String::from_utf8_lossy(a.as_ref()).to_string()).collect();
                for tier in &t.announce_list {
                    for a in tier {
                        own.push(String::from_utf8_lossy(a.as_ref()).to_string());
                    }
                }
                own
            })
        }));
        let (comment, created_by, creation_date, own_trackers) = parsed.unwrap_or((None, None, None, Vec::new()));

        let (have_pieces, piece_map) = match api.api_dump_haves(i) {
            Ok((bf, total)) => {
                let total = total as usize;
                let have: Vec<bool> = bf.iter().by_vals().take(total).collect();
                let slices = total.clamp(1, 400);
                let map = (0..slices)
                    .map(|k| {
                        let (a, b) = (k * total / slices, ((k + 1) * total / slices).max(k * total / slices + 1).min(total));
                        let n = have[a.min(have.len())..b.min(have.len())].iter().filter(|x| **x).count();
                        n as f32 / (b - a).max(1) as f32
                    })
                    .collect();
                (have.iter().filter(|x| **x).count() as u32, map)
            }
            // Not live (paused/finished-and-stopped): derive from progress.
            Err(_) => {
                let frac = if s.total_bytes > 0 { s.progress_bytes as f32 / s.total_bytes as f32 } else { 0.0 };
                ((frac * pieces as f32) as u32, vec![frac; 1])
            }
        };

        let mut trackers: Vec<TrackerInfo> = Vec::new();
        for t in handle.shared().trackers.iter() {
            let u = t.to_string();
            if !trackers.iter().any(|x| x.url == u) {
                trackers.push(TrackerInfo { public: !own_trackers.iter().any(|o| o.trim_end_matches('/') == u.trim_end_matches('/')), url: u });
            }
        }
        trackers.sort_by_key(|t| t.public);

        let peer_list = api
            .api_peer_stats(i, Default::default())
            .map(|p| {
                p.peers
                    .into_iter()
                    .map(|(addr, st)| PeerInfo {
                        addr,
                        client: st.client_name.clone(),
                        kind: st.conn_kind.and_then(|k| serde_json::to_value(k).ok()).and_then(|v| v.as_str().map(String::from)),
                        state: st.state.to_string(),
                        downloaded: st.counters.fetched_bytes,
                        uploaded: st.counters.uploaded_bytes,
                    })
                    .collect()
            })
            .unwrap_or_default();

        let files = self.files(hash).unwrap_or_default();
        let picked: Vec<(u64, bool)> = files.iter().map(|f| (f.length, f.included)).collect();
        // While its files are checked there's no progress per file yet: librqbit's checked bytes are shown then.
        let (downloaded, total) = picked_bytes(&picked, &s.file_progress).unwrap_or((s.progress_bytes, s.total_bytes));
        Ok(Details {
            info_hash: hash.to_string(),
            save_path: api.api_torrent_details(i).map(|d| d.output_folder).unwrap_or_default(),
            state: s.state.to_string(),
            error: s.error.clone(),
            total,
            downloaded,
            uploaded: s.uploaded_bytes,
            down_bps,
            up_bps,
            seeds: agg.map(|a| a.live_seeders).unwrap_or(0),
            peers: agg.map(|a| a.live.saturating_sub(a.live_seeders)).unwrap_or(0),
            peers_seen: agg.map(|a| a.seen).unwrap_or(0),
            connecting: agg.map(|a| a.connecting).unwrap_or(0),
            pieces,
            piece_size,
            have_pieces,
            piece_map,
            private,
            comment,
            created_by,
            creation_date,
            trackers,
            peer_list,
            files,
        })
    }
}

#[cfg(test)]
mod tests {
    // Full test N-7: a restart must not lose the pieces of a stopped torrent (both systems check the files at start).
    #[test]
    fn n7_torrents_check_their_files_at_start() {
        assert!(!super::FASTRESUME);
    }

    /// 4.12: 59.2 KB picked showed as 191.9 KB in the list (whole pieces counted).
    #[test]
    fn fix_4_12_the_size_is_what_was_picked() {
        // Three files sharing 64 KB pieces; only the 59.2 KB one is picked.
        let files = [(60_621, true), (120_000, false), (16_000, false)];
        assert_eq!(super::picked_bytes(&files, &[0, 0, 0]), Some((0, 60_621)));
        // Its pieces are all there, and parts of the others came with them: only the picked file counts.
        assert_eq!(super::picked_bytes(&files, &[60_621, 5_000, 3_000]), Some((60_621, 60_621)));
        // Not known yet (no file list, or no progress per file): librqbit's own numbers are used.
        assert_eq!(super::picked_bytes(&[], &[]), None);
        assert_eq!(super::picked_bytes(&files, &[]), None);
    }

    /// 4.08 (Windows S-35): a wrong link showed technical texts in the Add torrent dialog.
    #[test]
    fn fix_4_08_a_wrong_link_gets_a_plain_message() {
        let first = |src: &str, technical: &str| super::plain_link_error(src, technical).lines().next().unwrap().to_string();
        let missing = super::source("abc").err().expect("abc isn't a file");
        assert_eq!(first("abc", &missing), "This isn't a magnet link, a link to a .torrent file or a .torrent file on this PC.");
        let bad_file = "error adding torrent: error decoding torrent: invalid value";
        assert_eq!(first(r"C:\x\notes.torrent", bad_file), "This file isn't a .torrent file, or it's damaged.");
        assert_eq!(first("https://example.com/page", bad_file), "This link doesn't lead to a .torrent file.");
        let bad_magnet = "error adding torrent: provided path is not a valid magnet URL: expected a hex string of length 40 or 32";
        assert_eq!(first("magnet:?xt=urn:btih:12", bad_magnet), "This magnet link isn't complete or isn't right. Copy the whole link again.");
        assert_eq!(first("https://example.com/x.torrent", "error adding torrent: GET https://example.com/x.torrent returned 404 Not Found"), "Couldn't get the .torrent file from this link.");
        // The technical text stays under it, for the Error log.
        assert!(super::plain_link_error("magnet:?xt=urn:btih:12", bad_magnet).ends_with(&format!("\n{bad_magnet}")));
        // Something else is left as it was.
        assert_eq!(super::plain_link_error("magnet:?x", "The torrent engine is still starting"), "The torrent engine is still starting");
    }

    #[test]
    fn parses_tracker_lists() {
        let text = "udp://tracker.example.org:1337/announce\n\nhttps://t.example.com:443/announce\nnot a url\nudp://tracker.example.org:1337/announce\nwss://w.example.net/announce";
        let list = super::parse_trackers(text);
        assert_eq!(list, vec!["udp://tracker.example.org:1337/announce", "https://t.example.com:443/announce", "wss://w.example.net/announce"]);
    }
}
