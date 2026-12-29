//! Launch review H1: a download whose size the server doesn't send (no Content-Length, no ranges). Its one segment
//! runs "until the server ends the stream", so its length is unknown. Before the fix the length wrapped to 0 and a
//! paused half file counted as complete on resume.

mod common;

use windm_core::state::part_path_for;
use windm_core::{download, DownloadOptions, DownloadOutcome, DownloadState, Segment};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;

const SIZE: usize = 48 * 1024;

fn body() -> Vec<u8> {
    (0..SIZE).map(|i| (i % 249) as u8).collect()
}

/// A server that answers every request with the whole body and no size (the body ends when it closes).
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
                let head = String::from_utf8_lossy(&buf).to_lowercase().starts_with("head");
                let _ = sock.write_all(b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n").await;
                if !head {
                    let _ = sock.write_all(&body()).await;
                }
                let _ = sock.shutdown().await;
            });
        }
    });
    format!("http://{addr}/stream.bin")
}

/// A folder of the test's own (removed when the test ends, also on failure) and the file in it.
fn out_path(name: &str) -> (common::TempDir, std::path::PathBuf) {
    let dir = common::TempDir::new(&format!("windm-unknown-{name}"));
    let p = dir.join(name);
    (dir, p)
}

#[test]
fn a_size_unknown_segment_is_done_only_when_the_stream_ended() {
    let mut s = Segment { index: 0, start: 0, end: u64::MAX, downloaded: 1000, finished: false };
    assert_eq!(s.len(), u64::MAX); // no wrap-around to 0
    assert!(!s.is_done());
    s.finished = true;
    assert!(s.is_done());
}

#[tokio::test]
async fn a_size_unknown_download_completes() {
    let url = server().await;
    let (_dir, out) = out_path("fresh.bin");
    let r = download(&reqwest::Client::new(), &url, &out, &DownloadOptions::default(), CancellationToken::new(), None).await;
    assert_eq!(r.unwrap(), DownloadOutcome::Completed);
    assert_eq!(std::fs::read(&out).unwrap(), body());
}

#[tokio::test]
async fn a_paused_size_unknown_download_is_not_called_complete_on_resume() {
    let url = server().await;
    let (_dir, out) = out_path("paused.bin");
    // An earlier run paused halfway (a state saved before the fix, so no `finished` field).
    windm_core::state::make_work_dir(&out).unwrap();
    std::fs::write(part_path_for(&out), &body()[..SIZE / 2]).unwrap();
    DownloadState {
        url: url.clone(),
        output_path: out.clone(),
        total_size: None,
        supports_range: false,
        etag: None,
        last_modified: None,
        segments: vec![Segment { index: 0, start: 0, end: u64::MAX, downloaded: (SIZE / 2) as u64, finished: false }],
        active: 0,
    }
    .save()
    .unwrap();

    let r = download(&reqwest::Client::new(), &url, &out, &DownloadOptions::default(), CancellationToken::new(), None).await;
    assert_eq!(r.unwrap(), DownloadOutcome::Completed);
    // The whole file, not the half one renamed.
    assert_eq!(std::fs::read(&out).unwrap(), body());
}
