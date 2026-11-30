//! Round J: connections per server. Three downloads from a site that serves only two connections at once share the
//! site's connections, all finish, and WinDM learns (and saves) that the site allows two.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;
use windm_core::servers::server_key;
use windm_core::{download, DownloadOptions, DownloadOutcome, DownloadState, ServerLimits};

const SIZE: usize = 4 * 1024 * 1024;

fn body() -> Vec<u8> {
    (0..SIZE).map(|i| (i % 251) as u8).collect()
}

/// HEAD always works; a GET gets 429 while `limit` others are being answered. Returns the link base and the most
/// GETs it ever answered at once.
async fn server(limit: usize) -> (String, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let busy = Arc::new(AtomicUsize::new(0));
    let peak = Arc::new(AtomicUsize::new(0));
    let peak_out = peak.clone();
    tokio::spawn(async move {
        loop {
            let (mut sock, _) = listener.accept().await.unwrap();
            let (busy, peak) = (busy.clone(), peak.clone());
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
                let now = busy.fetch_add(1, Ordering::SeqCst) + 1;
                if now > limit {
                    busy.fetch_sub(1, Ordering::SeqCst);
                    let page = "<html><body>Too many requests</body></html>";
                    let h = format!("HTTP/1.1 429 Too Many Requests\r\nContent-Type: text/html\r\nRetry-After: 1\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{page}", page.len());
                    let _ = sock.write_all(h.as_bytes()).await;
                    return;
                }
                peak.fetch_max(now, Ordering::SeqCst);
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
    (format!("http://{addr}"), peak_out)
}

fn dir() -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("windm-per-server-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn out_path(name: &str) -> std::path::PathBuf {
    let p = dir().join(name);
    let _ = std::fs::remove_file(&p);
    let _ = std::fs::remove_file(DownloadState::state_path_for(&p));
    p
}

#[tokio::test]
async fn three_downloads_share_a_site_that_allows_two_and_it_is_remembered() {
    let (base, _peak) = server(2).await;
    let file = dir().join("server-limits.json");
    let _ = std::fs::remove_file(&file);
    let pool = ServerLimits::new(16, Some(file.clone()), Duration::from_secs(24 * 3600));
    let host = server_key(&base).unwrap();

    let mut runs = Vec::new();
    for i in 0..3 {
        let opts = DownloadOptions { max_connections: 8, retry_for: Duration::from_secs(60), servers: Some(pool.clone()), ..Default::default() };
        let url = format!("{base}/f{i}.bin");
        let out = out_path(&format!("f{i}.bin"));
        runs.push(tokio::spawn(async move {
            let r = download(&reqwest::Client::new(), &url, &out, &opts, CancellationToken::new(), None).await;
            (r, out)
        }));
    }
    for r in runs {
        let (r, out) = r.await.unwrap();
        assert_eq!(r.unwrap(), DownloadOutcome::Completed);
        assert!(std::fs::read(&out).unwrap() == body(), "file differs");
    }
    assert_eq!(pool.learned_limit(&host), Some(2), "learned the site's two connections");
    assert_eq!(pool.in_use(&host), 0, "every connection given back");

    // Restart: the limit is read back.
    let again = ServerLimits::new(16, Some(file), Duration::from_secs(24 * 3600));
    assert_eq!(again.limit(&host), 2);
}

#[tokio::test]
async fn a_learned_limit_means_no_refused_connections_next_time() {
    let (base, peak) = server(2).await;
    let pool = ServerLimits::new(16, None, Duration::from_secs(3600));
    let host = server_key(&base).unwrap();
    // Learn it first, as if from an earlier download (two serving, one refused).
    {
        let mut a = pool.acquire(&host).await;
        let mut b = pool.acquire(&host).await;
        a.streaming(true);
        b.streaming(true);
        pool.too_many(&host);
        pool.too_many(&host); // learned from a second refusal
    }
    assert_eq!(pool.limit(&host), 2);
    let opts = DownloadOptions { max_connections: 8, servers: Some(pool.clone()), ..Default::default() };
    let out = out_path("again.bin");
    let r = download(&reqwest::Client::new(), &format!("{base}/again.bin"), &out, &opts, CancellationToken::new(), None).await;
    assert_eq!(r.unwrap(), DownloadOutcome::Completed);
    assert!(peak.load(Ordering::SeqCst) <= 2);
    assert_eq!(pool.learned_limit(&host), Some(2), "stays at two, never lower");
}
