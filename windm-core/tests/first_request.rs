//! #24 (Error log, §18 bug 1): the first request to a site. WinDM asked with HEAD and stopped on any answer but OK:
//! a "429 Too Many Requests" failed at once (an r2.dev link), sites that refuse HEAD but send the file on GET failed,
//! and Google's download servers answer every HEAD with an empty web page while GET sends the file.

mod common;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;
use windm_core::{download, probe, probe_for, DownloadOptions, DownloadOutcome, WindmError};

const SIZE: usize = 3 * 1024 * 1024;

fn body() -> Vec<u8> {
    (0..SIZE).map(|i| (i % 253) as u8).collect()
}

#[derive(Clone, Copy)]
enum Head {
    /// 405 Method Not Allowed.
    Refused,
    /// 200, `text/html`, `Content-Length: 0` (Google's download servers).
    EmptyPage,
    /// Like the file's GET.
    Ok,
}

/// Serves `SIZE` bytes with ranges. The first `limited` requests (HEAD or GET) get 429 with `Retry-After: 1`;
/// `get_status` other than 0 answers every GET with that status. Counts GETs in `gets`.
async fn server(head: Head, limited: usize, get_status: u16, gets: Arc<AtomicUsize>) -> String {
    server_busy(429, head, limited, get_status, gets).await
}

/// [`server`], where the first `limited` requests get `busy` (429, or 503 "try later") instead of 429.
async fn server_busy(busy: u16, head: Head, limited: usize, get_status: u16, gets: Arc<AtomicUsize>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let seen = Arc::new(AtomicUsize::new(0));
    tokio::spawn(async move {
        loop {
            let (mut sock, _) = listener.accept().await.unwrap();
            let (seen, gets) = (seen.clone(), gets.clone());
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
                let is_head = req.starts_with("head");
                if seen.fetch_add(1, Ordering::SeqCst) < limited {
                    let page = "<html><body>Too many requests</body></html>";
                    let h = format!("HTTP/1.1 {busy} Busy\r\nContent-Type: text/html\r\nRetry-After: 1\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", page.len(), if is_head { "" } else { page });
                    let _ = sock.write_all(h.as_bytes()).await;
                    return;
                }
                if is_head {
                    let h = match head {
                        Head::Refused => "HTTP/1.1 405 Method Not Allowed\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_string(),
                        Head::EmptyPage => "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_string(),
                        Head::Ok => format!("HTTP/1.1 200 OK\r\nContent-Length: {SIZE}\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\n"),
                    };
                    let _ = sock.write_all(h.as_bytes()).await;
                    return;
                }
                gets.fetch_add(1, Ordering::SeqCst);
                if get_status != 0 {
                    let h = format!("HTTP/1.1 {get_status} No\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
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
                    "HTTP/1.1 206 Partial Content\r\nContent-Type: application/octet-stream\r\nContent-Disposition: attachment; filename=\"film.mkv\"\r\nContent-Length: {}\r\nContent-Range: bytes {start}-{end}/{SIZE}\r\nConnection: close\r\n\r\n",
                    part.len()
                );
                let _ = sock.write_all(h.as_bytes()).await;
                let _ = sock.write_all(part).await;
                let _ = sock.shutdown().await;
            });
        }
    });
    format!("http://{addr}/file")
}

/// A folder of the test's own (removed when the test ends, also on failure) and the file in it.
fn out_path(name: &str) -> (common::TempDir, std::path::PathBuf) {
    let dir = common::TempDir::new(&format!("windm-first-{name}"));
    let p = dir.join(name);
    (dir, p)
}

async fn get_file(url: &str, name: &str) -> (windm_core::Result<DownloadOutcome>, Option<Vec<u8>>) {
    let (_dir, out) = out_path(name);
    let opts = DownloadOptions { max_connections: 4, min_segment_size: 256 * 1024, retry_for: Duration::from_secs(20), ..Default::default() };
    let r = download(&reqwest::Client::new(), url, &out, &opts, CancellationToken::new(), None).await;
    (r, std::fs::read(&out).ok())
}

#[tokio::test]
async fn head_refused_falls_back_to_get() {
    let url = server(Head::Refused, 0, 0, Arc::default()).await;
    let info = probe(&reqwest::Client::new(), &url).await.expect("GET answers");
    assert_eq!(info.total_size, Some(SIZE as u64));
    assert!(info.supports_range, "a 206 means byte ranges work");
    assert_eq!(info.file_name.as_deref(), Some("film.mkv"));
    let (r, file) = get_file(&url, "refused.bin").await;
    assert!(matches!(r, Ok(DownloadOutcome::Completed)), "{r:?}");
    assert!(file == Some(body()));
}

#[tokio::test]
async fn an_empty_page_on_head_is_checked_with_get() {
    let url = server(Head::EmptyPage, 0, 0, Arc::default()).await;
    let info = probe(&reqwest::Client::new(), &url).await.unwrap();
    assert!(!info.is_html, "GET says it's the file, not a page");
    assert_eq!(info.total_size, Some(SIZE as u64));
    let (r, file) = get_file(&url, "google.bin").await;
    assert!(matches!(r, Ok(DownloadOutcome::Completed)), "{r:?}");
    assert!(file == Some(body()));
}

#[tokio::test]
async fn too_many_requests_on_the_first_request_waits_and_retries() {
    // HEAD 429, then the GET check 429, then it works (each with Retry-After: 1).
    let url = server(Head::Ok, 2, 0, Arc::default()).await;
    let busy = Arc::new(AtomicUsize::new(0));
    let b = busy.clone();
    let started = std::time::Instant::now();
    let info = probe_for(&reqwest::Client::new(), &url, Duration::from_secs(20), move |_| {
        b.fetch_add(1, Ordering::SeqCst);
    })
    .await
    .expect("works after waiting");
    assert_eq!(info.total_size, Some(SIZE as u64));
    assert_eq!(busy.load(Ordering::SeqCst), 1, "one wait: the GET check after HEAD's 429 also got 429");
    assert!(started.elapsed() >= Duration::from_secs(1), "waited the site's Retry-After");

    let url = server(Head::Ok, 2, 0, Arc::default()).await;
    let (r, file) = get_file(&url, "limited.bin").await;
    assert!(matches!(r, Ok(DownloadOutcome::Completed)), "{r:?}");
    assert!(file == Some(body()));
}

#[tokio::test]
async fn too_many_requests_gives_up_after_its_time() {
    let url = server(Head::Ok, usize::MAX, 0, Arc::default()).await;
    let r = probe_for(&reqwest::Client::new(), &url, Duration::from_millis(500), |_| {}).await;
    assert!(matches!(r, Err(WindmError::TooManyRequests(None))), "{r:?}");
}

#[tokio::test]
async fn a_refused_get_still_says_the_sites_answer() {
    let gets = Arc::new(AtomicUsize::new(0));
    let url = server(Head::Refused, 0, 403, gets.clone()).await;
    let r = probe(&reqwest::Client::new(), &url).await;
    assert!(matches!(r, Err(WindmError::BadStatus(s, _)) if s.as_u16() == 403), "{r:?}");
    assert_eq!(gets.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn a_working_head_needs_no_get() {
    let gets = Arc::new(AtomicUsize::new(0));
    let url = server(Head::Ok, 0, 0, gets.clone()).await;
    probe(&reqwest::Client::new(), &url).await.unwrap();
    assert_eq!(gets.load(Ordering::SeqCst), 0, "HEAD was enough");
}

/// S-1: one "503 Service Unavailable, try later" at the start failed the download at once; it is waited out like a
/// 429, for "Keep trying for".
#[tokio::test]
async fn s1_service_unavailable_on_the_first_request_waits_and_retries() {
    let url = server_busy(503, Head::Ok, 2, 0, Arc::default()).await;
    let busy = Arc::new(AtomicUsize::new(0));
    let b = busy.clone();
    let info = probe_for(&reqwest::Client::new(), &url, Duration::from_secs(20), move |_| {
        b.fetch_add(1, Ordering::SeqCst);
    })
    .await
    .expect("works after waiting");
    assert_eq!(info.total_size, Some(SIZE as u64));
    assert_eq!(busy.load(Ordering::SeqCst), 1);

    let url = server_busy(503, Head::Ok, 2, 0, Arc::default()).await;
    let (r, file) = get_file(&url, "unavailable.bin").await;
    assert!(matches!(r, Ok(DownloadOutcome::Completed)), "{r:?}");
    assert!(file == Some(body()));
}

/// S-1: a server that keeps saying 503 still fails after its time, with the site's own answer.
#[tokio::test]
async fn s1_service_unavailable_gives_up_after_its_time() {
    let url = server_busy(503, Head::Ok, usize::MAX, 0, Arc::default()).await;
    let r = probe_for(&reqwest::Client::new(), &url, Duration::from_millis(500), |_| {}).await;
    assert!(matches!(r, Err(WindmError::BadStatus(s, _)) if s.as_u16() == 503), "{r:?}");
}
