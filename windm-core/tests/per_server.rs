//! Round J: connections per server. Three downloads from a site that serves only two connections at once share the
//! site's connections, all finish, and WinDM learns (and saves) that the site allows two.

mod common;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;
use windm_core::servers::server_key;
use windm_core::{download, DownloadOptions, DownloadOutcome, ServerLimits};

const SIZE: usize = 4 * 1024 * 1024;

fn body() -> Vec<u8> {
    (0..SIZE).map(|i| (i % 251) as u8).collect()
}

/// HEAD always works; a GET gets 429 while `limit` others are being answered. Returns the link base and the most
/// GETs it ever answered at once.
async fn server(limit: usize) -> (String, Arc<AtomicUsize>) {
    server_with(limit, 5).await
}

/// `server`, waiting `pause_ms` after each 64 KB it sends.
async fn server_with(limit: usize, pause_ms: u64) -> (String, Arc<AtomicUsize>) {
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
                    tokio::time::sleep(Duration::from_millis(pause_ms)).await;
                }
                busy.fetch_sub(1, Ordering::SeqCst);
                let _ = sock.shutdown().await;
            });
        }
    });
    (format!("http://{addr}"), peak_out)
}

#[tokio::test]
async fn three_downloads_share_a_site_that_allows_two_and_it_is_remembered() {
    let (base, _peak) = server(2).await;
    let dir = common::TempDir::new("windm-per-server-share");
    let file = dir.join("server-limits.json");
    let pool = ServerLimits::new(16, Some(file.clone()), Duration::from_secs(24 * 3600));
    let host = server_key(&base).unwrap();

    let mut runs = Vec::new();
    for i in 0..3 {
        let opts = DownloadOptions { max_connections: 8, retry_for: Duration::from_secs(60), servers: Some(pool.clone()), ..Default::default() };
        let url = format!("{base}/f{i}.bin");
        let out = dir.join(format!("f{i}.bin"));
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
    let dir = common::TempDir::new("windm-per-server-again");
    let out = dir.join("again.bin");
    let r = download(&reqwest::Client::new(), &format!("{base}/again.bin"), &out, &opts, CancellationToken::new(), None).await;
    assert_eq!(r.unwrap(), DownloadOutcome::Completed);
    assert!(peak.load(Ordering::SeqCst) <= 2);
    assert_eq!(pool.learned_limit(&host), Some(2), "stays at two, never lower");
}

/// Owner, 2026-12-28: a download started while another from the same site holds all of the site's connections gets
/// its share at once (the first gives connections back while it runs), instead of waiting for it to finish.
#[tokio::test]
async fn a_second_download_from_a_busy_site_gets_its_share_while_the_first_runs() {
    let (base, peak) = server_with(100, 150).await;
    let dir = common::TempDir::new("windm-per-server-fair");
    // A 4 MB file gets 4 pieces: the site's 4 are all A's until it shares.
    let pool = ServerLimits::new(4, None, Duration::from_secs(3600));
    let host = server_key(&base).unwrap();
    let a_done = Arc::new(std::sync::atomic::AtomicU64::new(0));
    let run = |name: &str, seen: Option<Arc<std::sync::atomic::AtomicU64>>| {
        let opts = DownloadOptions { max_connections: 8, servers: Some(pool.clone()), ..Default::default() };
        let (url, out) = (format!("{base}/{name}"), dir.join(name));
        let (tx, mut rx) = tokio::sync::watch::channel((0u64, None));
        let first = tokio::spawn(async move {
            // The first progress with bytes: how far the first download was then.
            while rx.changed().await.is_ok() {
                let (got, _) = *rx.borrow();
                if let Some(seen) = &seen {
                    seen.store(got, Ordering::SeqCst);
                }
                if got > 0 {
                    return Some(got);
                }
            }
            None
        });
        let job = tokio::spawn(async move { download(&reqwest::Client::new(), &url, &out, &opts, CancellationToken::new(), Some(tx)).await });
        (job, first)
    };
    let (a, _) = run("a.bin", Some(a_done.clone()));
    // Let A take all 4 of the site's connections.
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert_eq!(pool.in_use(&host), 4);
    let (b, b_first) = run("b.bin", None);
    let b_started = tokio::time::timeout(Duration::from_secs(5), b_first).await.expect("B got a connection").unwrap();
    assert!(b_started.is_some());
    let a_then = a_done.load(Ordering::SeqCst) as usize;
    assert!(a_then < SIZE * 3 / 4, "B started only when A was {a_then} of {SIZE} bytes in");
    assert_eq!(a.await.unwrap().unwrap(), DownloadOutcome::Completed);
    assert_eq!(b.await.unwrap().unwrap(), DownloadOutcome::Completed);
    assert!(std::fs::read(dir.join("a.bin")).unwrap() == body() && std::fs::read(dir.join("b.bin")).unwrap() == body());
    // (The test site counts a connection that was given back until its socket closes, a moment later, as with a
    // piece split off; WinDM itself never holds more than the site's 4: `ServerLimits` hands out only 4.)
    let _ = peak;
    assert_eq!(pool.in_use(&host), 0);
}
