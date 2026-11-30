//! Launch review M4: a connection that ends cleanly before its part is done (a CDN or proxy closing early) must try
//! again, not leave the download "Paused" with no error.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::Duration;

use windm_core::{download, DownloadOptions, DownloadOutcome, DownloadState};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;

const SIZE: usize = 64 * 1024;

fn body() -> Vec<u8> {
    (0..SIZE).map(|i| (i % 247) as u8).collect()
}

/// HEAD tells the size. The first `early` GETs send half of what was asked as a chunked body and then end it
/// properly (a clean end, no error), the rest send everything.
async fn server(early: u32) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let left = Arc::new(AtomicU32::new(early));
    tokio::spawn(async move {
        loop {
            let (mut sock, _) = listener.accept().await.unwrap();
            let left = left.clone();
            tokio::spawn(async move {
                let mut buf = Vec::new();
                let mut chunk = [0u8; 1024];
                while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
                    let n = sock.read(&mut chunk).await.unwrap_or(0);
                    if n == 0 {
                        return;
                    }
                    buf.extend_from_slice(&chunk[..n]);
                }
                let req = String::from_utf8_lossy(&buf).to_lowercase();
                if req.starts_with("head") {
                    let h = format!("HTTP/1.1 200 OK\r\nContent-Length: {SIZE}\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\n");
                    let _ = sock.write_all(h.as_bytes()).await;
                    return;
                }
                let range = req.lines().find_map(|l| l.strip_prefix("range: bytes=")).unwrap_or("0-").to_string();
                let (a, b) = range.trim().split_once('-').unwrap_or(("0", ""));
                let start: usize = a.parse().unwrap_or(0);
                let end: usize = b.parse().map(|e: usize| e.min(SIZE - 1)).unwrap_or(SIZE - 1);
                let data = body();
                let mut part = &data[start..=end];
                if left.try_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1)).is_ok() {
                    part = &part[..part.len() / 2];
                }
                let h = format!(
                    "HTTP/1.1 206 Partial Content\r\nTransfer-Encoding: chunked\r\nContent-Range: bytes {start}-{end}/{SIZE}\r\nConnection: close\r\n\r\n"
                );
                let _ = sock.write_all(h.as_bytes()).await;
                if !part.is_empty() {
                    let _ = sock.write_all(format!("{:x}\r\n", part.len()).as_bytes()).await;
                    let _ = sock.write_all(part).await;
                    let _ = sock.write_all(b"\r\n").await;
                }
                let _ = sock.write_all(b"0\r\n\r\n").await;
                let _ = sock.shutdown().await;
            });
        }
    });
    format!("http://{addr}/file.bin")
}

#[tokio::test]
async fn a_connection_that_ends_early_tries_again() {
    let url = server(3).await;
    let dir = std::env::temp_dir().join(format!("windm-early-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let out = dir.join("early.bin");
    let _ = std::fs::remove_file(&out);
    let _ = std::fs::remove_file(DownloadState::state_path_for(&out));
    let opts = DownloadOptions { retry_for: Duration::from_secs(30), min_segment_size: 16 * 1024, ..Default::default() };
    let r = download(&reqwest::Client::new(), &url, &out, &opts, CancellationToken::new(), None).await;
    assert_eq!(r.unwrap(), DownloadOutcome::Completed);
    assert_eq!(std::fs::read(&out).unwrap(), body());
}
