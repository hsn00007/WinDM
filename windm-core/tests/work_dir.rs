//! FEEDBACK #42 / #46: unfinished downloads live in a hidden `.windm` folder and only the finished file appears in
//! the save folder; a server that reports a new version of a file with the same size keeps the downloaded bytes.

mod common;

use windm_core::state::{part_path_for, work_dir_for};
use windm_core::{download, DownloadOptions, DownloadOutcome, DownloadState, WindmError, Segment};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;

const SIZE: usize = 64 * 1024;

fn body() -> Vec<u8> {
    (0..SIZE).map(|i| (i % 251) as u8).collect()
}

/// A tiny range-capable HTTP server that answers with `etag` and a body of `size` bytes.
async fn server(etag: &'static str, size: usize) -> String {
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
                let data: Vec<u8> = (0..size).map(|i| (i % 251) as u8).collect();
                if req.starts_with("head") {
                    let h = format!("HTTP/1.1 200 OK\r\nContent-Length: {size}\r\nAccept-Ranges: bytes\r\nETag: \"{etag}\"\r\nConnection: close\r\n\r\n");
                    let _ = sock.write_all(h.as_bytes()).await;
                    return;
                }
                let (start, end) = req
                    .lines()
                    .find_map(|l| l.strip_prefix("range: bytes="))
                    .map(|r| {
                        let mut it = r.trim().split('-');
                        let a = it.next().and_then(|s| s.parse().ok()).unwrap_or(0);
                        let b = it.next().and_then(|s| s.parse().ok()).unwrap_or(size - 1);
                        (a, b)
                    })
                    .unwrap_or((0, size - 1));
                let part = &data[start..=end];
                let h = format!(
                    "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nContent-Range: bytes {start}-{end}/{size}\r\nETag: \"{etag}\"\r\nConnection: close\r\n\r\n",
                    part.len()
                );
                let _ = sock.write_all(h.as_bytes()).await;
                let _ = sock.write_all(part).await;
                let _ = sock.shutdown().await;
            });
        }
    });
    format!("http://{addr}/file.bin")
}

/// A folder of the test's own (removed when the test ends, also on failure) and the file in it.
fn out_path(name: &str) -> (common::TempDir, std::path::PathBuf) {
    let dir = common::TempDir::new(&format!("windm-work-{name}"));
    let p = dir.join(name);
    (dir, p)
}

/// A paused download from an earlier run: the first half done, saved with ETag "old".
fn half_done(out: &std::path::Path, url: &str) {
    let half = SIZE / 2;
    windm_core::state::make_work_dir(out).unwrap();
    let mut data = body();
    data[half..].fill(0);
    std::fs::write(part_path_for(out), data).unwrap();
    DownloadState {
        url: url.to_string(),
        output_path: out.to_path_buf(),
        total_size: Some(SIZE as u64),
        supports_range: true,
        etag: Some("\"old\"".into()),
        last_modified: None,
        segments: vec![
            Segment { index: 0, start: 0, end: half as u64 - 1, downloaded: half as u64, finished: false },
            Segment { index: 1, start: half as u64, end: SIZE as u64 - 1, downloaded: 0, finished: false },
        ],
        active: 0,
    }
    .save()
    .unwrap();
}

#[tokio::test]
async fn finished_file_appears_and_the_work_folder_goes() {
    let url = server("v1", SIZE).await;
    let (_dir, out) = out_path("fresh.bin");
    let r = download(&reqwest::Client::new(), &url, &out, &DownloadOptions::default(), CancellationToken::new(), None).await;
    assert_eq!(r.unwrap(), DownloadOutcome::Completed);
    assert_eq!(std::fs::read(&out).unwrap(), body());
    assert!(!work_dir_for(&out).exists(), "hidden folder removed when empty");
}

#[tokio::test]
async fn new_version_with_the_same_size_continues() {
    let url = server("new", SIZE).await;
    let (_dir, out) = out_path("same-size.bin");
    half_done(&out, "http://old-link.invalid/file.bin"); // Change: a new link too
    assert!(!out.exists(), "nothing in the save folder while unfinished");
    let r = download(&reqwest::Client::new(), &url, &out, &DownloadOptions::default(), CancellationToken::new(), None).await;
    assert_eq!(r.unwrap(), DownloadOutcome::Completed);
    assert_eq!(std::fs::read(&out).unwrap(), body());
}

#[tokio::test]
async fn new_version_with_another_size_is_a_changed_file() {
    let url = server("new", SIZE + 10).await;
    let (_dir, out) = out_path("other-size.bin");
    half_done(&out, &url);
    let r = download(&reqwest::Client::new(), &url, &out, &DownloadOptions::default(), CancellationToken::new(), None).await;
    assert!(matches!(r, Err(WindmError::ContentChanged)));
}

#[tokio::test]
async fn a_download_from_before_the_hidden_folder_moves_in() {
    let url = server("old", SIZE).await;
    let (_dir, out) = out_path("legacy.bin");
    half_done(&out, &url);
    // Put it where v1.7 kept it: next to the output.
    std::fs::rename(part_path_for(&out), &out).unwrap();
    let mut legacy = out.as_os_str().to_owned();
    legacy.push(".oxidm.json");
    std::fs::rename(DownloadState::state_path_for(&out), &legacy).unwrap();
    let r = download(&reqwest::Client::new(), &url, &out, &DownloadOptions::default(), CancellationToken::new(), None).await;
    assert_eq!(r.unwrap(), DownloadOutcome::Completed);
    assert_eq!(std::fs::read(&out).unwrap(), body());
    assert!(!std::path::Path::new(&legacy).exists());
}

#[tokio::test]
async fn a_download_paused_under_the_old_name_resumes() {
    // Phase 8 rename: `.windm/<name>.oxidm.json` from v1.9.12 and older is picked up as `.windm.json`.
    let url = server("old", SIZE).await;
    let (_dir, out) = out_path("renamed.bin");
    half_done(&out, &url);
    let mut old = part_path_for(&out).into_os_string();
    old.push(".oxidm.json");
    std::fs::rename(DownloadState::state_path_for(&out), &old).unwrap();
    let r = download(&reqwest::Client::new(), &url, &out, &DownloadOptions::default(), CancellationToken::new(), None).await;
    assert_eq!(r.unwrap(), DownloadOutcome::Completed);
    assert_eq!(std::fs::read(&out).unwrap(), body());
    assert!(!std::path::Path::new(&old).exists());
    assert!(!work_dir_for(&out).exists(), "work folder removed once done");
}
