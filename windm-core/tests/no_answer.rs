//! Fix 21: "Wait for a server" ignored a server that accepts the connection but never answers. The first question to
//! the server (probe) and each piece's request had no time limit, so the download said "Connecting…" for good; only
//! the data stream counted `idle_timeout`. Now an unanswered request is tried again after `idle_timeout`, until
//! `retry_for` passes. The times here are short so the tests stay fast.

mod common;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;
use windm_core::{download, DownloadOptions};

/// A server that accepts every connection and reads the request. `answer` gives the full answer for the requests it
/// answers (by the request's first line); every other request gets no answer at all, the connection stays open.
/// Counts connections.
async fn mute_server(answer: fn(&str) -> Option<String>, connections: Arc<AtomicUsize>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        loop {
            let (mut sock, _) = listener.accept().await.unwrap();
            connections.fetch_add(1, Ordering::SeqCst);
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
                let first = String::from_utf8_lossy(&buf).lines().next().unwrap_or("").to_string();
                if let Some(a) = answer(&first) {
                    let _ = sock.write_all(a.as_bytes()).await;
                    return;
                }
                tokio::time::sleep(Duration::from_secs(3600)).await; // never answers, keeps the connection
                drop(sock);
            });
        }
    });
    format!("http://{addr}")
}

fn nothing(_: &str) -> Option<String> {
    None
}

/// HEAD gets a normal answer: a 1 MB file with ranges.
fn head_only(first: &str) -> Option<String> {
    first.starts_with("HEAD").then(|| "HTTP/1.1 200 OK\r\nContent-Length: 1048576\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\n".to_string())
}

/// The stream's list is answered (one piece), the piece never.
fn list_only(first: &str) -> Option<String> {
    let list = "#EXTM3U\n#EXT-X-TARGETDURATION:4\n#EXTINF:4.0,\np0.ts\n#EXT-X-ENDLIST\n";
    first.contains(".m3u8").then(|| format!("HTTP/1.1 200 OK\r\nContent-Type: application/vnd.apple.mpegurl\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{list}", list.len()))
}

fn opts() -> DownloadOptions {
    let mut o = DownloadOptions::default();
    o.max_connections = 1;
    o.idle_timeout = Duration::from_millis(300);
    o.retry_for = Duration::from_millis(1500);
    o
}

/// A folder of the test's own (removed when the test ends, also on failure) and the file in it.
fn out(name: &str) -> (common::TempDir, std::path::PathBuf) {
    let dir = common::TempDir::new(&format!("windm-no-answer-{name}"));
    let p = dir.join("file.bin");
    (dir, p)
}

#[tokio::test]
async fn fix_21_a_server_that_never_answers_the_first_question_is_tried_again_then_given_up() {
    let connections = Arc::new(AtomicUsize::new(0));
    let url = format!("{}/file.bin", mute_server(nothing, connections.clone()).await);
    let (_dir, out) = out("probe");
    let r = tokio::time::timeout(Duration::from_secs(10), download(&reqwest::Client::new(), &url, &out, &opts(), CancellationToken::new(), None)).await;
    let r = r.expect("still \"Connecting…\" after 10 s: the first question to the server has no time limit");
    assert!(r.is_err(), "a server that never answered can't give a file: {r:?}");
    assert!(connections.load(Ordering::SeqCst) >= 2, "the server wasn't asked again after the wait");
}

#[tokio::test]
async fn fix_21_a_piece_whose_request_is_never_answered_is_tried_again_then_paused() {
    let connections = Arc::new(AtomicUsize::new(0));
    let url = format!("{}/file.bin", mute_server(head_only, connections.clone()).await);
    let (_dir, out) = out("piece");
    let r = tokio::time::timeout(Duration::from_secs(10), download(&reqwest::Client::new(), &url, &out, &opts(), CancellationToken::new(), None)).await;
    let r = r.expect("still waiting after 10 s: a piece's request has no time limit");
    assert!(matches!(r, Ok(windm_core::DownloadOutcome::Paused)), "after \"Keep trying for\" it pauses like a lost connection: {r:?}");
    assert!(connections.load(Ordering::SeqCst) >= 3, "HEAD, then the piece's request at least twice");
}

#[tokio::test]
async fn fix_21_a_stream_piece_whose_request_is_never_answered_is_tried_again_then_paused() {
    let connections = Arc::new(AtomicUsize::new(0));
    let url = format!("{}/v/list.m3u8", mute_server(list_only, connections.clone()).await);
    let mut o = opts();
    o.retry_for = Duration::from_millis(2500); // a stream piece waits 2 s between tries
    let (_dir, out) = out("stream.ts");
    let r = tokio::time::timeout(Duration::from_secs(15), windm_core::hls::download_hls(&reqwest::Client::new(), &url, &out, &o, CancellationToken::new(), None)).await;
    let r = r.expect("still waiting after 15 s: a stream piece's request has no time limit");
    assert!(matches!(r, Ok(windm_core::DownloadOutcome::Paused)), "after \"Keep trying for\" it pauses like a lost connection: {r:?}");
    assert!(connections.load(Ordering::SeqCst) >= 3, "the list, then the piece's request at least twice");
}
