//! WinDM's download queue, wrapping the `windm-core` engine (segmented,
//! resumable HTTP). State lives here; the UI gets snapshots through the
//! "tasks" event and changes it through the commands in `main.rs`.

use crate::lock::Lock;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use windm_core::{download, DownloadOptions, DownloadOutcome, DownloadState};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter};
use tokio_util::sync::CancellationToken;

mod limits;
mod login;
mod net;
mod queues;
pub(crate) mod runners;
mod sessions;
pub(crate) mod torrents;

pub use net::*;
pub use queues::{QUEUE_NAME_TAKEN, SAME_TIMES};
/// Rename's answers to what was typed (not errors: not in the Error log, `commands::tasks::engine_words`).
pub const NO_FILE_NAME: &str = "Type a file name";
pub const NAME_TAKEN: &str = "A file with that name already exists";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Queued,
    Downloading,
    Paused,
    Completed,
    Failed,
    /// Torrent finished and still sharing, until the user stops it.
    Seeding,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    #[default]
    File,
    Video,
    Social,
    Torrent,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Task {
    pub id: String,
    #[serde(default)]
    pub kind: Kind,
    /// Video: "best", a height like "1080", or "audio". Social: "all", "images" or "videos".
    #[serde(default)]
    pub quality: Option<String>,
    #[serde(default)]
    pub thumbnail: Option<String>,
    #[serde(default)]
    pub source: Option<String>,
    /// What a running video/social task is doing right now.
    #[serde(default)]
    pub stage: Option<String>,
    /// Social: files saved so far.
    #[serde(default)]
    pub items: Option<u32>,
    /// Torrent: info hash (the session's key for it).
    #[serde(default)]
    pub info_hash: Option<String>,
    #[serde(default)]
    pub uploaded: u64,
    #[serde(default)]
    pub up_speed: f64,
    #[serde(default)]
    pub peers: Option<u32>,
    #[serde(default)]
    pub seeds: Option<u32>,
    #[serde(default)]
    pub peers_seen: Option<u32>,
    pub url: String,
    pub file_name: String,
    pub path: PathBuf,
    pub category: String,
    pub status: Status,
    pub downloaded: u64,
    pub total: Option<u64>,
    #[serde(default)]
    pub speed: f64,
    pub error: Option<String>,
    pub connections: usize,
    pub added_at: u64,
    pub completed_at: Option<u64>,
    /// The queue this download belongs to, if any.
    #[serde(default)]
    pub queue: Option<String>,
    /// This download's own speed limit in KiB/s (0 = none), from its download window.
    #[serde(default)]
    pub speed_limit_kbps: u64,
    /// "When finished" choices from the download window.
    #[serde(default)]
    pub open_when_done: bool,
    #[serde(default)]
    pub reveal_when_done: bool,
    #[serde(default)]
    pub shutdown_when_done: bool,
    /// Video: part to download ("1:00-2:30"), subtitle language, file format (mp4/mkv/webm, mp3/m4a/opus).
    #[serde(default)]
    pub clip: Option<String>,
    #[serde(default)]
    pub subs: Option<String>,
    #[serde(default)]
    pub format: Option<String>,
    /// Expected checksum ("sha256:…", "sha1:…", "md5:…" or just the hex), checked when finished.
    #[serde(default)]
    pub checksum: Option<String>,
    /// What happened after it finished (checksum, extraction).
    #[serde(default)]
    pub post: Option<String>,
    /// Seconds this torrent has seeded (for the seeding time limit).
    #[serde(default)]
    pub seed_secs: u64,
    /// Video saved from the streams the browser played (see media::run_streams).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub streams: Option<Vec<String>>,
    /// Started in the background while its Download file / video window is still open (FEEDBACK #2):
    /// not shown in WinDM's lists until Start download or Download later is clicked (owner, 2026-11-25).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
    /// Place in a playlist (file name "07 - …").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub number: Option<u32>,
    /// A Spotify song (phase 4): tagged with Spotify's details when done.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub song: Option<crate::media::SongTags>,
    /// A video's file name without extension (`media::video_base`), chosen at File already exists or on the first run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub video_name: Option<String>,
    /// File already exists → Overwrite the old file (owner, 2026-11-28): the old file this download replaces once it has
    /// finished. Until then it downloads under the free "name (1)" and the old file stays.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replaces: Option<PathBuf>,
    /// NEXT_CHANGES 22: the video's English transcript is saved next to it as "<name>.txt" when it's done.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub transcript: bool,
    /// T-3 (owner, 2026-12-27 and 2026-12-29): a file of the Site grabber's Download all / Download picked. It never
    /// shows on the Downloader page (list, counts, filters); its progress and retry are on the Site grabber page.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub grabber: bool,
}

/// One connection's piece of a file download, for the download window.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SegmentView {
    pub start: u64,
    pub end: u64,
    pub downloaded: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Segments {
    pub supports_range: bool,
    pub total: Option<u64>,
    pub segments: Vec<SegmentView>,
    /// Connections working now (pieces outnumber them once connections take over halves of other pieces).
    pub active: usize,
}

/// What the download window can change on a download.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskOptions {
    pub speed_limit_kbps: u64,
    /// Missing = "Remember for this site" wasn't touched: the site's remembered limit stays (fix 18).
    #[serde(default)]
    pub remember_for_site: Option<bool>,
    pub open_when_done: bool,
    pub reveal_when_done: bool,
    pub shutdown_when_done: bool,
}

/// A download queue with its own schedule (owner's request): start/stop times on chosen days, how many
/// files at once, what to do when it finishes, and an optional repeat.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Queue {
    pub id: String,
    pub name: String,
    pub max_concurrent: usize,
    pub start_enabled: bool,
    pub start_time: String,
    pub stop_enabled: bool,
    pub stop_time: String,
    /// Days the schedule runs on: 0 = Monday … 6 = Sunday.
    pub days: Vec<u8>,
    /// Start the queue again this many minutes after it finishes (re-checks
    /// finished files and downloads them again when they changed on the server).
    pub repeat_enabled: bool,
    pub repeat_minutes: u32,
    /// "nothing", "exit" (close WinDM), "sleep" or "shutdown".
    pub on_done: String,
    /// Being processed right now.
    pub running: bool,
    /// When a repeating queue starts again (ms since 1970).
    pub next_run: Option<u64>,
}

impl Default for Queue {
    fn default() -> Self {
        Self {
            id: MAIN_QUEUE.into(),
            name: "Main queue".into(),
            max_concurrent: 2,
            start_enabled: false,
            start_time: "02:00".into(),
            stop_enabled: false,
            stop_time: "08:00".into(),
            days: (0..7).collect(),
            repeat_enabled: false,
            repeat_minutes: 60,
            on_done: "nothing".into(),
            running: false,
            next_run: None,
        }
    }
}

pub const MAIN_QUEUE: &str = "main";

/// A settings file without `welcomeDone` was written before the welcome card: WinDM was already in use (Q-9).
fn welcome_done_before() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub download_dir: PathBuf,
    pub connections: usize,
    /// Downloads › Connections per server (Round J): all downloads from one site share these (owner: 16).
    pub connections_per_server: usize,
    pub max_concurrent: usize,
    /// Minutes a download keeps retrying after the network drops, then it
    /// pauses (owner, 2026-11-24, FEEDBACK #11).
    pub retry_minutes: u64,
    pub category_folders: bool,
    /// KB/s for all downloads together; 0 = no limit.
    pub speed_limit_kbps: u64,
    pub schedule_start_enabled: bool,
    pub schedule_start: String,
    pub schedule_stop_enabled: bool,
    pub schedule_stop: String,
    /// "dark", "light", "system" or "custom" (owner, 2026-11-27: Appearance page). The Frosted theme ("glass") was
    /// removed (owner, 2026-12-20); a saved "glass" reads as "dark".
    pub theme: String,
    /// The Custom theme's three inputs (Linear-style): accent and background colors (#RRGGBB) and contrast 0–100.
    pub custom_accent: String,
    pub custom_background: String,
    pub custom_contrast: u8,
    /// The dark look the title-bar theme button returns to ("dark" or "custom"; owner, 2026-12-20): the last
    /// one picked in Settings › Theme. Empty = none picked yet (the button then uses the current theme, or Dark).
    pub dark_theme: String,
    pub clipboard_watch: bool,
    /// Torrent upload limit in KiB/s; 0 = no limit.
    pub upload_limit_kbps: u64,
    /// qBittorrent-style alternative limits (KiB/s), on now or on a schedule.
    pub alt_enabled: bool,
    pub alt_down_kbps: u64,
    pub alt_up_kbps: u64,
    pub alt_schedule_enabled: bool,
    pub alt_from: String,
    pub alt_to: String,
    /// "every", "weekdays" or "weekends".
    pub alt_days: String,
    /// Add the public tracker lists to torrents.
    pub public_trackers: bool,
    /// Per-site speed limits remembered from the download window (host → KiB/s).
    pub site_limits: HashMap<String, u64>,
    /// Open the download window when a download starts.
    pub show_download_window: bool,
    /// The download window shows "Download complete" at the end; off = it closes itself (owner, 2026-11-28:
    /// "Don't show this again" in Download complete).
    pub show_complete_window: bool,
    /// Save into subfolders: "none", "type" (Video, Music…), "site" or "date".
    pub sort_by: String,
    /// "system" (Windows proxy settings), "none" or "custom" (proxy_url: http://, https://, socks5://).
    pub proxy_mode: String,
    pub proxy_url: String,
    /// Extract zip / 7z / rar / tar archives when they finish (into a folder next to them).
    pub extract_archives: bool,
    /// Last day yt-dlp updated itself ("YYYY-MM-DD").
    pub ytdlp_updated: String,
    /// Last day yt-dlp was updated because a YouTube download failed (at most once a day), and last day Deno checked
    /// for a new version (owner, 2026-11-30).
    pub ytdlp_fix_updated: String,
    pub deno_updated: String,
    /// Show the "Download file info" window (address, type, save to, size) for
    /// every file the browser hands over, before it starts.
    pub confirm_browser_downloads: bool,
    /// When a new file's name is already in its folder (owner, 2026-11-28, pop-ups plan part 4): "ask" (File already
    /// exists), "rename" (name (1).ext, WinDM's old way), "overwrite" or "skip". Set by "Remember my choice" or Settings.
    pub on_file_exists: String,
    /// Torrent queueing: at most this many torrents download at once.
    pub torrent_queueing: bool,
    pub max_active_torrents: usize,
    /// Seeding limits; when one is reached, `seed_action` runs
    /// ("stop" = stop seeding, "remove" = take it off the list, files stay).
    pub seed_ratio_enabled: bool,
    pub seed_ratio: f64,
    pub seed_time_enabled: bool,
    pub seed_minutes: u64,
    pub seed_action: String,
    /// When a torrent finishes downloading: "stop" (owner's default: no
    /// seeding) or "seed" (keep seeding until stopped or a limit above is hit).
    #[serde(default = "default_seed_after")]
    pub seed_after: String,
    /// Only when YouTube shows its bot check: let the extension send
    /// youtube.com cookies for that one video (owner's one exception; never stored).
    #[serde(default = "default_true")]
    pub youtube_cookies_on_block: bool,
    /// Video & music › Fast quality list (on by default, owner 2026-12-20): WinDM reads a caught stream's list itself
    /// and shows its qualities at once; yt-dlp still runs behind it (`media::quick_lookup`). Off = yt-dlp only.
    #[serde(default = "default_true")]
    pub fast_quality_list: bool,
    /// Appearance › Font: a font family installed on this PC; empty = Windows' own (Segoe UI).
    pub font_family: String,
    /// Appearance › Size: 100 (Normal), 112 (Large) or 125 (Larger) percent (owner, 2026-11-30).
    pub ui_size: u32,
    /// Notifications & sounds: Windows notifications while WinDM isn't on screen, and which events send one.
    pub notify_windows: bool,
    pub notify_finished: bool,
    pub notify_failed: bool,
    pub notify_torrent: bool,
    pub notify_queue: bool,
    pub notify_needs_you: bool,
    /// General › Start with Windows (off by default): a Run entry that starts WinDM hidden in the tray.
    pub start_with_windows: bool,
    /// General › When you close the window: "tray" (keep running) or "exit".
    pub close_action: String,
    /// Downloads › Wait for a server: seconds without data before a connection is tried again (30 s).
    pub server_wait_secs: u64,
    /// Downloads › Keep the PC awake while downloading.
    pub keep_awake: bool,
    /// Downloads › When all downloads finish: "nothing", "sleep", "shutdown" or "exit" (Close WinDM).
    pub all_done_action: String,
    /// Downloads › Remove from the list (finished downloads; the file stays): "never", "now", "day" or "week".
    pub remove_finished: String,
    /// Video & music › Music: format for "audio only" (mp3, m4a, opus), a folder per playlist, cover and tags.
    pub music_format: String,
    pub playlist_folder: bool,
    pub cover_tags: bool,
    /// NEXT_CHANGES 22: the Download video / playlist window's "Also download the transcript", remembered (owner, 2026-12-28).
    pub video_transcript: bool,
    /// Browser › Send browser downloads to WinDM, Video button on web pages, Sites to skip (synced to the add-on).
    pub browser_takeover: bool,
    pub video_button: bool,
    pub skip_sites: Vec<String>,
    /// General › Copied links to ignore: links from these sites are never offered (owner, Round H).
    pub clipboard_ignore: Vec<String>,
    /// Advanced › Browser name WinDM uses: "windm", "edge", "chrome", "firefox" or "custom" (`user_agent_custom`).
    /// Downloads from the browser keep the browser's own (owner, Round H).
    pub user_agent: String,
    pub user_agent_custom: String,
    /// Advanced › Let other apps send downloads (aria2 RPC): off by default, only from this PC, with a secret code
    /// (owner, Round H). 6800 = aria2's own port, so aria2 add-ons work without changes.
    pub rpc_enabled: bool,
    pub rpc_port: u16,
    pub rpc_secret: String,
    /// Browser › Only these file types (extensions, empty = all) and Smallest file to take (KB, 0 = any), moved
    /// from the add-on's pop-up (owner, 2026-11-30) and synced like the skip list.
    pub browser_types: Vec<String>,
    pub browser_min_kb: u64,
    /// Torrents › UPnP: let the router open a port for torrents (applies when WinDM starts again).
    pub upnp: bool,
    /// Torrents › Fixed port (off = the system picks one each start), uTP, DHT, Local peers, Connections per torrent.
    /// All read when the torrent session starts, so they apply after a restart (docs/plans/torrent-settings.md).
    pub torrent_fixed_port: bool,
    pub torrent_port: u16,
    pub torrent_utp: bool,
    pub torrent_dht: bool,
    pub torrent_lsd: bool,
    pub torrent_peer_limit: usize,
    /// Advanced › Video tools › Update automatically (once a day, keeping the old copy to go back to).
    pub tools_auto_update: bool,
    /// About › Update automatically (owner, 2026-11-30): new WinDM versions download in the background (on by
    /// default); off = WinDM only says a new version is out (`appupdate.rs`).
    pub app_auto_update: bool,
    /// Q-9 (owner, 2026-12-28): the welcome card on the empty Downloader page was finished or dismissed. Only a new
    /// install starts with it off (`Default`); a settings file written before it has none and counts as done, so
    /// people who already use WinDM never see the card.
    #[serde(default = "welcome_done_before")]
    pub welcome_done: bool,
    /// Settings format version for one-time default changes (0 in files
    /// written before v0.8, so the migration below runs once).
    #[serde(default)]
    pub connections_version: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            download_dir: dirs::download_dir().or_else(dirs::home_dir).unwrap_or_else(std::env::temp_dir),
            connections: DownloadOptions::default().max_connections,
            connections_per_server: 16,
            max_concurrent: 3,
            retry_minutes: 5,
            category_folders: false,
            speed_limit_kbps: 0,
            schedule_start_enabled: false,
            schedule_start: "02:00".into(),
            schedule_stop_enabled: false,
            schedule_stop: "08:00".into(),
            theme: "dark".into(),
            custom_accent: "#575AC6".into(),
            custom_background: "#191A22".into(),
            custom_contrast: 30,
            dark_theme: String::new(),
            clipboard_watch: true,
            upload_limit_kbps: 0,
            // Same values as qBittorrent's Options > Speed defaults (owner's screenshot).
            alt_enabled: false,
            alt_down_kbps: 10,
            alt_up_kbps: 10,
            alt_schedule_enabled: false,
            alt_from: "08:00".into(),
            alt_to: "20:00".into(),
            alt_days: "every".into(),
            public_trackers: true,
            site_limits: HashMap::new(),
            show_download_window: true,
            show_complete_window: true,
            connections_version: 2,
            sort_by: "none".into(),
            proxy_mode: "system".into(),
            proxy_url: String::new(),
            extract_archives: false,
            ytdlp_updated: String::new(),
            ytdlp_fix_updated: String::new(),
            deno_updated: String::new(),
            confirm_browser_downloads: true,
            on_file_exists: "ask".into(),
            // Usual torrent-client defaults: queueing off, 3 active
            // downloads; ratio 1.00 / 1440 minutes, both off; action "Stop torrent".
            torrent_queueing: false,
            max_active_torrents: 3,
            seed_ratio_enabled: false,
            seed_ratio: 1.0,
            seed_time_enabled: false,
            seed_minutes: 1440,
            seed_action: "stop".into(),
            seed_after: default_seed_after(),
            youtube_cookies_on_block: true,
            fast_quality_list: true,
            font_family: String::new(),
            ui_size: 100,
            notify_windows: true,
            notify_finished: true,
            notify_failed: true,
            notify_torrent: true,
            notify_queue: true,
            notify_needs_you: true,
            start_with_windows: false,
            close_action: "tray".into(),
            server_wait_secs: 30,
            keep_awake: true,
            all_done_action: "nothing".into(),
            remove_finished: "never".into(),
            music_format: "mp3".into(),
            playlist_folder: true,
            cover_tags: true,
            video_transcript: false,
            browser_takeover: true,
            video_button: true,
            skip_sites: Vec::new(),
            clipboard_ignore: Vec::new(),
            user_agent: "windm".into(),
            user_agent_custom: String::new(),
            rpc_enabled: false,
            rpc_port: 6800,
            rpc_secret: String::new(),
            browser_types: Vec::new(),
            browser_min_kb: 0,
            upnp: true,
            // Off and 500 peers = how WinDM ran before these rows (v1.9.21). 6881 = BitTorrent's usual port.
            torrent_fixed_port: false,
            torrent_port: 6881,
            torrent_utp: true,
            torrent_dht: true,
            torrent_lsd: true,
            torrent_peer_limit: 500,
            tools_auto_update: true,
            app_auto_update: true,
            welcome_done: false,
        }
    }
}

pub struct Engine {
    app: AppHandle,
    tasks: Mutex<Vec<Task>>,
    active: Mutex<HashMap<String, CancellationToken>>,
    settings: Mutex<Settings>,
    dirty: AtomicBool,
    limiter: Arc<windm_core::RateLimiter>,
    /// Connections per server, shared by every file download, with the limits learned from sites (Round J).
    servers: Arc<windm_core::ServerLimits>,
    tools_lock: tokio::sync::Mutex<()>,
    /// Downloads waiting for the video tools: they show the fetch's progress, also when the download window started
    /// the fetch (Sandbox test 2026-12-01: the row said "Connecting" while yt-dlp and Deno came in).
    tool_waiters: Mutex<Vec<String>>,
    /// Held while yt-dlp / Deno update themselves: a video whose tools are all there waits for it (so it never runs
    /// an exe being replaced) without waiting for a first-time fetch of another tool under `tools_lock`.
    update_lock: tokio::sync::Mutex<()>,
    queues: Mutex<Vec<Queue>>,
    /// Names of repeating queues that started again by themselves after the restart, until the main window takes
    /// them for its toast (row 19).
    resumed: Mutex<Vec<String>>,
    /// Last minute each queue's start/stop fired ("<queue>:<start|stop>" → "YYYY-MM-DD HH:MM").
    fired: Mutex<HashMap<String, String>>,
    /// Each running file download's own limiter (its download-window limit).
    task_limiters: Mutex<HashMap<String, Arc<windm_core::RateLimiter>>>,
    /// Each running video's part of the download limit (bytes/s), fixed when
    /// yt-dlp starts because yt-dlp can't change its limit while running.
    video_shares: Mutex<HashMap<String, u64>>,
    /// youtube.com cookies the extension sent after YouTube's bot check, by
    /// video link. In memory only, for that video, dropped after 2 hours or
    /// when its download ends.
    yt_cookies: Mutex<HashMap<String, (String, Instant)>>,
    /// T-1: links whose add-on lookup hit the bot check and was answered NeedsCookies: the add-on is fetching
    /// youtube.com's cookies for them and asks again with them (`wait_yt_cookies`).
    yt_cookies_asked: Mutex<HashMap<String, Instant>>,
    /// Browser sessions waiting in a "Download file" window, by its id (not saved).
    pub pending_sessions: Mutex<HashMap<String, windm_core::ipc::BrowserSession>>,
    /// What each small window shows (Download file / Download video), by its id.
    pub window_payloads: Mutex<HashMap<String, serde_json::Value>>,
    /// The shut-down / sleep / close countdowns (Cancel, or a download that starts, stops them).
    countdowns: queues::Countdowns,
    pub torrents: Arc<crate::torrent::Torrents>,
    /// Browser downloads waiting in the "Download file info" window:
    /// confirm id → (task id, started now) or None when cancelled.
    pub confirms: Mutex<HashMap<String, tokio::sync::oneshot::Sender<Option<(String, bool)>>>>,
    /// Browser downloads waiting in the File already exists window: id → "rename" | "overwrite" | "skip".
    pub exists_asks: Mutex<HashMap<String, tokio::sync::oneshot::Sender<String>>>,
    /// Speed panel numbers (last hour, today).
    stats: Mutex<crate::stats::Stats>,
    /// The last SVGs the extension sent (SVG grabber page).
    pub last_svgs: Mutex<Option<serde_json::Value>>,
    /// Logins from the Sign in window, by download (memory only, until WinDM closes; owner, Round G).
    logins: Mutex<HashMap<String, (String, String)>>,
}

pub type Shared = Arc<Engine>;

fn default_seed_after() -> String {
    "stop".into()
}

fn default_true() -> bool {
    true
}

/// When "Remove from the list: Right away" was picked (ms); 0 = it was already on when WinDM started.
static REMOVE_NOW_SINCE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Where "Right away" counts from: when it was picked, else when WinDM started (fix 6: 0 used to take every finished
/// download in the list at the next start). The first call, from `Engine::new`, marks the start.
fn remove_now_since() -> u64 {
    use std::sync::atomic::Ordering::Relaxed;
    let _ = REMOVE_NOW_SINCE.compare_exchange(0, now_ms(), Relaxed, Relaxed);
    REMOVE_NOW_SINCE.load(Relaxed)
}

pub fn data_dir() -> PathBuf {
    dirs::data_dir().unwrap_or_else(std::env::temp_dir).join("WinDM")
}

/// Why a finished file isn't really the download, if it isn't.
/// Shown while a file starts over because the server has another file now (FEEDBACK #46).
const CHANGED: &str = "The file changed on the server: starting over";

/// "Waiting for the network… trying again in N s" (FEEDBACK #45).
fn retry_words(secs: u64) -> String {
    format!("Waiting for the network… trying again in {secs} s")
}

/// "Waiting for the network… trying again in N s" (FEEDBACK #45).
fn is_waiting(stage: &str) -> bool {
    stage.starts_with("Waiting for the network") || stage == SERVER_BUSY
}

/// A download whose site's connections are all in use by other downloads (Round J).
const SERVER_BUSY: &str = "Waiting for a free connection to this site";

/// Deletes the unfinished part of a file download (in the hidden `.windm` folder) and its state.
fn remove_part(path: &Path) {
    let _ = std::fs::remove_file(windm_core::state::part_path_for(path));
    let _ = DownloadState::clear(path);
}

/// A video's work folder: `<folder>\.windm\<id>` (hidden; FEEDBACK #43). A folder from v1.7 (`.windm-<id>`) moves in.
fn video_work_dir(folder: &Path, id: &str) -> std::io::Result<PathBuf> {
    let work = windm_core::state::work_dir_for(&folder.join(id)).join(id);
    let old = folder.join(format!(".windm-{id}"));
    // The first thing in the shared hidden folder (I-10: another download may remove it while it's empty).
    windm_core::state::in_work_dir(&folder.join(id), || {
        if old.is_dir() && !work.exists() {
            std::fs::rename(&old, &work)?;
        }
        std::fs::create_dir_all(&work)
    })
    .map_err(|e| match e {
        windm_core::WindmError::Io(e) => e, // the file system's own error, as before
        e => std::io::Error::other(e),
    })?;
    Ok(work)
}

/// Deletes a video's work folder (and `.windm` when nothing else is in it).
fn remove_video_work(folder: &Path, id: &str) {
    let _ = std::fs::remove_dir_all(folder.join(".windm").join(id));
    let _ = std::fs::remove_dir_all(folder.join(format!(".windm-{id}")));
    windm_core::state::remove_work_dir_if_empty(&folder.join(id)); // never while another download makes it (I-10)
}

/// `not_a_file`, for a download that just finished: an empty file is also taken off the disk, so a failed download
/// leaves nothing behind that counts as saved (5.12; nothing is lost, it has no bytes).
fn failed_file_check(path: &Path) -> Option<String> {
    let why = not_a_file(path)?;
    if std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.len() == 0) {
        let _ = std::fs::remove_file(path);
    }
    Some(why)
}

fn not_a_file(path: &Path) -> Option<String> {
    let len = std::fs::metadata(path).ok()?.len();
    if len == 0 {
        return Some("The site sent an empty file (it may need a sign-in). Download it from your browser instead.".into());
    }
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    if matches!(ext.as_str(), "html" | "htm" | "xhtml" | "mhtml" | "php" | "asp" | "aspx" | "jsp") {
        return None;
    }
    let mut head = [0u8; 512];
    let n = std::io::Read::read(&mut std::fs::File::open(path).ok()?, &mut head).ok()?;
    let text = String::from_utf8_lossy(&head[..n]).trim_start().to_ascii_lowercase();
    if text.starts_with("<!doctype html") || text.starts_with("<html") {
        return Some("The site sent a web page, not the file (it may need a sign-in). Download it from your browser instead.".into());
    }
    None
}

fn progress_engine_session(engine: &Arc<Engine>, id: &str) -> Option<windm_core::ipc::BrowserSession> {
    engine.session_of(id)
}

pub fn now_ms_pub() -> u64 {
    now_ms()
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// Reads a saved file; if it's broken (a power cut mid-write on an older WinDM), the backup from the save before
/// is used, so a damaged `tasks.json` never starts WinDM with an empty list (launch review M5).
fn read_json<T: for<'de> Deserialize<'de>>(name: &str) -> Option<T> {
    read_json_in(&data_dir(), name)
}

fn read_json_in<T: for<'de> Deserialize<'de>>(dir: &Path, name: &str) -> Option<T> {
    let main = std::fs::read(dir.join(name)).ok();
    if let Some(v) = main.as_deref().and_then(|b| serde_json::from_slice(b).ok()) {
        return Some(v);
    }
    let bak = std::fs::read(dir.join(format!("{name}.bak"))).ok().and_then(|b| serde_json::from_slice(&b).ok());
    if bak.is_some() {
        tracing::warn!("{name} was missing or damaged; loaded {name}.bak");
    } else if main.is_some() {
        // Neither copy can be read: keep the damaged file aside, so the next save can't destroy what's left of it.
        let aside = dir.join(format!("{name}.broken-{}", chrono::Local::now().format("%Y%m%d-%H%M%S")));
        let _ = std::fs::rename(dir.join(name), &aside);
        tracing::warn!("{name} and {name}.bak are damaged; kept the damaged file as {}", aside.display());
    }
    bak
}

/// One `tasks.json` save at a time, so an older copy of the list never lands after a newer one.
static SAVING_TASKS: Mutex<()> = Mutex::new(());
static TMP_COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Saves through a temp file that is on the disk (`sync_all`) before it replaces the old file; the old file is kept as
/// `<name>.bak` (launch review M5).
fn write_json<T: Serialize>(name: &str, value: &T) {
    if let Ok(bytes) = serde_json::to_vec_pretty(value) {
        write_bytes(name, &bytes);
    }
}

/// One save of `name` at a time, holding the lock from copying the data to the rename, so an older copy never lands
/// after a newer one (queues).
fn save_in_order<T: Serialize>(name: &str, data: impl FnOnce() -> T) {
    static ORDER: Mutex<()> = Mutex::new(());
    let _one = ORDER.locked();
    write_json(name, &data());
}

fn write_bytes(name: &str, bytes: &[u8]) {
    write_bytes_in(&data_dir(), name, bytes);
}

fn write_bytes_in(dir: &Path, name: &str, bytes: &[u8]) {
    use std::io::Write as _;
    let _ = std::fs::create_dir_all(dir);
    // Own temp name per save: two saves of one file at once must not write into the same temp file.
    let n = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let tmp = dir.join(format!("{name}.{n}.tmp"));
    let written = (|| {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()
    })();
    if let Err(e) = written {
        tracing::warn!("couldn't save {name}: {e}");
        let _ = std::fs::remove_file(&tmp);
        return;
    }
    let target = dir.join(name);
    if target.is_file() {
        let _ = std::fs::rename(&target, dir.join(format!("{name}.bak")));
    }
    if let Err(e) = std::fs::rename(&tmp, &target) {
        tracing::warn!("couldn't save {name}: {e}");
    }
}

/// File-type category from the extension (same grouping oxidm used).
pub fn category_of(name: &str) -> &'static str {
    let ext = Path::new(name).extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "zip" | "rar" | "7z" | "tar" | "gz" | "tgz" | "bz2" | "xz" => "compressed",
        "pdf" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "txt" | "odt" | "epub" => "documents",
        "mp3" | "wav" | "flac" | "aac" | "ogg" | "m4a" | "wma" | "opus" => "music",
        "exe" | "msi" | "msix" | "appx" | "dmg" | "pkg" | "deb" | "rpm" | "appimage" => "programs",
        "mp4" | "mkv" | "avi" | "mov" | "wmv" | "flv" | "webm" | "m4v" => "video",
        "jpg" | "jpeg" | "png" | "gif" | "webp" | "bmp" | "svg" | "heic" | "avif" => "images",
        _ => "other",
    }
}

/// The Site grabber's folder in WinDM, and its GIFs & stickers folder.
pub const SITE_GRABBER: &str = "Site grabber";
pub const GIFS_FOLDER: &str = "GIFs & stickers";

/// `WinDM\<type>` for a new download (owner, 2026-12-28: `WinDM\Video`, not `WinDM\Downloader\Video`).
fn type_dir(root: &Path, category_dir: &str) -> PathBuf {
    root.join(category_dir)
}

fn category_folder(category: &str) -> &'static str {
    match category {
        "compressed" => "Compressed",
        "documents" => "Documents",
        "music" => "Music",
        "programs" => "Programs",
        "video" => "Video",
        "images" => "Images",
        _ => "Other",
    }
}

/// The host of a URL ("www.example.com"), lowercase.
pub fn host_of(url: &str) -> Option<String> {
    url::Url::parse(url).ok()?.host_str().map(|h| h.to_ascii_lowercase())
}

/// Open a file with its default app, or select it in File Explorer.
/// Arguments go to explorer.exe directly, never through a shell.
/// The file on disk for a download: its path, or (videos: yt-dlp picks the final
/// extension and may add a suffix) the newest file in the same folder whose name
/// starts with the expected name.
pub fn existing_path(path: &Path) -> PathBuf {
    if path.exists() {
        return path.to_path_buf();
    }
    let (Some(dir), Some(stem)) = (path.parent(), path.file_stem().and_then(|s| s.to_str())) else { return path.to_path_buf() };
    let stem = stem.to_lowercase();
    std::fs::read_dir(dir)
        .ok()
        .and_then(|it| {
            it.flatten()
                .filter(|e| e.file_name().to_string_lossy().to_lowercase().starts_with(&stem))
                .filter(|e| !e.file_name().to_string_lossy().ends_with(".part"))
                .max_by_key(|e| e.metadata().and_then(|m| m.modified()).ok())
                .map(|e| e.path())
        })
        .unwrap_or_else(|| path.to_path_buf())
}

impl Engine {
    /// v1.5 (review §2): WinDM opens only its own places: the download folder (with WinDM\Link Grabber, SVG Grabber,
    /// GIFs…) and the files and folders of its downloads — never any path a page or message hands it.
    pub fn may_open(&self, path: &Path) -> bool {
        let real = |p: &Path| existing_path(p).canonicalize().ok();
        let Some(target) = real(path) else { return false };
        let mut roots: Vec<PathBuf> = vec![self.settings().download_dir];
        roots.extend(self.tasks.locked().iter().flat_map(|t| [t.path.clone(), t.path.parent().map(Path::to_path_buf).unwrap_or_default()]));
        roots.iter().filter(|r| !r.as_os_str().is_empty()).filter_map(|r| real(r)).any(|r| target.starts_with(&r))
    }
}

pub fn open_path(path: &Path, reveal: bool) {
    let path = existing_path(path);
    let path = path.as_path();
    // Full test N-2: nothing of it is there (folder removed, drive gone): File Explorer would open Documents.
    if !path.exists() && !path.parent().is_some_and(|d| d.is_dir()) {
        return;
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let mut cmd = std::process::Command::new("explorer.exe");
        if path.is_dir() || (!reveal && path.exists()) {
            cmd.arg(path);
        } else if reveal && path.exists() {
            // Explorer reads `/select,"C:\dir\file name.mp4"` itself: quoting the whole
            // argument (what Command::arg does with spaces) makes it open Documents.
            cmd.raw_arg(format!("/select,\"{}\"", path.display()));
        } else if let Some(dir) = path.parent() {
            cmd.arg(dir); // the file isn't there (yet): open its folder
        }
        let _ = cmd.spawn();
    }
    #[cfg(not(windows))]
    {
        let _ = std::process::Command::new("xdg-open").arg(xdg_target(path, reveal)).spawn();
    }
}

/// What `xdg-open` gets: a file manager can't select a file, so Show in folder opens the file's folder. Fix 4.01: a
/// folder (a torrent with several files) opens itself, as on Windows, not the folder above it.
#[cfg(not(windows))]
fn xdg_target(path: &Path, reveal: bool) -> &Path {
    if path.is_dir() || (!reveal && path.exists()) { path } else { path.parent().unwrap_or(path) }
}

impl Engine {
    pub fn new(app: AppHandle) -> Shared {
        // Temp files of saves a crash interrupted.
        for e in std::fs::read_dir(data_dir()).into_iter().flatten().flatten() {
            if e.file_name().to_string_lossy().ends_with(".tmp") {
                let _ = std::fs::remove_file(e.path());
            }
        }
        // Download history is gone (owner, 2026-11-29): the old list is deleted once, nothing new is saved.
        for f in ["history.json", "history.json.bak"] {
            let _ = std::fs::remove_file(data_dir().join(f));
        }
        remove_now_since(); // "Right away" counts from this start (fix 6)
        let mut settings: Settings = read_json("settings.json").unwrap_or_default();
        // The Frosted theme is gone (owner, 2026-12-20): it becomes Dark.
        if settings.theme == "glass" {
            settings.theme = "dark".into();
        }
        if settings.dark_theme == "glass" {
            settings.dark_theme = "dark".into();
        }
        // v0.8: the engine now re-splits pieces and defaults to 8 connections;
        // move the old untouched default (4) up once.
        if settings.connections_version < 2 {
            if settings.connections == 4 {
                settings.connections = 8;
            }
            settings.connections_version = 2;
            if settings.category_folders {
                settings.sort_by = "type".into();
            }
            write_json("settings.json", &settings);
        }
        let (queues, resume_queues) = Self::load_queues(&settings);
        set_proxy(&settings);
        let mut tasks: Vec<Task> = read_json("tasks.json").unwrap_or_default();
        // 4.09 (owner, 2026-12-28): a link that never showed its files isn't added; rows of the earlier build go.
        tasks.retain(|t| !torrents::is_old_unshared_row(t));
        // A download started behind a Download file / video window that was never answered (WinDM quit first):
        // nobody confirmed it, so it goes, with its part file.
        tasks.retain(|t| {
            if t.hidden && t.kind == Kind::File {
                remove_part(&t.path);
                let _ = std::fs::remove_file(&t.path);
            }
            if t.hidden && t.kind == Kind::Video {
                remove_video_work(&t.path, &t.id);
            }
            !t.hidden
        });
        drop_finished_grabber_files(&mut tasks);
        for t in &mut tasks {
            t.speed = 0.0;
            t.up_speed = 0.0;
            if t.kind == Kind::Torrent {
                // Nothing is connected yet after a restart (fix 4.06).
                torrent_at_rest(t);
                // Same rule as files: unfinished downloads come back paused;
                // seeding continues until the user stops it.
                if matches!(t.status, Status::Downloading | Status::Queued) {
                    t.status = Status::Paused;
                }
                continue;
            }
            if matches!(t.status, Status::Downloading | Status::Queued) {
                // A download only finished if its file exists and the
                // engine's resume checkpoint beside it is gone.
                let saved = saved_progress(&t.path); // also moves a v1.7 half file into the hidden folder
                let done = t.path.is_file() && !DownloadState::state_path_for(&t.path).exists();
                t.status = if done { Status::Completed } else { Status::Paused };
                // The list is saved on status changes only, so after a crash it still holds the bytes from when the
                // download started (often 0). The resume checkpoint has the real number (Round I).
                if let (false, Kind::File, Some((bytes, total))) = (done, &t.kind, saved) {
                    t.downloaded = bytes;
                    t.total = t.total.or(total);
                }
            }
        }
        let engine = Arc::new(Engine {
            app,
            tasks: Mutex::new(tasks),
            active: Mutex::new(HashMap::new()),
            limiter: Arc::new(windm_core::RateLimiter::new(0)),
            // A site's learned limit is kept for a day, also after a restart (owner, Round J).
            servers: windm_core::ServerLimits::new(settings.connections_per_server, Some(data_dir().join("server-limits.json")), Duration::from_secs(24 * 3600)),
            settings: Mutex::new(settings),
            dirty: AtomicBool::new(true),
            tools_lock: tokio::sync::Mutex::new(()),
            tool_waiters: Mutex::new(Vec::new()),
            update_lock: tokio::sync::Mutex::new(()),
            queues: Mutex::new(queues),
            resumed: Mutex::new(Vec::new()),
            fired: Mutex::new(HashMap::new()),
            countdowns: queues::Countdowns::default(),
            task_limiters: Mutex::new(HashMap::new()),
            logins: Mutex::new(HashMap::new()),
            video_shares: Mutex::new(HashMap::new()),
            yt_cookies: Mutex::new(HashMap::new()),
            yt_cookies_asked: Mutex::new(HashMap::new()),
            pending_sessions: Mutex::new(HashMap::new()),
            window_payloads: Mutex::new(HashMap::new()),
            confirms: Mutex::new(HashMap::new()),
            exists_asks: Mutex::new(HashMap::new()),
            stats: Mutex::new(crate::stats::Stats::load(&data_dir().join("stats.json"))),
            last_svgs: Mutex::new(None),
            torrents: crate::torrent::Torrents::new(),
        });
        let tor = engine.clone();
        tauri::async_runtime::spawn(async move { tor.torrent_loop().await });
        engine.apply_limits();
        engine.ensure_folders();
        engine.resume_queues(resume_queues);
        let sched = engine.clone();
        tauri::async_runtime::spawn(async move {
            let mut interval = tokio::time::interval(Duration::from_secs(15));
            loop {
                interval.tick().await;
                sched.check_schedule();
            }
        });
        // yt-dlp and Deno update themselves once a day (sites change; an old yt-dlp stops working).
        let updater = engine.clone();
        tauri::async_runtime::spawn(async move {
            let mut interval = tokio::time::interval(Duration::from_secs(3600));
            loop {
                interval.tick().await;
                // Missing tools are fetched in the background right after install, so the first video doesn't wait
                // for ~260 MB (owner, 2026-12-01: "C: fetch after install"). A failed fetch is tried again next hour
                // or by the first video; it continues where it stopped (`tools::fetch`).
                if crate::tools::MANAGED {
                    let all = [crate::tools::Tool::YtDlp, crate::tools::Tool::Deno, crate::tools::Tool::Ffmpeg];
                    if let Err(e) = updater.ensure_tools(&all, None).await {
                        tracing::warn!("background video tools fetch: {e}");
                    }
                }
                let today = chrono::Local::now().format("%Y-%m-%d").to_string();
                let s = updater.settings();
                if !crate::tools::MANAGED || !s.tools_auto_update {
                    continue;
                }
                // Not while a video downloads: Windows can't replace a running yt-dlp.exe / deno.exe, and a failed
                // replace would fetch the new copy again every hour (review, v1.9.19). Tried again next hour.
                if updater.videos_running(None) {
                    continue;
                }
                let _guard = updater.tools_lock.lock().await; // never while a tool is being fetched
                let _updating = updater.update_lock.lock().await; // a starting video waits (`ensure_tools`)
                if crate::tools::exe(crate::tools::Tool::YtDlp).is_some() && s.ytdlp_updated != today && crate::media::update_ytdlp().await.is_ok() {
                    updater.update_settings(|s| s.ytdlp_updated = today.clone());
                }
                if crate::tools::exe(crate::tools::Tool::Deno).is_some() && s.deno_updated != today && crate::tools::update_deno(&updater.tool_options()).await.is_ok() {
                    updater.update_settings(|s| s.deno_updated = today);
                }
            }
        });
        let ticker = engine.clone();
        tauri::async_runtime::spawn(async move {
            let mut interval = tokio::time::interval(Duration::from_millis(500));
            let mut half = false;
            // What the windows already have, so each tick sends only the rows that changed (launch review M6).
            let mut sent: Vec<(String, serde_json::Value)> = Vec::new();
            // Each download's "downloaded" count at the last second (S-18: data used counts bytes, not speeds). What
            // the list already has when WinDM starts was counted before.
            let mut seen_bytes: Option<HashMap<String, u64>> = None;
            loop {
                interval.tick().await;
                half = !half;
                if half {
                    // once a second: the speed panel's numbers
                    ticker.apply_limits();
                    let (down, up) = ticker.total_speed();
                    // Torrents keep counting by their speed: their count can jump when a torrent's files are checked
                    // again (S-34). Upload is a torrent's only.
                    let (files, torrent_down): (Vec<(String, u64)>, f64) = {
                        let tasks = ticker.tasks.locked();
                        let files = tasks.iter().filter(|t| t.kind != Kind::Torrent).map(|t| (t.id.clone(), t.downloaded)).collect();
                        (files, tasks.iter().filter(|t| t.kind == Kind::Torrent && t.status == Status::Downloading).map(|t| t.speed).sum())
                    };
                    let got = match seen_bytes.as_mut() {
                        Some(seen) => crate::stats::new_bytes(seen, files),
                        None => {
                            seen_bytes = Some(files.into_iter().collect());
                            0
                        }
                    };
                    let save = ticker.stats.locked().tick(now_ms(), down, up, (got as f64 + torrent_down, up));
                    if save {
                        ticker.stats.locked().save(&data_dir().join("stats.json"));
                    }
                }
                let torrent_active = ticker.tasks.locked().iter().any(|t| t.kind == Kind::Torrent && matches!(t.status, Status::Downloading | Status::Seeding));
                if ticker.dirty.swap(false, Ordering::AcqRel) || torrent_active || !ticker.active.locked().is_empty() {
                    let tasks = ticker.visible_tasks();
                    let now: Vec<(String, serde_json::Value)> = tasks.iter().map(|t| (t.id.clone(), serde_json::to_value(t).unwrap_or_default())).collect();
                    let same_rows = now.len() == sent.len() && now.iter().zip(&sent).all(|(a, b)| a.0 == b.0);
                    if !same_rows {
                        // A download was added, removed or moved: the whole list.
                        let _ = ticker.app.emit("tasks", &tasks);
                    } else {
                        let changed: Vec<&serde_json::Value> = now.iter().zip(&sent).filter(|(a, b)| a.1 != b.1).map(|(a, _)| &a.1).collect();
                        if !changed.is_empty() {
                            let _ = ticker.app.emit("tasks-patch", changed);
                        }
                    }
                    sent = now;
                }
            }
        });
        engine
    }

    /// Where the Site grabber saves, created (owner, 2026-11-28): WinDM\Site grabber\<site> for page links, pages and
    /// SVGs; WinDM\Site grabber\GIFs & stickers\<site> for GIFs and stickers.
    pub fn grab_folder(&self, kind: &str, site: &str) -> PathBuf {
        self.grab_page_folder(kind, site, None)
    }

    /// T-4 (owner, 2026-12-29): one folder per grabbed page, WinDM\Site grabber\<site>\<page> (`site::page_folder`),
    /// so a second page of a site never meets the first one's files. `page` is the page's address or a page folder's
    /// name; None (or GIFs,
    /// which come from the add-on, not a page) = the site's folder as before.
    pub fn grab_page_folder(&self, kind: &str, site: &str, page: Option<&str>) -> PathBuf {
        let site: String = site.chars().map(|c| if r#"<>:"/\|?*"#.contains(c) || c.is_control() { '_' } else { c }).collect();
        let site = site.trim().trim_start_matches("www.").to_string();
        let site = if site.is_empty() { "other".to_string() } else { site };
        let base = self.windm_root().join(SITE_GRABBER);
        let dir = match page.filter(|p| !p.trim().is_empty()) {
            _ if matches!(kind, "GIFs" | "GIFs & Stickers") => base.join(GIFS_FOLDER).join(site),
            // A page's address, or the name of a page folder already there (a saved page's own view).
            Some(page) if page.contains("://") => base.join(site).join(crate::site::page_folder(page)),
            Some(page) => base.join(site).join(crate::site::page_name(page)),
            None => base.join(site),
        };
        let _ = std::fs::create_dir_all(&dir);
        dir
    }

    /// Download and upload speed of everything running, bytes/s.
    fn total_speed(&self) -> (f64, f64) {
        let tasks = self.tasks.locked();
        let down = tasks.iter().filter(|t| t.status == Status::Downloading).map(|t| t.speed).sum();
        let up = tasks.iter().filter(|t| matches!(t.status, Status::Downloading | Status::Seeding)).map(|t| t.up_speed).sum();
        (down, up)
    }

    /// Everything the speed panel shows.
    pub fn speed_stats(&self) -> crate::stats::SpeedStats {
        let (down, up) = self.total_speed();
        let mut out = self.stats.locked().snapshot(down, up);
        let tasks = self.tasks();
        out.downloads_running = tasks.iter().filter(|t| t.kind != Kind::Torrent && t.status == Status::Downloading).count();
        out.torrents_running = tasks.iter().filter(|t| t.kind == Kind::Torrent && matches!(t.status, Status::Downloading | Status::Seeding)).count();
        out.connections = tasks
            .iter()
            .filter(|t| t.status == Status::Downloading)
            .map(|t| match t.kind {
                Kind::Torrent => t.peers.unwrap_or(0) as usize + t.seeds.unwrap_or(0) as usize,
                Kind::File => t.connections.max(1),
                _ => 1,
            })
            .sum();
        let dir = self.settings().download_dir;
        out.limit_kbps = Self::limits_kbps(&self.settings()).0;
        out.free_space = crate::stats::free_space(&dir);
        out.download_dir = dir.display().to_string();
        out
    }

    pub fn app_handle(&self) -> AppHandle {
        self.app.clone()
    }

    pub fn tasks(&self) -> Vec<Task> {
        self.tasks.locked().clone()
    }

    pub fn set_hidden(&self, id: &str, hidden: bool) {
        self.update(id, |t| t.hidden = hidden);
        self.save();
    }

    /// What WinDM's windows show: every download except those whose Download file window is still open.
    pub fn visible_tasks(&self) -> Vec<Task> {
        self.tasks.locked().iter().filter(|t| !t.hidden).cloned().collect()
    }

    /// The Download file window was answered for a download that started in the background (FEEDBACK #2).
    /// "start": keep it (a new name or folder starts it again there, or moves it when already finished);
    /// "later": pause it into `queue`; "cancel": delete it and its part file (owner, 2026-11-25).
    pub fn answer_prestarted(self: &Arc<Self>, id: &str, action: &str, name: Option<String>, directory: Option<PathBuf>, queue: Option<String>) -> Result<Task, String> {
        let t = self.task(id).ok_or("Download not found")?;
        if action == "cancel" {
            self.remove(id, true);
            return Ok(t);
        }
        let name = name.map(|n| n.trim().to_string()).filter(|n| !n.is_empty() && *n != t.file_name);
        let dir = directory.filter(|d| Some(d.as_path()) != t.path.parent());
        if name.is_some() || dir.is_some() {
            let folder = dir.clone().unwrap_or_else(|| t.path.parent().map(PathBuf::from).unwrap_or_default());
            if t.status == Status::Completed {
                let to = self.output_path(&windm_core::ipc::clean_file_name(name.as_deref().unwrap_or(&t.file_name)), &t.url, Some(folder.clone()));
                if std::fs::rename(&t.path, &to).is_err() {
                    std::fs::copy(&t.path, &to).map_err(|e| e.to_string())?;
                    let _ = std::fs::remove_file(&t.path);
                }
                self.update(id, |x| {
                    x.file_name = to.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                    x.path = to.clone();
                });
            } else {
                // Not finished: start again under the new name / folder (the few bytes so far are dropped).
                let session = self.session_of(id);
                self.remove(id, true);
                let new = self.add_with_session(t.url.clone(), Some(name.unwrap_or(t.file_name.clone())), Some(folder), action == "start", queue.clone(), session);
                self.update(&new.id, |x| x.speed_limit_kbps = t.speed_limit_kbps);
                self.save();
                return self.task(&new.id).ok_or_else(|| "Download not found".into());
            }
        }
        if action == "later" {
            self.pause(id);
            self.update(id, |x| {
                x.queue = queue.clone();
                if x.status == Status::Queued {
                    x.status = Status::Paused;
                }
            });
        }
        self.update(id, |x| x.hidden = false);
        self.save();
        if action == "start" {
            self.limit_check(id); // shown now that it's in the list (it was hidden while its window asked)
        }
        self.task(id).ok_or_else(|| "Download not found".into())
    }

    pub fn task(&self, id: &str) -> Option<Task> {
        self.tasks.locked().iter().find(|t| t.id == id).cloned()
    }

    pub fn settings(&self) -> Settings {
        self.settings.locked().clone()
    }

    pub fn set_settings(self: &Arc<Self>, mut s: Settings) {
        s.proxy_url = keep_good_proxy_url(&self.settings().proxy_url, std::mem::take(&mut s.proxy_url)); // fix 14
        s.download_dir = keep_good_download_dir(&self.settings().download_dir, std::mem::take(&mut s.download_dir)); // 6.03
        s.connections = s.connections.clamp(1, 32);
        s.connections_per_server = s.connections_per_server.clamp(1, 64);
        self.servers.set_default(s.connections_per_server);
        s.max_concurrent = s.max_concurrent.clamp(1, 50); // one limit for downloads and torrents, 1–50 (owner)
        s.server_wait_secs = s.server_wait_secs.clamp(5, 600);
        s.torrent_port = s.torrent_port.max(1024);
        s.torrent_peer_limit = s.torrent_peer_limit.clamp(10, 2000);
        // Written at once (a few registry values), so the next check of Windows' Startup list already sees it.
        if self.settings().start_with_windows != s.start_with_windows {
            crate::pcside::set_start_with_windows(s.start_with_windows);
        }
        let sweep = self.settings().remove_finished != s.remove_finished;
        // "Right away" counts from when it's picked: the finished downloads already in the list stay (found in the
        // round-3 test, 2026-11-30: picking it emptied the owner's finished list at once).
        if sweep && s.remove_finished == "now" {
            REMOVE_NOW_SINCE.store(now_ms(), std::sync::atomic::Ordering::Relaxed);
        }
        {
            let mut g = self.settings.locked();
            write_json("settings.json", &s);
            *g = s.clone();
        }
        set_proxy(&s);
        crate::aria2::apply(&self.app);
        self.apply_limits();
        self.over_limit_wait();
        self.schedule();
        self.ensure_folders();
        if sweep {
            self.sweep_finished();
        }
    }

    /// Settings › Remove from the list: finished downloads leave the list (their files stay) right away, after a day
    /// or after a week. One still showing "Download complete" waits until that window is closed. "Right away" only
    /// takes downloads that finished after it was picked (or since WinDM started, when it was already on).
    pub fn sweep_finished(&self) {
        let mode = self.settings().remove_finished;
        let keep_ms: u64 = match mode.as_str() {
            "now" => 0,
            "day" => 24 * 3600 * 1000,
            "week" => 7 * 24 * 3600 * 1000,
            _ => return,
        };
        let since = if mode == "now" { remove_now_since() } else { 0 };
        let now = now_ms();
        let old: Vec<String> = self
            .tasks()
            .into_iter()
            .filter(|t| t.status == Status::Completed && t.kind != Kind::Torrent && !t.hidden)
            .filter(|t| t.completed_at.is_some_and(|at| at >= since && now.saturating_sub(at) >= keep_ms))
            .filter(|t| tauri::Manager::get_webview_window(&self.app, &format!("dl-{}", t.id)).is_none())
            .map(|t| t.id)
            .collect();
        for id in old {
            self.remove(&id, false);
        }
    }

    /// Settings › When all downloads finish: once nothing downloads or waits any more after a download ended.
    pub(super) fn check_all_done(self: &Arc<Self>) {
        let action = self.settings().all_done_action;
        if action == "nothing" || self.tasks().iter().any(|t| matches!(t.status, Status::Downloading | Status::Queued)) {
            return;
        }
        self.pending_action("All downloads finished".into(), &action);
    }

    /// "Downloads at the same time" lowered while more run (owner, 2026-11-29: pause the extra ones): the newest
    /// running downloads outside a running queue go back to Waiting and continue by themselves when a place is free.
    /// Stopping a file takes a moment (it saves where it was), so each is put back in line once it has stopped.
    fn over_limit_wait(self: &Arc<Self>) {
        let max = self.settings().max_concurrent.max(1);
        let running: Vec<String> = self.queues().into_iter().filter(|q| q.running).map(|q| q.id).collect();
        let mut busy: Vec<Task> = self
            .tasks()
            .into_iter()
            .filter(|t| t.status == Status::Downloading && !t.queue.as_ref().is_some_and(|q| running.contains(q)))
            .collect();
        if busy.len() <= max {
            return;
        }
        let n = busy.len() - max;
        busy.sort_by_key(|t| std::cmp::Reverse(t.added_at));
        let extra: Vec<String> = busy.into_iter().take(n).map(|t| t.id).collect();
        for id in &extra {
            self.pause(id);
        }
        let engine = self.clone();
        tauri::async_runtime::spawn(async move {
            let mut left = extra;
            for _ in 0..100 {
                left.retain(|id| match engine.task(id) {
                    Some(t) if t.status == Status::Paused => {
                        engine.resume(id); // Paused → Waiting; the limit is full, so it waits for its turn
                        false
                    }
                    Some(t) => t.status == Status::Downloading, // still stopping
                    None => false,
                });
                if left.is_empty() {
                    return;
                }
                tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            }
        });
    }

    /// `<Download folder>\WinDM`: everything WinDM saves goes in here (owner, 2026-11-28).
    pub fn windm_root(&self) -> PathBuf {
        self.settings().download_dir.join("WinDM")
    }

    /// The owner's folder layout, made at start and whenever the download folder changes, and kept even when empty:
    /// WinDM\{Video, Music, Compressed, Programs, Documents, Images, Other}, WinDM\Torrents, WinDM\Site grabber
    /// (+ GIFs & stickers). No Downloader level since 2026-12-28 (owner); files already in WinDM\Downloader\… stay
    /// there and keep working (each download keeps its own path), and that folder isn't made any more.
    pub fn ensure_folders(&self) {
        let root = self.windm_root();
        for c in ["Video", "Music", "Compressed", "Programs", "Documents", "Images", "Other"] {
            let _ = std::fs::create_dir_all(root.join(c));
        }
        let _ = std::fs::create_dir_all(root.join("Torrents"));
        let _ = std::fs::create_dir_all(root.join(SITE_GRABBER).join(GIFS_FOLDER));
    }

    fn changed(&self) {
        self.dirty.store(true, Ordering::Release);
    }

    /// Copies the list under the lock and writes it after, so downloads and the UI don't wait for the disk (M5).
    fn save(&self) {
        let _one = SAVING_TASKS.locked();
        let tasks = self.tasks.locked().clone();
        if let Ok(bytes) = serde_json::to_vec_pretty(&tasks) {
            write_bytes("tasks.json", &bytes);
        }
        self.changed();
    }

    /// Settings › Start with Windows shows what Windows › Settings › Apps › Startup says (#22). Returns the new settings
    /// when they changed, for the open windows.
    pub fn follow_windows_startup(&self) -> Option<Settings> {
        let on = crate::pcside::starts_with_windows()?;
        if self.settings().start_with_windows == on {
            return None;
        }
        self.update_settings(|s| s.start_with_windows = on);
        Some(self.settings())
    }

    /// Changes settings under their lock and saves them, so two changes at the same time can't undo each other
    /// (the daily yt-dlp update used to write an older copy over the owner's change, M5).
    pub(super) fn update_settings(&self, f: impl FnOnce(&mut Settings)) {
        let mut g = self.settings.locked();
        f(&mut g);
        write_json("settings.json", &*g);
    }

    /// Where a new download goes: the given folder (or the default folder,
    /// plus a category subfolder when that setting is on), with " (n)"
    /// added if the name is already taken on disk or by another task.
    /// The default folder for a new download: the download folder, plus a
    /// subfolder by type, site or date when Settings says so.
    /// Always by type since 2026-11-28 (owner: the "Sort into folders" setting is gone): WinDM\<type> (owner,
    /// 2026-12-28: no Downloader level), torrents in WinDM\Torrents.
    pub fn sorted_dir(&self, category_dir: &str, _url: &str) -> PathBuf {
        type_dir(&self.windm_root(), category_dir)
    }

    /// A new file download's name already in its folder (pop-ups plan part 4): (that file, the free "name (1)" one).
    /// A file an unfinished download in the list is writing doesn't count (it is that download's own file).
    pub fn existing_file(&self, file_name: Option<String>, url: &str, directory: Option<PathBuf>) -> Option<(PathBuf, PathBuf)> {
        self.existing_file_except(file_name, url, directory, None)
    }

    /// The same, leaving out the file of `except`: the download a browser window already started in the background
    /// (its own file is never "already there"; Edge add-on test 2026-11-29, Skip used to delete it).
    pub fn existing_file_except(&self, file_name: Option<String>, url: &str, directory: Option<PathBuf>, except: Option<&str>) -> Option<(PathBuf, PathBuf)> {
        let (url, file_name) = crate::site::gif_version(url, file_name);
        let name = windm_core::ipc::clean_file_name(&file_name.filter(|n| !n.trim().is_empty()).unwrap_or_else(|| windm_core::guess_filename(&url)));
        let dir = directory.clone().unwrap_or_else(|| self.sorted_dir(category_folder(category_of(&name)), &url));
        let exact = dir.join(windm_core::ipc::fit_name(&dir, &name, 0));
        let busy = self.tasks.locked().iter().any(|t| t.path == exact && (t.status != Status::Completed || Some(t.id.as_str()) == except));
        if !exact.is_file() || busy {
            return None;
        }
        Some((exact, self.output_path_except(&name, &url, directory, except)))
    }

    /// "Overwrite the old file": the new download keeps its free name and takes the old file's place when it's done.
    pub fn replace_when_done(&self, id: &str, old: Option<PathBuf>) {
        if let Some(old) = old {
            self.update(id, |t| t.replaces = Some(old));
            self.save();
        }
    }

    fn output_path(&self, file_name: &str, url: &str, directory: Option<PathBuf>) -> PathBuf {
        self.output_path_except(file_name, url, directory, None)
    }

    /// The free name, counting `except`'s own path as free (it keeps that name when it is answered).
    fn output_path_except(&self, file_name: &str, url: &str, directory: Option<PathBuf>, except: Option<&str>) -> PathBuf {
        let clean = windm_core::ipc::clean_file_name(file_name);
        let file_name = clean.as_str();
        let dir = directory.unwrap_or_else(|| self.sorted_dir(category_folder(category_of(file_name)), url));
        let tasks = self.tasks.locked();
        let own = |p: &Path| except.is_some_and(|id| tasks.iter().any(|t| t.id == id && t.path == p));
        let taken = |p: &Path| !own(p) && (p.exists() || tasks.iter().any(|t| t.path == p));
        // T-16 (b): a name too long for the folder on Windows is shortened (its ending kept), " (n)" fits after it.
        let mut path = dir.join(windm_core::ipc::fit_name(&dir, file_name, 0));
        let mut n = 1;
        while taken(&path) {
            let room = format!(" ({n})").len();
            path = dir.join(windm_core::ipc::numbered_name(&windm_core::ipc::fit_name(&dir, file_name, room), n));
            n += 1;
        }
        path
    }

    #[allow(clippy::too_many_arguments)]
    pub fn add(
        self: &Arc<Self>,
        url: String,
        file_name: Option<String>,
        directory: Option<PathBuf>,
        connections: Option<usize>,
        start: bool,
        queue: Option<String>,
        checksum: Option<String>,
    ) -> Task {
        self.add_marked(url, file_name, directory, connections, start, queue, checksum, false)
    }

    /// `add`, with T-3's Site grabber mark (`grabber`): set before the download is scheduled.
    #[allow(clippy::too_many_arguments)]
    pub fn add_marked(
        self: &Arc<Self>,
        url: String,
        file_name: Option<String>,
        directory: Option<PathBuf>,
        connections: Option<usize>,
        start: bool,
        queue: Option<String>,
        checksum: Option<String>,
        grabber: bool,
    ) -> Task {
        // A Giphy WebP is saved as its GIF version, whichever way it arrives (GIF button, browser download, pasted
        // link), so Copy pastes a moving GIF in chat apps (v1.8 test #78, FEEDBACK #99).
        let (url, file_name) = crate::site::gif_version(&url, file_name);
        // A login written in the link stays in memory, not in the saved list (Round K).
        let (url, link_login) = crate::remote::split_login(&url);
        let name = windm_core::ipc::clean_file_name(&file_name.filter(|n| !n.trim().is_empty()).unwrap_or_else(|| windm_core::guess_filename(&url)));
        let site_limit = host_of(&url).and_then(|h| self.settings().site_limits.get(&h).copied()).unwrap_or(0);
        let path = self.output_path(&name, &url, directory);
        let task = Task {
            id: uuid::Uuid::new_v4().to_string(),
            kind: Kind::File,
            quality: None,
            thumbnail: None,
            source: None,
            stage: None,
            items: None,
            info_hash: None,
            uploaded: 0,
            up_speed: 0.0,
            peers: None,
            seeds: None,
            peers_seen: None,
            url,
            file_name: path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or(name.clone()),
            category: category_of(&name).to_string(),
            path,
            status: if start { Status::Queued } else { Status::Paused },
            downloaded: 0,
            total: None,
            speed: 0.0,
            error: None,
            connections: connections.unwrap_or_else(|| self.settings().connections).clamp(1, 32),
            added_at: now_ms(),
            completed_at: None,
            queue: if start { None } else { queue },
            speed_limit_kbps: site_limit,
            open_when_done: false,
            reveal_when_done: false,
            shutdown_when_done: false,
            clip: None,
            subs: None,
            format: None,
            checksum: checksum.map(|c| c.trim().to_string()).filter(|c| !c.is_empty()),
            post: None,
            seed_secs: 0,
            streams: None,
            hidden: false,
            number: None,
            song: None,
            video_name: None,
            replaces: None,
            transcript: false,
            grabber,
        };
        if let Some(login) = link_login {
            self.logins.locked().insert(task.id.clone(), login);
        }
        self.tasks.locked().push(task.clone());
        self.save();
        self.schedule();
        if start {
            self.download_started();
            self.limit_check(&task.id);
        }
        task
    }

    /// Where a video or song would be saved and under which name (pop-ups plan part 4): (folder, name without
    /// extension, extension). None when the name can't be known beforehand (lookup failed, "Keep as is" audio).
    pub async fn video_target(&self, url: &str, quality: &str, extras: &crate::media::VideoExtras, directory: Option<PathBuf>) -> Option<(PathBuf, String, String)> {
        let ext = crate::media::video_ext(quality, extras.format.as_deref())?;
        let dir = directory.unwrap_or_else(|| self.sorted_dir(if quality.starts_with("audio") { "Music" } else { "Video" }, url));
        let info = match extras.song {
            Some(_) => None,
            None => {
                // One cache file per address (kept 4 h like every lookup), not a new one each time Start is pressed.
                use std::hash::{Hash, Hasher};
                let mut h = std::collections::hash_map::DefaultHasher::new();
                url.hash(&mut h);
                crate::media::lookup(url, &data_dir().join("cache").join(format!("lookup-{:016x}.info.json", h.finish()))).await
            }
        };
        let base = crate::media::video_base(info.as_ref(), extras.number, extras.song.as_ref())?;
        Some((dir, base, ext.to_string()))
    }

    /// "Audio only" without a format of its own gets Settings › Music format (owner's default MP3).
    pub fn music_default(&self, quality: &str, mut extras: crate::media::VideoExtras) -> crate::media::VideoExtras {
        if quality.starts_with("audio") && extras.format.as_deref().is_none_or(str::is_empty) {
            extras.format = Some(self.settings().music_format);
        }
        extras
    }

    /// A video (yt-dlp) or social (gallery-dl) download. `title` names the
    /// row until the real file name is known.
    pub fn add_media(
        self: &Arc<Self>,
        kind: Kind,
        url: String,
        quality: String,
        title: Option<String>,
        thumbnail: Option<String>,
        source: Option<String>,
        directory: Option<PathBuf>,
        start: bool,
        queue: Option<String>,
        extras: crate::media::VideoExtras,
    ) -> Task {
        let dir = directory.unwrap_or_else(|| self.sorted_dir(if quality.starts_with("audio") { "Music" } else { "Video" }, &url));
        // Overwrite: download as "name (1)" and take the old file's place when done (owner, 2026-11-28).
        let mut video_name = extras.name.filter(|n| !n.trim().is_empty());
        let mut replaces = None;
        if let (true, Some(base), Some(ext)) = (extras.overwrite, video_name.clone(), crate::media::video_ext(&quality, extras.format.as_deref())) {
            let old = dir.join(format!("{base}.{ext}"));
            if old.is_file() {
                video_name = Some(crate::media::free_stem(&dir, &base, ext));
                replaces = Some(old);
            }
        }
        let fallback = url.split("://").nth(1).unwrap_or(&url).trim_end_matches('/').to_string();
        let task = Task {
            id: uuid::Uuid::new_v4().to_string(),
            kind,
            category: if kind == Kind::Video { if quality.starts_with("audio") { "music" } else { "video" } } else { "social" }.to_string(),
            quality: Some(quality),
            thumbnail,
            source,
            stage: None,
            items: None,
            info_hash: None,
            uploaded: 0,
            up_speed: 0.0,
            peers: None,
            seeds: None,
            peers_seen: None,
            file_name: title.filter(|t| !t.trim().is_empty()).unwrap_or(fallback),
            url,
            path: dir,
            status: if start { Status::Queued } else { Status::Paused },
            downloaded: 0,
            total: extras.size,
            speed: 0.0,
            error: None,
            connections: 1,
            added_at: now_ms(),
            completed_at: None,
            queue: if start { None } else { queue },
            speed_limit_kbps: 0,
            open_when_done: false,
            reveal_when_done: false,
            shutdown_when_done: false,
            clip: extras.clip.filter(|c| !c.trim().is_empty()),
            subs: extras.subs.filter(|c| !c.trim().is_empty()),
            format: extras.format.filter(|c| !c.trim().is_empty()),
            checksum: None,
            post: None,
            seed_secs: 0,
            streams: extras.streams.filter(|s| !s.is_empty()),
            hidden: false,
            number: extras.number,
            song: extras.song,
            video_name,
            replaces,
            transcript: extras.transcript,
            grabber: false,
        };
        self.keep_page_session(&task);
        self.tasks.locked().push(task.clone());
        self.save();
        self.schedule();
        if start {
            self.download_started();
            self.limit_check(&task.id);
        }
        task
    }

    /// Shows `SERVER_BUSY` while a download waits for one of its site's connections.
    fn busy_hook(self: &Arc<Self>, id: &str) -> windm_core::OnBusy {
        let (engine, id) = (self.clone(), id.to_string());
        windm_core::OnBusy(Arc::new(move || {
            engine.update(&id, |t| {
                t.speed = 0.0;
                t.stage = Some(SERVER_BUSY.into());
            });
        }))
    }

    /// Shows "Waiting for the network… trying again in N s" while a dropped connection is retried (FEEDBACK #45).
    /// Q-4 (owner, 2026-12-28): N counts down once a second until the next try; it stops as soon as the row says
    /// anything else (the download went on, was paused, or a newer wait began).
    fn wait_hook(self: &Arc<Self>, id: &str) -> windm_core::OnWait {
        let (engine, id) = (self.clone(), id.to_string());
        windm_core::OnWait(Arc::new(move |d: Duration| {
            let start = std::time::Instant::now();
            let mut shown = retry_words(d.as_secs().max(1));
            engine.update(&id, |t| {
                t.speed = 0.0;
                t.stage = Some(shown.clone());
            });
            let (engine, id) = (engine.clone(), id.clone());
            std::thread::spawn(move || loop {
                std::thread::sleep(Duration::from_secs(1));
                let left = d.saturating_sub(start.elapsed()).as_secs_f64().ceil() as u64;
                if left == 0 {
                    break;
                }
                let next = retry_words(left);
                let still = engine.tasks.locked().iter().any(|t| t.id == id && t.stage.as_deref() == Some(shown.as_str()));
                if !still {
                    break;
                }
                if next != shown {
                    engine.update(&id, |t| {
                        if t.stage.as_deref() == Some(shown.as_str()) {
                            t.stage = Some(next.clone());
                        }
                    });
                    shown = next;
                }
            });
        }))
    }

    fn update(&self, id: &str, f: impl FnOnce(&mut Task)) {
        if let Some(t) = self.tasks.locked().iter_mut().find(|t| t.id == id) {
            f(t);
        }
        self.changed();
    }

    /// Fetch any missing tools, reporting progress on the task's row.
    /// A YouTube download failed with an error a newer yt-dlp may fix: update yt-dlp, at most once a day and only
    /// with Settings › Video tools › Update automatically on. `true` = updated, so the download is worth one more try.
    pub async fn update_ytdlp_after_failure(&self, id: &str) -> bool {
        let today = chrono::Local::now().format("%Y-%m-%d").to_string();
        let _guard = self.tools_lock.lock().await;
        let _updating = self.update_lock.lock().await;
        let s = self.settings();
        // Another video still running holds yt-dlp.exe, so it can't be replaced now: the last of them to fail updates
        // (the day is only used up by an update that ran, review v1.9.19).
        if !crate::tools::MANAGED || !s.tools_auto_update || s.ytdlp_fix_updated == today || crate::tools::exe(crate::tools::Tool::YtDlp).is_none() || self.videos_running(Some(id)) {
            return false;
        }
        let ok = crate::media::update_ytdlp().await.is_ok();
        if ok {
            self.update_settings(|s| {
                s.ytdlp_fix_updated = today.clone();
                s.ytdlp_updated = today;
            });
        }
        ok
    }

    /// A video or social download is running (other than `except`): yt-dlp / Deno are in use.
    /// Any download (file, video or torrent) still downloading: an app update waits for it (owner: "never during a
    /// download"). Seeding torrents don't count.
    pub fn downloads_running(&self) -> bool {
        self.tasks.locked().iter().any(|t| t.status == Status::Downloading)
    }

    pub fn videos_running(&self, except: Option<&str>) -> bool {
        let active: Vec<String> = self.active.locked().keys().filter(|k| Some(k.as_str()) != except).cloned().collect();
        let tasks = self.tasks.locked();
        tasks.iter().any(|t| matches!(t.kind, Kind::Video | Kind::Social) && active.contains(&t.id))
    }

    pub async fn ensure_tools(&self, needed: &[crate::tools::Tool], task_id: Option<&str>) -> Result<(), String> {
        if needed.iter().all(|&t| crate::tools::exe(t).is_some()) {
            let _updating = self.update_lock.lock().await;
            return Ok(());
        }
        // Off the waiting list however this ends, also when the download is paused while it waits (the future is
        // dropped then, `run_media`).
        struct Waiting<'a>(&'a Engine, String);
        impl Drop for Waiting<'_> {
            fn drop(&mut self) {
                let mut w = self.0.tool_waiters.locked();
                if let Some(i) = w.iter().position(|x| *x == self.1) {
                    w.remove(i);
                }
            }
        }
        let _waiting = task_id.map(|id| {
            self.tool_waiters.locked().push(id.to_string());
            self.update(id, |t| t.stage = Some("Getting the video tools (first use only)".into()));
            Waiting(self, id.to_string())
        });
        self.fetch_tools(needed).await
    }

    /// How the video tools download: Connections per file and Connections per server like a file download.
    fn tool_options(&self) -> windm_core::DownloadOptions {
        let mut opts = windm_core::DownloadOptions::default();
        opts.max_connections = self.settings().connections.max(1);
        opts.servers = Some(self.servers.clone());
        opts
    }

    async fn fetch_tools(&self, needed: &[crate::tools::Tool]) -> Result<(), String> {
        let _guard = self.tools_lock.lock().await;
        for &tool in needed {
            if crate::tools::exe(tool).is_some() {
                continue;
            }
            let label = format!("Getting {} (first use only)", tool.label());
            let app = self.app.clone();
            let name = tool.name();
            let show = |done: u64, total: Option<u64>| {
                let _ = app.emit("tools-progress", (name, done, total));
                let ids = self.tool_waiters.locked().clone();
                for id in ids {
                    self.update(&id, |t| {
                        t.stage = Some(label.clone());
                        t.downloaded = done;
                        t.total = total;
                    });
                }
            };
            show(0, None);
            if let Err(e) = crate::tools::install(tool, &self.tool_options(), &show).await {
                // "failed": the download window drops its progress line and offers "Get them now" again.
                let _ = self.app.emit("tools-progress", ("failed", 0u64, None::<u64>));
                return Err(e);
            }
        }
        let _ = self.app.emit("tools-progress", ("", 0u64, None::<u64>));
        Ok(())
    }

    pub fn resume(self: &Arc<Self>, id: &str) {
        if let Some(t) = self.task(id).filter(|t| t.kind == Kind::Torrent) {
            if t.status == Status::Completed {
                // "Start seeding" on a finished torrent.
                self.update(id, |t| {
                    t.status = Status::Seeding;
                    t.error = None;
                });
                self.save();
                let engine = self.clone();
                tauri::async_runtime::spawn(async move { engine.torrent_start(&t).await });
                return;
            }
            if matches!(t.status, Status::Paused | Status::Failed) && self.queues().iter().any(|q| q.running && t.queue.as_ref() == Some(&q.id)) {
                // Its queue is running: it waits for the queue's turn like a file (`schedule`).
                self.update(id, |t| {
                    t.status = Status::Queued;
                    t.error = None;
                });
                self.download_started();
                self.save();
                self.schedule();
                return;
            }
            if matches!(t.status, Status::Paused | Status::Failed) {
                let status = self.torrent_start_status();
                self.update(id, |t| {
                    t.status = status;
                    t.error = None;
                });
                self.download_started();
                self.save();
                if status == Status::Downloading {
                    let engine = self.clone();
                    tauri::async_runtime::spawn(async move { engine.torrent_start(&t).await });
                }
            }
            return;
        }
        let mut tasks = self.tasks.locked();
        let mut resumed = false;
        if let Some(t) = tasks.iter_mut().find(|t| t.id == id) {
            if matches!(t.status, Status::Paused | Status::Failed) {
                runners::note_failed_join(t);
                t.status = Status::Queued;
                t.error = None;
                resumed = true;
            }
        }
        drop(tasks);
        if resumed {
            self.download_started();
        }
        self.save();
        self.schedule();
    }

    /// Rename a finished download's file (right-click > Rename, F2), in the same folder.
    pub fn rename_task(&self, id: &str, name: &str) -> Result<(), String> {
        let clean: String = name.trim().chars().map(|c| if r#"<>:"/\|?*"#.contains(c) || c.is_control() { '_' } else { c }).collect();
        if clean.is_empty() || clean == "." || clean == ".." {
            return Err(NO_FILE_NAME.into());
        }
        let t = self.task(id).ok_or("Download not found")?;
        if t.status != Status::Completed {
            return Err("Only finished downloads can be renamed".into());
        }
        let to = t.path.parent().ok_or("No folder")?.join(&clean);
        if to.exists() {
            return Err(NAME_TAKEN.into());
        }
        std::fs::rename(&t.path, &to).map_err(|e| e.to_string())?;
        self.update(id, |t| {
            t.path = to.clone();
            t.file_name = clean.clone();
        });
        self.save();
        Ok(())
    }

    pub fn pause(self: &Arc<Self>, id: &str) {
        if let Some(t) = self.task(id).filter(|t| t.kind == Kind::Torrent) {
            // Pausing a seeding torrent is "Stop seeding": it's done.
            let new = match t.status {
                Status::Seeding => Status::Completed,
                Status::Downloading | Status::Queued => Status::Paused,
                _ => return,
            };
            self.update(id, |t| {
                t.status = new;
                torrent_at_rest(t);
                t.stage = None; // "Finding peers" stayed on a stopped torrent
            });
            self.save();
            if let Some(hash) = t.info_hash.clone() {
                let tor = self.torrents.clone();
                tauri::async_runtime::spawn(async move {
                    let _ = tor.pause(&hash).await;
                });
            }
            // A torrent stopped: the next waiting download gets its slot; a queue's next item gets its turn, or the
            // queue ends (owner's v1.9.10 test).
            if let Some(q) = &t.queue {
                self.check_queue_done(q);
            }
            self.schedule();
            return;
        }
        if let Some(token) = self.active.locked().get(id) {
            token.cancel(); // the running task saves its checkpoint and reports Paused
            return;
        }
        let mut tasks = self.tasks.locked();
        if let Some(t) = tasks.iter_mut().find(|t| t.id == id && t.status == Status::Queued) {
            t.status = Status::Paused;
        }
        drop(tasks);
        self.save();
    }

    pub fn pause_all(self: &Arc<Self>) {
        let ids: Vec<String> = self.tasks().into_iter().filter(|t| matches!(t.status, Status::Queued | Status::Downloading)).map(|t| t.id).collect();
        for id in ids {
            self.pause(&id);
        }
    }

    pub fn resume_all(self: &Arc<Self>) {
        let ids: Vec<String> = self.tasks().into_iter().filter(|t| matches!(t.status, Status::Paused | Status::Failed)).map(|t| t.id).collect();
        for id in ids {
            self.resume(&id);
        }
    }

    pub fn remove(&self, id: &str, delete_file: bool) {
        self.drop_session(id);
        if let Some(token) = self.active.locked().remove(id) {
            token.cancel();
        }
        let removed = {
            let mut tasks = self.tasks.locked();
            let pos = tasks.iter().position(|t| t.id == id);
            pos.map(|i| tasks.remove(i))
        };
        if let Some(t) = removed.as_ref().filter(|t| t.kind == Kind::Torrent) {
            if let Some(hash) = t.info_hash.clone() {
                let tor = self.torrents.clone();
                // Deleted with its files: the saved .torrent goes too (owner, 2026-11-28: nothing left behind).
                if delete_file {
                    let _ = std::fs::remove_file(Self::torrents_dir().join(format!("{hash}.torrent")));
                }
                // The torrent library removes the folder it saved into when it empties it: for a torrent saved straight
                // into WinDM\Torrents that is the Torrents folder itself, which must stay (owner, 2026-11-28). Made again.
                let root = self.windm_root();
                tauri::async_runtime::spawn(async move {
                    let _ = tor.remove(&hash, delete_file).await;
                    let _ = std::fs::create_dir_all(root.join("Torrents"));
                });
            }
        }
        // A video's work folder (yt-dlp's parts and temp files): always when unfinished, and when a finished one is
        // deleted with its file (anything yt-dlp left there goes too).
        if let Some(t) = removed.as_ref().filter(|t| matches!(t.kind, Kind::Video | Kind::Social) && (t.status != Status::Completed || delete_file)) {
            let folder = if t.path.is_dir() { t.path.clone() } else { t.path.parent().map(Path::to_path_buf).unwrap_or_default() };
            let id = t.id.clone();
            tauri::async_runtime::spawn(async move {
                tokio::time::sleep(Duration::from_millis(800)).await; // let the cancelled run close its files
                remove_video_work(&folder, &id);
            });
        }
        // A finished video's path is its file. Without this, "Delete with the file" and Cancel on a Download video
        // window whose background download had already finished both left the file behind (v1.9.6 test).
        if let Some(t) = removed.as_ref().filter(|t| delete_file && matches!(t.kind, Kind::Video | Kind::Social) && t.status == Status::Completed && t.path.is_file()) {
            let _ = std::fs::remove_file(&t.path);
        }
        if let Some(t) = removed {
            if t.kind == Kind::File && (delete_file || t.status != Status::Completed) {
                // An unfinished part file is useless without its task.
                let path = t.path.clone();
                tauri::async_runtime::spawn(async move {
                    tokio::time::sleep(Duration::from_millis(800)).await; // let the cancelled task close the file
                    let unfinished = DownloadState::state_path_for(&path).exists();
                    remove_part(&path);
                    if delete_file || unfinished {
                        let _ = std::fs::remove_file(&path);
                    }
                });
            }
        }
        self.save();
    }

    // ------------------------------------------------------------ queues

    /// NEXT_CHANGES 22: the Download video window's "Also download the transcript" for a video that already started
    /// hidden at the page's pick. One that has finished meanwhile gets its transcript now.
    pub fn set_transcript(self: &Arc<Self>, id: &str, on: bool) {
        self.update(id, |t| t.transcript = on);
        if let Some(t) = self.task(id).filter(|t| on && t.kind == Kind::Video && t.status == Status::Completed) {
            let engine = self.clone();
            let id = id.to_string();
            tauri::async_runtime::spawn(async move {
                let cookies = engine.yt_cookies_for(&t.url).or_else(|| engine.restore_page_session(&t));
                engine.save_transcript_for(&id, cookies.as_deref(), &CancellationToken::new()).await;
            });
        }
    }

    /// Give a stopped download a new address (an expired or moved link). The
    /// downloaded part is kept when the server still has the same file.
    pub fn set_url(&self, id: &str, url: &str) -> Result<(), String> {
        let task = self.task(id).ok_or("Download not found")?;
        if matches!(task.status, Status::Downloading | Status::Queued) {
            return Err("Stop the download first".into());
        }
        // Fix 3.07: "x" was saved and Resume then failed with "network error".
        crate::links::check_file_link(url)?;
        if let Ok(Some(mut state)) = DownloadState::load(&task.path) {
            state.url = url.to_string();
            state.save().map_err(|e| e.to_string())?;
        }
        self.update(id, |t| {
            t.url = url.to_string();
            t.error = None;
        });
        self.save();
        Ok(())
    }

    /// The connections of a file download, read from its resume checkpoint.
    pub fn segments(&self, id: &str) -> Option<Segments> {
        let task = self.task(id)?;
        if task.kind != Kind::File {
            return None;
        }
        let state = DownloadState::load(&task.path).ok().flatten()?;
        Some(Segments {
            supports_range: state.supports_range,
            total: state.total_size,
            segments: state.segments.iter().map(|g| SegmentView { start: g.start, end: g.end, downloaded: g.downloaded }).collect(),
            active: state.active,
        })
    }

}

/// Bytes already downloaded (and the size) from an unfinished download's resume checkpoint, if it has one.
fn saved_progress(path: &std::path::Path) -> Option<(u64, Option<u64>)> {
    DownloadState::load(path).ok().flatten().map(|s| (s.total_downloaded(), s.total_size))
}

/// Settings sent by a window (fix 17): a decimal in a whole-number field rounds, and a value that still can't be used
/// keeps the old one; the other settings save either way (before, one decimal made every save fail).
pub fn settings_from_json(v: serde_json::Value, current: &Settings) -> Settings {
    if let Ok(s) = serde_json::from_value::<Settings>(v.clone()) {
        return s;
    }
    let (Some(sent), Ok(mut base)) = (v.as_object(), serde_json::to_value(current)) else {
        return current.clone();
    };
    for (key, value) in sent {
        let rounded = value.as_f64().filter(|f| f.fract() != 0.0).map(|f| {
            let f = f.round();
            if f >= 0.0 { serde_json::json!(f as u64) } else { serde_json::json!(f as i64) }
        });
        for candidate in std::iter::once(value.clone()).chain(rounded) {
            let mut next = base.clone();
            next[key.as_str()] = candidate;
            if serde_json::from_value::<Settings>(next.clone()).is_ok() {
                base = next;
                break;
            }
        }
    }
    serde_json::from_value(base).unwrap_or_else(|_| current.clone())
}

/// Why WinDM can't save downloads in `dir`, or None (6.03).
/// It makes WinDM's own folder in it (as saving it does) and writes a small file there, then removes the file.
pub fn download_dir_problem(dir: &Path) -> Option<String> {
    if dir.as_os_str().to_string_lossy().trim().is_empty() {
        return Some("Type a folder, or pick one with Browse.".into());
    }
    if !dir.is_absolute() {
        return Some("Type the folder's whole path, or pick one with Browse.".into());
    }
    folder_problem(&dir.join("WinDM"))
}

/// Why WinDM can't save files in `dir` (a whole path), or None: it makes the folder and writes a small file there,
/// then removes the file (6.03; also the Site grabber's Save to, 5.13).
pub fn folder_problem(dir: &Path) -> Option<String> {
    let probe = dir.join(".windm-write-check");
    let tried = std::fs::create_dir_all(dir).and_then(|_| std::fs::write(&probe, b""));
    let _ = std::fs::remove_file(&probe);
    tried.err().map(|e| format!("WinDM can't save files in this folder: {e}"))
}

/// A torrent that isn't running has no speeds and no peers. Stop, an error and a restart clear them (fix 4.06: the
/// list kept a stopped torrent's last Seeds and Peers, also after a restart, while its panel said 0).
pub(super) fn torrent_at_rest(t: &mut Task) {
    t.speed = 0.0;
    t.up_speed = 0.0;
    t.peers = None;
    t.seeds = None;
    t.peers_seen = None;
}

/// The download folder to save: a changed one only when WinDM can save files there (6.03, like the proxy in fix 14).
fn keep_good_download_dir(old: &Path, new: PathBuf) -> PathBuf {
    if new != old && download_dir_problem(&new).is_some() { old.to_path_buf() } else { new }
}

/// T-3: the Site grabber's finished files leave WinDM's list at the next start (nothing shows them any more); the files
/// stay on the PC. Unfinished and failed ones stay, so they can still be resumed or retried on the Site grabber page.
fn drop_finished_grabber_files(tasks: &mut Vec<Task>) {
    tasks.retain(|t| !(t.grabber && t.status == Status::Completed));
}

#[cfg(test)]
mod grabber_mark_tests {
    use super::*;

    fn row(id: &str, status: &str, grabber: Option<bool>) -> serde_json::Value {
        let mut v = serde_json::json!({ "id": id, "url": "https://example.com/a.png", "fileName": "a.png", "path": "a.png", "category": "images",
            "status": status, "downloaded": 0, "total": null, "error": null, "connections": 1, "addedAt": 1, "completedAt": null });
        if let Some(g) = grabber {
            v["grabber"] = g.into();
        }
        v
    }

    /// T-3: the Site grabber's mark is kept across restarts; downloads saved before it existed are no grabber files.
    #[test]
    fn t_3_the_grabber_mark_is_kept_and_old_rows_have_none() {
        let old: Task = serde_json::from_value(row("old", "paused", None)).unwrap();
        assert!(!old.grabber);
        assert!(serde_json::to_value(&old).unwrap().get("grabber").is_none(), "nothing new written for normal downloads");
        let marked: Task = serde_json::from_value(row("g", "paused", Some(true))).unwrap();
        let again: Task = serde_json::from_value(serde_json::to_value(&marked).unwrap()).unwrap();
        assert!(again.grabber);
    }

    /// T-3: at the next start finished grabber files leave the list; unfinished / failed ones and every normal download stay.
    #[test]
    fn t_3_finished_grabber_files_leave_the_list_at_start() {
        let mut tasks: Vec<Task> = [("a", "completed", Some(true)), ("b", "failed", Some(true)), ("c", "paused", Some(true)), ("d", "completed", None)]
            .into_iter()
            .map(|(id, st, g)| serde_json::from_value(row(id, st, g)).unwrap())
            .collect();
        drop_finished_grabber_files(&mut tasks);
        assert_eq!(tasks.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), ["b", "c", "d"]);
    }
}

#[cfg(test)]
mod empty_file_tests {
    use super::failed_file_check;

    /// 5.12: a site that sends an empty (0-byte) file: the download fails, and the empty file stayed in the folder,
    /// where the Site grabber counted it as saved.
    #[tokio::test]
    async fn fix_5_12_a_failed_empty_file_is_not_left_in_the_folder() {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/empty.png", l.local_addr().unwrap());
        std::thread::spawn(move || {
            for s in l.incoming().flatten() {
                use std::io::{Read, Write};
                let mut s = s;
                let mut buf = [0u8; 2048];
                let _ = s.read(&mut buf);
                let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
            }
        });
        let dir = crate::test_dir::TempDir::new("windm-5-12");
        let path = dir.join("empty.png");
        let client = reqwest::Client::new();
        let opts = windm_core::DownloadOptions::default();
        let done = windm_core::download(&client, &url, &path, &opts, tokio_util::sync::CancellationToken::new(), None).await.unwrap();
        assert!(matches!(done, windm_core::DownloadOutcome::Completed));
        assert!(path.is_file(), "the download core wrote the empty file");
        assert!(failed_file_check(&path).is_some_and(|w| w.contains("empty file")), "an empty file still fails");
        assert!(!path.exists(), "the failed empty file stayed in the folder");
        // A file with bytes that fails (a web page) is left as it is.
        let page = dir.join("page.zip");
        std::fs::write(&page, "<html><body>sign in</body></html>").unwrap();
        assert!(failed_file_check(&page).is_some());
        assert!(page.is_file());
        // A good file passes and stays.
        let good = dir.join("good.bin");
        std::fs::write(&good, [1u8, 2, 3]).unwrap();
        assert_eq!(failed_file_check(&good), None);
        assert!(good.is_file());
    }
}

#[cfg(test)]
mod download_dir_tests {
    use super::{download_dir_problem, keep_good_download_dir};
    use std::path::{Path, PathBuf};

    /// 6.03: an empty folder, one that isn't a whole path, or one WinDM can't write to was taken without a word, and
    /// every download then failed.
    #[test]
    fn fix_6_03_a_folder_windm_cant_save_in_is_refused() {
        let dir = crate::test_dir::TempDir::new("windm-6-03");
        let base = dir.to_path_buf();
        let file = base.join("a file, not a folder");
        std::fs::write(&file, b"x").unwrap();
        assert!(download_dir_problem(Path::new("")).is_some(), "empty");
        assert!(download_dir_problem(Path::new("no such <>|")).is_some(), "not a whole path");
        assert!(download_dir_problem(&file.join("below")).is_some(), "can't be made: a file is in the way");
        // A good folder, also one that is made now, is fine; nothing of the check is left in it.
        let new = base.join("new folder");
        assert_eq!(download_dir_problem(&new), None);
        assert_eq!(std::fs::read_dir(new.join("WinDM")).unwrap().count(), 0);
        // Saving: a changed bad folder keeps the old one; a good or unchanged one is taken.
        assert_eq!(keep_good_download_dir(&base, PathBuf::new()), base);
        assert_eq!(keep_good_download_dir(&base, file.join("below")), base);
        assert_eq!(keep_good_download_dir(&base, new.clone()), new);
    }
}

#[cfg(test)]
mod settings_json_tests {
    use super::{settings_from_json, Settings};

    fn sent(change: serde_json::Value) -> serde_json::Value {
        let mut v = serde_json::to_value(Settings::default()).unwrap();
        for (k, x) in change.as_object().unwrap() {
            v[k] = x.clone();
        }
        v
    }

    /// Q-9: a new install shows the welcome card; a settings file from before the card (no `welcomeDone`) doesn't.
    #[test]
    fn q9_welcome_card_only_on_a_new_install() {
        assert!(!Settings::default().welcome_done, "new install");
        let old: Settings = serde_json::from_value(serde_json::json!({ "connections": 8 })).unwrap();
        assert!(old.welcome_done, "settings written before the card");
        let saved: Settings = serde_json::from_value(serde_json::json!({ "welcomeDone": false })).unwrap();
        assert!(!saved.welcome_done, "a new install's own file keeps it off until the card is done");
    }

    /// Fix 17: a decimal in a whole-number field (here 3.5 downloads at once) rounds, and the rest still saves.
    #[test]
    fn fix_17_a_decimal_rounds_and_the_other_settings_still_save() {
        let s = settings_from_json(sent(serde_json::json!({ "maxConcurrent": 3.5, "retryMinutes": 2.4, "theme": "light" })), &Settings::default());
        assert_eq!(s.theme, "light", "one decimal stopped every other setting from saving");
        assert_eq!(s.max_concurrent, 4);
        assert_eq!(s.retry_minutes, 2);
    }

    /// Fix 17: a value that can't be used at all keeps the old one; the others save.
    #[test]
    fn fix_17_one_bad_setting_never_blocks_the_others() {
        let old = Settings::default();
        let s = settings_from_json(sent(serde_json::json!({ "connections": "lots", "torrentPort": -5, "rpcPort": 70000.2, "speedLimitKbps": 512 })), &old);
        assert_eq!(s.speed_limit_kbps, 512);
        assert_eq!(s.connections, old.connections);
        assert_eq!(s.torrent_port, old.torrent_port);
        assert_eq!(s.rpc_port, old.rpc_port);
    }

    /// Decimals stay where a setting has them (seed ratio).
    #[test]
    fn fix_17_decimal_settings_keep_their_decimals() {
        let s = settings_from_json(sent(serde_json::json!({ "seedRatio": 1.5 })), &Settings::default());
        assert_eq!(s.seed_ratio, 1.5);
    }
}

#[cfg(test)]
mod torrent_rest_tests {
    /// 4.06: a stopped torrent kept its last Seeds and Peers in the list (63, 2 (1280)), also after a restart.
    #[test]
    fn fix_4_06_a_stopped_torrent_has_no_seeds_or_peers() {
        let mut t: super::Task = serde_json::from_value(serde_json::json!({
            "id": "a", "kind": "torrent", "url": "magnet:?xt=urn:btih:00", "fileName": "x", "path": "x", "category": "torrent",
            "status": "paused", "downloaded": 1, "speed": 5.0, "upSpeed": 3.0, "error": null, "connections": 0, "addedAt": 0,
            "peers": 2, "seeds": 63, "peersSeen": 1280, "replaces": null
        }))
        .unwrap();
        super::torrent_at_rest(&mut t);
        assert_eq!((t.seeds, t.peers, t.peers_seen), (None, None, None));
        assert_eq!((t.speed, t.up_speed), (0.0, 0.0));
        assert_eq!(t.downloaded, 1, "progress stays");
    }
}

#[cfg(test)]
mod remove_now_tests {
    /// Fix 6: with "Remove from the list: Right away" already on, a restart must not empty the finished list:
    /// "Right away" counts from when WinDM started.
    #[test]
    fn fix_6_right_away_counts_from_the_start_not_from_ever() {
        let before = super::now_ms();
        let since = super::remove_now_since();
        assert!(since >= before, "downloads that finished before this start would leave the list (since = {since})");
        assert_eq!(super::remove_now_since(), since, "the start moment stays the same");
    }
}

#[cfg(test)]
mod save_tests {
    use super::{read_json_in, write_bytes_in};

    fn dir(name: &str) -> crate::test_dir::TempDir {
        crate::test_dir::TempDir::new(&format!("windm-save-{name}"))
    }

    #[test]
    fn a_save_keeps_the_last_copy_as_backup() {
        let d = dir("bak");
        write_bytes_in(&d, "tasks.json", b"[1]");
        write_bytes_in(&d, "tasks.json", b"[1,2]");
        assert_eq!(read_json_in::<Vec<u32>>(&d, "tasks.json"), Some(vec![1, 2]));
        assert_eq!(std::fs::read(d.join("tasks.json.bak")).unwrap(), b"[1]");
        assert!(std::fs::read_dir(&d).unwrap().flatten().all(|e| !e.file_name().to_string_lossy().ends_with(".tmp")));
    }

    #[test]
    fn a_damaged_list_loads_the_backup() {
        let d = dir("damaged");
        std::fs::write(d.join("tasks.json"), b"[1,2").unwrap(); // cut off mid-write
        std::fs::write(d.join("tasks.json.bak"), b"[1]").unwrap();
        assert_eq!(read_json_in::<Vec<u32>>(&d, "tasks.json"), Some(vec![1]));
    }

    #[test]
    fn when_both_copies_are_damaged_the_file_is_kept_aside() {
        let d = dir("both");
        std::fs::write(d.join("tasks.json"), b"[1,2").unwrap();
        std::fs::write(d.join("tasks.json.bak"), b"{").unwrap();
        assert_eq!(read_json_in::<Vec<u32>>(&d, "tasks.json"), None);
        assert!(!d.join("tasks.json").exists(), "the next save must not overwrite the damaged file");
        assert!(std::fs::read_dir(&d).unwrap().flatten().any(|e| e.file_name().to_string_lossy().starts_with("tasks.json.broken-")));
    }
}

#[cfg(test)]
mod reopen_tests {
    use super::saved_progress;
    use windm_core::{DownloadState, Segment};

    #[test]
    fn an_unfinished_download_shows_its_saved_bytes_after_a_crash() {
        let d = crate::test_dir::TempDir::new("windm-reopen");
        let path = d.join("big.bin");
        assert_eq!(saved_progress(&path), None); // no checkpoint: nothing to show
        let seg = |index, start, end, downloaded| Segment { index, start, end, downloaded, finished: false };
        DownloadState {
            url: "https://example.com/big.bin".into(),
            output_path: path.clone(),
            total_size: Some(2000),
            supports_range: true,
            etag: None,
            last_modified: None,
            segments: vec![seg(0, 0, 999, 300), seg(1, 1000, 1999, 450)],
            active: 0,
        }
        .save()
        .unwrap();
        assert_eq!(saved_progress(&path), Some((750, Some(2000))));
    }
}

#[cfg(all(test, not(windows)))]
mod xdg_open_tests {
    use super::xdg_target;

    /// Fix 4.01: Show in folder / Open folder on a download that is a folder (a torrent with several files) opens that
    /// folder, not its parent; on a file, its folder; Open on a file, the file. Only the decision: nothing opens.
    #[test]
    fn fix_4_01_a_folder_opens_itself() {
        let d = crate::test_dir::TempDir::new("windm-fix401");
        let out = d.join("out");
        std::fs::create_dir_all(&out).unwrap();
        let file = out.join("a.bin");
        std::fs::write(&file, b"x").unwrap();
        assert_eq!(xdg_target(&out, true), out.as_path(), "Show in folder on a folder");
        assert_eq!(xdg_target(&out, false), out.as_path(), "Open on a folder");
        assert_eq!(xdg_target(&file, true), out.as_path(), "Show in folder on a file");
        assert_eq!(xdg_target(&file, false), file.as_path(), "Open on a file");
        assert_eq!(xdg_target(&out.join("gone.bin"), false), out.as_path(), "a file that isn't there: its folder");
    }
}

#[cfg(test)]
mod folder_layout_tests {
    /// Owner, 2026-12-28: new downloads go to WinDM\<type>, no Downloader level (same on Windows and Linux).
    #[test]
    fn new_downloads_go_to_windm_type_without_a_downloader_level() {
        let root = std::path::Path::new("D").join("WinDM");
        for c in ["Video", "Music", "Compressed", "Programs", "Documents", "Images", "Other", "Torrents"] {
            assert_eq!(super::type_dir(&root, c), root.join(c));
        }
        assert_eq!(super::type_dir(&root, super::category_folder("video")), root.join("Video"));
        assert_eq!(super::type_dir(&root, super::category_folder("nothing known")), root.join("Other"));
        assert!(!super::type_dir(&root, "Video").to_string_lossy().contains("Downloader"));
    }
}
