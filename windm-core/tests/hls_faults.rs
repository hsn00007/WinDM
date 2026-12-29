//! Fix round T-15 / T-16: HLS streams that misbehave, against a local stream server. Pieces hidden behind fake
//! picture headers (BMP, PNG, JPEG, GIF) are saved as the media alone; piece links that run out during the download
//! (403 after some pieces) go on with a fresh list, or end with a clear message when no fresh list works.

mod common;

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;
use windm_core::hls::download_hls;
use windm_core::{DownloadOptions, DownloadOutcome};

const PIECES: usize = 16;

/// A piece of MPEG-TS: `n` packets of 188 bytes, each starting with the sync byte 0x47.
fn ts_piece(i: usize) -> Vec<u8> {
    let n = 30 + i;
    (0..n).flat_map(|p| (0..188usize).map(move |j| if j == 0 { 0x47 } else { ((p * 7 + j + i * 3) % 250) as u8 | 1 })).collect()
}

/// Fake picture headers of the kinds sites use.
fn picture(i: usize) -> Vec<u8> {
    let mut v: Vec<u8> = match i % 4 {
        0 => b"BM\x36\x0c\0\0\0\0\0\0\x36\0\0\0\x28\0\0\0".to_vec(),
        1 => b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\0\0\0\x01\0\0\0\x01\x08\x02\0\0\0".to_vec(),
        2 => vec![0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10, b'J', b'F', b'I', b'F', 0],
        _ => b"GIF89a\x01\0\x01\0\x80\0\0".to_vec(),
    };
    v.extend((0..100 + i * 9).map(|k| (k * 13 % 251) as u8));
    v
}

#[derive(Clone, Copy, PartialEq)]
enum Pieces {
    Plain,
    Covered,
}

/// How the server's links run out: never; pieces signed with the list's first token answer 403 after `after`
/// pieces (each read of the list gives a new token); the same, but the list keeps giving the old token (a link that
/// can't be renewed); or the quality's list itself refuses after that, and only the master list gives a new token.
#[derive(Clone, Copy, PartialEq)]
enum Expiry {
    Never,
    Renewable { after: usize },
    Dead { after: usize },
    MasterOnly { after: usize },
}

struct Server {
    base: String,
    lists: Arc<AtomicUsize>,
}

async fn server(kind: Pieces) -> Server {
    server_with(kind, Expiry::Never).await
}

async fn server_with(kind: Pieces, expiry: Expiry) -> Server {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let mut files: HashMap<String, Vec<u8>> = HashMap::new();
    for i in 0..PIECES {
        let mut body = if kind == Pieces::Covered { picture(i) } else { Vec::new() };
        body.extend(ts_piece(i));
        files.insert(format!("/v/p{i}.ts"), body);
    }
    let files = Arc::new(files);
    let gets = Arc::new(AtomicUsize::new(0));
    let lists = Arc::new(AtomicUsize::new(0));
    let lists_out = lists.clone();
    tokio::spawn(async move {
        loop {
            let (mut sock, _) = listener.accept().await.unwrap();
            let (files, gets, lists) = (files.clone(), gets.clone(), lists.clone());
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
                    let target = req.split_whitespace().nth(1).unwrap_or("/").to_string();
                    let (path, query) = target.split_once('?').unwrap_or((&target, ""));
                    let token: usize = query.strip_prefix("t=").and_then(|t| t.parse().ok()).unwrap_or(0);
                    let after = match expiry {
                        Expiry::Never => usize::MAX,
                        Expiry::Renewable { after } | Expiry::Dead { after } | Expiry::MasterOnly { after } => after,
                    };
                    let ran_out = gets.load(Ordering::SeqCst) >= after;
                    let ok = |body: &[u8]| {
                        let mut r = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", body.len()).into_bytes();
                        r.extend(body);
                        r
                    };
                    let refused = b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\n\r\n".to_vec();
                    let reply = if path == "/master.m3u8" {
                        let n = lists.fetch_add(1, Ordering::SeqCst) + 2; // newer than the first token
                        ok(format!("#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=900000,RESOLUTION=1280x720\nv/index.m3u8?t={n}\n").as_bytes())
                    } else if path == "/v/index.m3u8" {
                        if matches!(expiry, Expiry::MasterOnly { .. }) && ran_out && token <= 1 {
                            refused
                        } else {
                            // Each read gives a new token, except for a link that can't be renewed.
                            let n = match expiry {
                                Expiry::Dead { .. } => 1,
                                Expiry::MasterOnly { .. } => token.max(1),
                                _ => lists.fetch_add(1, Ordering::SeqCst) + 1,
                            };
                            let mut list = String::from("#EXTM3U\n#EXT-X-VERSION:3\n#EXT-X-TARGETDURATION:4\n");
                            for i in 0..PIECES {
                                list.push_str(&format!("#EXTINF:4.0,\np{i}.ts?t={n}\n"));
                            }
                            list.push_str("#EXT-X-ENDLIST\n");
                            ok(list.as_bytes())
                        }
                    } else {
                        match files.get(path) {
                            Some(_) if ran_out && token <= 1 => refused,
                            Some(body) => {
                                gets.fetch_add(1, Ordering::SeqCst);
                                ok(body)
                            }
                            None => b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n".to_vec(),
                        }
                    };
                    if sock.write_all(&reply).await.is_err() {
                        return;
                    }
                }
            });
        }
    });
    Server { base: format!("http://{addr}"), lists: lists_out }
}

fn clean_stream() -> Vec<u8> {
    (0..PIECES).flat_map(ts_piece).collect()
}

#[tokio::test]
async fn fake_picture_headers_are_left_out_of_the_saved_stream() {
    let s = server(Pieces::Covered).await;
    let dir = common::TempDir::new("windm-faults-covered");
    let out = dir.join("video.stream");
    let opts = DownloadOptions { max_connections: 4, ..Default::default() };
    let r = download_hls(&reqwest::Client::new(), &format!("{}/v/index.m3u8", s.base), &out, &opts, CancellationToken::new(), None).await;
    assert_eq!(r.unwrap(), DownloadOutcome::Completed);
    assert!(std::fs::read(&out).unwrap() == clean_stream(), "only the media is saved");
}

#[tokio::test]
async fn clean_pieces_are_saved_byte_for_byte() {
    let s = server(Pieces::Plain).await;
    let dir = common::TempDir::new("windm-faults-plain");
    let out = dir.join("video.stream");
    let opts = DownloadOptions { max_connections: 4, ..Default::default() };
    let r = download_hls(&reqwest::Client::new(), &format!("{}/v/index.m3u8", s.base), &out, &opts, CancellationToken::new(), None).await;
    assert_eq!(r.unwrap(), DownloadOutcome::Completed);
    assert!(std::fs::read(&out).unwrap() == clean_stream());
}

#[tokio::test]
async fn pieces_whose_link_ran_out_go_on_with_a_fresh_list() {
    let s = server_with(Pieces::Plain, Expiry::Renewable { after: 5 }).await;
    let dir = common::TempDir::new("windm-faults-renew");
    let out = dir.join("video.stream");
    let opts = DownloadOptions { max_connections: 3, ..Default::default() };
    let r = download_hls(&reqwest::Client::new(), &format!("{}/v/index.m3u8", s.base), &out, &opts, CancellationToken::new(), None).await;
    assert_eq!(r.unwrap(), DownloadOutcome::Completed);
    assert!(std::fs::read(&out).unwrap() == clean_stream(), "every piece, in order");
    assert!(s.lists.load(Ordering::SeqCst) >= 2, "the list was read again");
}

#[tokio::test]
async fn a_quality_list_that_ran_out_is_renewed_from_the_master_list() {
    let s = server_with(Pieces::Plain, Expiry::MasterOnly { after: 4 }).await;
    let dir = common::TempDir::new("windm-faults-master");
    let out = dir.join("video.stream");
    let opts = DownloadOptions { max_connections: 2, ..Default::default() };
    let master = format!("{}/master.m3u8", s.base);
    let quality = format!("{}/v/index.m3u8?t=1", s.base);
    let r = windm_core::hls::download_hls_from(&reqwest::Client::new(), &quality, Some(&master), &out, &opts, CancellationToken::new(), None).await;
    assert_eq!(r.unwrap(), DownloadOutcome::Completed);
    assert!(std::fs::read(&out).unwrap() == clean_stream());
}

#[tokio::test]
async fn a_link_that_cant_be_renewed_says_so_and_keeps_the_pieces() {
    let s = server_with(Pieces::Plain, Expiry::Dead { after: 5 }).await;
    let dir = common::TempDir::new("windm-faults-dead");
    let out = dir.join("video.stream");
    let opts = DownloadOptions { max_connections: 2, ..Default::default() };
    let started = std::time::Instant::now();
    let r = download_hls(&reqwest::Client::new(), &format!("{}/v/index.m3u8", s.base), &out, &opts, CancellationToken::new(), None).await;
    let e = r.unwrap_err();
    assert!(matches!(e, windm_core::WindmError::LinkExpired), "{e}");
    assert!(e.to_string().contains("Play the video again"), "{e}");
    assert!(started.elapsed() < std::time::Duration::from_secs(20), "no long retrying of the old link");
    let kept = std::fs::read_dir(windm_core::hls::pieces_dir(&out)).unwrap().filter(|e| e.as_ref().unwrap().path().extension().is_some_and(|x| x == "piece")).count();
    assert!(kept >= 5, "the pieces downloaded so far are kept ({kept})");

    // Retry with the old link, whose list now refuses too: the same plain message, pieces still kept.
    let s2 = server_with(Pieces::Plain, Expiry::MasterOnly { after: 0 }).await;
    let r = download_hls(&reqwest::Client::new(), &format!("{}/v/index.m3u8?t=1", s2.base), &out, &opts, CancellationToken::new(), None).await;
    assert!(matches!(r, Err(windm_core::WindmError::LinkExpired)), "{r:?}");
    assert!(windm_core::hls::pieces_dir(&out).exists());
}
