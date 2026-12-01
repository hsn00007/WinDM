//! DASH video streams (Round M2), written from the standard: ISO/IEC 23009-1 "Dynamic adaptive streaming over HTTP"
//! and the DASH-IF Interoperability Points (https://dashif.org/guidelines/). The playlist (`.mpd`, XML) lists picture
//! and sound tracks ("Representations"), each as pieces described by a `SegmentTemplate` (a link pattern with a
//! number or a time, with or without a `SegmentTimeline`), a `SegmentList`, or a single file (`SegmentBase`).
//!
//! A track's pieces become the same piece list HLS uses (`hls::Media`), so the same downloader fetches them (several
//! at once, limits, connections per server, resume after a pause or crash). A single-file track goes to the normal
//! file engine (several connections, resumable).
//!
//! Not done here (the caller falls back to yt-dlp): live streams (`type="dynamic"`), DRM (`ContentProtection`), and
//! streams in several parts (more than one `Period`).

use std::collections::HashMap;
use std::path::Path;

use reqwest::{Client, Url};
use tokio_util::sync::CancellationToken;

use crate::download::{DownloadOptions, DownloadOutcome, ProgressTx};
use crate::error::{Result, WindmError};
use crate::hls::{InitSection, Media, Piece};

/// One XML element (a small tree is enough for a playlist).
#[derive(Debug, Clone, Default)]
struct El {
    name: String,
    attrs: HashMap<String, String>,
    children: Vec<El>,
    text: String,
}

impl El {
    fn attr(&self, k: &str) -> Option<&str> {
        self.attrs.get(k).map(String::as_str)
    }
    fn child(&self, name: &str) -> Option<&El> {
        self.children.iter().find(|c| c.name == name)
    }
    fn all<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a El> + 'a {
        self.children.iter().filter(move |c| c.name == name)
    }
}

fn xml_tree(text: &str) -> std::result::Result<El, String> {
    use quick_xml::events::Event;
    let mut reader = quick_xml::Reader::from_str(text);
    let mut stack: Vec<El> = vec![El::default()];
    let open = |e: &quick_xml::events::BytesStart| -> std::result::Result<El, String> {
        let mut el = El { name: e.local_name().as_ref().to_string(), ..Default::default() };
        for a in e.attributes() {
            let a = a.map_err(|e| e.to_string())?;
            let k = a.key.local_name().as_ref().to_string();
            let v = a.normalized_value(quick_xml::XmlVersion::Implicit1_0).map_err(|e| e.to_string())?.into_owned();
            el.attrs.insert(k, v);
        }
        Ok(el)
    };
    loop {
        match reader.read_event().map_err(|e| format!("not a valid playlist: {e}"))? {
            Event::Start(e) => stack.push(open(&e)?),
            Event::Empty(e) => {
                let el = open(&e)?;
                stack.last_mut().ok_or("bad playlist")?.children.push(el);
            }
            Event::End(_) => {
                let el = stack.pop().ok_or("bad playlist")?;
                stack.last_mut().ok_or("bad playlist")?.children.push(el);
            }
            Event::Text(t) => {
                if let Some(el) = stack.last_mut() {
                    el.text.push_str(&t.xml10_content());
                }
            }
            Event::CData(t) => {
                if let Some(el) = stack.last_mut() {
                    el.text.push_str(&t.into_inner());
                }
            }
            Event::GeneralRef(r) => {
                // `&amp;` in a link is split out by the reader: put it back.
                let s = if r.is_char_ref() {
                    r.resolve_char_ref().ok().flatten().map(String::from)
                } else {
                    quick_xml::escape::resolve_predefined_entity(&r.xml10_content()).map(String::from)
                };
                if let (Some(el), Some(s)) = (stack.last_mut(), s) {
                    el.text.push_str(&s);
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    let root = stack.pop().ok_or("bad playlist")?;
    root.children.into_iter().find(|c| c.name == "MPD").ok_or_else(|| "not a DASH playlist".into())
}

/// ISO 8601 duration (`PT1H2M3.5S`, `P1DT2H`) in seconds.
fn duration(s: &str) -> Option<f64> {
    let s = s.trim().strip_prefix('P')?;
    let (days, time) = match s.split_once('T') {
        Some((d, t)) => (d, t),
        None => (s, ""),
    };
    let mut total = 0.0;
    let mut take = |part: &str, units: &[(char, f64)]| -> Option<()> {
        let mut num = String::new();
        for c in part.chars() {
            if c.is_ascii_digit() || c == '.' {
                num.push(c);
            } else {
                let mult = units.iter().find(|(u, _)| *u == c)?.1;
                total += num.parse::<f64>().ok()? * mult;
                num.clear();
            }
        }
        num.is_empty().then_some(())
    };
    take(days, &[('Y', 365.0 * 86400.0), ('M', 30.0 * 86400.0), ('W', 7.0 * 86400.0), ('D', 86400.0)])?;
    take(time, &[('H', 3600.0), ('M', 60.0), ('S', 1.0)])?;
    Some(total)
}

/// `a-b` (inclusive) → (offset, length).
fn range(s: &str) -> Option<(u64, u64)> {
    let (a, b) = s.trim().split_once('-')?;
    let (a, b): (u64, u64) = (a.trim().parse().ok()?, b.trim().parse().ok()?);
    (b >= a).then(|| (a, b - a + 1))
}

/// Fills a link pattern (§5.3.9.4.4): `$RepresentationID$`, `$Bandwidth$`, `$Number$` / `$Time$` with an optional
/// `%0Nd` width, `$$` = `$`.
fn fill(pattern: &str, id: &str, bandwidth: u64, number: u64, time: u64) -> String {
    let mut out = String::new();
    let mut rest = pattern;
    while let Some(i) = rest.find('$') {
        out.push_str(&rest[..i]);
        let after = &rest[i + 1..];
        let Some(j) = after.find('$') else {
            out.push_str(&rest[i..]);
            return out;
        };
        let tag = &after[..j];
        let (name, fmt) = tag.split_once('%').unwrap_or((tag, ""));
        let width: usize = fmt.trim_start_matches('0').trim_end_matches('d').parse().unwrap_or(0);
        let num = |n: u64| if width > 0 { format!("{n:0width$}") } else { n.to_string() };
        match name {
            "" => out.push('$'),
            "RepresentationID" => out.push_str(id),
            "Bandwidth" => out.push_str(&num(bandwidth)),
            "Number" => out.push_str(&num(number)),
            "Time" => out.push_str(&num(time)),
            _ => {
                out.push('$');
                out.push_str(tag);
                out.push('$');
            }
        }
        rest = &after[j + 1..];
    }
    out.push_str(rest);
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrackKind {
    Video,
    Audio,
    Other,
}

/// One track the playlist offers (a `Representation`).
#[derive(Debug, Clone, PartialEq)]
pub struct Rep {
    pub id: String,
    pub kind: TrackKind,
    pub bandwidth: u64,
    pub height: Option<u64>,
    pub codecs: Option<String>,
    pub protected: bool,
}

/// A track's content: pieces for the piece downloader, or one file for the file engine.
#[derive(Debug, Clone, PartialEq)]
pub enum Track {
    Pieces(Media),
    File(String),
}

/// A parsed `.mpd`.
#[derive(Debug, Clone)]
pub struct Manifest {
    mpd: El,
    /// Where the playlist came from (relative links resolve against it).
    url: Url,
    /// The link the caller asked for (the resume check uses it; same as `url` without redirects).
    source_url: Url,
    /// Rep, and where it sits: (period, adaptation set, representation) indexes into the tree.
    reps: Vec<(Rep, usize, usize, usize)>,
}

fn base(parent: &Url, el: &El) -> Url {
    match el.child("BaseURL").map(|b| b.text.trim()).filter(|t| !t.is_empty()) {
        Some(t) => parent.join(t).unwrap_or_else(|_| parent.clone()),
        None => parent.clone(),
    }
}

/// Segment information for one track, with what's set lower down overriding what's set higher up (§5.3.9.1).
#[derive(Debug, Default)]
struct SegInfo<'a> {
    attrs: HashMap<String, String>,
    timeline: Option<&'a El>,
    list: Option<&'a El>,
    template: bool,
    base: bool,
}

fn seg_info<'a>(levels: &[&'a El]) -> SegInfo<'a> {
    let mut s = SegInfo::default();
    for el in levels {
        // The lowest level that says how its pieces are addressed decides (template, list or one file); a timeline
        // set higher up only carries on within the same kind.
        if let Some(t) = el.child("SegmentTemplate") {
            if !s.template {
                s.timeline = None;
            }
            (s.template, s.list, s.base) = (true, None, false);
            s.attrs.extend(t.attrs.clone());
            if let Some(tl) = t.child("SegmentTimeline") {
                s.timeline = Some(tl);
            }
        } else if let Some(l) = el.child("SegmentList") {
            if s.list.is_none() {
                s.timeline = None;
            }
            (s.template, s.list, s.base) = (false, Some(l), false);
            for (k, v) in &l.attrs {
                s.attrs.insert(k.clone(), v.clone());
            }
            if let Some(tl) = l.child("SegmentTimeline") {
                s.timeline = Some(tl);
            }
        } else if let Some(b) = el.child("SegmentBase") {
            (s.template, s.list, s.base, s.timeline) = (false, None, true, None);
            s.attrs.extend(b.attrs.clone());
        }
    }
    s
}

fn kind_of(aset: &El, rep: &El) -> TrackKind {
    let pick = |k: &str| rep.attr(k).or_else(|| aset.attr(k)).unwrap_or("");
    let t = format!("{} {} {}", pick("contentType"), pick("mimeType"), pick("codecs")).to_ascii_lowercase();
    if t.contains("video") {
        TrackKind::Video
    } else if t.contains("audio") || t.contains("mp4a") || t.contains("opus") || t.contains("ec-3") {
        TrackKind::Audio
    } else {
        TrackKind::Other
    }
}

/// Reads a playlist; `url` is the link it came from (relative links resolve against it).
pub fn parse(text: &str, url: &str) -> std::result::Result<Manifest, String> {
    let url = Url::parse(url).map_err(|e| format!("bad link: {e}"))?;
    let mpd = xml_tree(text)?;
    let mut reps = Vec::new();
    for (pi, period) in mpd.all("Period").enumerate() {
        for (ai, aset) in period.all("AdaptationSet").enumerate() {
            let aset_protected = aset.child("ContentProtection").is_some();
            for (ri, rep) in aset.all("Representation").enumerate() {
                let attr = |k: &str| rep.attr(k).or_else(|| aset.attr(k));
                reps.push((
                    Rep {
                        id: rep.attr("id").unwrap_or_default().to_string(),
                        kind: kind_of(aset, rep),
                        bandwidth: rep.attr("bandwidth").and_then(|b| b.parse().ok()).unwrap_or(0),
                        height: attr("height").and_then(|h| h.parse().ok()),
                        codecs: attr("codecs").map(String::from),
                        protected: aset_protected || rep.child("ContentProtection").is_some(),
                    },
                    pi,
                    ai,
                    ri,
                ));
            }
        }
    }
    Ok(Manifest { mpd, source_url: url.clone(), url, reps })
}

impl Manifest {
    /// The tracks the playlist offers.
    pub fn reps(&self) -> impl Iterator<Item = &Rep> {
        self.reps.iter().map(|(r, ..)| r)
    }

    /// Why WinDM's engine can't download this playlist (live, several parts), or None. DRM is per track (`Rep`).
    pub fn unsupported(&self) -> Option<&'static str> {
        if self.mpd.attr("type") == Some("dynamic") {
            return Some("a live stream");
        }
        let periods = self.mpd.all("Period").filter(|p| p.all("AdaptationSet").next().is_some()).count();
        if periods > 1 {
            return Some("a stream in several parts");
        }
        if self.reps.is_empty() {
            return Some("an empty stream");
        }
        None
    }

    /// The best picture track at or below `max_height` (None = the best), and the best sound track (when the picture
    /// has none of its own). Protected tracks are left out.
    pub fn pick(&self, max_height: Option<u64>) -> Option<(&Rep, Option<&Rep>)> {
        let ok = |r: &&Rep| !r.protected;
        let video = self
            .reps()
            .filter(ok)
            .filter(|r| r.kind == TrackKind::Video && max_height.is_none_or(|h| r.height.is_none_or(|rh| rh <= h)))
            .max_by_key(|r| (r.height.unwrap_or(0), r.bandwidth))?;
        let audio = self.reps().filter(ok).filter(|r| r.kind == TrackKind::Audio).max_by_key(|r| r.bandwidth);
        Some((video, audio))
    }

    /// The track whose id is `id`.
    pub fn rep(&self, id: &str) -> Option<&Rep> {
        self.reps().find(|r| r.id == id)
    }

    /// A track's pieces (or single file).
    pub fn track(&self, id: &str) -> std::result::Result<Track, String> {
        let rep = self.rep(id).ok_or("no such track")?;
        self.track_of(rep)
    }

    /// The pieces of `rep` (one of this playlist's tracks; ids may repeat across picture and sound).
    pub fn track_of(&self, rep: &Rep) -> std::result::Result<Track, String> {
        let (rep, pi, ai, ri) = self.reps.iter().find(|(r, ..)| std::ptr::eq(r, rep)).ok_or("no such track")?;
        if rep.protected {
            return Err("protected (DRM)".into());
        }
        let period = self.mpd.all("Period").nth(*pi).ok_or("bad playlist")?;
        let aset = period.all("AdaptationSet").nth(*ai).ok_or("bad playlist")?;
        let r = aset.all("Representation").nth(*ri).ok_or("bad playlist")?;
        let base_url = base(&base(&base(&base(&self.url, &self.mpd), period), aset), r);
        let link = |s: &str| base_url.join(s.trim()).map(|u| u.to_string()).unwrap_or_else(|_| s.to_string());
        let seg = seg_info(&[period, aset, r]);
        // The period's length: its own, or the whole stream's minus where the period starts.
        let period_start = period.attr("start").and_then(duration).unwrap_or(0.0);
        let total_secs = period
            .attr("duration")
            .and_then(duration)
            .or_else(|| self.mpd.attr("mediaPresentationDuration").and_then(duration).map(|d| (d - period_start).max(0.0)));
        let num = |k: &str, d: u64| seg.attrs.get(k).and_then(|v| v.parse::<u64>().ok()).unwrap_or(d);
        let timescale = num("timescale", 1).max(1);
        // Media times start at presentationTimeOffset (§5.3.9.2), not at 0.
        let offset = num("presentationTimeOffset", 0);
        let mut media = Media { ended: true, source: format!("{}#{}", self.source_url.as_str().split('?').next().unwrap_or_default(), rep.id), ..Default::default() };

        if seg.template {
            let tmpl = seg.attrs.get("media").ok_or("the playlist's pieces have no link pattern")?;
            if let Some(init) = seg.attrs.get("initialization") {
                media.inits.push(InitSection { uri: link(&fill(init, &rep.id, rep.bandwidth, 0, 0)), range: None });
            }
            let init = (!media.inits.is_empty()).then_some(0);
            let start = num("startNumber", 1);
            if let Some(tl) = seg.timeline {
                // §5.3.9.6: S@t (start), S@d (length), S@r (repeats; -1 = until the next S or the end).
                let ss: Vec<&El> = tl.all("S").collect();
                let mut t = 0u64;
                // The timeline covers the period from its first piece (which may start at a large media time).
                let first = ss.first().and_then(|s| s.attr("t")).and_then(|v| v.parse::<u64>().ok()).unwrap_or(0);
                let mut n = start;
                for (i, s) in ss.iter().enumerate() {
                    if let Some(st) = s.attr("t").and_then(|v| v.parse::<u64>().ok()) {
                        t = st;
                    }
                    let d: u64 = s.attr("d").and_then(|v| v.parse().ok()).filter(|&d| d > 0).ok_or("a piece has no length")?;
                    let r: i64 = s.attr("r").and_then(|v| v.parse().ok()).unwrap_or(0);
                    let count = if r >= 0 {
                        r as u64 + 1
                    } else {
                        let until = ss.get(i + 1).and_then(|n| n.attr("t")).and_then(|v| v.parse::<u64>().ok()).or_else(|| total_secs.map(|s| first + (s * timescale as f64).round() as u64));
                        let until = until.ok_or("the playlist's length isn't given")?;
                        until.saturating_sub(t).div_ceil(d)
                    };
                    for _ in 0..count {
                        let uri = link(&fill(tmpl, &rep.id, rep.bandwidth, n, t));
                        media.pieces.push(Piece { uri, duration: d as f64 / timescale as f64, range: None, key: None, init, seq: n });
                        t += d;
                        n += 1;
                    }
                }
            } else {
                let d = num("duration", 0);
                if d == 0 {
                    return Err("the playlist's pieces have no length".into());
                }
                let secs = total_secs.ok_or("the playlist's length isn't given")?;
                let piece = d as f64 / timescale as f64;
                let count = (secs / piece).ceil().max(1.0) as u64;
                for i in 0..count {
                    let n = start + i;
                    let uri = link(&fill(tmpl, &rep.id, rep.bandwidth, n, offset + i * d));
                    let len = if i + 1 == count { secs - piece * i as f64 } else { piece };
                    media.pieces.push(Piece { uri, duration: len, range: None, key: None, init, seq: n });
                }
            }
        } else if let Some(list) = seg.list {
            if let Some(i) = list.child("Initialization") {
                let uri = i.attr("sourceURL").map(link).unwrap_or_else(|| base_url.to_string());
                media.inits.push(InitSection { uri, range: i.attr("range").and_then(range) });
            }
            let init = (!media.inits.is_empty()).then_some(0);
            let d = num("duration", 0) as f64 / timescale as f64;
            for (i, s) in list.all("SegmentURL").enumerate() {
                let uri = s.attr("media").map(link).unwrap_or_else(|| base_url.to_string());
                media.pieces.push(Piece { uri, duration: d, range: s.attr("mediaRange").and_then(range), key: None, init, seq: i as u64 });
            }
        } else {
            // SegmentBase or nothing: the track is one file at its BaseURL.
            let _ = seg.base;
            return Ok(Track::File(base_url.to_string()));
        }
        if media.pieces.is_empty() {
            return Err("the track lists no pieces".into());
        }
        Ok(Track::Pieces(media))
    }
}

/// Downloads and reads the playlist at `url`.
pub async fn load(client: &Client, url: &str) -> Result<Manifest> {
    // Relative links resolve against where the playlist finally came from (after redirects).
    let (final_url, text) = crate::hls::get_text(client, url).await?;
    let mut m = parse(&text, final_url.as_str()).map_err(WindmError::Unsupported)?;
    // The resume check compares the requested link (without its query), not a CDN's redirect target.
    m.source_url = Url::parse(url).unwrap_or(final_url);
    if let Some(why) = m.unsupported() {
        return Err(WindmError::Unsupported(why.into()));
    }
    Ok(m)
}

/// Which track a caller wants: its id when known (yt-dlp names DASH formats after it, sometimes with a prefix), else
/// the closest by kind, height and bandwidth.
#[derive(Debug, Clone, Default)]
pub struct Want {
    pub id: Option<String>,
    pub audio: bool,
    pub height: Option<u64>,
    pub bandwidth: Option<u64>,
}

impl Manifest {
    /// The track `want` describes.
    pub fn find(&self, want: &Want) -> Option<&Rep> {
        let kind = if want.audio { TrackKind::Audio } else { TrackKind::Video };
        if let Some(id) = want.id.as_deref() {
            // "dash-video=1500000" → "video=1500000": the id itself, or a part after a dash; only a track of the
            // wanted kind (picture or sound), so a short id shared by both can't pick the wrong one.
            let same_kind = |r: &&Rep| r.kind == kind || r.kind == TrackKind::Other;
            let exact = self
                .reps()
                .filter(same_kind)
                .find(|r| r.id == id)
                .or_else(|| self.reps().filter(same_kind).find(|r| !r.id.is_empty() && id.ends_with(&format!("-{}", r.id))));
            if exact.is_some() {
                return exact;
            }
        }
        self.reps().filter(|r| r.kind == kind && !r.protected).min_by_key(|r| {
            let dh = match (want.height, r.height) {
                (Some(a), Some(b)) => a.abs_diff(b),
                _ => 0,
            };
            let db = want.bandwidth.map_or(0, |b| b.abs_diff(r.bandwidth));
            (dh, db)
        })
    }
}

/// Downloads one track of the DASH stream at `url` into `out` (pieces joined in order, or the single file). Resumes
/// from what's already on disk. `Err(Unsupported)` = live, DRM or several parts: nothing downloaded.
pub async fn download_dash(
    client: &Client,
    url: &str,
    want: &Want,
    out: &Path,
    opts: &DownloadOptions,
    cancel: CancellationToken,
    progress_tx: Option<ProgressTx>,
) -> Result<DownloadOutcome> {
    let track = tokio::select! {
        _ = cancel.cancelled() => return Ok(DownloadOutcome::Paused),
        t = check(client, url, want) => t?,
    };
    match track {
        Track::Pieces(media) => crate::hls::download_media(client, &media, out, opts, cancel, progress_tx).await,
        Track::File(file) => crate::download::download(client, &file, out, opts, cancel, progress_tx).await,
    }
}

/// The track `want` names in the DASH stream at `url`, without downloading it. `Err(Unsupported)` = WinDM's engine
/// can't download it (live, DRM, several parts, track missing): callers check this before downloading anything, so
/// a video whose sound can't be done here goes to yt-dlp whole instead of failing halfway.
pub async fn check(client: &Client, url: &str, want: &Want) -> Result<Track> {
    let m = load(client, url).await?;
    let rep = m.find(want).ok_or_else(|| WindmError::Unsupported("the track isn't in the playlist".into()))?;
    if rep.protected {
        return Err(WindmError::Unsupported("protected (DRM)".into()));
    }
    m.track_of(rep).map_err(WindmError::Unsupported)
}

#[cfg(test)]
mod tests {
    use super::*;

    const URL: &str = "https://cdn.example.test/v/manifest.mpd?token=1";

    #[test]
    fn reads_iso_durations() {
        assert_eq!(duration("PT1M30.5S"), Some(90.5));
        assert_eq!(duration("PT2H"), Some(7200.0));
        assert_eq!(duration("P1DT1S"), Some(86401.0));
        assert_eq!(duration("1M"), None);
    }

    #[test]
    fn fills_link_patterns() {
        assert_eq!(fill("$RepresentationID$/seg-$Number%05d$.m4s", "v1", 0, 7, 0), "v1/seg-00007.m4s");
        assert_eq!(fill("t$Time$_$Bandwidth$$$.m4s", "a", 128000, 0, 9000), "t9000_128000$.m4s");
        assert_eq!(fill("plain.mp4", "a", 0, 1, 0), "plain.mp4");
    }

    #[test]
    fn template_with_number_and_fixed_length() {
        let mpd = r#"<?xml version="1.0"?>
<MPD xmlns="urn:mpeg:dash:schema:mpd:2011" type="static" mediaPresentationDuration="PT10S">
  <BaseURL>media/</BaseURL>
  <Period>
    <AdaptationSet mimeType="video/mp4">
      <SegmentTemplate timescale="1000" duration="4000" startNumber="1" initialization="$RepresentationID$/init.mp4" media="$RepresentationID$/$Number%03d$.m4s"/>
      <Representation id="720" bandwidth="3000000" width="1280" height="720" codecs="avc1.64001f"/>
      <Representation id="360" bandwidth="800000" width="640" height="360" codecs="avc1.64001e"/>
    </AdaptationSet>
    <AdaptationSet mimeType="audio/mp4" lang="en">
      <SegmentTemplate timescale="48000" duration="192000" initialization="a/init.mp4" media="a/$Number$.m4s"/>
      <Representation id="aac" bandwidth="128000" codecs="mp4a.40.2"/>
    </AdaptationSet>
  </Period>
</MPD>"#;
        let m = parse(mpd, URL).unwrap();
        assert!(m.unsupported().is_none());
        let (v, a) = m.pick(None).unwrap();
        assert_eq!((v.id.as_str(), a.map(|a| a.id.as_str())), ("720", Some("aac")));
        assert_eq!(m.pick(Some(480)).unwrap().0.id, "360");
        let Track::Pieces(p) = m.track("720").unwrap() else { panic!() };
        assert_eq!(p.inits[0].uri, "https://cdn.example.test/v/media/720/init.mp4");
        assert_eq!(p.pieces.len(), 3);
        assert_eq!(p.pieces[0].uri, "https://cdn.example.test/v/media/720/001.m4s");
        assert_eq!(p.pieces[2].uri, "https://cdn.example.test/v/media/720/003.m4s");
        assert!((p.pieces[2].duration - 2.0).abs() < 1e-9);
        let Track::Pieces(au) = m.track("aac").unwrap() else { panic!() };
        assert_eq!(au.pieces.len(), 3);
        assert_eq!(au.pieces[0].uri, "https://cdn.example.test/v/media/a/1.m4s");
    }

    #[test]
    fn template_with_timeline_and_repeats() {
        let mpd = r#"<MPD type="static" mediaPresentationDuration="PT12S"><Period>
  <AdaptationSet contentType="video">
    <Representation id="v" bandwidth="1" height="1080">
      <SegmentTemplate timescale="90000" initialization="init-$RepresentationID$.mp4" media="chunk-$RepresentationID$-$Time$.m4s">
        <SegmentTimeline><S t="0" d="360000" r="1"/><S d="180000"/><S d="90000" r="-1"/></SegmentTimeline>
      </SegmentTemplate>
    </Representation>
  </AdaptationSet></Period></MPD>"#;
        let m = parse(mpd, URL).unwrap();
        let Track::Pieces(p) = m.track("v").unwrap() else { panic!() };
        let times: Vec<String> = p.pieces.iter().map(|x| x.uri.rsplit('-').next().unwrap().to_string()).collect();
        // 2 × 4 s, 1 × 2 s, then 1 s pieces until 12 s.
        assert_eq!(times, ["0.m4s", "360000.m4s", "720000.m4s", "900000.m4s", "990000.m4s"]);
        let total: f64 = p.pieces.iter().map(|x| x.duration).sum();
        assert!((total - 12.0).abs() < 1e-9);
    }

    #[test]
    fn segment_list_with_ranges_and_single_files() {
        let mpd = r#"<MPD type="static" mediaPresentationDuration="PT8S"><Period>
  <AdaptationSet mimeType="video/mp4">
    <Representation id="list" bandwidth="1" height="480"><BaseURL>https://other.test/a.mp4?x=1&amp;y=2</BaseURL>
      <SegmentList timescale="1" duration="4"><Initialization range="0-99"/><SegmentURL mediaRange="100-199"/><SegmentURL mediaRange="200-299"/></SegmentList>
    </Representation>
    <Representation id="file" bandwidth="2" height="240"><BaseURL>whole.mp4</BaseURL><SegmentBase indexRange="0-500"/></Representation>
  </AdaptationSet></Period></MPD>"#;
        let m = parse(mpd, URL).unwrap();
        let Track::Pieces(p) = m.track("list").unwrap() else { panic!() };
        assert_eq!(p.inits[0], InitSection { uri: "https://other.test/a.mp4?x=1&y=2".into(), range: Some((0, 100)) });
        assert_eq!(p.pieces[1].range, Some((200, 100)));
        assert_eq!(m.track("file").unwrap(), Track::File("https://cdn.example.test/v/whole.mp4".into()));
    }

    #[test]
    fn live_drm_and_parts_are_left_to_ytdlp() {
        let live = r#"<MPD type="dynamic"><Period><AdaptationSet mimeType="video/mp4"><Representation id="v"/></AdaptationSet></Period></MPD>"#;
        assert_eq!(parse(live, URL).unwrap().unsupported(), Some("a live stream"));
        let parts = r#"<MPD type="static"><Period><AdaptationSet mimeType="video/mp4"><Representation id="a"/></AdaptationSet></Period><Period><AdaptationSet mimeType="video/mp4"><Representation id="b"/></AdaptationSet></Period></MPD>"#;
        assert_eq!(parse(parts, URL).unwrap().unsupported(), Some("a stream in several parts"));
        let drm = r#"<MPD type="static" mediaPresentationDuration="PT4S"><Period><AdaptationSet mimeType="video/mp4"><ContentProtection schemeIdUri="urn:mpeg:dash:mp4protection:2011"/><Representation id="v" height="720"/></AdaptationSet></Period></MPD>"#;
        let m = parse(drm, URL).unwrap();
        assert!(m.pick(None).is_none());
        assert!(m.track("v").is_err());
        assert!(parse("<html></html>", URL).is_err());
    }

    #[test]
    fn timeline_starting_late_and_period_start() {
        // A timeline that starts at a large media time (cut from a live recording): the "until the end" piece
        // still covers the whole length.
        let mpd = r#"<MPD type="static" mediaPresentationDuration="PT6S"><Period>
  <AdaptationSet contentType="video"><SegmentTemplate timescale="10" presentationTimeOffset="9000" media="$Time$.m4s">
    <SegmentTimeline><S t="9000" d="20" r="-1"/></SegmentTimeline></SegmentTemplate>
    <Representation id="v" bandwidth="1"/></AdaptationSet></Period></MPD>"#;
        let Track::Pieces(p) = parse(mpd, URL).unwrap().track("v").unwrap() else { panic!() };
        let names: Vec<&str> = p.pieces.iter().map(|x| x.uri.rsplit('/').next().unwrap()).collect();
        assert_eq!(names, ["9000.m4s", "9020.m4s", "9040.m4s"]);
        // A number pattern: pieces only for the period's own length; $Time$ starts at the offset.
        let mpd = r#"<MPD type="static" mediaPresentationDuration="PT10S"><Period start="PT4S">
  <AdaptationSet contentType="video"><SegmentTemplate timescale="1" duration="2" presentationTimeOffset="4" media="$Number$-$Time$.m4s"/>
    <Representation id="v" bandwidth="1"/></AdaptationSet></Period></MPD>"#;
        let Track::Pieces(p) = parse(mpd, URL).unwrap().track("v").unwrap() else { panic!() };
        let names: Vec<&str> = p.pieces.iter().map(|x| x.uri.rsplit('/').next().unwrap()).collect();
        assert_eq!(names, ["1-4.m4s", "2-6.m4s", "3-8.m4s"]);
    }

    #[test]
    fn the_lowest_level_decides_how_pieces_are_addressed() {
        // A template for the set, but one track is a single file of its own.
        let mpd = r#"<MPD type="static" mediaPresentationDuration="PT4S"><Period>
  <AdaptationSet mimeType="video/mp4"><SegmentTemplate timescale="1" duration="2" media="$Number$.m4s"/>
    <Representation id="t" bandwidth="1"/>
    <Representation id="f" bandwidth="1"><BaseURL>one.mp4</BaseURL><SegmentBase indexRange="0-9"/></Representation>
  </AdaptationSet></Period></MPD>"#;
        let m = parse(mpd, URL).unwrap();
        assert!(matches!(m.track("t").unwrap(), Track::Pieces(_)));
        assert_eq!(m.track("f").unwrap(), Track::File("https://cdn.example.test/v/one.mp4".into()));
    }

    #[test]
    fn a_short_id_shared_by_picture_and_sound_picks_the_right_kind() {
        let mpd = r#"<MPD type="static" mediaPresentationDuration="PT4S"><Period>
  <AdaptationSet mimeType="video/mp4"><Representation id="1" bandwidth="1000" height="720"/></AdaptationSet>
  <AdaptationSet mimeType="audio/mp4"><Representation id="1" bandwidth="128"/></AdaptationSet></Period></MPD>"#;
        let m = parse(mpd, URL).unwrap();
        let audio = Want { id: Some("dash-audio-1".into()), audio: true, ..Default::default() };
        assert_eq!(m.find(&audio).unwrap().kind, TrackKind::Audio);
        let video = Want { id: Some("dash-video-1".into()), ..Default::default() };
        assert_eq!(m.find(&video).unwrap().kind, TrackKind::Video);
    }

    #[test]
    fn finds_the_track_ytdlp_named() {
        let mpd = r#"<MPD type="static" mediaPresentationDuration="PT4S"><Period>
  <AdaptationSet mimeType="video/mp4"><Representation id="video=1500000" bandwidth="1500000" height="720"/><Representation id="video=400000" bandwidth="400000" height="360"/></AdaptationSet>
  <AdaptationSet mimeType="audio/mp4"><Representation id="audio=128000" bandwidth="128000"/></AdaptationSet></Period></MPD>"#;
        let m = parse(mpd, URL).unwrap();
        let w = |id: &str| Want { id: Some(id.into()), ..Default::default() };
        assert_eq!(m.find(&w("video=400000")).unwrap().id, "video=400000");
        assert_eq!(m.find(&w("dash-video=1500000")).unwrap().id, "video=1500000");
        let by_size = Want { id: Some("unknown".into()), height: Some(360), ..Default::default() };
        assert_eq!(m.find(&by_size).unwrap().id, "video=400000");
        let audio = Want { audio: true, ..Default::default() };
        assert_eq!(m.find(&audio).unwrap().id, "audio=128000");
    }
}
