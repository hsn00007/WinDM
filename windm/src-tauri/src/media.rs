//! Video downloads with yt-dlp (https://github.com/yt-dlp/yt-dlp), for
//! YouTube, X, Instagram and the other sites yt-dlp supports. WinDM is
//! standalone (owner's rule): no accounts and no logins.
//! yt-dlp runs as a child process; pausing kills it and resuming runs it
//! again (it continues its .part files).

use crate::lock::Lock;
use std::path::{Path, PathBuf};

use serde::Serialize;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio_util::sync::CancellationToken;

use crate::tools::{self, Tool};

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Quality {
    pub id: String,
    pub label: String,
    pub size: Option<u64>,
    /// What the quality picker shows next to the label, e.g. "MP4 · 60 fps" (Figma §3).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// The files that get downloaded and joined (FEEDBACK #16), e.g. video "1080p MP4 (H.264)" + audio "M4A 128 kbps".
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parts: Option<Parts>,
    /// The size is the site's estimate (shown as "about").
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub approx: bool,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Parts {
    pub video: String,
    pub video_size: Option<u64>,
    pub audio: Option<String>,
    pub audio_size: Option<u64>,
}

/// A format with a picture. X's plain MP4 files have no codec info at all (vcodec / acodec empty) but a height.
fn has_video(f: &serde_json::Value) -> bool {
    (f["vcodec"].is_string() && f["vcodec"] != "none") || (f["vcodec"].is_null() && f["height"].as_u64().is_some())
}

/// A format with picture and sound in one file (or X's codec-less MP4 files, which are complete files).
fn has_both(f: &serde_json::Value) -> bool {
    (f["acodec"].is_string() && f["acodec"] != "none") || (f["acodec"].is_null() && f["vcodec"].is_null() && f["height"].as_u64().is_some())
}

/// FEEDBACK #26: plain files whose size the site only estimates (X guesses from the bitrate in the link, often 10-20x
/// too big) get their real size from the server (HEAD, in parallel, a few seconds at most).
/// yt-dlp doesn't always see an HLS stream's DRM: Vimeo's player read with the page it sits in as referrer (#25) lists
/// FairPlay streams (`METHOD=SAMPLE-AES`, `skd://`) as plain ones, and the download then fails. One quality's list is
/// read the way WinDM's download engine reads it (`hls::unsupported`); true = it names a DRM key (never DRM, owner).
/// At most 6 s, alongside the size checks.
async fn hls_drm(formats: &[serde_json::Value]) -> bool {
    let Some(f) = formats.iter().find(|f| is_hls(f) && has_video(f)).or_else(|| formats.iter().find(|f| is_hls(f))) else { return false };
    let Some(url) = f["url"].as_str() else { return false };
    let client = crate::engine::client_for_format(f);
    match tokio::time::timeout(std::time::Duration::from_secs(6), windm_core::hls::load_media(&client, url, None)).await {
        Ok(Ok(m)) => windm_core::hls::unsupported(&m) == Some("protected (DRM)"),
        _ => false,
    }
}

async fn exact_sizes(formats: &mut [serde_json::Value]) {
    let jobs: Vec<(usize, String, serde_json::Value)> = formats
        .iter()
        .enumerate()
        .filter(|(_, f)| f["filesize"].is_null() && matches!(f["protocol"].as_str(), Some("https" | "http")) && f["url"].is_string())
        .take(16)
        .map(|(i, f)| (i, f["url"].as_str().unwrap_or_default().to_string(), f["http_headers"].clone()))
        .collect();
    let mut heads = tokio::task::JoinSet::new();
    for (i, url, headers) in jobs {
        heads.spawn(async move {
            let client = crate::engine::client_with_headers(&headers);
            let r = tokio::time::timeout(std::time::Duration::from_secs(4), client.head(&url).send()).await;
            let mut len = r.ok().and_then(|r| r.ok()).filter(|r| r.status().is_success()).and_then(|r| r.content_length()).filter(|n| *n > 0);
            // Some video servers refuse HEAD or leave out the size; then ask for the first byte and read the total from
            // Content-Range ("bytes 0-0/<total>"), instead of keeping the site's estimate (launch review #127).
            if len.is_none() {
                let r = tokio::time::timeout(std::time::Duration::from_secs(4), client.get(&url).header(reqwest::header::RANGE, "bytes=0-0").send()).await;
                len = r.ok().and_then(|r| r.ok()).and_then(|r| total_from_content_range(r.headers().get(reqwest::header::CONTENT_RANGE)?.to_str().ok()?));
            }
            (i, len)
        });
    }
    while let Some(Ok((i, len))) = heads.join_next().await {
        if let Some(n) = len {
            formats[i]["filesize"] = n.into();
        }
    }
}

/// The total size in a `Content-Range: bytes 0-0/12345` answer (not `*`).
fn total_from_content_range(v: &str) -> Option<u64> {
    v.rsplit('/').next()?.trim().parse().ok().filter(|n| *n > 0)
}

fn q(id: impl Into<String>, label: impl Into<String>, size: Option<u64>) -> Quality {
    Quality { id: id.into(), label: label.into(), size, note: None, parts: None, approx: false }
}

/// The video and audio stream yt-dlp picks for `height` (WinDM asks for MP4 first: `-S ext`), as the picker shows them.
fn parts_for(formats: &[serde_json::Value], height: u64) -> Option<(String, Parts, bool)> {
    let size = |f: &serde_json::Value| f["filesize"].as_u64().or_else(|| f["filesize_approx"].as_u64());
    let exact = |f: &serde_json::Value| f["filesize"].as_u64().is_some();
    let v = formats
        .iter()
        .filter(|f| has_video(f) && f["height"].as_u64() == Some(height))
        .max_by_key(|f| (f["protocol"] == "https", f["ext"] == "mp4", f["fps"].as_f64().unwrap_or(0.0) as u64, size(f).unwrap_or(0)))?;
    let ext = v["ext"].as_str().unwrap_or("mp4").to_uppercase();
    let codec = v["vcodec"].as_str().unwrap_or("");
    let codec = if codec.starts_with("avc") { "H.264" } else if codec.starts_with("vp9") || codec.starts_with("vp09") { "VP9" } else if codec.starts_with("av01") { "AV1" } else { "" };
    let fps = v["fps"].as_f64().filter(|f| *f >= 1.0).map(|f| format!(" · {} fps", f.round())).unwrap_or_default();
    let joined = has_both(v);
    let audio = if joined {
        None
    } else {
        formats
            .iter()
            .filter(|f| f["vcodec"] == "none" && f["acodec"] != "none" && f["acodec"].is_string())
            .max_by_key(|f| (f["ext"] == "m4a", f["abr"].as_f64().unwrap_or(0.0) as u64))
    };
    let parts = Parts {
        video: if codec.is_empty() { format!("{height}p {ext}") } else { format!("{height}p {ext} ({codec})") },
        video_size: size(v),
        audio: audio.map(|a| {
            let kind = if a["ext"] == "m4a" { "M4A".to_string() } else if a["acodec"].as_str().is_some_and(|c| c.starts_with("opus")) { "Opus".to_string() } else { a["ext"].as_str().unwrap_or("audio").to_uppercase() };
            a["abr"].as_f64().map(|k| format!("{kind} {} kbps", k.round())).unwrap_or(kind)
        }),
        audio_size: audio.and_then(size),
    };
    let approx = !exact(v) || audio.is_some_and(|a| !exact(a));
    Some((format!("{ext}{fps}"), parts, approx))
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct VideoInfo {
    pub title: String,
    pub thumbnail: Option<String>,
    pub duration: Option<f64>,
    pub uploader: Option<String>,
    pub site: Option<String>,
    pub qualities: Vec<Quality>,
    /// Audio choices: "audio" (best) and each audio stream the site offers
    /// ("audio:<format id>", e.g. "M4A · 129 kbps").
    pub audios: Vec<Quality>,
    /// Subtitle languages the video has (not automatic captions).
    pub subtitles: Vec<String>,
}

/// Extra video choices from the Download video window.
#[derive(Debug, Clone, Default, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VideoExtras {
    /// Part of the video, "1:00-2:30" (yt-dlp --download-sections).
    pub clip: Option<String>,
    /// Subtitle language to embed ("en", "ur"…).
    pub subs: Option<String>,
    /// mp4 / mkv / webm for video, mp3 / m4a / opus for audio.
    pub format: Option<String>,
    /// Stream files the browser was already playing (Instagram: video track,
    /// sound track). Downloaded and joined with FFmpeg instead of yt-dlp.
    #[serde(default)]
    pub streams: Option<Vec<String>>,
    /// Their total size in bytes, when the browser saw it.
    #[serde(default)]
    pub size: Option<u64>,
    /// Place in a playlist: the file name starts with "01 - " (MUSIC_PLAN: numbered in playlist order).
    #[serde(default)]
    pub number: Option<u32>,
    /// A Spotify song: named "Artist - Title" and tagged with Spotify's details when done.
    #[serde(default)]
    pub song: Option<SongTags>,
    /// The file's name without extension, as WinDM chose it (see `video_base`); set when File already exists was
    /// answered ("name (1)" for Rename) or on the first run.
    #[serde(default)]
    pub name: Option<String>,
    /// File already exists → Overwrite the old file: with `name`, the download takes "name (1)" and replaces the old
    /// file when it's done (`Task::replaces`).
    #[serde(default)]
    pub overwrite: bool,
    /// Settings › Cover and tags: put the cover, title and artist into an "audio only" file (set by the engine).
    #[serde(skip)]
    pub tags: bool,
}

/// Windows-safe file name part: characters Windows can't use become spaces, at most 150 characters (the way WinDM's
/// own direct video download always named files).
pub fn clean_stem(s: &str) -> String {
    let clean: String = s.chars().map(|c| if r#"<>:"/\|?*"#.contains(c) || c.is_control() { ' ' } else { c }).collect::<String>().trim().chars().take(150).collect();
    clean.trim().to_string()
}

/// The name (no extension) of a video or song, the same for yt-dlp and WinDM's direct download (owner, 2026-11-28:
/// one name, so File already exists can be asked first): "07 - Title [id]" or "Artist - Title" for a Spotify song.
pub fn video_base(info: Option<&serde_json::Value>, number: Option<u32>, song: Option<&SongTags>) -> Option<String> {
    let raw = match song {
        Some(s) => format!("{} - {}", s.artists, s.title),
        None => {
            let info = info?;
            // A caught stream: the page's title (Round F).
            let page = info["original_url"].as_str().and_then(page_info).and_then(|p| p.title);
            match page {
                Some(title) => title,
                None => format!("{} [{}]", info["title"].as_str().unwrap_or("video"), info["id"].as_str().unwrap_or("")),
            }
        }
    };
    let base = clean_stem(&format!("{}{raw}", number_prefix(number)));
    Some(if base.is_empty() { "video".into() } else { base })
}

/// The extension the finished file gets: the container for a video, the audio format for "audio only".
/// None for "Keep as is" (the site's own audio type, not known beforehand).
pub fn video_ext(quality: &str, format: Option<&str>) -> Option<&'static str> {
    if quality.starts_with("audio") {
        match format.unwrap_or("") {
            "original" => None,
            "m4a" => Some("m4a"),
            "opus" => Some("opus"),
            _ => Some("mp3"),
        }
    } else {
        Some(match format.unwrap_or("") {
            "mkv" => "mkv",
            "webm" => "webm",
            _ => "mp4",
        })
    }
}

/// `base`, or "base (1)", "base (2)"… when that name is already in `dir`.
pub fn free_stem(dir: &Path, base: &str, ext: &str) -> String {
    let mut name = base.to_string();
    let mut n = 1;
    while dir.join(format!("{name}.{ext}")).exists() {
        name = format!("{base} ({n})");
        n += 1;
    }
    name
}

/// The video's details for naming it: the lookup the window already made, else yt-dlp `-J` (kept in `cache`).
pub async fn lookup(url: &str, cache: &Path) -> Option<serde_json::Value> {
    info_json(url, cache, None).await.ok()
}

/// Spotify's details for a song downloaded from YouTube Music (phase 4).
#[derive(Debug, Clone, Default, serde::Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SongTags {
    /// Spotify's song id (album and track number are read from its page when missing).
    pub id: String,
    pub title: String,
    pub artists: String,
    #[serde(default)]
    pub album: Option<String>,
    #[serde(default)]
    pub track: Option<u32>,
    #[serde(default)]
    pub cover: Option<String>,
}

/// The first `n` results of a search page yt-dlp understands (e.g. YouTube Music songs), as links.
pub async fn search_urls(url: &str, n: u32) -> Result<Vec<String>, String> {
    let mut cmd = tools::command(&need(Tool::YtDlp)?);
    cmd.args(["-J", "--flat-playlist", "--no-warnings", "--encoding", "utf-8", "--playlist-end", &n.to_string()]);
    add_common(&mut cmd, None);
    let out = cmd.arg("--").arg(ytdlp_url(url)?).output().await.map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err("YouTube Music didn't answer".into());
    }
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).map_err(|e| e.to_string())?;
    Ok(v["entries"].as_array().map(|a| a.iter().filter_map(|e| e["url"].as_str().map(String::from)).collect()).unwrap_or_default())
}

/// Writes Spotify's title, artist, album, track number and cover into a finished song (FFmpeg, no re-encoding).
/// Opus files get the text only (FFmpeg can't put a picture into them).
pub async fn tag_audio(path: &Path, tags: &SongTags) -> Result<(), String> {
    let ffmpeg = tools::exe(Tool::Ffmpeg).ok_or("FFmpeg is missing")?;
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("mp3").to_lowercase();
    let tmp = path.with_extension(format!("tagged.{ext}"));
    let cover = path.with_extension("cover.jpg");
    let mut with_cover = false;
    if let Some(url) = tags.cover.as_deref().filter(|_| ext != "opus" && ext != "ogg") {
        if let Ok(r) = crate::engine::client().get(url).send().await {
            if let Ok(b) = r.bytes().await {
                with_cover = std::fs::write(&cover, &b).is_ok();
            }
        }
    }
    let mut cmd = tools::command(&ffmpeg);
    cmd.args(["-y", "-hide_banner", "-loglevel", "error"]).arg("-i").arg(path);
    if with_cover {
        cmd.arg("-i").arg(&cover).args(["-map", "0:a", "-map", "1:v", "-c:v", "copy", "-disposition:v:0", "attached_pic"]);
    } else {
        cmd.args(["-map", "0:a"]);
    }
    cmd.args(["-c:a", "copy", "-map_metadata", "-1"]);
    let mut meta = vec![("title", tags.title.clone()), ("artist", tags.artists.clone())];
    if let Some(a) = &tags.album {
        meta.push(("album", a.clone()));
    }
    if let Some(t) = tags.track {
        meta.push(("track", t.to_string()));
    }
    for (k, v) in meta {
        cmd.arg("-metadata").arg(format!("{k}={v}"));
    }
    if ext == "mp3" {
        cmd.args(["-id3v2_version", "3"]);
    }
    let ok = cmd.arg(&tmp).status().await.map_err(|e| e.to_string())?.success();
    let _ = std::fs::remove_file(&cover);
    if !ok {
        let _ = std::fs::remove_file(&tmp);
        return Err("FFmpeg couldn't add the song details".into());
    }
    std::fs::rename(&tmp, path).map_err(|e| e.to_string())
}

/// yt-dlp's name for the file: a Spotify song "Artist - Title", else the video's title and id.
fn file_stem(song: Option<&SongTags>) -> String {
    match song {
        Some(s) => {
            let name: String = format!("{} - {}", s.artists, s.title).chars().map(|c| if r#"<>:"/\|?*"#.contains(c) || c.is_control() { ' ' } else { c }).take(150).collect();
            name.trim().replace('%', "%%")
        }
        None => "%(title).150B [%(id)s]".into(),
    }
}

/// "07 - " for the 7th video of a playlist, "" otherwise.
pub fn number_prefix(n: Option<u32>) -> String {
    n.map(|n| format!("{n:02} - ")).unwrap_or_default()
}

/// One video of a playlist or channel.
#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct PlaylistEntry {
    pub url: String,
    pub title: String,
    pub duration: Option<f64>,
    /// The channel that posted it (Figma: "Blender Guru · 1080p").
    pub uploader: Option<String>,
    /// Private / deleted / members-only: shown unticked, "Can't be downloaded".
    pub unavailable: bool,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct PlaylistInfo {
    pub title: String,
    pub entries: Vec<PlaylistEntry>,
    pub thumbnail: Option<String>,
    pub site: Option<String>,
}

fn add_proxy(cmd: &mut tokio::process::Command) {
    if let Some(p) = crate::engine::proxy_arg() {
        // A proxy with its login (Credential Manager) goes through the environment, which yt-dlp reads too: a
        // command line is visible to every program on the PC (Round K review).
        if url::Url::parse(&p).is_ok_and(|u| !u.username().is_empty()) {
            for k in ["HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY"] {
                cmd.env(k, &p);
            }
        } else {
            cmd.arg("--proxy").arg(p);
        }
    }
}

pub enum Event {
    Progress { downloaded: u64, total: Option<u64>, speed: f64 },
    Stage(String),
    File(PathBuf),
}

/// Start of the error for YouTube's "Sign in to confirm you're not a bot".
pub const BOT_CHECK: &str = "[bot-check] ";

/// Only `http(s)` links reach yt-dlp, FFmpeg and Edge (launch review M1): a value starting with `-` would
/// otherwise be read as an option, and `file:` / `concat:` links would make FFmpeg read local files.
pub fn web_url(s: &str) -> Result<&str, String> {
    match url::Url::parse(s.trim()) {
        Ok(u) if matches!(u.scheme(), "http" | "https") && u.host_str().is_some() => Ok(s.trim()),
        _ => Err("This isn't a web link (only http:// and https:// links work here)".into()),
    }
}

/// The link yt-dlp gets: a web link, with Vimeo's page link turned into its player link. yt-dlp's Vimeo page reader
/// wants an account now ("The web client only works when logged-in"); the player link gives every quality without
/// one (full add-on test 2026-12-02). An unlisted video's hash (vimeo.com/ID/HASH) goes along as ?h=HASH.
pub fn ytdlp_url(s: &str) -> Result<String, String> {
    let s = web_url(s)?;
    if let Ok(u) = url::Url::parse(s) {
        let host = u.host_str().unwrap_or("").trim_start_matches("www.");
        let parts: Vec<&str> = u.path_segments().map(|p| p.filter(|x| !x.is_empty()).collect()).unwrap_or_default();
        if host == "vimeo.com" {
            if let Some(i) = parts.iter().rposition(|p| p.len() >= 6 && p.chars().all(|c| c.is_ascii_digit())) {
                let hash = parts.get(i + 1).filter(|h| h.chars().all(|c| c.is_ascii_hexdigit()) && h.len() >= 6);
                return Ok(match hash {
                    Some(h) => format!("https://player.vimeo.com/video/{}?h={h}", parts[i]),
                    None => format!("https://player.vimeo.com/video/{}", parts[i]),
                });
            }
        }
    }
    Ok(s.to_string())
}

/// YouTube or not (YouTube needs the JavaScript runtime).
pub fn is_youtube(url: &str) -> bool {
    crate::engine::host_of(url).is_some_and(|h| h == "youtu.be" || h == "youtube.com" || h.ends_with(".youtube.com") || h == "youtube-nocookie.com")
}

/// A stream the add-on caught on a page (Round F): the page's address (referrer), the browser's user agent, the other
/// headers the player sent (Origin…, #25) and the page's title, by stream link. In memory for 2 hours; a download
/// also keeps the headers with itself (`Engine::add_media`, read back by `remember_page` on Retry / after a restart).
/// yt-dlp sends the headers (some video servers refuse requests without them); the title names the file (a stream's
/// own name is often a code like "x36xhzz").
#[derive(Clone, Default)]
pub struct PageInfo {
    pub referer: Option<String>,
    pub user_agent: Option<String>,
    pub headers: std::collections::BTreeMap<String, String>,
    title: Option<String>,
}

static PAGES: std::sync::LazyLock<std::sync::Mutex<std::collections::HashMap<String, (PageInfo, std::time::Instant)>>> =
    std::sync::LazyLock::new(Default::default);
const PAGE_TTL: std::time::Duration = std::time::Duration::from_secs(2 * 3600);

/// A header value from the add-on: one line, printable, not too long.
fn header_value(v: Option<&str>) -> Option<String> {
    v.map(str::trim).filter(|v| !v.is_empty() && v.len() <= 2048 && !v.chars().any(char::is_control)).map(str::to_string)
}

/// The player's other headers WinDM sends again: a real header name, a clean value, and none the HTTP library or
/// yt-dlp sets itself (Host, Cookie, Range, lengths, the browser's own `Sec-…` / `Accept…`). At most 16.
pub fn clean_headers(headers: &std::collections::BTreeMap<String, String>) -> std::collections::BTreeMap<String, String> {
    const OWN: &[&str] = &[
        "host", "cookie", "referer", "user-agent", "range", "content-length", "content-type", "connection", "keep-alive", "transfer-encoding",
        "te", "upgrade", "proxy-authorization", "proxy-connection", "expect", "if-range", "if-none-match", "if-modified-since", "accept-encoding",
        "accept", "accept-language", "cache-control", "pragma", "priority", "dnt", "upgrade-insecure-requests",
    ];
    headers
        .iter()
        .filter_map(|(k, v)| {
            let k = k.trim().to_ascii_lowercase();
            let ok_name = !k.is_empty() && k.len() <= 64 && k.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
            (ok_name && !OWN.contains(&k.as_str()) && !k.starts_with("sec-")).then_some(k).zip(header_value(Some(v)))
        })
        .take(16)
        .collect()
}

pub fn remember_page(url: &str, referer: Option<&str>, user_agent: Option<&str>, title: Option<&str>, headers: &std::collections::BTreeMap<String, String>) {
    let referer = header_value(referer).filter(|r| web_url(r).is_ok());
    let user_agent = header_value(user_agent);
    let title = header_value(title);
    let headers = clean_headers(headers);
    if referer.is_none() && user_agent.is_none() && title.is_none() && headers.is_empty() {
        return;
    }
    let mut map = PAGES.locked();
    map.retain(|_, (_, at)| at.elapsed() < PAGE_TTL);
    let old = map.remove(url).map(|(p, _)| p).unwrap_or_default();
    let info = PageInfo {
        referer: referer.or(old.referer),
        user_agent: user_agent.or(old.user_agent),
        headers: if headers.is_empty() { old.headers } else { headers },
        title: title.or(old.title),
    };
    map.insert(url.to_string(), (info, std::time::Instant::now()));
}

/// Links whose server refuses yt-dlp's own requests but lets a browser in (Cloudflare and similar check how the
/// connection looks, owner's test 2026-12-20: an anime player's stream server answered 403 until yt-dlp acted like
/// Chrome). Found by a refused lookup (`ytdlp_json`), kept with the download (`BrowserSession::chrome`).
static CHROME: std::sync::LazyLock<std::sync::Mutex<std::collections::HashSet<String>>> = std::sync::LazyLock::new(Default::default);

pub fn needs_chrome(url: &str) -> bool {
    CHROME.locked().contains(url)
}

pub fn mark_chrome(url: &str) {
    let mut set = CHROME.locked();
    if set.len() > 500 {
        set.clear();
    }
    set.insert(url.to_string());
}

/// yt-dlp's words for a server that refused it but may let a browser in.
fn refused_like_a_bot(err: &str) -> bool {
    let l = err.to_lowercase();
    l.contains("impersonat") || l.contains("cloudflare") || l.contains("http error 403")
}

/// What the page sent with a caught stream (see `PageInfo`), while it's remembered.
pub fn page_info(url: &str) -> Option<PageInfo> {
    PAGES.locked().get(url).filter(|(_, at)| at.elapsed() < PAGE_TTL).map(|(p, _)| p.clone())
}

/// The referrer, user agent and the player's other headers of a caught stream, for yt-dlp. yt-dlp also puts them in
/// each format's `http_headers`, so WinDM's own engine sends them too (`client_for_format`).
fn add_page(cmd: &mut tokio::process::Command, url: &str) {
    let Some(p) = page_info(url) else { return };
    if let Some(r) = p.referer {
        cmd.arg("--referer").arg(r);
    }
    if let Some(ua) = p.user_agent {
        cmd.arg("--user-agent").arg(ua);
    }
    for (k, v) in p.headers {
        cmd.arg("--add-header").arg(format!("{k}:{v}"));
    }
}

/// yt-dlp acts like Chrome for a link whose server refused it (`needs_chrome`).
fn add_chrome(cmd: &mut tokio::process::Command, url: &str) {
    if needs_chrome(url) {
        cmd.args(["--impersonate", "chrome", "--extractor-args", "generic:impersonate"]);
    }
}

/// Options every yt-dlp run gets: the JavaScript runtime (Deno) yt-dlp needs
/// for YouTube, and youtube.com cookies only when YouTube asked for its bot
/// check and the owner's setting allows it (never stored, deleted after the run).
fn add_common(cmd: &mut tokio::process::Command, cookies: Option<&Path>) {
    if let Some(deno) = tools::exe(Tool::Deno) {
        cmd.arg("--js-runtimes").arg(format!("deno:{}", deno.display()));
    }
    if let Some(c) = cookies {
        cmd.arg("--cookies").arg(c);
    }
    add_proxy(cmd);
}

/// yt-dlp's error in WinDM's words. YouTube's bot check gets `BOT_CHECK` in front.
fn explain(err: &str) -> String {
    let lower = err.to_lowercase();
    if lower.contains("drm") {
        // Never DRM (owner): say it plainly instead of yt-dlp's text.
        return "This video is protected (DRM), so it can't be saved.".into();
    }
    if lower.contains("not a bot") || lower.contains("sign in to confirm") {
        format!("{BOT_CHECK}YouTube wants to check this network before it allows downloads.")
    } else if lower.contains("[instagram]") && (lower.contains("rate-limit") || lower.contains("login page")) {
        // Instagram limits looking at posts without an account; a copied link goes through yt-dlp, which hits it
        // (owner, v1.9.5 test #8). The page's own button saves the reel the browser plays, with no login.
        "Instagram didn't let WinDM read this post without an account (it limits this at times, and private posts \
         always need one). Open the reel in your browser and use its Download video button."
            .into()
    } else if lower.contains("account authentication is required") || lower.contains("--cookies") || lower.contains("login required") {
        // A site that shows the video only to signed-in people (full test 2026-12-01: Facebook, Reddit). WinDM never
        // signs in (owner's rule); the add-on's button works where the browser can play it.
        format!(
            "{} only shows this video to people who are signed in, so WinDM can't read it from a link. If you can watch it \
             in your browser, use the add-on's Download video button there.",
            site_name(&lower)
        )
    } else if lower.contains("ip address is blocked") || lower.contains("not available in your country") || lower.contains("geo restrict") {
        format!("{} doesn't allow this video from your internet connection right now. Try again later or on another network.", site_name(&lower))
    } else if lower.contains("http error 404") {
        "The video wasn't found. It may have been deleted or made private.".into()
    } else if let Some(plain) = network_words(&lower) {
        plain
    } else {
        err.replace("ERROR: ", "").trim().to_string()
    }
}

/// yt-dlp's network and site answers in plain words (#24, §18 bug 3: Instagram "Could not contact DNS servers" was
/// shown as it came, and it only meant "no internet"). None: say yt-dlp's own text.
fn network_words(lower: &str) -> Option<String> {
    let any = |words: &[&str]| words.iter().any(|w| lower.contains(w));
    if any(&["could not resolve host", "failed to resolve", "getaddrinfo failed", "could not contact dns", "name or service not known", "no address associated"]) {
        return Some("No internet connection (or the site's address doesn't exist any more). Check your connection and use Retry.".into());
    }
    if any(&["connection aborted", "connectionreseterror", "connection was reset", "forcibly closed", "recv failure", "connection refused", "timed out", "network is unreachable"]) {
        return Some("The connection to the video site broke off. Check your internet and use Retry.".into());
    }
    if any(&["http error 403", "error 403 when using impersonate", "anti-bot challenge"]) {
        return Some(format!("{REFUSED_403}. Open the page in your browser and use the add-on's Download video button there."));
    }
    if lower.contains("http error 429") {
        return Some("The video site says too many requests are coming from this PC (429). Wait a few minutes and use Retry.".into());
    }
    if let Some(code) = ["500", "502", "503", "504"].iter().find(|c| lower.contains(&format!("http error {c}"))) {
        return Some(format!("The video site is having problems right now ({code}). Try again later."));
    }
    // The add-on looks for "unsupported URL" to try the video the page plays instead (`content.js`): keep the words.
    if lower.contains("unsupported url") {
        return Some("No video found at this link: yt-dlp doesn't know this site (unsupported URL). If the video plays in your browser, use the add-on's Download video button there.".into());
    }
    None
}

/// The start of the plain 403 message; `newer_ytdlp_may_fix` looks for it too.
const REFUSED_403: &str = "The video site refused the download (403)";

/// The site's name from yt-dlp's "[reddit] …" prefix, for the messages above.
fn site_name(lower: &str) -> String {
    let tag = lower.split('[').nth(1).and_then(|s| s.split(']').next()).unwrap_or("");
    match tag.split(':').next().unwrap_or("") {
        "facebook" => "Facebook".into(),
        "reddit" => "Reddit".into(),
        "tiktok" => "TikTok".into(),
        "vimeo" => "Vimeo".into(),
        "twitter" => "X".into(),
        "instagram" => "Instagram".into(),
        "youtube" => "YouTube".into(),
        "" => "The site".into(),
        other => {
            let mut c = other.chars();
            c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_else(|| "The site".into())
        }
    }
}

/// The browser's cookies for one link (Netscape text from the extension) in a private file that's deleted when this
/// value is dropped. Owner's rule (2026-11-23): a download the browser hands over may take that site's cookies along.
pub struct CookieFile(PathBuf);

impl CookieFile {
    pub fn new(text: &str, url: &str) -> Option<Self> {
        let host = crate::engine::host_of(url)?.to_ascii_lowercase();
        let dir = std::env::temp_dir().join("WinDM-yt");
        std::fs::create_dir_all(&dir).ok()?;
        let path = dir.join(format!("{}.txt", uuid::Uuid::new_v4()));
        // Only the lines the browser would send to this link's site are kept, whatever was sent (a youtube.com video
        // keeps youtube.com's, as before; a caught stream its own server's; any other page its own site's).
        let mut out = String::from("# Netscape HTTP Cookie File\n");
        for line in text.lines().filter(|l| !l.starts_with('#') && !l.trim().is_empty()) {
            let domain = line.split('\t').next().unwrap_or("").trim_start_matches('.').to_ascii_lowercase();
            if !domain.is_empty() && (host == domain || host.ends_with(&format!(".{domain}"))) {
                out.push_str(line);
                out.push('\n');
            }
        }
        std::fs::write(&path, out).ok()?;
        Some(Self(path))
    }
    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for CookieFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn need(tool: Tool) -> Result<PathBuf, String> {
    tools::exe(tool).ok_or_else(|| format!("{} isn't installed yet", tool.name()))
}

/// Answers kept for 30 minutes per link (owner, 2026-11-24, FEEDBACK #1). Only the list of
/// qualities is kept, never a stream address, so an old entry can't point at an expired link.
pub struct TtlCache<V> {
    map: std::collections::HashMap<String, (std::time::Instant, V)>,
}

impl<V> Default for TtlCache<V> {
    fn default() -> Self {
        Self { map: Default::default() }
    }
}

impl<V: Clone> TtlCache<V> {
    const KEEP: std::time::Duration = std::time::Duration::from_secs(30 * 60);

    pub fn get(&mut self, key: &str, now: std::time::Instant) -> Option<V> {
        self.map.retain(|_, (at, _)| now.duration_since(*at) < Self::KEEP);
        self.map.get(key).map(|(_, v)| v.clone())
    }

    pub fn put(&mut self, key: String, value: V, now: std::time::Instant) {
        self.map.insert(key, (now, value));
    }
}

static FORMATS: std::sync::LazyLock<std::sync::Mutex<TtlCache<VideoInfo>>> = std::sync::LazyLock::new(Default::default);
/// yt-dlp's whole answer per link, kept as long as `FORMATS`: Start / Resume reuse it instead of looking the video
/// up again (FEEDBACK #17).
static RAW: std::sync::LazyLock<std::sync::Mutex<TtlCache<std::sync::Arc<Vec<u8>>>>> = std::sync::LazyLock::new(Default::default);

/// Writes the remembered lookup of `url` to `info_cache` when that file is missing, so the download needn't read the
/// page again (yt-dlp `--load-info-json`, or WinDM's own stream download).
pub fn prime_info_cache(url: &str, info_cache: &Path) {
    if info_cache.exists() {
        return;
    }
    if let Some(raw) = RAW.locked().get(url, std::time::Instant::now()) {
        if let Some(dir) = info_cache.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(info_cache, &*raw);
    }
}

/// The lookup for a download: the cache file when it is fresh (stream links last ~6 h), else yt-dlp `-J` (saved).
pub async fn info_json(url: &str, info_cache: &Path, cookies: Option<&Path>) -> Result<serde_json::Value, String> {
    prime_info_cache(url, info_cache);
    let fresh = info_cache.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|a| a.as_secs() < 4 * 3600);
    if fresh {
        if let Some(v) = std::fs::read(info_cache).ok().and_then(|b| serde_json::from_slice(&b).ok()) {
            return Ok(v);
        }
    }
    let stdout = ytdlp_json_shared(url, cookies).await?;
    if let Some(dir) = info_cache.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(info_cache, &*stdout);
    serde_json::from_slice(&stdout).map_err(|e| e.to_string())
}

/// yt-dlp's lookup of `url`, run once for everyone who asks at the same time (owner, 2026-12-20): the page's menu, the
/// download that starts hidden at the pick and the window's Start button (file name) used to start one yt-dlp each
/// for the same video. A finished answer is kept in `RAW` like before; failed ones are not. Calls with and without
/// cookies (YouTube's bot check) never share a run.
async fn ytdlp_json_shared(url: &str, cookies: Option<&Path>) -> Result<std::sync::Arc<Vec<u8>>, String> {
    if let Some(raw) = RAW.locked().get(url, std::time::Instant::now()) {
        return Ok(raw);
    }
    let key = format!("{}|{url}", cookies.is_some());
    let cell = RAW_RUNNING.locked().entry(key.clone()).or_default().clone();
    let result = cell
        .get_or_init(|| async {
            let out = std::sync::Arc::new(ytdlp_json(url, cookies).await?);
            RAW.locked().put(url.to_string(), out.clone(), std::time::Instant::now());
            Ok(out)
        })
        .await
        .clone();
    let mut running = RAW_RUNNING.locked();
    if running.get(&key).is_some_and(|c| std::sync::Arc::ptr_eq(c, &cell)) {
        running.remove(&key);
    }
    result
}

/// yt-dlp lookups running now, by "cookies?|link" (`ytdlp_json_shared`).
static RAW_RUNNING: std::sync::LazyLock<std::sync::Mutex<std::collections::HashMap<String, std::sync::Arc<tokio::sync::OnceCell<Result<std::sync::Arc<Vec<u8>>, String>>>>>> =
    std::sync::LazyLock::new(Default::default);

/// yt-dlp's lookup (`-J`) of a page. A page yt-dlp reads only as a web page (its generic reader, one "html" format)
/// under a language folder (`/en/`, `/de-de/`) is read once more without that folder: sites send visitors to their
/// own language's address, which yt-dlp's reader for the site doesn't know (add-on test 2026-12-02: Bilibili's
/// `/en/video/…` gave the web page itself as "Best quality", and the download failed with "extension html").
async fn ytdlp_json(url: &str, cookies: Option<&Path>) -> Result<Vec<u8>, String> {
    // Err = yt-dlp's own last error line (explained below)
    async fn run(url: &str, link: String, cookies: Option<&Path>) -> Result<Vec<u8>, String> {
        let mut cmd = tools::command(&need(Tool::YtDlp)?);
        cmd.args(["-J", "--no-playlist", "--no-warnings", "--encoding", "utf-8"]);
        add_common(&mut cmd, cookies);
        add_page(&mut cmd, url);
        add_chrome(&mut cmd, url);
        let out = cmd.arg("--").arg(link).output().await.map_err(|e| e.to_string())?;
        if !out.status.success() {
            let err = String::from_utf8_lossy(&out.stderr);
            return Err(err.lines().rev().find(|l| l.contains("ERROR")).unwrap_or("Couldn't read this link").to_string());
        }
        Ok(out.stdout)
    }
    let first = match run(url, ytdlp_url(url)?, cookies).await {
        // Refused (403, a Cloudflare check): once more acting like Chrome; if that works, the download does too.
        Err(e) if refused_like_a_bot(&e) && !needs_chrome(url) && !is_youtube(url) => {
            mark_chrome(url);
            match run(url, ytdlp_url(url)?, cookies).await {
                Ok(out) => out,
                Err(_) => {
                    CHROME.locked().remove(url);
                    return Err(explain(&e));
                }
            }
        }
        r => r.map_err(|e| explain(&e))?,
    };
    if only_page(&first) {
        if let Some(plain) = without_language(url) {
            if let Ok(again) = run(url, ytdlp_url(&plain)?, cookies).await {
                if !only_page(&again) {
                    return Ok(again);
                }
            }
        }
    }
    Ok(first)
}

/// yt-dlp's answer is only the web page itself (no video or sound format, just HTML).
fn only_page(json: &[u8]) -> bool {
    let Ok(v) = serde_json::from_slice::<serde_json::Value>(json) else { return false };
    let formats = v["formats"].as_array().cloned().unwrap_or_else(|| vec![v.clone()]);
    !formats.is_empty() && formats.iter().all(|f| matches!(f["ext"].as_str(), Some("html" | "htm" | "php" | "asp" | "aspx")))
}

/// The link without a leading language folder (`/en/`, `/pt-br/`), when it has one and more path after it.
fn without_language(url: &str) -> Option<String> {
    let mut u = url::Url::parse(url).ok()?;
    let parts: Vec<String> = u.path_segments()?.map(str::to_string).collect();
    let lang = parts.first()?;
    let is_lang = (lang.len() == 2 && lang.chars().all(|c| c.is_ascii_alphabetic()))
        || (lang.len() == 5 && matches!(lang.as_bytes()[2], b'-' | b'_') && lang.chars().filter(|c| c.is_ascii_alphabetic()).count() == 4);
    if !is_lang || parts.len() < 2 || parts[1..].iter().all(|p| p.is_empty()) {
        return None;
    }
    u.set_path(&format!("/{}", parts[1..].join("/")));
    Some(u.to_string())
}

/// The video and audio stream WinDM downloads itself for `quality` ("best" or a height): the ones yt-dlp would pick
/// (`bv*[height<=h]+ba`, MP4 / M4A first). Plain https files first; when a video has none, its HLS streams (Round M1,
/// `is_hls`), then its DASH streams (Round M2, `is_dash`). None otherwise (audio only, live, DRM): then yt-dlp
/// downloads it.
pub fn pick_streams(formats: &[serde_json::Value], quality: &str) -> Option<(serde_json::Value, Option<serde_json::Value>)> {
    if quality.starts_with("audio") {
        return None;
    }
    let plain = |f: &serde_json::Value| matches!(f["protocol"].as_str(), Some("https" | "http")) && f["url"].is_string();
    pick_with(formats, quality, &plain)
        .or_else(|| pick_with(formats, quality, &|f| plain(f) || (is_hls(f) && f["url"].is_string())))
        .or_else(|| pick_with(formats, quality, &|f| plain(f) || is_dash(f)))
        .or_else(|| single_stream(formats))
}

/// A stream the add-on caught that has only one quality (an HLS piece list without a list of qualities): yt-dlp
/// knows nothing about its picture or sound, so `pick_with` can't tell it's a video. It's the whole video, picture and
/// sound together (Round M3).
fn single_stream(formats: &[serde_json::Value]) -> Option<(serde_json::Value, Option<serde_json::Value>)> {
    let [f] = formats else { return None };
    let unknown = |k: &str| f[k].is_null();
    (is_hls(f) && f["url"].is_string() && unknown("vcodec") && unknown("acodec") && unknown("height")).then(|| (f.clone(), None))
}

/// The site's cookies the browser handed over for this download (cookie rule, 2026-11-23), as yt-dlp keeps
/// them in a format's `cookies` ("name=value; Domain=…; Path=/;name2=value2; …"): one Set-Cookie line per cookie,
/// with its own attributes, for a cookie jar (`engine::client_for_format`). Round M3.
pub fn split_cookies(text: &str) -> Vec<String> {
    const ATTRS: [&str; 9] = ["domain", "path", "expires", "max-age", "secure", "httponly", "samesite", "comment", "version"];
    let mut out: Vec<String> = Vec::new();
    for part in text.split(';').map(str::trim).filter(|p| !p.is_empty() && !p.chars().any(char::is_control)) {
        let key = part.split_once('=').map_or(part, |(k, _)| k).trim().to_ascii_lowercase();
        match (ATTRS.contains(&key.as_str()), out.last_mut()) {
            (true, Some(c)) => {
                c.push_str("; ");
                c.push_str(part);
            }
            (true, None) => {}
            (false, _) if part.contains('=') => {
                let (k, v) = part.split_once('=').unwrap_or((part, ""));
                out.push(format!("{}={}", k.trim(), v.trim().trim_matches('"')));
            }
            (false, _) => {}
        }
    }
    out
}

/// A DASH stream (yt-dlp's `http_dash_segments`) with its playlist (`manifest_url`), WinDM downloads it itself
/// (Round M2): not live (`…_generator`), not DRM, nothing only yt-dlp's site code knows.
pub fn is_dash(f: &serde_json::Value) -> bool {
    let extras = ["hls_aes", "extra_param_to_segment_url"].iter().any(|k| !f[*k].is_null()) || f["has_drm"].as_bool() == Some(true);
    f["protocol"].as_str() == Some("http_dash_segments") && f["manifest_url"].is_string() && !extras
}

/// Which DASH track a yt-dlp format is: its id (yt-dlp names formats after it), kind, height and bitrate.
pub fn dash_want(f: &serde_json::Value) -> windm_core::dash::Want {
    windm_core::dash::Want {
        id: f["format_id"].as_str().map(String::from),
        audio: !has_video(f),
        height: f["height"].as_u64(),
        bandwidth: f["tbr"].as_f64().map(|k| (k * 1000.0) as u64),
    }
}

/// An HLS stream (yt-dlp's `m3u8` / `m3u8_native`): its `url` is the stream's piece list. Not one whose pieces need
/// something only yt-dlp's site code knows (a key from the site, extra link parameters, its own piece list, DRM).
pub fn is_hls(f: &serde_json::Value) -> bool {
    let extras = ["hls_aes", "extra_param_to_segment_url", "fragments"].iter().any(|k| !f[*k].is_null()) || f["has_drm"].as_bool() == Some(true);
    matches!(f["protocol"].as_str(), Some("m3u8" | "m3u8_native")) && !extras
}

fn pick_with(formats: &[serde_json::Value], quality: &str, direct: &dyn Fn(&serde_json::Value) -> bool) -> Option<(serde_json::Value, Option<serde_json::Value>)> {
    let max_h = quality.parse::<u64>().unwrap_or(u64::MAX);
    let size = |f: &serde_json::Value| f["filesize"].as_u64().or_else(|| f["filesize_approx"].as_u64()).unwrap_or(0);
    let has = |f: &serde_json::Value, k: &str| f[k].is_string() && f[k] != "none";
    // YouTube offers most heights both as plain files and as HLS pieces: only plain files count here.
    let video = formats
        .iter()
        .filter(|f| direct(f) && has_video(f) && f["height"].as_u64().is_some_and(|h| h <= max_h))
        .max_by_key(|f| (f["ext"] == "mp4", f["height"].as_u64().unwrap_or(0), f["fps"].as_f64().unwrap_or(0.0) as u64, size(f)))?;
    if has_both(video) {
        return Some((video.clone(), None)); // one file with sound (X: one progress, exact size; FEEDBACK #27)
    }
    // HLS sound tracks often name no codec (X): "no picture" is enough there.
    let audio = formats.iter().filter(|f| direct(f) && !has(f, "vcodec") && (has(f, "acodec") || (is_hls(f) && f["vcodec"] == "none"))).max_by_key(|f| (f["ext"] == "m4a", f["abr"].as_f64().unwrap_or(0.0) as u64))?;
    Some((video.clone(), Some(audio.clone())))
}

/// `analyze_video`, answered from the 30-minute cache when it can. The extension starts a
/// lookup as soon as a video page opens, so the click usually finds the answer here.
/// Failed lookups (bot check, errors) are not kept.
/// A lookup already running for a link is shared (owner, 2026-12-20: the Download video window said "Finding
/// qualities…" on YouTube while the add-on's lookup of the same video was still running, and started a second yt-dlp):
/// a second ask waits for that run instead. Calls with cookies (YouTube's bot check) and without never share one.
pub async fn analyze_video_cached(url: &str, cookies: Option<&Path>) -> Result<VideoInfo, String> {
    if let Some(info) = FORMATS.locked().get(url, std::time::Instant::now()) {
        return Ok(info);
    }
    let key = format!("{}|{url}", cookies.is_some());
    let cell = RUNNING.locked().entry(key.clone()).or_default().clone();
    let result = cell.get_or_init(|| analyze_video(url, cookies)).await.clone();
    {
        let mut running = RUNNING.locked();
        if running.get(&key).is_some_and(|c| std::sync::Arc::ptr_eq(c, &cell)) {
            running.remove(&key); // done: a later ask looks again (failed lookups are not kept)
        }
    }
    let info = result?;
    FORMATS.locked().put(url.to_string(), info.clone(), std::time::Instant::now());
    Ok(info)
}

/// Lookups running now, by "cookies?|link" (`analyze_video_cached`).
static RUNNING: std::sync::LazyLock<std::sync::Mutex<std::collections::HashMap<String, std::sync::Arc<tokio::sync::OnceCell<Result<VideoInfo, String>>>>>> =
    std::sync::LazyLock::new(Default::default);

/// About how big an MP3 of this length is: MP3s are made with `--audio-quality 0` (VBR, ~245 kbit/s).
pub fn mp3_size(seconds: Option<f64>) -> Option<u64> {
    seconds.filter(|s| *s > 0.0).map(|s| (s * 245_000.0 / 8.0) as u64)
}

/// The quality name of a w×h video, as YouTube names it: the biggest standard step the picture fills, by its short
/// side or by its long side at 16:9 (1920×1080 and 1080×1920 → 1080, 1920×800 → 1080, 480×854 → 480). Without a
/// width, the height.
pub fn quality_rung(width: Option<u64>, height: u64) -> u64 {
    let Some(w) = width.filter(|w| *w > 0) else { return height };
    let (short, long) = (w.min(height) as f64, w.max(height) as f64);
    [4320u64, 2160, 1440, 1080, 720, 480, 360, 240, 144]
        .into_iter()
        .find(|r| short >= *r as f64 * 0.95 || long >= *r as f64 * 16.0 / 9.0 * 0.95)
        .unwrap_or(short as u64)
}

pub async fn analyze_video(url: &str, cookies: Option<&Path>) -> Result<VideoInfo, String> {
    let stdout = ytdlp_json_shared(url, cookies).await?;
    if only_page(&stdout) {
        // yt-dlp read it only as a web page: there's no video here it knows (the add-on's other ways take over).
        return Err(format!("Unsupported URL: {url}"));
    }
    let v: serde_json::Value = serde_json::from_slice(&stdout).map_err(|e| e.to_string())?;
    let mut formats = v["formats"].as_array().cloned().unwrap_or_default();
    // Never DRM (owner): a protected format can't be saved, so it isn't offered (add-on test 2026-12-02: Vimeo listed
    // qualities, then every download said "protected (DRM)"). All of them protected: say so now.
    let all = formats.len();
    formats.retain(|f| f["has_drm"].as_bool() != Some(true));
    if all > 0 && formats.is_empty() {
        return Err(explain("DRM"));
    }
    let probe = formats.clone();
    let (hidden_drm, ()) = tokio::join!(hls_drm(&probe), exact_sizes(&mut formats));
    if hidden_drm {
        formats.retain(|f| !is_hls(f));
        if formats.is_empty() {
            return Err(explain("DRM"));
        }
    }
    Ok(info_from(&v, &formats))
}

/// The menu's rows from a lookup (yt-dlp's, or WinDM's quick read of a stream list, `quick`): its formats after the
/// DRM checks.
fn info_from(v: &serde_json::Value, formats: &[serde_json::Value]) -> VideoInfo {
    let size = |f: &serde_json::Value| f["filesize"].as_u64().or_else(|| f["filesize_approx"].as_u64());
    let best_audio = formats
        .iter()
        .filter(|f| f["vcodec"] == "none" && f["acodec"] != "none")
        .filter_map(size)
        .max();
    let mut heights: Vec<u64> = formats.iter().filter(|f| has_video(f)).filter_map(|f| f["height"].as_u64()).collect();
    heights.sort_unstable_by(|a, b| b.cmp(a));
    heights.dedup();
    // Each height named like YouTube's own menu (owner, 2026-11-29: a vertical Short's 1080×1920 is "1080p", not
    // "1920p"), biggest first; heights that get the same name keep only the bigger one. The row's id stays the
    // height: the download picks `height<=id`.
    let mut rows: Vec<(u64, u64)> = heights
        .iter()
        .filter(|h| **h >= 144)
        .map(|h| {
            let width = formats.iter().filter(|f| f["height"].as_u64() == Some(*h) && has_video(f)).filter_map(|f| f["width"].as_u64()).max();
            (*h, quality_rung(width, *h))
        })
        .collect();
    rows.sort_by(|a, b| b.1.cmp(&a.1).then(b.0.cmp(&a.0)));
    rows.dedup_by_key(|r| r.1);
    let mut qualities = vec![q("best", "Best available", None)];
    for (h, rung) in rows.iter() {
        let video = formats.iter().filter(|f| f["height"].as_u64() == Some(*h) && has_video(f)).filter_map(size).max();
        let label = match rung {
            2160 => "2160p (4K)".to_string(),
            1440 => "1440p (2K)".to_string(),
            _ => format!("{rung}p"),
        };
        let mut row = q(h.to_string(), label, video.map(|v| v + best_audio.unwrap_or(0)));
        if let Some((note, parts, approx)) = parts_for(&formats, *h) {
            row.size = parts.video_size.map(|v| v + parts.audio_size.unwrap_or(0)).or(row.size);
            row.note = Some(note);
            row.parts = Some(parts);
            row.approx = approx;
        }
        qualities.push(row);
    }
    qualities[0].size = qualities.get(1).and_then(|q| q.size);
    qualities.push(q("audio", "Audio only (MP3)", best_audio));
    // Owner (FEEDBACK #30): one "Best audio" row; the MP3 / M4A / Opus choice stays in the window.
    let audios = vec![q("audio", "Best audio", best_audio)];
    VideoInfo {
        title: v["title"].as_str().unwrap_or("Video").to_string(),
        thumbnail: v["thumbnail"].as_str().map(String::from),
        duration: v["duration"].as_f64(),
        uploader: v["uploader"].as_str().or(v["channel"].as_str()).map(String::from),
        site: v["extractor_key"].as_str().map(String::from),
        qualities,
        audios,
        subtitles: {
            let mut langs: Vec<String> = v["subtitles"].as_object().map(|o| o.keys().filter(|k| *k != "live_chat").cloned().collect()).unwrap_or_default();
            langs.sort();
            langs
        },
    }
}

/// The videos of a playlist or channel, without reading each one (fast).
pub async fn analyze_playlist(url: &str) -> Result<PlaylistInfo, String> {
    let mut cmd = tools::command(&need(Tool::YtDlp)?);
    cmd.args(["-J", "--flat-playlist", "--yes-playlist", "--no-warnings", "--encoding", "utf-8"]);
    add_common(&mut cmd, None);
    let out = cmd.arg("--").arg(ytdlp_url(url)?).output().await.map_err(|e| e.to_string())?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(explain(err.lines().rev().find(|l| l.contains("ERROR")).unwrap_or("Couldn't read this playlist")));
    }
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).map_err(|e| e.to_string())?;
    let entries = v["entries"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|e| {
                    let url = e["url"].as_str().or(e["webpage_url"].as_str())?.to_string();
                    let title = e["title"].as_str().unwrap_or("Video").to_string();
                    // yt-dlp marks them by availability, or YouTube by title ("[Private video]", "[Deleted video]").
                    let unavailable = matches!(e["availability"].as_str(), Some("private" | "needs_auth" | "subscriber_only" | "premium_only"))
                        || (title.starts_with('[') && title.ends_with(" video]"));
                    let uploader = e["channel"].as_str().or(e["uploader"].as_str()).map(String::from);
                    Some(PlaylistEntry { url, title, duration: e["duration"].as_f64(), uploader, unavailable })
                })
                .collect()
        })
        .unwrap_or_default();
    let thumbnail = v["thumbnails"].as_array().and_then(|t| t.last()).and_then(|t| t["url"].as_str()).map(String::from);
    let site = v["webpage_url_domain"].as_str().map(String::from);
    Ok(PlaylistInfo { title: v["title"].as_str().unwrap_or("Playlist").to_string(), entries, thumbnail, site })
}

/// yt-dlp updates itself (its own -U), so a site that changed works again.
pub async fn update_ytdlp() -> Result<(), String> {
    let exe = need(Tool::YtDlp)?;
    // Settings › Video tools: the old copy is kept, and comes back when the new one doesn't start (owner, 2026-11-29).
    let backup = exe.with_extension("old.exe");
    let kept = std::fs::copy(&exe, &backup).is_ok();
    let mut cmd = tools::command(&exe);
    cmd.arg("-U");
    add_proxy(&mut cmd);
    let out = cmd.output().await.map_err(|e| e.to_string())?;
    let starts = tools::command(&exe).arg("--version").output().await.is_ok_and(|o| o.status.success());
    if !starts && kept {
        let _ = std::fs::copy(&backup, &exe);
        return Err("The new yt-dlp didn't start, so the old one is back".into());
    }
    if out.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

/// A YouTube error that a newer yt-dlp may fix (YouTube changed its page or player): WinDM then updates yt-dlp
/// once and tries again (owner, 2026-11-30). Not the bot check, a private / removed video or a network error — a
/// new yt-dlp doesn't help those.
pub fn newer_ytdlp_may_fix(err: &str) -> bool {
    let e = err.to_lowercase();
    if e.starts_with(&BOT_CHECK.to_lowercase()) || ["private video", "video unavailable", "has been removed", "members-only", "timed out", "getaddrinfo", "connection"].iter().any(|w| e.contains(w)) {
        return false;
    }
    // YouTube's 403 comes in WinDM's words (`network_words`) or yt-dlp's.
    if e.starts_with(&REFUSED_403.to_lowercase()) {
        return true;
    }
    ["yt-dlp -u", "signature", "nsig", "unable to extract", "precondition check failed", "requested format is not available", "no video formats found", "player response", "http error 403"]
        .iter()
        .any(|w| e.contains(w))
}

fn num(s: Option<&str>) -> Option<f64> {
    s.and_then(|v| v.parse::<f64>().ok())
}

/// Download a video. `info_cache` is where the video's details are kept after
/// the first run: resuming then skips re-reading the page (seconds faster). The
/// stream links in it expire after some hours, so older details aren't used,
/// and a failed run with them is retried from the page. A "403 Forbidden"
/// (the site refused a stream link, often only once) is retried too.
#[allow(clippy::too_many_arguments)]
pub async fn run_video(
    url: &str,
    quality: &str,
    extras: &VideoExtras,
    dir: &Path,
    work: &Path,
    limit_bps: u64,
    info_cache: &Path,
    cookies: Option<&Path>,
    cancel: CancellationToken,
    emit: impl Fn(Event),
) -> Result<(), String> {
    let fresh = |p: &Path| p.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|age| age.as_secs() < 4 * 3600);
    let mut attempt = 0;
    loop {
        let cached = fresh(info_cache);
        let result = run_video_once(url, quality, extras, dir, work, limit_bps, info_cache, cached, cookies, cancel.clone(), &emit).await;
        match result {
            Err(e) if !cancel.is_cancelled() && attempt < 2 && (cached || e.contains("403")) => {
                attempt += 1;
                let _ = std::fs::remove_file(info_cache); // read the page again for new stream links
                emit(Event::Stage("Connecting".into()));
                tokio::time::sleep(std::time::Duration::from_secs(2)).await;
            }
            other => {
                if other.is_ok() {
                    let _ = std::fs::remove_file(info_cache);
                }
                return other;
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn run_video_once(
    url: &str,
    quality: &str,
    extras: &VideoExtras,
    dir: &Path,
    work: &Path,
    limit_bps: u64,
    info_cache: &Path,
    use_cache: bool,
    cookies: Option<&Path>,
    cancel: CancellationToken,
    emit: &impl Fn(Event),
) -> Result<(), String> {
    let mut cmd = tools::command(&need(Tool::YtDlp)?);
    cmd.args(["--no-playlist", "--newline", "--no-colors", "--quiet", "--progress", "--no-warnings", "--encoding", "utf-8", "--no-simulate"])
        .args(["--progress-template", "download:WINDMP %(progress.downloaded_bytes)s %(progress.total_bytes)s %(progress.total_bytes_estimate)s %(progress.speed)s"])
        .args(["--print", "after_move:WINDMF %(filepath)s"])
        // Several pieces at once for HLS / DASH videos (X); plain files are WinDM's own job (FEEDBACK #18).
        .args(["-N", "8"])
        // Unfinished pieces stay in the hidden work folder; only the finished file lands in `dir` (FEEDBACK #41, #43).
        // The name must be relative for yt-dlp to use the temp path.
        .arg("-P")
        .arg(format!("home:{}", dir.display()))
        .arg("-P")
        .arg(format!("temp:{}", work.display()))
        .arg("-o")
        .arg(match extras.name.as_deref() {
            // WinDM's own name (owner, 2026-11-28): the same as its direct download; % is yt-dlp's template sign.
            Some(name) => format!("{}.%(ext)s", name.replace('%', "%%")),
            None => format!("{}{}.%(ext)s", number_prefix(extras.number), file_stem(extras.song.as_ref())),
        });
    if let Some(ff) = tools::exe(Tool::Ffmpeg) {
        cmd.arg("--ffmpeg-location").arg(ff);
    }
    if limit_bps > 0 {
        cmd.args(["--limit-rate", &limit_bps.to_string()]);
    }
    add_common(&mut cmd, cookies);
    add_page(&mut cmd, url);
    add_chrome(&mut cmd, url);
    let fmt = extras.format.as_deref().unwrap_or("");
    if let Some(stream) = quality.strip_prefix("audio") {
        // "audio" = best audio; "audio:<id>" = that audio stream of the site.
        let pick = stream.strip_prefix(':').filter(|id| !id.is_empty()).map(|id| format!("{id}/ba/b")).unwrap_or_else(|| "ba/b".into());
        cmd.args(["-f", &pick, "-x"]);
        match fmt {
            "original" => &mut cmd, // keep the stream as it is (M4A / Opus), no re-encoding
            "m4a" | "opus" => cmd.args(["--audio-format", fmt]),
            _ => cmd.args(["--audio-format", "mp3", "--audio-quality", "0"]),
        };
        // A Spotify song gets Spotify's own details afterwards (tag_audio); other songs get the site's.
        // Not for "Keep as is": its file may be WebM, where yt-dlp can't embed a cover and the download would fail.
        if extras.tags && extras.song.is_none() && fmt != "original" {
            cmd.args(["--embed-thumbnail", "--embed-metadata"]);
        }
    } else {
        let container = if matches!(fmt, "mkv" | "webm") { fmt } else { "mp4" };
        let f = if quality == "best" { "bv*+ba/b".to_string() } else { format!("bv*[height<={quality}]+ba/b[height<={quality}]") };
        cmd.args(["-f", &f]);
        match container {
            "webm" => cmd.args(["-S", "ext:webm:webm"]),
            "mkv" => &mut cmd,
            _ => cmd.args(["-S", "ext"]),
        };
        cmd.args(["--merge-output-format", container]);
        if let Some(lang) = extras.subs.as_deref().filter(|l| !l.is_empty()) {
            cmd.args(["--write-subs", "--sub-langs", lang, "--embed-subs"]);
        }
    }
    if let Some(clip) = extras.clip.as_deref().map(str::trim).filter(|c| !c.is_empty()) {
        cmd.args(["--download-sections", &format!("*{clip}")]);
    }
    if use_cache {
        cmd.arg("--load-info-json").arg(info_cache);
    } else {
        // Keep the details for a quick resume: "<cache>.info.json" (yt-dlp adds .info.json).
        if let Some(dir) = info_cache.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let stem = info_cache.with_extension("");
        cmd.arg("--write-info-json").arg("-o").arg(format!("infojson:{}", stem.with_extension("").display()));
        cmd.arg("--").arg(ytdlp_url(url)?);
    }
    // yt-dlp reports the video and the audio one after the other, each from 0. WinDM shows one size (the picker's)
    // and one bar over both parts (v1.8 test #62, #63).
    let mut parts = PartsProgress::new(extras.size);
    run_process(cmd, cancel, |line| {
        if let Some(rest) = line.strip_prefix("WINDMP ") {
            let p: Vec<&str> = rest.split(' ').collect();
            let downloaded = num(p.first().copied()).unwrap_or(0.0) as u64;
            let total = num(p.get(1).copied()).or(num(p.get(2).copied())).map(|t| t as u64);
            let speed = num(p.get(3).copied()).unwrap_or(0.0);
            let (downloaded, total) = parts.step(downloaded, total);
            emit(Event::Stage(if total.is_some_and(|t| downloaded >= t) { "Finishing".into() } else { "Downloading".into() }));
            emit(Event::Progress { downloaded, total, speed });
        } else if let Some(path) = line.strip_prefix("WINDMF ") {
            emit(Event::File(PathBuf::from(path.trim())));
        }
    })
    .await
}

/// One progress over the parts yt-dlp downloads one after the other (video, then audio), each counted from 0.
pub struct PartsProgress {
    planned: Option<u64>,
    before: u64,
    last: (u64, Option<u64>),
}

impl PartsProgress {
    pub fn new(planned: Option<u64>) -> Self {
        Self { planned: planned.filter(|&p| p > 0), before: 0, last: (0, None) }
    }

    /// The part's (downloaded, total) as (downloaded, total) over all parts.
    pub fn step(&mut self, done: u64, total: Option<u64>) -> (u64, Option<u64>) {
        let (last_done, last_total) = self.last;
        // A new part starts from 0: the one before is done.
        if done < last_done && last_done - done > last_done / 2 {
            self.before += last_total.unwrap_or(last_done).max(last_done);
        }
        self.last = (done, total);
        let done = self.before + done;
        let total = match (self.planned, total) {
            (Some(p), _) => Some(p.max(done)),
            (None, t) => t.map(|t| self.before + t),
        };
        (done, total)
    }
}

async fn run_process(mut cmd: tokio::process::Command, cancel: CancellationToken, mut on_line: impl FnMut(&str)) -> Result<(), String> {
    cmd.stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped());
    let mut child = cmd.spawn().map_err(|e| e.to_string())?;
    let mut out = BufReader::new(child.stdout.take().unwrap()).lines();
    let stderr = child.stderr.take().unwrap();
    let err_task = tokio::spawn(async move {
        let mut lines = BufReader::new(stderr).lines();
        let mut last = String::new();
        while let Ok(Some(l)) = lines.next_line().await {
            if l.contains("ERROR") || l.contains("[error]") {
                last = l;
            }
        }
        last
    });
    loop {
        tokio::select! {
            _ = cancel.cancelled() => {
                let _ = child.kill().await;
                return Ok(());
            }
            line = out.next_line() => match line {
                Ok(Some(l)) => on_line(&l),
                _ => break,
            }
        }
    }
    let status = child.wait().await.map_err(|e| e.to_string())?;
    let last_err = err_task.await.unwrap_or_default();
    if status.success() {
        Ok(())
    } else {
        let msg = explain(&last_err);
        Err(if msg.is_empty() { format!("Stopped with exit code {}", status.code().unwrap_or(-1)) } else { msg })
    }
}

/// `<dir>/<title>.<ext>` with characters Windows can't use removed, " (n)" added when the name is taken.
pub fn free_name(dir: &Path, title: &str, ext: &str) -> PathBuf {
    let clean: String = title.chars().map(|c| if r#"<>:"/\|?*"#.contains(c) || c.is_control() { ' ' } else { c }).collect::<String>().trim().chars().take(150).collect();
    let base = if clean.is_empty() { "video".to_string() } else { clean };
    let mut out = dir.join(format!("{base}.{ext}"));
    let mut n = 1;
    while out.exists() {
        out = dir.join(format!("{base} ({n}).{ext}"));
        n += 1;
    }
    out
}

/// Joins a downloaded video file and sound file into one MP4 without re-encoding (FEEDBACK #18).
pub async fn join_streams(video: &Path, audio: Option<&Path>, out: &Path, cancel: CancellationToken) -> Result<(), String> {
    let ffmpeg = tools::exe(Tool::Ffmpeg).ok_or("FFmpeg is missing")?;
    let mut cmd = tools::command(&ffmpeg);
    cmd.args(["-y", "-hide_banner", "-nostats", "-loglevel", "error"]).arg("-i").arg(video);
    if let Some(a) = audio {
        cmd.arg("-i").arg(a).args(["-map", "0:v:0", "-map", "1:a:0"]);
    }
    cmd.args(["-c", "copy", "-movflags", "+faststart"]).arg(out);
    let r = run_process(cmd, cancel.clone(), |_| {}).await;
    if r.is_err() || cancel.is_cancelled() {
        let _ = std::fs::remove_file(out);
    }
    r
}

/// Save stream files the browser was playing (e.g. an Instagram reel's video
/// and sound tracks) as one MP4: FFmpeg reads them straight from the video
/// server and joins them without re-encoding. No login and no cookies: the
/// links are the ones the page itself played.
pub async fn run_streams(streams: &[String], dir: &Path, title: &str, ext: &str, total: Option<u64>, cancel: CancellationToken, emit: impl Fn(Event)) -> Result<(), String> {
    let ffmpeg = tools::exe(Tool::Ffmpeg).ok_or("FFmpeg is missing")?;
    let out = free_name(dir, title, ext);
    let mut cmd = tools::command(&ffmpeg);
    cmd.args(["-y", "-hide_banner", "-nostats", "-loglevel", "error", "-progress", "pipe:1"]);
    // Only web streams, and FFmpeg may only open web protocols (M1: no local files through a crafted stream link).
    // Input options apply to the next `-i` only, so each stream gets the whitelist.
    for s in streams.iter().take(2) {
        cmd.args(["-protocol_whitelist", "http,https,tls,tcp,crypto", "-reconnect", "1", "-reconnect_streamed", "1", "-i", web_url(s)?]);
    }
    if streams.len() >= 2 {
        cmd.args(["-map", "0:v:0", "-map", "1:a:0?"]);
    }
    cmd.args(["-c", "copy", "-movflags", "+faststart"]).arg(&out);
    let start = std::time::Instant::now();
    emit(Event::Stage("Downloading".into()));
    let result = run_process(cmd, cancel, |line| {
        if let Some(v) = line.strip_prefix("total_size=") {
            if let Ok(done) = v.trim().parse::<u64>() {
                let speed = done as f64 / start.elapsed().as_secs_f64().max(0.5);
                emit(Event::Progress { downloaded: done, total, speed });
            }
        }
    })
    .await;
    match result {
        Ok(()) => {
            emit(Event::File(out));
            Ok(())
        }
        Err(e) => {
            let _ = std::fs::remove_file(&out); // FFmpeg can't continue a half file: start over next time
            Err(e)
        }
    }
}

// ---- Quick quality list (NEXT_CHANGES §19 "Order from here" step 2, owner 2026-12-20: "working slow is better than
// not working"). For an HLS stream the add-on caught, WinDM reads the list itself with the player's headers (≈ 1 s)
// instead of waiting for yt-dlp (≈ 6 s). yt-dlp still looks the same link up behind it (`full_answer`); the add-on
// asks for that answer and updates its menu. Anything unsure stays on yt-dlp: YouTube and the big sites, a link that
// needed Chrome, DASH, live and DRM lists, lists WinDM can't read, qualities without a picture size, and every site
// where the quick way failed once (`quick_failed`, kept in WinDM's folder). Settings › Video & music › "Fast quality
// list" turns it off.

/// What WinDM read itself, by stream link (the same 30 minutes as yt-dlp's answers): a yt-dlp-like lookup, so the
/// download picks its streams the usual way (`pick_streams`) and WinDM's own HLS engine downloads them.
static QUICK: std::sync::LazyLock<std::sync::Mutex<TtlCache<std::sync::Arc<serde_json::Value>>>> = std::sync::LazyLock::new(Default::default);

/// yt-dlp's lookup behind a quick answer, one per link: the background run and the add-on's second ask share it.
type FullCell = std::sync::Arc<tokio::sync::OnceCell<Result<VideoInfo, String>>>;
static FULL: std::sync::LazyLock<std::sync::Mutex<std::collections::HashMap<String, (std::time::Instant, FullCell)>>> =
    std::sync::LazyLock::new(Default::default);

/// Pages and stream servers yt-dlp knows by name (its own readers do more than the list): never the quick way.
const QUICK_NEVER: &[&str] = &[
    "youtube.com", "youtu.be", "youtube-nocookie.com", "googlevideo.com", "google.com", "vimeo.com", "vimeocdn.com", "dailymotion.com", "dmcdn.net",
    "x.com", "twitter.com", "twimg.com", "instagram.com", "cdninstagram.com", "facebook.com", "fbcdn.net", "tiktok.com", "tiktokcdn.com",
    "twitch.tv", "ttvnw.net", "reddit.com", "redd.it", "bilibili.com", "bilivideo.com", "soundcloud.com", "sndcdn.com", "netflix.com",
    "nflxvideo.net", "primevideo.com", "disneyplus.com", "hulu.com", "spotify.com",
];

const QUICK_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

fn host_in(host: &str, list: &[&str]) -> bool {
    list.iter().any(|d| host == *d || host.ends_with(&format!(".{d}")))
}

/// The stream's server and the page it played on: both are remembered when the quick way fails.
fn quick_hosts(url: &str) -> Vec<String> {
    let page = page_info(url).and_then(|p| p.referer);
    [Some(url.to_string()), page].into_iter().flatten().filter_map(|u| crate::engine::host_of(&u)).collect()
}

fn slow_file() -> PathBuf {
    crate::engine::data_dir().join("quick-list-off.json")
}

/// Sites where the quick way failed once (host → when, ms): they go the old yt-dlp way from then on.
fn slow_sites() -> std::collections::BTreeMap<String, u64> {
    std::fs::read(slow_file()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

/// The quick way is never tried for `url` (see the list above).
fn quick_unsure(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    let path = url::Url::parse(url).map(|u| u.path().to_ascii_lowercase()).unwrap_or_default();
    let slow = slow_sites();
    is_youtube(url)
        || needs_chrome(url)
        || path.ends_with(".mpd")
        || !lower.starts_with("http")
        || quick_hosts(url).iter().any(|h| host_in(h, QUICK_NEVER) || slow.contains_key(h))
}

/// The quick way failed for this link (its list couldn't be read, or its download got no bytes): its site goes the
/// old way from now on, and this link's quick answer is dropped.
pub fn quick_failed(url: &str) {
    QUICK.locked().map.remove(url);
    let mut slow = slow_sites();
    for h in quick_hosts(url) {
        slow.insert(h, crate::engine::now_ms_pub());
    }
    while slow.len() > 500 {
        let oldest = slow.iter().min_by_key(|(_, t)| **t).map(|(h, _)| h.clone());
        oldest.map(|h| slow.remove(&h));
    }
    let _ = std::fs::create_dir_all(crate::engine::data_dir());
    let _ = std::fs::write(slow_file(), serde_json::to_vec_pretty(&slow).unwrap_or_default());
}

/// WinDM's own quick lookup of `url`, when there is one and yt-dlp's isn't there yet (a download then starts from it).
pub fn quick_info(url: &str) -> Option<std::sync::Arc<serde_json::Value>> {
    if RAW.locked().get(url, std::time::Instant::now()).is_some() {
        return None; // yt-dlp's own answer came in: the old way
    }
    QUICK.locked().get(url, std::time::Instant::now())
}

/// The site's cookies for `url` as yt-dlp keeps them in a format (`split_cookies` reads them back): only the lines
/// the browser would send to that server.
pub fn cookie_field(text: &str, url: &str) -> Option<String> {
    let host = crate::engine::host_of(url)?;
    let mut out = Vec::new();
    for line in text.lines().filter(|l| !l.starts_with('#') && !l.trim().is_empty()) {
        let f: Vec<&str> = line.split('\t').collect();
        let [domain, _, path, _, _, name, value] = f[..] else { continue };
        let d = domain.trim_start_matches('.').to_ascii_lowercase();
        if !d.is_empty() && (host == d || host.ends_with(&format!(".{d}"))) {
            out.push(format!("{name}={value}; Domain={d}; Path={path}"));
        }
    }
    (!out.is_empty()).then(|| out.join("; "))
}

fn video_codec(c: &str) -> bool {
    ["avc", "hvc", "hev", "vp0", "vp8", "vp9", "av01", "dvh", "dva"].iter().any(|p| c.starts_with(p))
}

/// A quality that names only sound codecs (some lists offer sound alone as a quality): yt-dlp lists it as audio.
fn sound_only(v: &windm_core::hls::Variant) -> bool {
    v.height.is_none() && v.codecs.as_deref().is_some_and(|c| c.split(',').map(str::trim).all(|c| !c.is_empty() && !video_codec(c)))
}

/// yt-dlp-like formats for a master list: one per quality (picture + sound, or picture only when the sound is a
/// separate list), then each separate sound list (the default last: the download takes the last best one).
fn quick_formats(master: &windm_core::hls::Master, base: &str, headers: &serde_json::Value, cookies: Option<&str>) -> Vec<serde_json::Value> {
    let with_extras = |mut f: serde_json::Value| {
        f["manifest_url"] = base.into();
        f["protocol"] = "m3u8_native".into();
        f["ext"] = "mp4".into();
        f["http_headers"] = headers.clone();
        if let Some(c) = cookies {
            f["cookies"] = c.into();
        }
        f
    };
    let mut out = Vec::new();
    let mut audio_codec = None;
    for v in master.variants.iter().filter(|v| sound_only(v)) {
        let f = serde_json::json!({
            "format_id": format!("hls-audio-{}", v.bandwidth / 1000),
            "url": v.uri,
            "vcodec": "none",
            "acodec": v.codecs.as_deref().unwrap_or("").split(',').next().unwrap_or("").trim(),
            "tbr": v.bandwidth as f64 / 1000.0,
            "abr": v.bandwidth as f64 / 1000.0,
        });
        out.push(with_extras(f));
    }
    for v in master.variants.iter().filter(|v| !sound_only(v)) {
        let codecs: Vec<&str> = v.codecs.as_deref().unwrap_or("").split(',').map(str::trim).filter(|c| !c.is_empty()).collect();
        let vcodec = codecs.iter().find(|c| video_codec(c)).copied();
        let acodec = codecs.iter().find(|c| !video_codec(c)).copied();
        audio_codec = audio_codec.or(acodec);
        let separate = v.audio.as_ref().is_some_and(|g| master.audio.iter().any(|r| &r.group == g && r.uri.is_some()));
        let mut f = serde_json::json!({
            "format_id": format!("hls-{}", v.bandwidth / 1000),
            "url": v.uri,
            "tbr": v.bandwidth as f64 / 1000.0,
        });
        if let Some(h) = v.height {
            f["height"] = h.into();
        }
        if let Some(w) = v.width {
            f["width"] = w.into();
        }
        if let Some(fps) = v.fps {
            f["fps"] = fps.into();
        }
        if let Some(c) = vcodec {
            f["vcodec"] = c.into();
        }
        if separate {
            f["acodec"] = "none".into();
        } else if let Some(c) = acodec {
            f["acodec"] = c.into();
        } else if vcodec.is_some() {
            f["acodec"] = "none".into(); // the list names only a picture codec: no sound in this one
        }
        out.push(with_extras(f));
    }
    let mut tracks: Vec<&windm_core::hls::Rendition> = Vec::new();
    for r in master.audio.iter().filter(|r| r.uri.is_some()) {
        if !tracks.iter().any(|t| t.uri == r.uri) {
            tracks.push(r);
        }
    }
    tracks.sort_by_key(|r| r.default);
    for (i, r) in tracks.iter().enumerate() {
        let mut f = serde_json::json!({
            "format_id": format!("hls-audio-{i}"),
            "url": r.uri,
            "vcodec": "none",
        });
        if let Some(c) = audio_codec {
            f["acodec"] = c.into();
        }
        if let Some(l) = &r.language {
            f["language"] = l.as_str().into();
        }
        out.push(with_extras(f));
    }
    out
}

/// WinDM reads the caught stream list `url` itself (with the player's headers and, on a click, the site's cookies)
/// and gives the menu's rows. None = not sure: the caller asks yt-dlp, as before. At most ~5 s.
pub async fn quick_lookup(url: &str, cookies: Option<&str>) -> Option<VideoInfo> {
    if quick_unsure(url) {
        return None;
    }
    if let Some(v) = QUICK.locked().get(url, std::time::Instant::now()) {
        return Some(info_from(&v, v["formats"].as_array()?));
    }
    let page = page_info(url).unwrap_or_default();
    let mut headers = serde_json::json!({ "User-Agent": page.user_agent.clone().unwrap_or_else(|| QUICK_UA.to_string()) });
    if let Some(r) = &page.referer {
        headers["Referer"] = r.as_str().into();
    }
    for (k, v) in &page.headers {
        headers[k.as_str()] = v.as_str().into();
    }
    let cookies = cookies.and_then(|c| cookie_field(c, url));
    let probe = serde_json::json!({ "url": url, "http_headers": headers, "cookies": cookies });
    let client = crate::engine::client_for_format(&probe);
    let wait = std::time::Duration::from_secs(4);
    let read = tokio::time::timeout(wait, windm_core::hls::read_playlist(&client, url)).await;
    let (base, list) = match read {
        Ok(Ok(r)) => r,
        // Refused or not a list WinDM reads: yt-dlp (it may act like Chrome); a refusal is remembered.
        Ok(Err(windm_core::WindmError::BadStatus(..))) => {
            quick_failed(url);
            return None;
        }
        _ => return None,
    };
    let formats = match &list {
        windm_core::hls::Playlist::Master(m) => {
            // Every quality needs its picture size (else the menu can't name it): unsure otherwise.
            if m.variants.len() > 1 && m.variants.iter().any(|v| v.height.is_none() && !sound_only(v)) {
                return None;
            }
            quick_formats(m, base.as_str(), &headers, cookies.as_deref())
        }
        windm_core::hls::Playlist::Media(_) => {
            let mut f = serde_json::json!({ "format_id": "hls", "url": base.as_str(), "manifest_url": base.as_str(), "protocol": "m3u8_native", "ext": "mp4", "http_headers": headers });
            if let Some(c) = &cookies {
                f["cookies"] = c.as_str().into();
            }
            vec![f]
        }
    };
    // One quality's piece list read the way the download reads it: live, DRM or ads in parts → yt-dlp.
    let media = match &list {
        windm_core::hls::Playlist::Media(m) => m.clone(),
        windm_core::hls::Playlist::Master(_) => {
            let best = formats.iter().filter(|f| f["vcodec"] != "none").max_by_key(|f| f["height"].as_u64().unwrap_or(0))?;
            let client = crate::engine::client_for_format(best);
            let load = windm_core::hls::load_media_from(&client, best["url"].as_str()?, Some(base.as_str()), None);
            match tokio::time::timeout(wait, load).await {
                Ok(Ok(m)) => m,
                _ => return None,
            }
        }
    };
    if media.pieces.is_empty() || windm_core::hls::unsupported(&media).is_some() {
        return None;
    }
    let seconds: f64 = media.pieces.iter().map(|p| p.duration).sum();
    let stem = base.path_segments().and_then(|mut s| s.next_back()).map(|n| n.trim_end_matches(".m3u8").to_string()).filter(|n| !n.is_empty()).unwrap_or_else(|| "video".into());
    let v = serde_json::json!({
        "id": stem,
        "title": page.title.clone().unwrap_or_else(|| stem.clone()),
        "extractor_key": "Generic",
        "webpage_url": url,
        "original_url": url, // names the file after the page (`video_base`), as yt-dlp's answer does
        "duration": if seconds > 0.0 { serde_json::json!(seconds) } else { serde_json::Value::Null },
        "formats": formats,
        "_windm_quick": true,
    });
    let info = info_from(&v, &formats);
    QUICK.locked().put(url.to_string(), std::sync::Arc::new(v), std::time::Instant::now());
    Some(info)
}

/// yt-dlp's answer for `url`, looked up once behind a quick answer (`lookup` runs it): the background run and the
/// add-on's second ask (`full`) wait for the same run.
pub async fn full_answer<F: std::future::Future<Output = Result<VideoInfo, String>>>(url: &str, lookup: F) -> Result<VideoInfo, String> {
    let cell = {
        let mut map = FULL.locked();
        map.retain(|_, (at, _)| at.elapsed() < std::time::Duration::from_secs(10 * 60));
        map.entry(url.to_string()).or_insert_with(|| (std::time::Instant::now(), Default::default())).1.clone()
    };
    cell.get_or_init(|| lookup).await.clone()
}

#[cfg(test)]
mod tests {
    fn quick_master(text: &str) -> Vec<serde_json::Value> {
        let base = url::Url::parse("https://cdn.example.test/v/master.m3u8?token=1").unwrap();
        let windm_core::hls::Playlist::Master(m) = windm_core::hls::parse(text, &base).unwrap() else { panic!("master") };
        super::quick_formats(&m, base.as_str(), &serde_json::json!({ "Referer": "https://page.test/" }), None)
    }

    #[test]
    fn quick_list_gives_the_same_rows_and_streams_as_ytdlp_would() {
        // Picture and sound in each quality (the usual player list).
        let f = quick_master(
            "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=800000,RESOLUTION=640x360,CODECS=\"avc1.4d401e,mp4a.40.2\"\n360/index.m3u8\n\
             #EXT-X-STREAM-INF:BANDWIDTH=2500000,RESOLUTION=1280x720,CODECS=\"avc1.4d401f,mp4a.40.2\"\n720/index.m3u8\n\
             #EXT-X-STREAM-INF:BANDWIDTH=5000000,RESOLUTION=1920x1080,CODECS=\"avc1.640028,mp4a.40.2\"\n1080/index.m3u8\n",
        );
        let v = serde_json::json!({ "title": "t", "formats": f });
        let info = super::info_from(&v, &f);
        let ids: Vec<&str> = info.qualities.iter().map(|q| q.id.as_str()).collect();
        assert_eq!(ids, ["best", "1080", "720", "360", "audio"]);
        assert_eq!(info.qualities[1].label, "1080p");
        let (video, audio) = super::pick_streams(&f, "720").unwrap();
        assert_eq!(video["url"], "https://cdn.example.test/v/720/index.m3u8");
        assert_eq!(video["manifest_url"], "https://cdn.example.test/v/master.m3u8?token=1");
        assert_eq!(video["http_headers"]["Referer"], "https://page.test/");
        assert!(audio.is_none(), "sound is inside each quality");
        assert!(super::is_hls(&video));
    }

    #[test]
    fn quick_list_takes_the_separate_default_sound() {
        let f = quick_master(
            "#EXTM3U\n#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"a\",NAME=\"Hindi\",DEFAULT=YES,URI=\"a/hi.m3u8\"\n\
             #EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"a\",NAME=\"English\",DEFAULT=NO,URI=\"a/en.m3u8\"\n\
             #EXT-X-STREAM-INF:BANDWIDTH=2500000,RESOLUTION=1280x720,CODECS=\"avc1.4d401f,mp4a.40.2\",AUDIO=\"a\"\n720.m3u8\n",
        );
        let (video, audio) = super::pick_streams(&f, "best").unwrap();
        assert_eq!(video["url"], "https://cdn.example.test/v/720.m3u8");
        assert_eq!(audio.unwrap()["url"], "https://cdn.example.test/v/a/hi.m3u8");
    }

    #[test]
    fn quick_list_without_codecs_still_picks_picture_and_sound() {
        let f = quick_master("#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=900000,RESOLUTION=854x480\n480.m3u8\n#EXT-X-STREAM-INF:BANDWIDTH=300000,RESOLUTION=426x240\n240.m3u8\n");
        let (video, audio) = super::pick_streams(&f, "best").unwrap();
        assert_eq!(video["url"], "https://cdn.example.test/v/480.m3u8");
        assert!(audio.is_none());
    }

    #[test]
    fn quick_list_lists_sound_only_qualities_as_audio() {
        let f = quick_master(
            "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=932000,CODECS=\"mp4a.40.2,avc1.66.30\",RESOLUTION=448x200\nv1.m3u8\n\
             #EXT-X-STREAM-INF:BANDWIDTH=2468000,CODECS=\"mp4a.40.2,avc1.100.40\",RESOLUTION=1680x750\nv2.m3u8\n\
             #EXT-X-STREAM-INF:BANDWIDTH=136000,CODECS=\"mp4a.40.2\"\na.m3u8\n",
        );
        let v = serde_json::json!({ "title": "t", "formats": f });
        let ids: Vec<String> = super::info_from(&v, &f).qualities.into_iter().map(|q| q.label).collect();
        assert_eq!(ids, ["Best available", "720p", "240p", "Audio only (MP3)"]);
        let (video, audio) = super::pick_streams(&f, "best").unwrap();
        assert_eq!(video["url"], "https://cdn.example.test/v/v2.m3u8");
        assert!(audio.is_none(), "the picture's own list has sound");
    }

    #[test]
    fn quick_cookies_only_for_the_streams_server() {
        let text = ".cdn.example.test\tTRUE\t/\tTRUE\t0\tcf\tabc\nother.test\tFALSE\t/\tFALSE\t0\tx\ty\n";
        assert_eq!(super::cookie_field(text, "https://s1.cdn.example.test/a.m3u8").as_deref(), Some("cf=abc; Domain=cdn.example.test; Path=/"));
        assert_eq!(super::cookie_field(text, "https://elsewhere.test/a.m3u8"), None);
    }

    #[test]
    fn names_qualities_like_youtube() {
        let r = |w, h| super::quality_rung(Some(w), h);
        assert_eq!([r(1080, 1920), r(720, 1280), r(480, 854), r(360, 640), r(240, 426), r(144, 256)], [1080, 720, 480, 360, 240, 144]);
        assert_eq!([r(1920, 1080), r(1920, 800), r(1280, 720), r(854, 480), r(256, 144)], [1080, 1080, 720, 480, 144]);
        assert_eq!([r(1080, 1350), r(720, 900), r(608, 1080), r(3840, 2160)], [1080, 720, 480, 2160]);
        assert_eq!(super::quality_rung(None, 720), 720);
    }

    #[test]
    fn names_a_video_the_same_way_for_both_downloads() {
        let info = serde_json::json!({ "title": "How to cook: pasta?", "id": "abc123" });
        assert_eq!(super::video_base(Some(&info), None, None).as_deref(), Some("How to cook  pasta  [abc123]"));
        assert_eq!(super::video_base(Some(&info), Some(7), None).as_deref(), Some("07 - How to cook  pasta  [abc123]"));
        assert_eq!(super::video_base(None, None, None), None);
        assert_eq!(super::video_ext("best", Some("mkv")), Some("mkv"));
        assert_eq!(super::video_ext("audio", None), Some("mp3"));
        assert_eq!(super::video_ext("audio", Some("original")), None);
    }

    #[test]
    fn picks_a_free_name_with_a_number() {
        let dir = std::env::temp_dir().join(format!("windm-free-stem-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        assert_eq!(super::free_stem(&dir, "clip [x]", "mp4"), "clip [x]");
        std::fs::write(dir.join("clip [x].mp4"), b"").unwrap();
        assert_eq!(super::free_stem(&dir, "clip [x]", "mp4"), "clip [x] (1)");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn reads_the_total_from_content_range() {
        assert_eq!(super::total_from_content_range("bytes 0-0/6186242"), Some(6186242));
        assert_eq!(super::total_from_content_range("bytes 0-0/*"), None);
        assert_eq!(super::total_from_content_range("garbage"), None);
    }

    #[test]
    fn instagram_limit_in_plain_words() {
        let e = super::explain("ERROR: [Instagram] abc: The webpage request was redirected to the login page. You have exceeded the rate-limit for accessing posts anonymously.");
        assert!(e.starts_with("Instagram didn't let WinDM read this post"), "{e}");
        assert_eq!(super::explain("ERROR: [generic] other"), "[generic] other");
    }

    #[test]
    fn vimeo_links_become_player_links() {
        assert_eq!(super::ytdlp_url("https://vimeo.com/76979871").unwrap(), "https://player.vimeo.com/video/76979871");
        assert_eq!(super::ytdlp_url("https://vimeo.com/channels/staffpicks/76979871").unwrap(), "https://player.vimeo.com/video/76979871");
        assert_eq!(super::ytdlp_url("https://vimeo.com/76979871/abc123def0").unwrap(), "https://player.vimeo.com/video/76979871?h=abc123def0");
        assert_eq!(super::ytdlp_url("https://www.youtube.com/watch?v=x").unwrap(), "https://www.youtube.com/watch?v=x");
        assert!(super::ytdlp_url("file:///c:/x").is_err());
    }

    #[test]
    fn site_refusals_in_plain_words() {
        // The real texts yt-dlp gave in the full test (2026-12-01).
        let reddit = super::explain("ERROR: [Reddit] 6rrwyj: Account authentication is required. Use --cookies-from-browser or --cookies for the authentication.");
        assert!(reddit.starts_with("Reddit only shows this video to people who are signed in"), "{reddit}");
        let fb = super::explain("ERROR: [facebook] 367: No video found. Check if this post is accessible in your browser without being logged-in. If it is not, then use --cookies-from-browser or --cookies for the authentication.");
        assert!(fb.starts_with("Facebook only shows"), "{fb}");
        let tt = super::explain("ERROR: [TikTok] 674: Your IP address is blocked from accessing this post");
        assert!(tt.starts_with("TikTok doesn't allow this video from your internet connection"), "{tt}");
        let gone = super::explain("ERROR: [vimeo] 560: Unable to download webpage: HTTP Error 404: Not Found (caused by <HTTPError 404: Not Found>)");
        assert_eq!(gone, "The video wasn't found. It may have been deleted or made private.");
        // The photo-post text the Download video window looks for stays as it is.
        assert!(super::explain("ERROR: [Instagram] x: No video formats found!; please report this issue").contains("No video formats found"));
        // YouTube's bot check still wins.
        assert!(super::explain("ERROR: [youtube] x: Sign in to confirm you're not a bot. Use --cookies-from-browser").starts_with(super::BOT_CHECK));
    }

    #[test]
    fn network_errors_in_plain_words() {
        // Texts yt-dlp gave in the owner's Error log (site names changed).
        let dns = super::explain("ERROR: [Instagram] abc: Unable to download webpage: Failed to perform, curl: (6) Could not resolve host: www.example.com (Could not contact DNS servers). See https://curl.se/libcurl/c/libcurl-errors.html first for more details.");
        assert!(dns.starts_with("No internet connection"), "{dns}");
        let dns2 = super::explain("ERROR: [generic] player: Unable to download webpage: HTTPSConnection(host='www.example.com', port=443): Failed to resolve 'www.example.com' ([Errno 11001] getaddrinfo failed)");
        assert!(dns2.starts_with("No internet connection"), "{dns2}");
        let reset = super::explain("ERROR: [generic] x: Unable to download webpage: ('Connection aborted.', ConnectionResetError(10054, 'An existing connection was forcibly closed by the remote host', None, 10054, None))");
        assert!(reset.starts_with("The connection to the video site broke off"), "{reset}");
        let slow = super::explain("ERROR: [generic] x: Unable to download webpage: HTTPSConnectionPool(host='a.example.com', port=443): Read timed out. (read timeout=20.0)");
        assert!(slow.starts_with("The connection to the video site broke off"), "{slow}");
        let refused = super::explain("ERROR: [generic] x: Unable to download webpage: HTTP Error 403: Forbidden (caused by <HTTPError 403: Forbidden>)");
        assert!(refused.starts_with("The video site refused the download (403)"), "{refused}");
        let ip = super::explain("ERROR: [generic] x: Got HTTP Error 403 when using impersonate target \"chrome-152:windows-10\". If you are using a data center IP or VPN/proxy, your IP may be blocked");
        assert!(ip.starts_with("The video site refused the download (403)"), "{ip}");
        let cf = super::explain("ERROR: [generic] Got HTTP Error 403 caused by Cloudflare anti-bot challenge; try again with --extractor-args \"generic:impersonate\"");
        assert!(cf.starts_with("The video site refused the download (403)"), "{cf}");
        let many = super::explain("ERROR: [Reddit] x: HTTP Error 429: Too Many Requests (caused by <HTTPError 429: Too Many Requests>)");
        assert!(many.contains("(429)"), "{many}");
        let down = super::explain("ERROR: [generic] x: Unable to download webpage: HTTP Error 503: Service Temporarily Unavailable");
        assert!(down.starts_with("The video site is having problems right now (503)"), "{down}");
        // The add-on matches "unsupported url" to try the page's own video instead.
        let unknown = super::explain("ERROR: Unsupported URL: https://www.example.com/player");
        assert!(unknown.to_lowercase().contains("unsupported url"), "{unknown}");
        assert!(unknown.starts_with("No video found at this link"), "{unknown}");
        // YouTube's 403 in plain words still lets WinDM try a newer yt-dlp; a network error doesn't.
        assert!(super::newer_ytdlp_may_fix(&super::explain("ERROR: [youtube] abc: HTTP Error 403: Forbidden")));
        assert!(!super::newer_ytdlp_may_fix(&dns));
        assert!(!super::newer_ytdlp_may_fix(&reset));
    }

    use super::*;

    // Round F: a caught stream's page details (from the add-on) are checked, and the page title names the file.
    #[test]
    fn caught_stream_page_details() {
        let url = "https://cdn.example.test/v/master.m3u8";
        remember_page(url, Some("https://news.example.test/clip"), Some("Mozilla/5.0 Edg/150"), Some("A clip"), &Default::default());
        let p = page_info(url).unwrap();
        assert_eq!(p.referer.as_deref(), Some("https://news.example.test/clip"));
        assert_eq!(p.user_agent.as_deref(), Some("Mozilla/5.0 Edg/150"));
        let info = serde_json::json!({ "title": "master", "id": "master", "original_url": url });
        assert_eq!(video_base(Some(&info), None, None).as_deref(), Some("A clip"));
        // a header with a line break, or a referrer that isn't a web link, is dropped
        let bad = "https://cdn.example.test/v/other.m3u8";
        remember_page(bad, Some("file:///C:/x"), Some("UA
X-Evil: 1"), None, &Default::default());
        assert!(page_info(bad).is_none());
    }

    #[test]
    fn refused_lookups_try_as_chrome() {
        assert!(refused_like_a_bot("ERROR: [generic] abc: Unable to download webpage: HTTP Error 403: Forbidden"));
        assert!(refused_like_a_bot("ERROR: [generic] Got HTTP Error 403 caused by Cloudflare anti-bot challenge; try again with --extractor-args \"generic:impersonate\""));
        assert!(!refused_like_a_bot("ERROR: Unsupported URL: https://example.test/x"));
        assert!(!refused_like_a_bot("ERROR: [generic] x: HTTP Error 404: Not Found"));
        let url = "https://cdn.example.test/chrome.m3u8";
        assert!(!needs_chrome(url));
        mark_chrome(url);
        assert!(needs_chrome(url));
    }

    #[test]
    fn player_headers_kept_and_cleaned() {
        // #25: Origin and a player's own header go along; the ones the HTTP library sets itself, the browser's own,
        // and broken names or values are dropped.
        let sent: std::collections::BTreeMap<String, String> = [
            ("Origin", "https://embed.example.test"),
            ("X-Player-Token", "abc123"),
            ("Cookie", "a=b"),
            ("Range", "bytes=0-"),
            ("Sec-Fetch-Mode", "cors"),
            ("Accept", "*/*"),
            ("Bad Name", "x"),
            ("X-Line", "a\nb"),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
        let kept = clean_headers(&sent);
        assert_eq!(kept.len(), 2, "{kept:?}");
        assert_eq!(kept.get("origin").map(String::as_str), Some("https://embed.example.test"));
        assert_eq!(kept.get("x-player-token").map(String::as_str), Some("abc123"));
        let url = "https://cdn.example.test/v/hdr.m3u8";
        remember_page(url, None, None, None, &sent);
        assert_eq!(page_info(url).unwrap().headers, kept);
        // a later lookup without headers keeps the ones already known
        remember_page(url, Some("https://site.example.test/"), None, None, &Default::default());
        let p = page_info(url).unwrap();
        assert_eq!(p.headers, kept);
        assert_eq!(p.referer.as_deref(), Some("https://site.example.test/"));
    }
    use std::time::{Duration, Instant};

    #[test]
    fn video_and_audio_make_one_progress() {
        // The picker said 85 MB; yt-dlp reports the video (61 MB) and then the audio (9 MB), each from 0.
        let mb = 1_000_000;
        let mut p = PartsProgress::new(Some(85 * mb));
        assert_eq!(p.step(30 * mb, Some(61 * mb)), (30 * mb, Some(85 * mb)));
        assert_eq!(p.step(61 * mb, Some(61 * mb)), (61 * mb, Some(85 * mb)));
        assert_eq!(p.step(mb, Some(9 * mb)), (62 * mb, Some(85 * mb)));
        assert_eq!(p.step(9 * mb, Some(9 * mb)), (70 * mb, Some(85 * mb)));
        // Without the picker's size: the parts so far.
        let mut p = PartsProgress::new(None);
        p.step(61 * mb, Some(61 * mb));
        assert_eq!(p.step(0, Some(9 * mb)), (61 * mb, Some(70 * mb)));
    }

    // FEEDBACK #18: WinDM downloads YouTube's plain https streams itself; HLS only when there's no plain file (M1).
    #[test]
    fn picks_the_streams_yt_dlp_would() {
        let f: Vec<serde_json::Value> = serde_json::from_str(r#"[
            {"format_id":"137","ext":"mp4","vcodec":"avc1","acodec":"none","height":1080,"protocol":"https","url":"https://v/137"},
            {"format_id":"136","ext":"mp4","vcodec":"avc1","acodec":"none","height":720,"protocol":"https","url":"https://v/136"},
            {"format_id":"247","ext":"webm","vcodec":"vp9","acodec":"none","height":720,"protocol":"https","url":"https://v/247"},
            {"format_id":"311","ext":"mp4","vcodec":"avc1","acodec":"none","height":720,"fps":60,"protocol":"m3u8_native","url":"https://v/311.m3u8"},
            {"format_id":"140","ext":"m4a","vcodec":"none","acodec":"mp4a","abr":128.0,"protocol":"https","url":"https://a/140"},
            {"format_id":"251","ext":"webm","vcodec":"none","acodec":"opus","abr":160.0,"protocol":"https","url":"https://a/251"}
        ]"#).unwrap();
        let id = |v: &serde_json::Value| v["format_id"].as_str().unwrap().to_string();
        let (v, a) = pick_streams(&f, "720").unwrap();
        assert_eq!((id(&v), a.map(|a| id(&a))), ("136".to_string(), Some("140".to_string())));
        assert_eq!(id(&pick_streams(&f, "best").unwrap().0), "137");
        assert!(pick_streams(&f, "audio").is_none());
        let hls: Vec<serde_json::Value> = serde_json::from_str(r#"[{"ext":"mp4","vcodec":"avc1","acodec":"mp4a","height":720,"protocol":"m3u8_native","url":"https://x/m.m3u8"}]"#).unwrap();
        assert_eq!(pick_streams(&hls, "best").unwrap().0["url"], "https://x/m.m3u8");
        // Only HLS, picture and sound apart (X without plain files): both streams, the sound without a codec name.
        let split: Vec<serde_json::Value> = serde_json::from_str(r#"[
            {"format_id":"hls-audio","protocol":"m3u8_native","vcodec":"none","url":"https://x/a.m3u8"},
            {"format_id":"hls-720","protocol":"m3u8_native","ext":"mp4","vcodec":"avc1","acodec":"none","height":720,"url":"https://x/720.m3u8"},
            {"format_id":"hls-1080","protocol":"m3u8_native","ext":"mp4","vcodec":"avc1","acodec":"none","height":1080,"url":"https://x/1080.m3u8"}
        ]"#).unwrap();
        let (v, a) = pick_streams(&split, "720").unwrap();
        assert_eq!((id(&v), a.map(|a| id(&a))), ("hls-720".to_string(), Some("hls-audio".to_string())));
        // A stream that needs yt-dlp's site code (a key from the site) stays with yt-dlp.
        let keyed: Vec<serde_json::Value> = serde_json::from_str(r#"[{"ext":"mp4","vcodec":"avc1","acodec":"mp4a","height":720,"protocol":"m3u8_native","url":"https://x/k.m3u8","hls_aes":{"key":"00"}}]"#).unwrap();
        assert!(pick_streams(&keyed, "best").is_none());
        // Only DASH (Round M2): picture + sound from the playlist; a live one stays with yt-dlp.
        let dash: Vec<serde_json::Value> = serde_json::from_str(r#"[
            {"format_id":"dash-aac","protocol":"http_dash_segments","manifest_url":"https://x/m.mpd","vcodec":"none","acodec":"mp4a.40.2","tbr":128},
            {"format_id":"dash-v720","protocol":"http_dash_segments","manifest_url":"https://x/m.mpd","ext":"mp4","vcodec":"avc1","acodec":"none","height":720,"tbr":3000},
            {"format_id":"dash-live","protocol":"http_dash_segments_generator","manifest_url":"https://x/l.mpd","ext":"mp4","vcodec":"avc1","acodec":"none","height":1080}
        ]"#).unwrap();
        let (v, a) = pick_streams(&dash, "best").unwrap();
        assert_eq!((id(&v), a.map(|a| id(&a))), ("dash-v720".to_string(), Some("dash-aac".to_string())));
        assert_eq!(dash_want(&v).id.as_deref(), Some("dash-v720"));
        assert!(dash_want(&dash[0]).audio);
        // The site's cookies, each with its own attributes, for the cookie jar of WinDM's own engine (Round M3).
        let text = "sid=abc; Domain=.site.test; Path=/; Secure; Expires=Tue, 01 Dec 2026 10:00:00 GMT;lang=\"en\"; Path=/";
        assert_eq!(split_cookies(text), ["sid=abc; Domain=.site.test; Path=/; Secure; Expires=Tue, 01 Dec 2026 10:00:00 GMT", "lang=en; Path=/"]);
        assert!(split_cookies("").is_empty());
        // In a jar they go to the site (and its subdomains), never to another server the pieces come from.
        use reqwest::cookie::CookieStore;
        let jar = reqwest::cookie::Jar::default();
        let site = reqwest::Url::parse("https://www.site.test/v/list.m3u8").unwrap();
        for c in split_cookies("sid=abc; Domain=.site.test; Path=/") {
            jar.add_cookie_str(&c, &site);
        }
        let header = |u: &str| jar.cookies(&reqwest::Url::parse(u).unwrap()).map(|h| h.to_str().unwrap().to_string());
        assert_eq!(header("https://cdn.site.test/p/1.ts").as_deref(), Some("sid=abc"));
        assert_eq!(header("https://cdn.other.test/p/1.ts"), None);
        // A caught stream with one quality (Round M3): yt-dlp knows nothing about it, it's the whole video.
        let single: Vec<serde_json::Value> = serde_json::from_str(r#"[{"format_id":"0","protocol":"m3u8_native","url":"https://x/one.m3u8","ext":"mp4"}]"#).unwrap();
        assert_eq!(pick_streams(&single, "best").map(|(v, a)| (id(&v), a.is_none())), Some(("0".to_string(), true)));
        assert!(pick_streams(&single, "audio").is_none());
        // Only for that case: a known sound-only stream stays with yt-dlp.
        let sound: Vec<serde_json::Value> = serde_json::from_str(r#"[{"format_id":"a","protocol":"m3u8_native","url":"https://x/a.m3u8","vcodec":"none","acodec":"mp4a"}]"#).unwrap();
        assert!(pick_streams(&sound, "best").is_none());
    }

    // FEEDBACK #16: the picker shows both files that get downloaded and their real total.
    #[test]
    fn quality_parts_name_both_files() {
        let f: Vec<serde_json::Value> = serde_json::from_str(r#"[
            {"format_id":"137","ext":"mp4","vcodec":"avc1.640028","acodec":"none","height":1080,"fps":60,"filesize":389400000},
            {"format_id":"248","ext":"webm","vcodec":"vp9","acodec":"none","height":1080,"fps":60,"filesize":300000000},
            {"format_id":"140","ext":"m4a","vcodec":"none","acodec":"mp4a.40.2","abr":128.0,"filesize":23200000},
            {"format_id":"251","ext":"webm","vcodec":"none","acodec":"opus","abr":160.0,"filesize_approx":25000000},
            {"format_id":"18","ext":"mp4","vcodec":"avc1","acodec":"mp4a","height":360,"fps":30,"filesize_approx":52800000}
        ]"#).unwrap();
        let (note, parts, approx) = parts_for(&f, 1080).unwrap();
        assert_eq!(note, "MP4 · 60 fps");
        assert_eq!(parts, Parts { video: "1080p MP4 (H.264)".into(), video_size: Some(389400000), audio: Some("M4A 128 kbps".into()), audio_size: Some(23200000) });
        assert!(!approx);
        // A format that already has sound is one file; an estimated size is "about".
        let (_, p360, approx360) = parts_for(&f, 360).unwrap();
        assert_eq!(p360.audio, None);
        assert!(approx360);
        assert!(parts_for(&f, 720).is_none());
    }

    // FEEDBACK #26 / #27: X lists plain MP4 files without codec info (they hold picture and sound) next to HLS
    // pieces with a separate sound track. WinDM takes the one plain file: one progress, its real size.
    #[test]
    fn x_plain_mp4_is_one_file() {
        let f: Vec<serde_json::Value> = serde_json::from_str(r#"[
            {"format_id":"hls-audio-128000-Audio","protocol":"m3u8_native","vcodec":"none","url":"u"},
            {"format_id":"http-1280","protocol":"https","ext":"mp4","height":720,"filesize":3000000,"url":"u"},
            {"format_id":"hls-286","protocol":"m3u8_native","ext":"mp4","vcodec":"avc1.640020","acodec":"none","height":720,"url":"u"},
            {"format_id":"http-8768","protocol":"https","ext":"mp4","height":1080,"filesize":18564300,"url":"u"},
            {"format_id":"hls-2834","protocol":"m3u8_native","ext":"mp4","vcodec":"avc1.64002A","acodec":"none","height":1080,"url":"u"}
        ]"#).unwrap();
        let (v, a) = pick_streams(&f, "best").unwrap();
        assert_eq!(v["format_id"], "http-8768");
        assert!(a.is_none());
        assert_eq!(pick_streams(&f, "720").unwrap().0["format_id"], "http-1280");
        let (_, parts, approx) = parts_for(&f, 1080).unwrap();
        assert_eq!((parts.video_size, parts.audio), (Some(18564300), None));
        assert!(!approx);
    }

    // FEEDBACK #1: a video's qualities are remembered for 30 minutes.
    #[test]
    fn knows_when_a_new_yt_dlp_may_help() {
        assert!(newer_ytdlp_may_fix("ERROR: [youtube] abc: Signature extraction failed: Some formats may be missing"));
        assert!(newer_ytdlp_may_fix("ERROR: [youtube] abc: Unable to extract yt initial data; please report this issue ... Confirm you are on the latest version using yt-dlp -U"));
        assert!(newer_ytdlp_may_fix("ERROR: Requested format is not available"));
        assert!(!newer_ytdlp_may_fix(&format!("{BOT_CHECK}YouTube wants to check this network")));
        assert!(!newer_ytdlp_may_fix("ERROR: [youtube] abc: Private video. Sign in if you've been granted access"));
        assert!(!newer_ytdlp_may_fix("ERROR: Unable to download webpage: <urlopen error [Errno 11001] getaddrinfo failed>"));
    }

    #[test]
    fn cache_keeps_30_minutes() {
        let t0 = Instant::now();
        let mut c = TtlCache::default();
        c.put("https://youtu.be/x".into(), 7, t0);
        assert_eq!(c.get("https://youtu.be/x", t0 + Duration::from_secs(29 * 60)), Some(7));
        assert_eq!(c.get("https://youtu.be/x", t0 + Duration::from_secs(31 * 60)), None);
        assert_eq!(c.get("https://youtu.be/other", t0), None);
    }

    #[test]
    fn cookie_file_keeps_only_the_links_site() {
        let text = "# Netscape HTTP Cookie File\n.youtube.com\tTRUE\t/\tTRUE\t0\tA\t1\n.google.com\tTRUE\t/\tTRUE\t0\tB\t2\n\
                    .example.com\tTRUE\t/\tTRUE\t0\tC\t3\nvideo.example.com\tFALSE\t/\tTRUE\t0\tD\t4\nnotexample.com\tFALSE\t/\tTRUE\t0\tE\t5\n";
        let read = |url: &str| std::fs::read_to_string(CookieFile::new(text, url).unwrap().path()).unwrap();
        let yt = read("https://www.youtube.com/watch?v=x");
        assert!(yt.contains("\tA\t1") && !yt.contains("\tB\t2") && !yt.contains("\tC\t3"));
        let ex = read("https://video.example.com/a.m3u8");
        assert!(ex.contains("\tC\t3") && ex.contains("\tD\t4") && !ex.contains("\tE\t5") && !ex.contains("\tA\t1"));
        let other = read("https://www.example.com/");
        assert!(other.contains("\tC\t3") && !other.contains("\tD\t4"));
    }

    #[test]
    fn language_folder_and_page_only_answers() {
        assert_eq!(without_language("https://www.bilibili.com/en/video/BV1bK411W797/").as_deref(), Some("https://www.bilibili.com/video/BV1bK411W797/"));
        assert_eq!(without_language("https://example.com/pt-br/watch?v=1").as_deref(), Some("https://example.com/watch?v=1"));
        assert_eq!(without_language("https://example.com/videos/123"), None);
        assert_eq!(without_language("https://example.com/en/"), None);
        assert!(only_page(br#"{"formats":[{"ext":"html","url":"https://x/"}]}"#));
        assert!(only_page(br#"{"ext":"html","url":"https://x/"}"#));
        assert!(!only_page(br#"{"formats":[{"ext":"html"},{"ext":"mp4"}]}"#));
    }
}
