//! Spotify songs, albums and playlists (phase 4, docs/MUSIC_PLAN.md; owner: "our own Spotify module", no login ever).
//! Spotify's audio is locked, so WinDM reads the song list from Spotify's public embed page (title, artists, length,
//! cover; album and track number from the song's own page), finds the same song on YouTube Music (same length) and
//! downloads that audio with yt-dlp; the Spotify details are written into the file afterwards (media::tag_audio).
//! The embed page lists at most 100 songs of a playlist (checked 2026-11-25; owner: "first 100, with a note").
use serde::Serialize;

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Song {
    pub id: String,
    pub title: String,
    pub artists: String,
    /// Seconds.
    pub duration: f64,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct SpotifyInfo {
    /// "track", "album" or "playlist".
    pub kind: String,
    pub name: String,
    /// The artists (song, album) or who made the playlist.
    pub subtitle: String,
    pub album: Option<String>,
    pub track_number: Option<u32>,
    pub cover: Option<String>,
    pub songs: Vec<Song>,
    /// Spotify showed only the first 100 songs.
    pub limited: bool,
}

/// The same song on YouTube Music.
#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Match {
    pub url: String,
    pub title: String,
    pub duration: Option<f64>,
    /// Within 3 seconds of Spotify's length.
    pub same: bool,
    /// The best audio's size, when known.
    pub size: Option<u64>,
}

/// ("track" | "album" | "playlist", id) of an open.spotify.com link (also /intl-xx/ and /embed/ links).
pub fn parse_link(url: &str) -> Option<(String, String)> {
    let u = reqwest::Url::parse(url.trim()).ok()?;
    if !u.host_str()?.ends_with("spotify.com") {
        return None;
    }
    let parts: Vec<&str> = u.path_segments()?.filter(|s| !s.is_empty() && !s.starts_with("intl-") && *s != "embed").collect();
    match parts.as_slice() {
        [kind @ ("track" | "album" | "playlist"), id, ..] if id.chars().all(|c| c.is_ascii_alphanumeric()) => Some((kind.to_string(), id.to_string())),
        _ => None,
    }
}

/// The page's data (`__NEXT_DATA__`) → the song / album / playlist.
fn entity(html: &str) -> Option<serde_json::Value> {
    let start = html.find(r#"<script id="__NEXT_DATA__" type="application/json">"#)?;
    let rest = &html[start..];
    let body = &rest[rest.find('>')? + 1..];
    let v: serde_json::Value = serde_json::from_str(&body[..body.find("</script>")?]).ok()?;
    Some(v["props"]["pageProps"]["state"]["data"]["entity"].clone())
}

fn biggest(images: &serde_json::Value) -> Option<String> {
    images.as_array()?.iter().max_by_key(|i| i["maxWidth"].as_u64().or(i["width"].as_u64()).unwrap_or(0))?["url"].as_str().map(String::from)
}

/// What the embed page says about `kind` (pure, tested).
pub fn parse_embed(kind: &str, e: &serde_json::Value) -> Option<SpotifyInfo> {
    let name = e["name"].as_str().or(e["title"].as_str())?.to_string();
    let clean = |s: &str| s.replace('\u{a0}', " ");
    if kind == "track" {
        let artists = e["artists"].as_array().map(|a| a.iter().filter_map(|x| x["name"].as_str()).collect::<Vec<_>>().join(", ")).unwrap_or_default();
        let id = e["id"].as_str().unwrap_or_default().to_string();
        let song = Song { id, title: name.clone(), artists: artists.clone(), duration: e["duration"].as_f64().unwrap_or(0.0) / 1000.0 };
        return Some(SpotifyInfo { kind: kind.into(), name, subtitle: artists, album: None, track_number: None, cover: biggest(&e["visualIdentity"]["image"]), songs: vec![song], limited: false });
    }
    let songs: Vec<Song> = e["trackList"]
        .as_array()?
        .iter()
        .filter_map(|t| {
            Some(Song {
                id: t["uri"].as_str()?.rsplit(':').next()?.to_string(),
                title: t["title"].as_str()?.to_string(),
                artists: clean(t["subtitle"].as_str().unwrap_or_default()),
                duration: t["duration"].as_f64().unwrap_or(0.0) / 1000.0,
            })
        })
        .collect();
    let cover = biggest(&e["coverArt"]["sources"]).or_else(|| biggest(&e["visualIdentity"]["image"]));
    let limited = kind == "playlist" && songs.len() >= 100;
    Some(SpotifyInfo { kind: kind.into(), name: name.clone(), subtitle: clean(e["subtitle"].as_str().unwrap_or_default()), album: (kind == "album").then_some(name), track_number: None, cover, songs, limited })
}

/// Album and track number from a song's own page ("Artist · Album · Song · Year", music:album:track).
pub fn parse_song_page(html: &str) -> (Option<String>, Option<u32>) {
    let meta = |key: &str| -> Option<String> {
        let i = html.find(&format!("\"{key}\" content=\""))? + key.len() + 12;
        Some(html[i..i + html[i..].find('"')?].to_string())
    };
    let album = meta("og:description").and_then(|d| {
        let parts: Vec<&str> = d.split(" · ").collect();
        (parts.len() >= 3 && parts[2] == "Song").then(|| parts[1].to_string())
    });
    (album.map(|a| a.replace("&amp;", "&")), meta("music:album:track").and_then(|n| n.parse().ok()))
}

async fn get(url: &str) -> Result<String, String> {
    let r = crate::engine::client().get(url).send().await.map_err(|e| e.to_string())?;
    if !r.status().is_success() {
        return Err(format!("Spotify answered {}", r.status()));
    }
    r.text().await.map_err(|e| e.to_string())
}

/// Reads a Spotify song, album or playlist link (no login).
pub async fn read(url: &str) -> Result<SpotifyInfo, String> {
    let (kind, id) = parse_link(url).ok_or("This isn't a Spotify song, album or playlist link")?;
    let html = get(&format!("https://open.spotify.com/embed/{kind}/{id}")).await?;
    let mut info = entity(&html).and_then(|e| parse_embed(&kind, &e)).ok_or("Spotify didn't show this one (is it private?)")?;
    if kind == "track" {
        if let Ok(page) = get(&format!("https://open.spotify.com/track/{id}")).await {
            (info.album, info.track_number) = parse_song_page(&page);
        }
    }
    Ok(info)
}

/// Album and track number of one song (for a playlist's songs, read when each is downloaded).
pub async fn song_details(id: &str) -> (Option<String>, Option<u32>) {
    match get(&format!("https://open.spotify.com/track/{id}")).await {
        Ok(page) => parse_song_page(&page),
        Err(_) => (None, None),
    }
}

/// Searches YouTube Music's songs for "artists title" and takes the first of the top 3 whose length is within 3 s
/// (else the closest, marked not the same).
/// Songs already found, so the same playlist opened again doesn't search YouTube Music for every song again (Edge
/// add-on test 2026-11-29: ~4.5 min the second time). Kept while WinDM runs; only real answers are kept.
static FOUND: std::sync::LazyLock<std::sync::Mutex<std::collections::HashMap<String, Match>>> = std::sync::LazyLock::new(Default::default);

pub async fn find(artists: &str, title: &str, duration: f64) -> Result<Option<Match>, String> {
    use crate::lock::Lock;
    let key = format!("{artists}\u{1f}{title}\u{1f}{duration:.0}");
    if let Some(m) = FOUND.locked().get(&key) {
        return Ok(Some(m.clone()));
    }
    let found = search(artists, title, duration).await?;
    if let Some(m) = found.as_ref().filter(|m| m.same) {
        FOUND.locked().insert(key, m.clone());
    }
    Ok(found)
}

async fn search(artists: &str, title: &str, duration: f64) -> Result<Option<Match>, String> {
    let first_artist = artists.split(", ").next().unwrap_or(artists);
    let search = reqwest::Url::parse_with_params("https://music.youtube.com/search", &[("q", format!("{first_artist} {title}"))]).map_err(|e| e.to_string())?;
    let urls = crate::media::search_urls(&format!("{search}#songs"), 3).await?;
    let mut best: Option<Match> = None;
    for url in urls {
        let Ok(v) = crate::media::analyze_video_cached(&url, None).await else { continue };
        let d = v.duration;
        let m = Match { url, title: v.title.clone(), duration: d, same: d.is_some_and(|d| (d - duration).abs() <= 3.0), size: v.audios.first().and_then(|a| a.size) };
        if m.same {
            return Ok(Some(m));
        }
        let off = |m: &Match| m.duration.map(|d| (d - duration).abs()).unwrap_or(f64::MAX);
        if best.as_ref().is_none_or(|b| off(&m) < off(b)) {
            best = Some(m);
        }
    }
    Ok(best)
}

#[cfg(test)]
mod tests {
    use super::*;

    // Live check against Spotify itself (network): `cargo test -p windm live_spotify -- --ignored --nocapture`.
    #[tokio::test]
    #[ignore]
    async fn live_spotify() {
        let song = read("https://open.spotify.com/track/4cOdK2wGLETKBW3PvgPWqT").await.unwrap();
        println!("{} · {} · {:?} · track {:?} · cover {}", song.name, song.subtitle, song.album, song.track_number, song.cover.is_some());
        assert!(song.album.is_some() && song.songs[0].duration > 100.0);
        let list = read("https://open.spotify.com/playlist/37i9dQZF1DX4o1oenSJRJd").await.unwrap();
        println!("{}: {} songs, limited {}", list.name, list.songs.len(), list.limited);
        assert!(list.songs.len() == 100 && list.limited);
    }

    #[test]
    fn reads_spotify_links() {
        assert_eq!(parse_link("https://open.spotify.com/track/4cOdK2wGLETKBW3PvgPWqT?si=x"), Some(("track".into(), "4cOdK2wGLETKBW3PvgPWqT".into())));
        assert_eq!(parse_link("https://open.spotify.com/intl-de/playlist/37i9dQZF1DX4o1oenSJRJd"), Some(("playlist".into(), "37i9dQZF1DX4o1oenSJRJd".into())));
        assert_eq!(parse_link("https://open.spotify.com/artist/0gxyHStUsqpMadRV0Di1Qt"), None);
        assert_eq!(parse_link("https://example.com/track/abc"), None);
    }

    // Shapes as the embed page sends them (2026-11-25).
    #[test]
    fn reads_the_embed_page() {
        let html = r#"<html><script id="__NEXT_DATA__" type="application/json">{"props":{"pageProps":{"state":{"data":{"entity":{"name":"Hits","subtitle":"Spotify","coverArt":{"sources":[{"url":"s","width":64},{"url":"b","width":640}]},"trackList":[{"uri":"spotify:track:AAA","title":"One","subtitle":"X, Y","duration":200500}]}}}}}}</script></html>"#;
        let info = parse_embed("playlist", &entity(html).unwrap()).unwrap();
        assert_eq!(info.songs, vec![Song { id: "AAA".into(), title: "One".into(), artists: "X, Y".into(), duration: 200.5 }]);
        assert_eq!((info.cover.as_deref(), info.limited), (Some("b"), false));
        let page = r#"<meta property="og:description" content="Rick Astley · Whenever You Need Somebody · Song · 1987"/><meta name="music:album:track" content="1"/>"#;
        assert_eq!(parse_song_page(page), (Some("Whenever You Need Somebody".into()), Some(1)));
    }
}
