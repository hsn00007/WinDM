//! HLS video streams (Round M1), written from the standard: RFC 8216 "HTTP Live Streaming"
//! (https://www.rfc-editor.org/rfc/rfc8216). A stream is a playlist of small pieces; WinDM fetches the pieces several
//! at once (same speed limits and connections per server as file downloads), decrypts AES-128 pieces (§4.3.2.4,
//! §5.2), keeps every finished piece so Pause, a crash or a restart continue where they stopped, and finally writes
//! the pieces into one file in order (with the stream's init section, §4.3.2.5). FFmpeg then puts that file into an
//! MP4 without re-encoding (the app does that part).
//!
//! Not done here (the caller falls back to yt-dlp): live playlists (no end), DRM (SAMPLE-AES or a key format other
//! than "identity").

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use futures_util::StreamExt;
use reqwest::{Client, Url};
use serde::{Deserialize, Serialize};
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;

use crate::download::{DownloadOptions, DownloadOutcome, ProgressTx};
use crate::error::{Result, WindmError};

/// One quality of a stream (`#EXT-X-STREAM-INF`, §4.3.4.2).
#[derive(Debug, Clone, PartialEq)]
pub struct Variant {
    pub uri: String,
    pub bandwidth: u64,
    pub height: Option<u64>,
    /// Picture width (`RESOLUTION`), its codecs (`CODECS`) and frame rate, when the list names them.
    pub width: Option<u64>,
    pub codecs: Option<String>,
    pub fps: Option<f64>,
    /// The `AUDIO` group whose sound goes with this picture, if the sound is a separate playlist.
    pub audio: Option<String>,
}

/// A separate sound track (`#EXT-X-MEDIA:TYPE=AUDIO`, §4.3.4.1).
#[derive(Debug, Clone, PartialEq)]
pub struct Rendition {
    pub group: String,
    pub uri: Option<String>,
    pub default: bool,
    pub language: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Master {
    pub variants: Vec<Variant>,
    pub audio: Vec<Rendition>,
}

/// How a piece is encrypted (`#EXT-X-KEY`, §4.3.2.4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Key {
    pub method: String,
    pub uri: Option<String>,
    pub iv: Option<[u8; 16]>,
    pub keyformat: Option<String>,
}

/// The init section pieces need first (`#EXT-X-MAP`, §4.3.2.5): fMP4 streams have one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InitSection {
    pub uri: String,
    /// (offset, length)
    pub range: Option<(u64, u64)>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Piece {
    pub uri: String,
    pub duration: f64,
    /// (offset, length) inside `uri` (`#EXT-X-BYTERANGE`, §4.3.2.2).
    pub range: Option<(u64, u64)>,
    pub key: Option<Key>,
    /// Index into `Media::inits`.
    pub init: Option<usize>,
    /// Media sequence number (§4.3.3.2): the IV when the key gives none (§5.2).
    pub seq: u64,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Media {
    pub pieces: Vec<Piece>,
    pub inits: Vec<InitSection>,
    /// `#EXT-X-ENDLIST` or `#EXT-X-PLAYLIST-TYPE:VOD`: the list is complete (not a live stream).
    pub ended: bool,
    /// `#EXT-X-DISCONTINUITY` (§4.3.2.3): parts with their own timestamps (ads); joining them needs more than
    /// putting the pieces end to end, so yt-dlp does those.
    pub discontinuity: bool,
    /// The piece list's link without its query (set by `load_media`): a resumed download keeps its pieces only for
    /// the same list, not another quality of the same length.
    pub source: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Playlist {
    Master(Master),
    Media(Media),
}

/// `NAME=value,NAME="quoted, value"` (§4.2).
fn attributes(s: &str) -> HashMap<String, String> {
    let mut out = HashMap::new();
    let mut rest = s.trim();
    while !rest.is_empty() {
        let Some(eq) = rest.find('=') else { break };
        let name = rest[..eq].trim().to_ascii_uppercase();
        rest = &rest[eq + 1..];
        let value;
        if let Some(r) = rest.strip_prefix('"') {
            let end = r.find('"').unwrap_or(r.len());
            value = r[..end].to_string();
            rest = r.get(end + 1..).unwrap_or("");
            rest = rest.trim_start().strip_prefix(',').unwrap_or(rest);
        } else {
            let end = rest.find(',').unwrap_or(rest.len());
            value = rest[..end].trim().to_string();
            rest = rest.get(end + 1..).unwrap_or("");
        }
        out.insert(name, value);
    }
    out
}

/// `0x` + 32 hex digits (an IV, §4.3.2.4).
fn hex16(s: &str) -> Option<[u8; 16]> {
    let h = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X"))?;
    let h = format!("{:0>32}", h);
    if h.len() != 32 {
        return None;
    }
    let mut out = [0u8; 16];
    for (i, b) in out.iter_mut().enumerate() {
        *b = u8::from_str_radix(&h[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(out)
}

/// `n[@o]` (§4.3.2.2): without `@o` the range starts where the last one of the same file ended.
fn byte_range(s: &str, last_end: Option<u64>) -> Option<(u64, u64)> {
    let (n, o) = match s.split_once('@') {
        Some((n, o)) => (n.trim().parse().ok()?, o.trim().parse().ok()?),
        None => (s.trim().parse().ok()?, last_end.unwrap_or(0)),
    };
    Some((o, n))
}

fn resolve(base: &Url, uri: &str) -> String {
    base.join(uri.trim()).map(|u| u.to_string()).unwrap_or_else(|_| uri.trim().to_string())
}

/// Reads a playlist; `base` is the link it came from (piece links may be relative to it, §4.1).
pub fn parse(text: &str, base: &Url) -> std::result::Result<Playlist, String> {
    let text = text.trim_start_matches('\u{feff}');
    let mut lines = text.lines().map(str::trim).filter(|l| !l.is_empty());
    if lines.next() != Some("#EXTM3U") {
        return Err("not an HLS playlist".into());
    }
    let mut master = Master::default();
    let mut media = Media::default();
    let mut is_master = false;
    let mut pending_variant: Option<HashMap<String, String>> = None;
    let mut duration = 0.0f64;
    let mut range: Option<(u64, u64)> = None;
    let mut last_range_end: Option<(String, u64)> = None;
    let mut key: Option<Key> = None;
    let mut init: Option<usize> = None;
    let mut seq = 0u64;
    let mut next_range_pending: Option<String> = None;
    for line in lines {
        if let Some(tag) = line.strip_prefix('#') {
            let (name, value) = tag.split_once(':').unwrap_or((tag, ""));
            match name {
                "EXT-X-STREAM-INF" => {
                    is_master = true;
                    pending_variant = Some(attributes(value));
                }
                "EXT-X-MEDIA" => {
                    let a = attributes(value);
                    if a.get("TYPE").map(String::as_str) == Some("AUDIO") {
                        master.audio.push(Rendition {
                            group: a.get("GROUP-ID").cloned().unwrap_or_default(),
                            uri: a.get("URI").map(|u| resolve(base, u)),
                            default: a.get("DEFAULT").map(String::as_str) == Some("YES"),
                            language: a.get("LANGUAGE").cloned(),
                        });
                    }
                }
                "EXT-X-MEDIA-SEQUENCE" => seq = value.trim().parse().unwrap_or(0),
                "EXTINF" => duration = value.split(',').next().and_then(|d| d.trim().parse().ok()).unwrap_or(0.0),
                "EXT-X-BYTERANGE" => next_range_pending = Some(value.to_string()),
                "EXT-X-KEY" => {
                    let a = attributes(value);
                    let method = a.get("METHOD").cloned().unwrap_or_else(|| "NONE".into());
                    key = (method != "NONE").then(|| Key {
                        method,
                        uri: a.get("URI").map(|u| resolve(base, u)),
                        iv: a.get("IV").and_then(|v| hex16(v)),
                        keyformat: a.get("KEYFORMAT").cloned(),
                    });
                }
                "EXT-X-MAP" => {
                    let a = attributes(value);
                    if let Some(u) = a.get("URI") {
                        let r = a.get("BYTERANGE").and_then(|b| byte_range(b, None));
                        let sec = InitSection { uri: resolve(base, u), range: r };
                        init = Some(match media.inits.iter().position(|s| *s == sec) {
                            Some(i) => i,
                            None => {
                                media.inits.push(sec);
                                media.inits.len() - 1
                            }
                        });
                    }
                }
                "EXT-X-ENDLIST" => media.ended = true,
                "EXT-X-DISCONTINUITY" => media.discontinuity = true,
                "EXT-X-PLAYLIST-TYPE" if value.trim() == "VOD" => media.ended = true,
                _ => {}
            }
            continue;
        }
        // A link line.
        if let Some(a) = pending_variant.take() {
            master.variants.push(Variant {
                uri: resolve(base, line),
                bandwidth: a.get("BANDWIDTH").and_then(|b| b.parse().ok()).unwrap_or(0),
                height: a.get("RESOLUTION").and_then(|r| r.split_once(['x', 'X'])).and_then(|(_, h)| h.parse().ok()),
                width: a.get("RESOLUTION").and_then(|r| r.split_once(['x', 'X'])).and_then(|(w, _)| w.parse().ok()),
                codecs: a.get("CODECS").filter(|c| !c.trim().is_empty()).cloned(),
                fps: a.get("FRAME-RATE").and_then(|f| f.parse().ok()),
                audio: a.get("AUDIO").cloned(),
            });
            continue;
        }
        let uri = resolve(base, line);
        if let Some(r) = next_range_pending.take() {
            let last = last_range_end.as_ref().filter(|(u, _)| *u == uri).map(|(_, e)| *e);
            range = byte_range(&r, last);
            if let Some((o, n)) = range {
                last_range_end = Some((uri.clone(), o + n));
            }
        }
        media.pieces.push(Piece { uri, duration, range: range.take(), key: key.clone(), init, seq });
        seq += 1;
        duration = 0.0;
    }
    if is_master {
        if master.variants.is_empty() {
            return Err("the playlist lists no qualities".into());
        }
        return Ok(Playlist::Master(master));
    }
    Ok(Playlist::Media(media))
}

/// The quality WinDM takes from a master playlist: the highest at or below `max_height` (None = the best), by
/// picture height, then bandwidth.
pub fn pick_variant(m: &Master, max_height: Option<u64>) -> Option<&Variant> {
    let fits = |v: &&Variant| max_height.is_none_or(|h| v.height.is_none_or(|vh| vh <= h));
    m.variants.iter().filter(fits).max_by_key(|v| (v.height.unwrap_or(0), v.bandwidth)).or_else(|| m.variants.iter().min_by_key(|v| v.bandwidth))
}

/// The sound playlist for `variant`, when its sound is separate: the group's default track, else its first.
pub fn audio_for<'a>(m: &'a Master, variant: &Variant) -> Option<&'a str> {
    let group = variant.audio.as_deref()?;
    let tracks: Vec<&Rendition> = m.audio.iter().filter(|r| r.group == group && r.uri.is_some()).collect();
    tracks.iter().find(|r| r.default).or(tracks.first()).and_then(|r| r.uri.as_deref())
}

/// Saved next to the pieces: a resumed download continues only when the stream still has the same pieces.
#[derive(Debug, Serialize, Deserialize, PartialEq)]
struct Saved {
    pieces: usize,
    seconds: u64,
    #[serde(default)]
    source: String,
}

/// Where the pieces of `out` are kept until they're joined (in the hidden `.windm` folder).
pub fn pieces_dir(out: &Path) -> PathBuf {
    let name = out.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    crate::state::work_dir_for(out).join(format!("{name}.hls"))
}

/// Deletes the pieces of `out` (a download removed or started over).
pub fn clear(out: &Path) {
    let _ = std::fs::remove_dir_all(pieces_dir(out));
}

/// A playlist's text and the link it finally came from (after redirects): relative links resolve against that one.
pub(crate) async fn get_text(client: &Client, url: &str) -> Result<(Url, String)> {
    let resp = client.get(url).send().await?;
    if !resp.status().is_success() {
        return Err(WindmError::BadStatus(resp.status(), url.to_string()));
    }
    let final_url = resp.url().clone();
    Ok((final_url, resp.text().await?))
}

/// A playlist as it is (master or piece list) and the link it finally came from: WinDM's quick quality list for a
/// stream the add-on caught (the app's `media::fast`).
pub async fn read_playlist(client: &Client, url: &str) -> Result<(Url, Playlist)> {
    let (base, text) = get_text(client, url).await?;
    let list = parse(&text, &base).map_err(WindmError::Unsupported)?;
    Ok((base, list))
}

/// The piece list for `url`: a master playlist is followed to its best quality (`max_height` caps it).
pub async fn load_media(client: &Client, url: &str, max_height: Option<u64>) -> Result<Media> {
    load_media_from(client, url, None, max_height).await
}

/// `load_media` for a quality's piece list read from the master list `from` (yt-dlp's `manifest_url`): see
/// `get_text_like`.
pub async fn load_media_from(client: &Client, url: &str, from: Option<&str>, max_height: Option<u64>) -> Result<Media> {
    let base = Url::parse(url).map_err(|e| WindmError::Unsupported(format!("bad link: {e}")))?;
    let from = from.and_then(|f| Url::parse(f).ok());
    let (final_base, text) = get_text_like(client, url, from.as_ref()).await?;
    let without_query = |u: &Url| {
        let mut u = u.clone();
        u.set_query(None);
        u.set_fragment(None);
        u.to_string()
    };
    match parse(&text, &final_base).map_err(WindmError::Unsupported)? {
        Playlist::Media(mut m) => {
            m.source = without_query(&base);
            sign_like_list(client, &mut m, &final_base).await;
            Ok(m)
        }
        Playlist::Master(m) => {
            let v = pick_variant(&m, max_height).ok_or_else(|| WindmError::Unsupported("no quality".into()))?;
            let vbase = Url::parse(&v.uri).map_err(|e| WindmError::Unsupported(e.to_string()))?;
            let (vfinal, vtext) = get_text_like(client, &v.uri, Some(&final_base)).await?;
            match parse(&vtext, &vfinal).map_err(WindmError::Unsupported)? {
                Playlist::Media(mut m) => {
                    m.source = without_query(&vbase);
                    sign_like_list(client, &mut m, &vfinal).await;
                    Ok(m)
                }
                Playlist::Master(_) => Err(WindmError::Unsupported("a quality's playlist is another list of qualities".into())),
            }
        }
    }
}

/// A quality's list whose link has no query, from a master list whose link has one (a token the site's player adds
/// to every request, owner's test 2026-12-20): when the server refuses it (401 / 403), the same list with the master's
/// query is asked for. Its pieces then get that query too when they're refused (`sign_like_list`).
async fn get_text_like(client: &Client, url: &str, from: Option<&Url>) -> Result<(Url, String)> {
    match get_text(client, url).await {
        Err(WindmError::BadStatus(code, _)) if matches!(code.as_u16(), 401 | 403) => {
            let query = from.filter(|f| f.host_str() == Url::parse(url).ok().as_ref().and_then(|u| u.host_str())).and_then(|f| f.query()).filter(|q| !q.is_empty());
            match query {
                Some(q) if Url::parse(url).is_ok_and(|u| u.query().is_none()) => get_text(client, &format!("{url}?{q}")).await,
                _ => Err(WindmError::BadStatus(code, url.to_string())),
            }
        }
        r => r,
    }
}

/// Signed video servers (CloudFront-style `?Policy=…&Signature=…`, Loom and others): the list's link carries the
/// signature, the pieces' links don't, and the server refuses a piece without it (the site's own player adds it).
/// When the first piece is refused (401 / 403) and the same piece with the list's query is accepted, every piece and
/// init part on the list's server without a query of its own gets the list's query. Nothing changes otherwise
/// (add-on test 2026-12-02: Loom's pieces answered 403).
async fn sign_like_list(client: &Client, m: &mut Media, list: &Url) {
    let Some(query) = list.query().filter(|q| !q.is_empty()).map(str::to_string) else { return };
    let unsigned = |uri: &str| Url::parse(uri).is_ok_and(|u| u.query().is_none() && u.host_str() == list.host_str());
    let Some(first) = m.inits.first().map(|i| i.uri.clone()).or_else(|| m.pieces.first().map(|p| p.uri.clone())) else { return };
    if !unsigned(&first) {
        return;
    }
    let refused = |uri: String| async move {
        let r = client.get(&uri).header(reqwest::header::RANGE, "bytes=0-0").send().await;
        r.map(|r| matches!(r.status().as_u16(), 401 | 403)).unwrap_or(false)
    };
    if !refused(first.clone()).await || refused(format!("{first}?{query}")).await {
        return;
    }
    for uri in m.inits.iter_mut().map(|i| &mut i.uri).chain(m.pieces.iter_mut().map(|p| &mut p.uri)) {
        if unsigned(uri) {
            *uri = format!("{uri}?{query}");
        }
    }
}

/// Why WinDM's engine can't download this stream (live or DRM), or None.
pub fn unsupported(m: &Media) -> Option<&'static str> {
    if !m.ended {
        return Some("a live stream");
    }
    if m.pieces.is_empty() {
        return Some("an empty stream");
    }
    if m.discontinuity {
        return Some("a stream in several parts");
    }
    for p in &m.pieces {
        if let Some(k) = &p.key {
            let identity = k.keyformat.as_deref().is_none_or(|f| f == "identity");
            if k.method != "AES-128" || !identity || k.uri.is_none() {
                return Some("protected (DRM)");
            }
        }
    }
    None
}

/// Downloads the HLS stream at `url` (a piece list, or a master list followed to its best quality) into `out`: the
/// pieces joined in order, as the stream's own format (MPEG-TS or fragmented MP4). Resumes from the pieces kept in
/// `pieces_dir(out)`. `Err(Unsupported)` = live or DRM, nothing downloaded.
pub async fn download_hls(
    client: &Client,
    url: &str,
    out: &Path,
    opts: &DownloadOptions,
    cancel: CancellationToken,
    progress_tx: Option<ProgressTx>,
) -> Result<DownloadOutcome> {
    download_hls_from(client, url, None, out, opts, cancel, progress_tx).await
}

/// `download_hls` for a quality's piece list read from the master list `from` (`load_media_from`).
pub async fn download_hls_from(
    client: &Client,
    url: &str,
    from: Option<&str>,
    out: &Path,
    opts: &DownloadOptions,
    cancel: CancellationToken,
    progress_tx: Option<ProgressTx>,
) -> Result<DownloadOutcome> {
    let media = tokio::select! {
        _ = cancel.cancelled() => return Ok(DownloadOutcome::Paused),
        m = load_media_from(client, url, from, None) => match m {
            // Retry of a download whose link ran out (T-16 a): its pieces are kept; say what to do, not "403".
            Err(e) if link_ran_out(&e) && std::fs::read_dir(pieces_dir(out)).is_ok_and(|mut d| d.any(|e| e.is_ok_and(|e| e.path().extension().is_some_and(|x| x == "piece")))) => {
                return Err(WindmError::LinkExpired)
            }
            m => m?,
        },
    };
    let refresh = Arc::new(Refresher::new(client, url, from, &media));
    download_pieces(client, &media, Some(refresh), out, opts, cancel, progress_tx).await
}

/// `download_hls` for a piece list already read.
pub async fn download_media(
    client: &Client,
    media: &Media,
    out: &Path,
    opts: &DownloadOptions,
    cancel: CancellationToken,
    progress_tx: Option<ProgressTx>,
) -> Result<DownloadOutcome> {
    download_pieces(client, media, None, out, opts, cancel, progress_tx).await
}

/// Piece links that run out during a long download (T-16 a, owner 2026-12-29): many sites sign a stream's links
/// with a token that's good for an hour or two, and its pieces then answer 403 / 404. The stream's list is read
/// again from where it came (its own link, else the master list it was picked from, which also renews a token in
/// the list's own link), and the pieces still to do go on with the fresh links. Only a list with the same pieces
/// (same number and playing times) is used.
struct Refresher {
    client: Client,
    url: String,
    from: Option<String>,
    source: String,
    shape: Vec<f64>,
    inits: usize,
    /// (generation, the newest list; None until the first refresh), and whether reading a fresh one failed for the
    /// current generation.
    state: tokio::sync::Mutex<(u64, Option<Arc<Media>>, bool)>,
}

/// How often one download reads its list again (a site that keeps refusing doesn't make WinDM ask forever).
const MAX_REFRESH: u64 = 20;

impl Refresher {
    fn new(client: &Client, url: &str, from: Option<&str>, m: &Media) -> Self {
        Refresher {
            client: client.clone(),
            url: url.to_string(),
            from: from.map(str::to_string),
            source: m.source.clone(),
            shape: m.pieces.iter().map(|p| p.duration).collect(),
            inits: m.inits.len(),
            state: tokio::sync::Mutex::new((0, None, false)),
        }
    }

    fn same_pieces(&self, m: &Media) -> bool {
        m.inits.len() == self.inits && m.pieces.len() == self.shape.len() && m.pieces.iter().zip(&self.shape).all(|(p, d)| (p.duration - d).abs() < 0.01)
    }

    async fn load(&self) -> Option<Media> {
        if let Ok(m) = load_media_from(&self.client, &self.url, self.from.as_deref(), None).await {
            if self.same_pieces(&m) {
                return Some(m);
            }
        }
        // The list's own link has run out too: the master list again, and the same quality from it.
        let from = self.from.as_deref()?;
        let (base, list) = read_playlist(&self.client, from).await.ok()?;
        let uri = match list {
            Playlist::Master(master) => master.variants.into_iter().map(|v| v.uri).find(|u| {
                Url::parse(u).is_ok_and(|mut u| {
                    u.set_query(None);
                    u.set_fragment(None);
                    u.to_string() == self.source
                })
            })?,
            Playlist::Media(_) => base.to_string(),
        };
        let m = load_media_from(&self.client, &uri, Some(from), None).await.ok()?;
        self.same_pieces(&m).then_some(m)
    }

    /// A piece list newer than generation `seen`: its generation and the list. None = no fresh list works.
    async fn fresh(&self, seen: u64) -> Option<(u64, Arc<Media>)> {
        let mut st = self.state.lock().await;
        if st.0 > seen {
            return st.1.clone().map(|m| (st.0, m));
        }
        if st.2 || st.0 >= MAX_REFRESH {
            return None;
        }
        match self.load().await {
            Some(m) => {
                st.0 += 1;
                st.1 = Some(Arc::new(m));
                st.1.clone().map(|m| (st.0, m))
            }
            None => {
                st.2 = true;
                None
            }
        }
    }
}

/// The answers that mean a piece's link ran out.
fn link_ran_out(e: &WindmError) -> bool {
    matches!(e, WindmError::BadStatus(s, _) if matches!(s.as_u16(), 401 | 403 | 404 | 410))
}

async fn download_pieces(
    client: &Client,
    media: &Media,
    refresh: Option<Arc<Refresher>>,
    out: &Path,
    opts: &DownloadOptions,
    cancel: CancellationToken,
    progress_tx: Option<ProgressTx>,
) -> Result<DownloadOutcome> {
    if let Some(why) = unsupported(media) {
        return Err(WindmError::Unsupported(why.into()));
    }
    crate::state::make_work_dir(out)?;
    let dir = pieces_dir(out);
    let total_secs: f64 = media.pieces.iter().map(|p| p.duration).sum();
    let saved = Saved { pieces: media.pieces.len(), seconds: total_secs.round() as u64, source: media.source.clone() };
    let info = dir.join("stream.json");
    let same = std::fs::read(&info).ok().and_then(|b| serde_json::from_slice::<Saved>(&b).ok()).is_some_and(|s| s == saved);
    if !same {
        // Another stream (or the first run): start over.
        let _ = std::fs::remove_dir_all(&dir);
    }
    // The first thing in the shared hidden folder (I-10: another download may remove it while it's empty).
    crate::state::in_work_dir(out, || std::fs::create_dir_all(&dir))?;
    std::fs::write(&info, serde_json::to_vec(&saved)?)?;

    let piece_path = |i: usize| dir.join(format!("{i:06}.piece"));
    let init_path = |i: usize| dir.join(format!("init{i}.piece"));
    let done_bytes = Arc::new(AtomicU64::new(0));
    let done_secs = Arc::new(Mutex::new(0.0f64));
    let mut todo: Vec<Job> = Vec::new();
    for (i, s) in media.inits.iter().enumerate() {
        match std::fs::metadata(init_path(i)) {
            Ok(m) => {
                done_bytes.fetch_add(m.len(), Ordering::Relaxed);
            }
            Err(_) => todo.push(Job { uri: s.uri.clone(), range: s.range, key: None, seq: 0, path: init_path(i), secs: 0.0, slot: Slot::Init(i), gen: 0 }),
        }
    }
    for (i, p) in media.pieces.iter().enumerate() {
        match std::fs::metadata(piece_path(i)) {
            Ok(m) => {
                done_bytes.fetch_add(m.len(), Ordering::Relaxed);
                *done_secs.lock().unwrap() += p.duration;
            }
            Err(_) => todo.push(Job { uri: p.uri.clone(), range: p.range, key: p.key.clone(), seq: p.seq, path: piece_path(i), secs: p.duration, slot: Slot::Piece(i), gen: 0 }),
        }
    }

    // Progress: finished pieces + bytes arriving now; the total is exact when every piece has a byte range,
    // otherwise estimated from the playing time already downloaded (and exact once all are done).
    let live = Arc::new(AtomicU64::new(0));
    let exact_total: Option<u64> = if media.pieces.iter().all(|p| p.range.is_some()) && media.inits.iter().all(|s| s.range.is_some()) {
        Some(media.pieces.iter().filter_map(|p| p.range.map(|r| r.1)).chain(media.inits.iter().filter_map(|s| s.range.map(|r| r.1))).sum())
    } else {
        None
    };
    let report = {
        let (done_bytes, done_secs, live) = (done_bytes.clone(), done_secs.clone(), live.clone());
        move || -> (u64, Option<u64>) {
            let finished = done_bytes.load(Ordering::Relaxed);
            let secs = *done_secs.lock().unwrap();
            let total = exact_total.or_else(|| (secs > 0.0).then(|| (finished as f64 / secs * total_secs) as u64));
            let now = finished + live.load(Ordering::Relaxed);
            (now, total.map(|t| t.max(now)))
        }
    };
    let ticker = progress_tx.clone().map(|tx| {
        let report = report.clone();
        let cancel = cancel.clone();
        tokio::spawn(async move {
            let mut iv = tokio::time::interval(Duration::from_millis(500));
            loop {
                iv.tick().await;
                let _ = tx.send(report());
                if cancel.is_cancelled() {
                    break;
                }
            }
        })
    });

    let jobs = Arc::new(Mutex::new(todo.into_iter().rev().collect::<Vec<_>>()));
    let keys: Arc<tokio::sync::Mutex<HashMap<String, [u8; 16]>>> = Arc::default();
    let stop = cancel.child_token(); // an error in one piece stops the others
    let workers = opts.max_connections.max(1);
    let busy = Arc::new(AtomicUsize::new(0));
    let mut set = JoinSet::new();
    for _ in 0..workers {
        let (jobs, keys, stop, live, done_bytes, done_secs, busy, refresh) =
            (jobs.clone(), keys.clone(), stop.clone(), live.clone(), done_bytes.clone(), done_secs.clone(), busy.clone(), refresh.clone());
        let client = client.clone();
        let opts = opts.clone();
        set.spawn(async move {
            loop {
                if stop.is_cancelled() {
                    return Ok(());
                }
                let Some(mut job) = jobs.lock().unwrap().pop() else { return Ok(()) };
                // Its link ran out (T-16 a): the fresh list's link for the same piece, twice at most per piece.
                let mut renewed = 0;
                let r = loop {
                    let r = fetch_piece(&client, &job, &opts, &keys, &stop, &live, &busy, refresh.is_some()).await;
                    let Some(refresh) = refresh.as_ref().filter(|_| r.as_ref().err().is_some_and(link_ran_out)) else { break r };
                    if renewed >= 2 {
                        break Err(WindmError::LinkExpired);
                    }
                    match refresh.fresh(job.gen).await {
                        Some((gen, m)) => {
                            job.renew(&m);
                            job.gen = gen;
                            renewed += 1;
                        }
                        None => break Err(WindmError::LinkExpired),
                    }
                };
                match r {
                    Ok(Some(n)) => {
                        done_bytes.fetch_add(n, Ordering::Relaxed);
                        *done_secs.lock().unwrap() += job.secs;
                    }
                    Ok(None) => {
                        jobs.lock().unwrap().push(job); // stopped: still to do
                        return Ok(());
                    }
                    Err(e) => {
                        stop.cancel();
                        return Err(e);
                    }
                }
            }
        });
    }
    let mut first_err = None;
    while let Some(r) = set.join_next().await {
        match r {
            Ok(Err(e)) if first_err.is_none() => first_err = Some(e),
            Err(e) if first_err.is_none() => first_err = Some(WindmError::Io(std::io::Error::other(e))),
            _ => {}
        }
    }
    if let Some(tx) = &progress_tx {
        let _ = tx.send(report());
    }
    if let Some(t) = ticker {
        t.abort();
    }
    match first_err {
        Some(WindmError::ConnectionLost) => return Ok(DownloadOutcome::Paused),
        Some(e) => return Err(e),
        None => {}
    }
    if cancel.is_cancelled() || !jobs.lock().unwrap().is_empty() {
        return Ok(DownloadOutcome::Paused);
    }

    // All pieces are here: one file, in order, each init section before the pieces that need it.
    // (Copying a big stream takes seconds: not on the async threads.)
    let tmp = crate::state::part_path_for(out);
    let order: Vec<PathBuf> = {
        let mut v = Vec::new();
        let mut last_init = None;
        for (i, p) in media.pieces.iter().enumerate() {
            if let Some(n) = p.init.filter(|_| p.init != last_init) {
                v.push(init_path(n));
                last_init = p.init;
            }
            v.push(piece_path(i));
        }
        v
    };
    let (tmp2, out2, dir2) = (tmp.clone(), out.to_path_buf(), dir.clone());
    tokio::task::spawn_blocking(move || -> Result<()> {
        use std::io::Write;
        let mut f = std::io::BufWriter::new(std::fs::File::create(&tmp2)?);
        for p in &order {
            f.write_all(&std::fs::read(p)?)?;
        }
        f.flush()?;
        drop(f);
        // A virus scanner checking the new file may hold it for a moment (T-16 d).
        crate::state::waiting_for_lock(|| std::fs::rename(&tmp2, &out2))?;
        let _ = std::fs::remove_dir_all(&dir2);
        Ok(())
    })
    .await
    .map_err(|e| WindmError::Io(std::io::Error::other(e)))??;
    if let Some(tx) = &progress_tx {
        let n = std::fs::metadata(out).map(|m| m.len()).unwrap_or(0);
        let _ = tx.send((n, Some(n)));
    }
    Ok(DownloadOutcome::Completed)
}

struct Job {
    uri: String,
    range: Option<(u64, u64)>,
    key: Option<Key>,
    seq: u64,
    path: PathBuf,
    secs: f64,
    /// Which part of the list it is, and the list generation its link came from (`Refresher`).
    slot: Slot,
    gen: u64,
}

#[derive(Clone, Copy)]
enum Slot {
    Init(usize),
    Piece(usize),
}

impl Job {
    /// The same part's link (and key) from a fresh list.
    fn renew(&mut self, m: &Media) {
        match self.slot {
            Slot::Init(i) => {
                if let Some(s) = m.inits.get(i) {
                    self.uri = s.uri.clone();
                }
            }
            Slot::Piece(i) => {
                if let Some(p) = m.pieces.get(i) {
                    self.uri = p.uri.clone();
                    self.key = p.key.clone();
                }
            }
        }
    }
}

/// The 16-byte AES key at `uri` (fetched once per stream).
async fn key_bytes(client: &Client, uri: &str, keys: &tokio::sync::Mutex<HashMap<String, [u8; 16]>>) -> Result<[u8; 16]> {
    let mut keys = keys.lock().await;
    if let Some(k) = keys.get(uri) {
        return Ok(*k);
    }
    let resp = client.get(uri).send().await?;
    if resp.status() == reqwest::StatusCode::TOO_MANY_REQUESTS {
        return Err(WindmError::TooManyRequests(None));
    }
    if !resp.status().is_success() {
        return Err(WindmError::BadStatus(resp.status(), uri.to_string()));
    }
    let b = resp.bytes().await?;
    let k: [u8; 16] = b.as_ref().try_into().map_err(|_| WindmError::Unsupported("the stream's key isn't 16 bytes".into()))?;
    keys.insert(uri.to_string(), k);
    Ok(k)
}

/// AES-128-CBC with PKCS#7 padding (RFC 8216 §4.3.2.4); the IV is the key's, or the piece's sequence number (§5.2).
pub fn decrypt(data: &mut Vec<u8>, key: &[u8; 16], iv: Option<[u8; 16]>, seq: u64) -> std::result::Result<(), String> {
    use cbc::cipher::{block_padding::Pkcs7, BlockModeDecrypt, KeyIvInit};
    let iv = iv.unwrap_or_else(|| {
        let mut b = [0u8; 16];
        b[8..].copy_from_slice(&seq.to_be_bytes());
        b
    });
    let n = cbc::Decryptor::<aes::Aes128>::new(key.into(), &iv.into())
        .decrypt_padded::<Pkcs7>(data)
        .map_err(|_| "a piece didn't decrypt (wrong key?)".to_string())?
        .len();
    data.truncate(n);
    Ok(())
}

/// One piece, with retries like a file download's connection. `Ok(None)` = stopped (pause). `renewable`: a refused
/// link (`link_ran_out`) comes back after one more try, so a fresh list can be read instead of trying the old link.
#[allow(clippy::too_many_arguments)]
async fn fetch_piece(
    client: &Client,
    job: &Job,
    opts: &DownloadOptions,
    keys: &tokio::sync::Mutex<HashMap<String, [u8; 16]>>,
    stop: &CancellationToken,
    live: &AtomicU64,
    busy: &AtomicUsize,
    renewable: bool,
) -> Result<Option<u64>> {
    let mut attempt = 0u32;
    let mut since = Instant::now(); // last time bytes arrived (dropped connections retry for `retry_for`)
    loop {
        // Connections per server: one of the site's connections for this piece.
        let host = crate::servers::server_key(&job.uri);
        let _permit = match (&opts.servers, &host) {
            (Some(pool), Some(h)) => {
                let p = match pool.try_acquire(h) {
                    Some(p) => p,
                    None => {
                        if busy.load(Ordering::SeqCst) == 0 {
                            if let Some(b) = &opts.on_server_busy {
                                (b.0)();
                            }
                        }
                        tokio::select! {
                            _ = stop.cancelled() => return Ok(None),
                            p = pool.acquire(h) => p,
                        }
                    }
                };
                if let Some(d) = pool.calm(h) {
                    tokio::select! {
                        _ = stop.cancelled() => return Ok(None),
                        _ = tokio::time::sleep(d) => {}
                    }
                }
                Some(p)
            }
            _ => None,
        };
        busy.fetch_add(1, Ordering::SeqCst);
        let mut got = 0u64;
        let r = get_piece(client, job, opts, stop, live, &mut got).await;
        busy.fetch_sub(1, Ordering::SeqCst);
        live.fetch_sub(got, Ordering::Relaxed);
        if got > 0 {
            since = Instant::now();
        }
        // The key is fetched like a piece: a dropped connection or "too many requests" is retried below.
        let r = match (r, &job.key) {
            (Ok(Some(data)), Some(k)) => key_bytes(client, k.uri.as_deref().unwrap_or_default(), keys).await.map(|key| Some((data, Some((key, k))))),
            (Ok(Some(data)), None) => Ok(Some((data, None))),
            (Ok(None), _) => Ok(None),
            (Err(e), _) => Err(e),
        };
        let err = match r {
            Ok(None) => return Ok(None),
            Ok(Some((mut data, key))) => {
                if let Some((key, k)) = key {
                    decrypt(&mut data, &key, k.iv, job.seq).map_err(WindmError::Unsupported)?;
                }
                // A fake picture in front of the piece (T-15): only the media is kept.
                let start = crate::cover::media_start(&data);
                if start > 0 {
                    data.drain(..start);
                }
                let tmp = job.path.with_extension("tmp");
                // T-16 (c): a full drive stops the download with that reason (the pieces saved so far are kept).
                if let Err(e) = tokio::fs::write(&tmp, &data).await {
                    let _ = tokio::fs::remove_file(&tmp).await;
                    return Err(WindmError::Io(e).full_or_self());
                }
                tokio::fs::rename(&tmp, &job.path).await?;
                return Ok(Some(data.len() as u64));
            }
            Err(e) => e,
        };
        drop(_permit);
        let wait = match &err {
            WindmError::TooManyRequests(w) => {
                if let (Some(pool), Some(h)) = (&opts.servers, &host) {
                    pool.too_many(h);
                }
                if since.elapsed() >= opts.retry_for {
                    return Err(WindmError::TooManyRequests(None));
                }
                if let Some(b) = &opts.on_server_busy {
                    (b.0)();
                }
                w.unwrap_or(Duration::from_secs(2))
            }
            e if crate::download::is_connection_error(e) => {
                if since.elapsed() >= opts.retry_for {
                    return Err(WindmError::ConnectionLost);
                }
                let d = Duration::from_secs(2);
                if let Some(w) = &opts.on_wait {
                    (w.0)(d);
                }
                d
            }
            _ => {
                attempt += 1;
                let budget = if renewable && link_ran_out(&err) { 1 } else { opts.retries_per_segment };
                if attempt > budget {
                    return Err(err);
                }
                Duration::from_millis((250 * 2u64.pow(attempt.min(4))).min(4000))
            }
        };
        tokio::select! {
            _ = stop.cancelled() => return Ok(None),
            _ = tokio::time::sleep(wait) => {}
        }
    }
}

/// The bytes of one piece (`Ok(None)` = stopped). `got` counts what arrived, for the live progress.
async fn get_piece(client: &Client, job: &Job, opts: &DownloadOptions, stop: &CancellationToken, live: &AtomicU64, got: &mut u64) -> Result<Option<Vec<u8>>> {
    let mut req = client.get(&job.uri);
    if let Some((o, n)) = job.range {
        req = req.header(reqwest::header::RANGE, format!("bytes={}-{}", o, o + n.max(1) - 1));
    }
    let resp = tokio::select! {
        _ = stop.cancelled() => return Ok(None),
        // A request never answered counts like a dropped connection after "Wait for a server" (fix 21).
        r = tokio::time::timeout(opts.idle_timeout, req.send()) => r.map_err(|_| crate::probe::no_answer(opts.idle_timeout))??,
    };
    let status = resp.status();
    if status == reqwest::StatusCode::TOO_MANY_REQUESTS {
        let wait = resp
            .headers()
            .get(reqwest::header::RETRY_AFTER)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.trim().parse::<u64>().ok())
            .map(|s| Duration::from_secs(s.clamp(1, 120)));
        return Err(WindmError::TooManyRequests(wait));
    }
    let ok = if job.range.is_some() { status == reqwest::StatusCode::PARTIAL_CONTENT } else { status.is_success() };
    if !ok {
        return Err(WindmError::BadStatus(status, job.uri.clone()));
    }
    let mut data = Vec::with_capacity(resp.content_length().unwrap_or(0) as usize);
    let mut stream = resp.bytes_stream();
    loop {
        let next = tokio::select! {
            _ = stop.cancelled() => return Ok(None),
            n = tokio::time::timeout(opts.idle_timeout, stream.next()) => n,
        };
        let chunk = match next {
            Err(_) => return Err(WindmError::Io(std::io::Error::new(std::io::ErrorKind::TimedOut, "no data received"))),
            Ok(None) => break,
            Ok(Some(c)) => c?,
        };
        let wait = async {
            if let Some(l) = &opts.rate_limiter {
                l.take(chunk.len()).await;
            }
            if let Some(l) = &opts.task_limiter {
                l.take(chunk.len()).await;
            }
        };
        tokio::select! {
            _ = stop.cancelled() => return Ok(None),
            _ = wait => {}
        }
        data.extend_from_slice(&chunk);
        *got += chunk.len() as u64;
        live.fetch_add(chunk.len() as u64, Ordering::Relaxed);
    }
    if let Some((_, n)) = job.range {
        if (data.len() as u64) < n {
            return Err(WindmError::Io(std::io::Error::new(std::io::ErrorKind::UnexpectedEof, "the server ended the piece early")));
        }
    }
    Ok(Some(data))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base() -> Url {
        Url::parse("https://cdn.example.test/v/master.m3u8?t=1").unwrap()
    }

    #[test]
    fn reads_a_master_playlist() {
        let text = "#EXTM3U\n#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"aud\",NAME=\"English\",DEFAULT=YES,URI=\"a/en.m3u8\"\n\
            #EXT-X-STREAM-INF:BANDWIDTH=800000,RESOLUTION=640x360,CODECS=\"avc1.4d401e,mp4a.40.2\",AUDIO=\"aud\"\nlow/index.m3u8\n\
            #EXT-X-STREAM-INF:BANDWIDTH=5000000,RESOLUTION=1920x1080,AUDIO=\"aud\"\nhttps://other.test/hd.m3u8\n";
        let Playlist::Master(m) = parse(text, &base()).unwrap() else { panic!("master") };
        assert_eq!(m.variants.len(), 2);
        assert_eq!(m.variants[0].uri, "https://cdn.example.test/v/low/index.m3u8");
        assert_eq!(m.variants[0].height, Some(360));
        assert_eq!(m.variants[0].width, Some(640));
        assert_eq!(m.variants[0].codecs.as_deref(), Some("avc1.4d401e,mp4a.40.2"));
        assert_eq!(m.variants[1].codecs, None);
        let best = pick_variant(&m, None).unwrap();
        assert_eq!(best.uri, "https://other.test/hd.m3u8");
        assert_eq!(pick_variant(&m, Some(720)).unwrap().height, Some(360));
        assert_eq!(audio_for(&m, best), Some("https://cdn.example.test/v/a/en.m3u8"));
    }

    #[test]
    fn reads_pieces_keys_ranges_and_init() {
        let text = "#EXTM3U\n#EXT-X-VERSION:7\n#EXT-X-TARGETDURATION:6\n#EXT-X-MEDIA-SEQUENCE:7\n#EXT-X-MAP:URI=\"init.mp4\"\n\
            #EXT-X-KEY:METHOD=AES-128,URI=\"key.bin\",IV=0x000102030405060708090a0b0c0d0e0f\n\
            #EXTINF:6.0,\n#EXT-X-BYTERANGE:1000@0\nall.mp4\n#EXTINF:4.5,\n#EXT-X-BYTERANGE:500\nall.mp4\n\
            #EXT-X-KEY:METHOD=NONE\n#EXTINF:2,\nlast.m4s\n#EXT-X-ENDLIST\n";
        let Playlist::Media(m) = parse(text, &base()).unwrap() else { panic!("media") };
        assert!(m.ended);
        assert_eq!(m.pieces.len(), 3);
        assert_eq!(m.inits, vec![InitSection { uri: "https://cdn.example.test/v/init.mp4".into(), range: None }]);
        assert_eq!(m.pieces[0].range, Some((0, 1000)));
        assert_eq!(m.pieces[1].range, Some((1000, 500)));
        assert_eq!(m.pieces[1].seq, 8);
        assert_eq!(m.pieces[0].key.as_ref().unwrap().iv.unwrap()[15], 0x0f);
        assert_eq!(m.pieces[2].key, None);
        assert_eq!(m.pieces[2].init, Some(0));
        assert!(unsupported(&m).is_none());
    }

    #[test]
    fn live_and_drm_are_left_to_ytdlp() {
        let live = "#EXTM3U\n#EXTINF:6,\na.ts\n";
        let Playlist::Media(m) = parse(live, &base()).unwrap() else { panic!() };
        assert_eq!(unsupported(&m), Some("a live stream"));
        let drm = "#EXTM3U\n#EXT-X-KEY:METHOD=SAMPLE-AES,URI=\"skd://x\",KEYFORMAT=\"com.apple.streamingkeydelivery\"\n#EXTINF:6,\na.ts\n#EXT-X-ENDLIST\n";
        let Playlist::Media(m) = parse(drm, &base()).unwrap() else { panic!() };
        assert_eq!(unsupported(&m), Some("protected (DRM)"));
        assert!(parse("<html>", &base()).is_err());
        let parts = "#EXTM3U\n#EXTINF:6,\na.ts\n#EXT-X-DISCONTINUITY\n#EXTINF:6,\nad.ts\n#EXT-X-ENDLIST\n";
        let Playlist::Media(m) = parse(parts, &base()).unwrap() else { panic!() };
        assert_eq!(unsupported(&m), Some("a stream in several parts"));
    }

    #[test]
    fn decrypts_aes_128_with_the_sequence_number_as_iv() {
        use cbc::cipher::{block_padding::Pkcs7, BlockModeEncrypt, KeyIvInit};
        let key = [7u8; 16];
        let plain = b"pieces of a video stream, 47 bytes long........".to_vec();
        let mut iv = [0u8; 16];
        iv[8..].copy_from_slice(&42u64.to_be_bytes());
        let mut buf = vec![0u8; plain.len() + 16];
        let enc = cbc::Encryptor::<aes::Aes128>::new(&key.into(), &iv.into()).encrypt_padded_b2b::<Pkcs7>(&plain, &mut buf).unwrap().to_vec();
        let mut data = enc;
        decrypt(&mut data, &key, None, 42).unwrap();
        assert_eq!(data, plain);
    }
}
