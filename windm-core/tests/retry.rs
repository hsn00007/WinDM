//! FEEDBACK #11: a dropped network (VPN off, Wi-Fi gone) must not fail the
//! download after a few seconds. Connection errors retry for
//! `DownloadOptions::retry_for`, then the download pauses (Resume continues).

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::Duration;

use windm_core::{download, DownloadOptions, DownloadOutcome, DownloadState};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;

const SIZE: usize = 64 * 1024;

fn body() -> Vec<u8> {
    (0..SIZE).map(|i| (i % 251) as u8).collect()
}

/// A tiny HTTP server. HEAD always works; the first `drops` GETs send their
/// headers and then hang up before any byte of the body.
async fn server(drops: u32) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let left = Arc::new(AtomicU32::new(drops));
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
                let data = body();
                if req.starts_with("head") {
                    let h = format!("HTTP/1.1 200 OK\r\nContent-Length: {SIZE}\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\n");
                    let _ = sock.write_all(h.as_bytes()).await;
                    return;
                }
                let start: usize = req
                    .lines()
                    .find_map(|l| l.strip_prefix("range: bytes="))
                    .and_then(|r| r.split('-').next())
                    .and_then(|s| s.trim().parse().ok())
                    .unwrap_or(0);
                let part = &data[start..];
                let h = format!(
                    "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nContent-Range: bytes {start}-{}/{SIZE}\r\nConnection: close\r\n\r\n",
                    part.len(),
                    SIZE - 1
                );
                let _ = sock.write_all(h.as_bytes()).await;
                let dropping = left.try_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1)).is_ok();
                if !dropping {
                    let _ = sock.write_all(part).await;
                }
                let _ = sock.shutdown().await;
            });
        }
    });
    format!("http://{addr}/file.bin")
}

fn out_path(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("windm-retry-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join(name);
    let _ = std::fs::remove_file(&p);
    let _ = std::fs::remove_file(DownloadState::state_path_for(&p));
    p
}

#[tokio::test]
async fn keeps_going_through_a_short_drop() {
    // 6 drops: more than the old 5 tries, well inside the time budget.
    let url = server(6).await;
    let out = out_path("short-drop.bin");
    let opts = DownloadOptions { retry_for: Duration::from_secs(60), ..Default::default() };
    let r = download(&reqwest::Client::new(), &url, &out, &opts, CancellationToken::new(), None).await;
    assert_eq!(r.unwrap(), DownloadOutcome::Completed);
    assert_eq!(std::fs::read(&out).unwrap(), body());
}

#[tokio::test]
async fn pauses_when_the_network_stays_down() {
    let url = server(u32::MAX).await;
    let out = out_path("stays-down.bin");
    let opts = DownloadOptions { retry_for: Duration::from_secs(2), ..Default::default() };
    let r = download(&reqwest::Client::new(), &url, &out, &opts, CancellationToken::new(), None).await;
    assert_eq!(r.unwrap(), DownloadOutcome::Paused);
    assert!(DownloadState::state_path_for(&out).exists(), "state kept so Resume continues");
}
