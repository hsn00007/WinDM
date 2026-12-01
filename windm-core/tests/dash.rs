//! Round M2: DASH streams in WinDM's own engine, against a local server. A numbered-template track, a timeline track
//! and a single-file track are each downloaded and checked byte for byte.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;
use windm_core::dash::{download_dash, Want};
use windm_core::hls::pieces_dir;
use windm_core::{DownloadOptions, DownloadOutcome, DownloadState};

fn bytes(tag: u8, n: usize) -> Vec<u8> {
    (0..n).map(|i| tag.wrapping_add((i % 251) as u8)).collect()
}

const MPD: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<MPD xmlns="urn:mpeg:dash:schema:mpd:2011" type="static" mediaPresentationDuration="PT20S" minBufferTime="PT2S">
  <Period>
    <AdaptationSet mimeType="video/mp4" segmentAlignment="true">
      <SegmentTemplate timescale="1000" duration="4000" startNumber="1" initialization="v/$RepresentationID$/init.mp4" media="v/$RepresentationID$/$Number%03d$.m4s"/>
      <Representation id="v720" bandwidth="3000000" width="1280" height="720" codecs="avc1.64001f"/>
      <Representation id="v360" bandwidth="800000" width="640" height="360" codecs="avc1.64001e"/>
    </AdaptationSet>
    <AdaptationSet mimeType="audio/mp4" lang="en">
      <Representation id="aac" bandwidth="128000" codecs="mp4a.40.2">
        <SegmentTemplate timescale="48000" initialization="a/init.mp4" media="a/t$Time$.m4s">
          <SegmentTimeline><S t="0" d="192000" r="3"/><S d="192000" r="-1"/></SegmentTimeline>
        </SegmentTemplate>
      </Representation>
    </AdaptationSet>
    <AdaptationSet mimeType="video/mp4">
      <Representation id="whole" bandwidth="500000" height="240"><BaseURL>whole.mp4</BaseURL><SegmentBase indexRange="0-99"/></Representation>
    </AdaptationSet>
  </Period>
</MPD>"#;

/// Every file the server has, and what each track should come out as.
fn files() -> (HashMap<String, Vec<u8>>, HashMap<&'static str, Vec<u8>>) {
    let mut f = HashMap::new();
    let mut want = HashMap::new();
    f.insert("/s/manifest.mpd".to_string(), MPD.as_bytes().to_vec());
    for (id, tag) in [("v720", 10u8), ("v360", 60)] {
        let mut all = bytes(tag, 1000);
        f.insert(format!("/s/v/{id}/init.mp4"), all.clone());
        for n in 1..=5 {
            let p = bytes(tag + n as u8, 150_000 + n * 1000);
            all.extend(&p);
            f.insert(format!("/s/v/{id}/{n:03}.m4s"), p);
        }
        want.insert(id, all);
    }
    let mut audio = bytes(200, 500);
    f.insert("/s/a/init.mp4".into(), audio.clone());
    for i in 0..5u64 {
        let p = bytes(201 + i as u8, 20_000);
        audio.extend(&p);
        f.insert(format!("/s/a/t{}.m4s", i * 192000), p);
    }
    want.insert("aac", audio);
    let whole = bytes(33, 3 * 1024 * 1024);
    f.insert("/s/whole.mp4".into(), whole.clone());
    want.insert("whole", whole);
    (f, want)
}

async fn server() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let files = Arc::new(files().0);
    tokio::spawn(async move {
        loop {
            let (mut sock, _) = listener.accept().await.unwrap();
            let files = files.clone();
            tokio::spawn(async move {
                loop {
                    let mut buf = Vec::new();
                    let mut chunk = [0u8; 2048];
                    while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
                        let n = sock.read(&mut chunk).await.unwrap_or(0);
                        if n == 0 {
                            return;
                        }
                        buf.extend_from_slice(&chunk[..n]);
                    }
                    let req = String::from_utf8_lossy(&buf).to_string();
                    let head = req.starts_with("HEAD");
                    let path = req.split_whitespace().nth(1).unwrap_or("/").to_string();
                    // A playlist link that redirects (relative piece links then belong to the new place).
                    if path == "/r/manifest.mpd" {
                        let _ = sock.write_all(b"HTTP/1.1 302 Found\r\nLocation: /s/manifest.mpd\r\nContent-Length: 0\r\n\r\n").await;
                        continue;
                    }
                    let Some(body) = files.get(&path) else {
                        let _ = sock.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n").await;
                        continue;
                    };
                    let range = req.lines().find_map(|l| l.to_lowercase().strip_prefix("range: bytes=").map(str::to_string));
                    let (status, part, extra) = match range {
                        Some(r) => {
                            let (a, b) = r.trim().split_once('-').unwrap();
                            let a: usize = a.parse().unwrap();
                            let b: usize = if b.is_empty() { body.len() - 1 } else { b.parse().unwrap() };
                            ("206 Partial Content", &body[a..=b], format!("Content-Range: bytes {a}-{b}/{}\r\n", body.len()))
                        }
                        None => ("200 OK", &body[..], String::new()),
                    };
                    let h = format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\nAccept-Ranges: bytes\r\n{extra}\r\n", part.len());
                    if sock.write_all(h.as_bytes()).await.is_err() || head {
                        if head {
                            continue;
                        }
                        return;
                    }
                    for c in part.chunks(32 * 1024) {
                        if sock.write_all(c).await.is_err() {
                            return;
                        }
                        tokio::time::sleep(Duration::from_millis(2)).await;
                    }
                }
            });
        }
    });
    format!("http://{addr}/s/manifest.mpd")
}

fn out_path(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("windm-dash-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join(name);
    let _ = std::fs::remove_file(&p);
    let _ = std::fs::remove_dir_all(pieces_dir(&p));
    let _ = std::fs::remove_file(DownloadState::state_path_for(&p));
    p
}

#[tokio::test]
async fn downloads_template_timeline_and_single_file_tracks() {
    let url = server().await;
    let want = files().1;
    let opts = DownloadOptions { max_connections: 4, ..Default::default() };
    let cases = [
        ("v720", Want { id: Some("v720".into()), ..Default::default() }),
        // yt-dlp may name the format with a prefix; the 360p track by its own id.
        ("v360", Want { id: Some("dash-v360".into()), ..Default::default() }),
        ("aac", Want { audio: true, ..Default::default() }),
        ("whole", Want { id: Some("whole".into()), ..Default::default() }),
    ];
    for (id, w) in cases {
        let out = out_path(&format!("{id}.stream"));
        let r = download_dash(&reqwest::Client::new(), &url, &w, &out, &opts, CancellationToken::new(), None).await;
        assert_eq!(r.unwrap(), DownloadOutcome::Completed, "{id}");
        assert!(std::fs::read(&out).unwrap() == want[id], "{id}: joined track differs");
    }
}

#[tokio::test]
async fn a_redirected_playlist_resolves_pieces_where_it_landed() {
    let url = server().await.replace("/s/", "/r/");
    let out = out_path("redirected.stream");
    let w = Want { id: Some("v360".into()), ..Default::default() };
    let r = download_dash(&reqwest::Client::new(), &url, &w, &out, &DownloadOptions::default(), CancellationToken::new(), None).await;
    assert_eq!(r.unwrap(), DownloadOutcome::Completed);
    assert!(std::fs::read(&out).unwrap() == files().1["v360"]);
}

#[tokio::test]
async fn a_missing_playlist_is_an_error() {
    let url = server().await;
    let missing = url.replace("manifest.mpd", "missing.mpd");
    let r = download_dash(&reqwest::Client::new(), &missing, &Want::default(), &out_path("x.stream"), &DownloadOptions::default(), CancellationToken::new(), None).await;
    assert!(r.is_err());
}
