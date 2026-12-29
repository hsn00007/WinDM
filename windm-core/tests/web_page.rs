//! FEEDBACK #172 / #175: a server (Google Drive) that answers with a web page where the file should be. The page is
//! never written into the file, and a download under way keeps its bytes instead of starting over.

mod common;

use windm_core::state::part_path_for;
use windm_core::{download, DownloadOptions, DownloadState, WindmError, Segment};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;

const SIZE: usize = 64 * 1024;
const PAGE: &str = "<!DOCTYPE html><html><body>Too many users have viewed or downloaded this file recently.</body></html>";

/// Answers HEAD like a file of SIZE bytes (or a page, `head_page`), and every GET with a web page.
async fn server(head_page: bool) -> String {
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
                let h = if head && !head_page {
                    format!("HTTP/1.1 200 OK\r\nContent-Length: {SIZE}\r\nAccept-Ranges: bytes\r\nContent-Type: application/octet-stream\r\nConnection: close\r\n\r\n")
                } else {
                    format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nContent-Type: text/html; charset=utf-8\r\nConnection: close\r\n\r\n", PAGE.len())
                };
                let _ = sock.write_all(h.as_bytes()).await;
                if !head {
                    let _ = sock.write_all(PAGE.as_bytes()).await;
                }
                let _ = sock.shutdown().await;
            });
        }
    });
    format!("http://{addr}/film.mkv")
}

/// A folder of the test's own (removed when the test ends, also on failure) and the file in it.
fn out_path(name: &str) -> (common::TempDir, std::path::PathBuf) {
    let dir = common::TempDir::new(&format!("windm-page-{name}"));
    let p = dir.join(name);
    (dir, p)
}

#[tokio::test]
async fn a_page_is_never_written_into_the_file() {
    let url = server(false).await;
    let (_dir, out) = out_path("film.mkv");
    let r = download(&reqwest::Client::new(), &url, &out, &DownloadOptions::default(), CancellationToken::new(), None).await;
    assert!(matches!(r, Err(WindmError::WebPage)), "{r:?}");
    let part = std::fs::read(part_path_for(&out)).unwrap_or_default();
    assert!(!String::from_utf8_lossy(&part).contains("<html"), "no page bytes in the file");
}

#[tokio::test]
async fn a_download_under_way_keeps_its_bytes_when_a_page_comes() {
    let url = server(true).await;
    let (_dir, out) = out_path("half.mkv");
    let half = SIZE / 2;
    windm_core::state::make_work_dir(&out).unwrap();
    let mut data: Vec<u8> = (0..SIZE).map(|i| (i % 251) as u8).collect();
    data[half..].fill(0);
    std::fs::write(part_path_for(&out), &data).unwrap();
    DownloadState {
        url: url.clone(),
        output_path: out.clone(),
        total_size: Some(SIZE as u64),
        supports_range: true,
        etag: None,
        last_modified: None,
        segments: vec![
            Segment { index: 0, start: 0, end: half as u64 - 1, downloaded: half as u64, finished: true },
            Segment { index: 1, start: half as u64, end: SIZE as u64 - 1, downloaded: 0, finished: false },
        ],
        active: 0,
    }
    .save()
    .unwrap();
    let r = download(&reqwest::Client::new(), &url, &out, &DownloadOptions::default(), CancellationToken::new(), None).await;
    assert!(matches!(r, Err(WindmError::WebPage)), "not ContentChanged (which starts over): {r:?}");
    assert_eq!(std::fs::read(part_path_for(&out)).unwrap(), data, "downloaded bytes kept");
}
