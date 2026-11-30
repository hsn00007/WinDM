//! Round I: a site that limits connections answers some range requests with "429 Too Many Requests" (a small web
//! page). The download must not fail as "the site sent a web page": connections that get 429 step aside, the rest
//! finish the file.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;
use windm_core::{download, DownloadOptions, DownloadOutcome, DownloadState, WindmError};

const SIZE: usize = 8 * 1024 * 1024;

fn body() -> Vec<u8> {
    (0..SIZE).map(|i| (i % 251) as u8).collect()
}

/// HEAD always works. A GET gets 429 (with a small HTML page) while `limit` other GETs are already being answered;
/// `limit == 0` = every GET gets 429. Bodies are sent slowly so connections overlap.
async fn server(limit: usize) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let busy = Arc::new(AtomicUsize::new(0));
    tokio::spawn(async move {
        loop {
            let (mut sock, _) = listener.accept().await.unwrap();
            let busy = busy.clone();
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
                if busy.fetch_add(1, Ordering::SeqCst) >= limit {
                    busy.fetch_sub(1, Ordering::SeqCst);
                    let page = "<html><body>Too many requests</body></html>";
                    let h = format!("HTTP/1.1 429 Too Many Requests\r\nContent-Type: text/html\r\nRetry-After: 1\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{page}", page.len());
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
                for c in part.chunks(64 * 1024) {
                    if sock.write_all(c).await.is_err() {
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
                busy.fetch_sub(1, Ordering::SeqCst);
                let _ = sock.shutdown().await;
            });
        }
    });
    format!("http://{addr}/file.bin")
}

fn out_path(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("windm-429-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join(name);
    let _ = std::fs::remove_file(&p);
    let _ = std::fs::remove_file(DownloadState::state_path_for(&p));
    p
}

#[tokio::test]
async fn a_site_that_allows_two_connections_still_gets_the_whole_file() {
    let url = server(2).await;
    let out = out_path("two.bin");
    let opts = DownloadOptions { max_connections: 8, retry_for: Duration::from_secs(60), ..Default::default() };
    let r = download(&reqwest::Client::new(), &url, &out, &opts, CancellationToken::new(), None).await;
    assert_eq!(r.unwrap(), DownloadOutcome::Completed);
    assert!(std::fs::read(&out).unwrap() == body(), "file differs");
}

#[tokio::test]
async fn a_site_that_always_says_too_many_ends_with_its_own_error() {
    let url = server(0).await;
    let out = out_path("never.bin");
    let opts = DownloadOptions { max_connections: 4, retry_for: Duration::from_secs(3), ..Default::default() };
    let r = download(&reqwest::Client::new(), &url, &out, &opts, CancellationToken::new(), None).await;
    assert!(matches!(r, Err(WindmError::TooManyRequests(_))), "got {r:?}");
    assert!(DownloadState::state_path_for(&out).exists(), "state kept so Retry continues");
}
