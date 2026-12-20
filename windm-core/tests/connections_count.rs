//! §19 C: the saved "connections working" count (`DownloadState::active`, shown in the download window's Status) never
//! goes above the connections asked for, while finished connections take halves of other pieces (so pieces outnumber
//! connections).

use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;
use windm_core::{download, DownloadOptions, DownloadOutcome, DownloadState};

const SIZE: usize = 24 * 1024 * 1024;

fn body() -> Vec<u8> {
    (0..SIZE).map(|i| (i % 251) as u8).collect()
}

/// Serves ranges; pieces that start in the first quarter of the file come slowly, the rest fast, so fast connections
/// finish early and take halves of the slow ones.
async fn server() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        loop {
            let (mut sock, _) = listener.accept().await.unwrap();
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
                let (start, end) = req
                    .lines()
                    .find_map(|l| l.strip_prefix("range: bytes="))
                    .map(|r| {
                        let mut it = r.trim().split('-');
                        let s: usize = it.next().unwrap().parse().unwrap();
                        let e: usize = it.next().filter(|e| !e.is_empty()).map(|e| e.parse().unwrap()).unwrap_or(SIZE - 1);
                        (s, e)
                    })
                    .unwrap_or((0, SIZE - 1));
                let data = body();
                let part = &data[start..=end];
                let h = format!(
                    "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nContent-Range: bytes {start}-{end}/{SIZE}\r\nConnection: close\r\n\r\n",
                    part.len()
                );
                let _ = sock.write_all(h.as_bytes()).await;
                let wait = if start < SIZE / 4 { 60 } else { 5 };
                for c in part.chunks(64 * 1024) {
                    if sock.write_all(c).await.is_err() {
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(wait)).await;
                }
                let _ = sock.shutdown().await;
            });
        }
    });
    format!("http://{addr}")
}

#[tokio::test]
async fn saved_connection_count_never_exceeds_the_connections_asked_for() {
    let base = server().await;
    let dir = std::env::temp_dir().join(format!("windm-conn-count-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let out = dir.join("count.bin");
    let _ = std::fs::remove_file(&out);
    let _ = std::fs::remove_file(DownloadState::state_path_for(&out));

    let opts = DownloadOptions { max_connections: 8, ..Default::default() };
    let watch = out.clone();
    let stop = CancellationToken::new();
    let stop2 = stop.clone();
    // Reads the checkpoint the download window reads, as often as it can.
    let watcher = tokio::spawn(async move {
        let (mut most_active, mut most_pieces) = (0usize, 0usize);
        while !stop2.is_cancelled() {
            if let Ok(Some(s)) = DownloadState::load(&watch) {
                most_active = most_active.max(s.active);
                most_pieces = most_pieces.max(s.segments.len());
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        (most_active, most_pieces)
    });
    let r = download(&reqwest::Client::new(), &format!("{base}/count.bin"), &out, &opts, CancellationToken::new(), None).await;
    stop.cancel();
    let (most_active, most_pieces) = watcher.await.unwrap();
    assert_eq!(r.unwrap(), DownloadOutcome::Completed);
    assert!(std::fs::read(&out).unwrap() == body(), "file differs");
    assert!(most_pieces > 8, "fast connections took halves of slow pieces (pieces: {most_pieces})");
    assert!(most_active <= 8, "saved {most_active} connections working with 8 asked for");
    assert!(most_active >= 2, "saw connections working ({most_active})");
}
