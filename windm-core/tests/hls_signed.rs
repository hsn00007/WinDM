//! Signed video servers (add-on test 2026-12-02, Loom): the piece list's link carries a signature (`?sig=â€¦`), the
//! pieces' links in it don't, and the server refuses a piece without the signature. WinDM gives the pieces the list's
//! signature and the stream downloads whole; a server that accepts unsigned pieces gets them unchanged.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;
use windm_core::hls::download_hls_from;
use windm_core::{DownloadOptions, DownloadOutcome};

fn piece(i: usize) -> Vec<u8> {
    (0..50_000 + i).map(|j| ((i * 7 + j) % 251) as u8).collect()
}

/// `strict`: pieces only with `sig=ok` in the query. Counts the requests that carried the signature.
async fn server(strict: bool) -> (String, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let signed = Arc::new(AtomicUsize::new(0));
    let count = signed.clone();
    tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else { break };
            let count = count.clone();
            tokio::spawn(async move {
                let mut buf = vec![0u8; 8192];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]).to_string();
                let target = req.split_whitespace().nth(1).unwrap_or("/").to_string();
                let (path, query) = target.split_once('?').unwrap_or((&target, ""));
                let has_sig = query.contains("sig=ok");
                if has_sig {
                    count.fetch_add(1, Ordering::Relaxed);
                }
                let range = req.lines().any(|l| l.to_ascii_lowercase().starts_with("range: bytes=0-0"));
                let body: Option<Vec<u8>> = if path == "/s/master.m3u8" {
                    has_sig.then(|| b"#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=800000,RESOLUTION=640x360\nlist.m3u8\n".to_vec())
                } else if path == "/s/list.m3u8" {
                    has_sig.then(|| {
                        let mut l = String::from("#EXTM3U\n#EXT-X-TARGETDURATION:4\n");
                        for i in 0..4 {
                            l.push_str(&format!("#EXTINF:4.0,\np{i}.ts\n"));
                        }
                        l.push_str("#EXT-X-ENDLIST\n");
                        l.into_bytes()
                    })
                } else if let Some(i) = path.strip_prefix("/s/p").and_then(|p| p.strip_suffix(".ts")).and_then(|i| i.parse::<usize>().ok()) {
                    (has_sig || !strict).then(|| piece(i))
                } else {
                    None
                };
                let head = match &body {
                    None => "HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_string(),
                    Some(b) if range => format!("HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 0-0/{}\r\nContent-Length: 1\r\nConnection: close\r\n\r\n", b.len()),
                    Some(b) => format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", b.len()),
                };
                let _ = sock.write_all(head.as_bytes()).await;
                if let Some(b) = body {
                    let _ = sock.write_all(if range { &b[..1] } else { &b }).await;
                }
            });
        }
    });
    (format!("http://{addr}/s/list.m3u8?sig=ok"), signed)
}

async fn fetch(url: &str, name: &str) -> Vec<u8> {
    fetch_from(url, None, name).await
}

async fn fetch_from(url: &str, from: Option<&str>, name: &str) -> Vec<u8> {
    let dir = std::env::temp_dir().join(format!("windm-hls-signed-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let out = dir.join(name);
    let client = reqwest::Client::new();
    let r = download_hls_from(&client, url, from, &out, &DownloadOptions::default(), CancellationToken::new(), None).await.unwrap();
    assert!(matches!(r, DownloadOutcome::Completed), "{r:?}");
    let data = std::fs::read(&out).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    data
}

#[tokio::test]
async fn pieces_get_the_lists_signature_when_the_server_wants_it() {
    let (url, signed) = server(true).await;
    let got = fetch(&url, "a.ts").await;
    let want: Vec<u8> = (0..4).flat_map(piece).collect();
    assert_eq!(got, want);
    assert!(signed.load(Ordering::Relaxed) >= 5, "the list and every piece went with the signature");
}

#[tokio::test]
async fn pieces_stay_as_they_are_when_the_server_accepts_them() {
    let (url, signed) = server(false).await;
    let got = fetch(&url, "b.ts").await;
    assert_eq!(got, (0..4).flat_map(piece).collect::<Vec<u8>>());
    assert_eq!(signed.load(Ordering::Relaxed), 1, "only the list itself carried the signature");
}

// Owner's test 2026-12-20: the player adds its token to every request; the master list's link has it, the quality
// lists and pieces in it don't, and the server refuses them without it.
#[tokio::test]
async fn a_quality_list_gets_the_masters_token_when_the_server_wants_it() {
    let (url, _) = server(true).await;
    let master = url.replace("/s/list.m3u8", "/s/master.m3u8");
    let want: Vec<u8> = (0..4).flat_map(piece).collect();
    assert_eq!(fetch(&master, "c.ts").await, want, "followed from the master list");
    let quality = url.split('?').next().unwrap().to_string();
    assert_eq!(fetch_from(&quality, Some(&master), "d.ts").await, want, "the quality list yt-dlp named, with its master");
}
