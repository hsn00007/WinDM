//! T-16 (b)-(e): saving faults the owner hasn't hit yet, made on purpose.

mod common;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;
use windm_core::{download, DownloadOptions, DownloadOutcome, WindmError};

fn byte(i: u64) -> u8 {
    (i % 251) as u8
}

/// A range-capable server with a body of `size` bytes, sent in 64 KB chunks. With `hold`, a connection stops after
/// the first `hold.0` bytes until `hold.1` is told to go on (the test fills the drive meanwhile).
async fn server_with(size: u64, hold: Option<(u64, std::sync::Arc<tokio::sync::Notify>)>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        loop {
            let (mut sock, _) = listener.accept().await.unwrap();
            let hold = hold.clone();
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
                    let h = format!("HTTP/1.1 200 OK\r\nContent-Length: {size}\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\n");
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
                let h = format!(
                    "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nContent-Range: bytes {start}-{end}/{size}\r\nConnection: close\r\n\r\n",
                    end + 1 - start
                );
                if sock.write_all(h.as_bytes()).await.is_err() {
                    return;
                }
                let mut at = start;
                while at <= end {
                    if let Some((after, go)) = &hold {
                        if at == *after {
                            go.notified().await;
                        }
                    }
                    let stop = (at + 65536).min(end + 1);
                    let stop = match &hold {
                        Some((after, _)) if at < *after => stop.min(*after),
                        _ => stop,
                    };
                    let data: Vec<u8> = (at..stop).map(byte).collect();
                    if sock.write_all(&data).await.is_err() {
                        return;
                    }
                    at = stop;
                }
                let _ = sock.shutdown().await;
            });
        }
    });
    format!("http://{addr}/file.bin")
}

async fn server(size: u64) -> String {
    server_with(size, None).await
}

fn one_connection() -> DownloadOptions {
    DownloadOptions { max_connections: 1, dynamic_split: false, retries_per_segment: 2, ..DownloadOptions::default() }
}

/// T-16 (c): a new download bigger than the drive's free space stops before anything is made, with both sizes.
#[tokio::test]
async fn t16c_a_download_too_big_for_the_drive_stops_before_it_starts() {
    let url = server(1 << 60).await;
    let dir = common::TempDir::new("windm-save-nospace");
    let out = dir.join("huge.bin");
    let r = download(&reqwest::Client::new(), &url, &out, &DownloadOptions::default(), CancellationToken::new(), None).await;
    match r {
        Err(WindmError::NoSpace { needed, free }) => assert!(needed == 1 << 60 && free > 0),
        other => panic!("{other:?}"),
    }
    assert!(!out.exists() && !windm_core::state::work_dir_for(&out).exists(), "nothing left behind");
}

/// T-16 (c), on a real full drive: `WINDM_SMALL_DISK` names an empty folder on a small drive (Linux:
/// `unshare -rm sh -c 'mount -t tmpfs -o size=4m tmpfs /tmp/t16c && WINDM_SMALL_DISK=/tmp/t16c cargo test …'`).
/// A 3 MB download is let through 1 MB, the drive is filled, then the rest comes: the download stops at once with
/// "disk full", no finished file, the written part kept; once space is freed the same download continues to a whole,
/// correct file.
#[tokio::test]
#[ignore = "needs WINDM_SMALL_DISK (a small drive)"]
async fn t16c_a_full_drive_stops_the_download_and_it_continues_after() {
    let disk = std::path::PathBuf::from(std::env::var("WINDM_SMALL_DISK").expect("WINDM_SMALL_DISK"));
    const SIZE: u64 = 3 * 1024 * 1024;
    let go = std::sync::Arc::new(tokio::sync::Notify::new());
    let url = server_with(SIZE, Some((1024 * 1024, go.clone()))).await;
    let out = disk.join("film.bin");
    let filler = disk.join("filler");
    let (tx, mut rx) = tokio::sync::watch::channel((0u64, None::<u64>));
    let run = tokio::spawn({
        let (url, out) = (url.clone(), out.clone());
        async move { download(&reqwest::Client::new(), &url, &out, &one_connection(), CancellationToken::new(), Some(tx)).await }
    });
    while rx.borrow().0 < 1024 * 1024 {
        rx.changed().await.unwrap();
    }
    // Fill what is left of the drive.
    {
        use std::io::Write;
        let mut f = std::fs::File::create(&filler).unwrap();
        let block = vec![0u8; 64 * 1024];
        while f.write_all(&block).and_then(|_| f.flush()).is_ok() {}
        let _ = f.sync_all();
    }
    go.notify_one();
    let started = std::time::Instant::now();
    let r = run.await.unwrap();
    assert!(matches!(r, Err(WindmError::DiskFull)), "{r:?}");
    assert!(started.elapsed() < std::time::Duration::from_secs(5), "no retries on a full drive");
    assert!(!out.exists(), "a broken file never counts as saved");
    let kept = windm_core::DownloadState::load(&out).unwrap().expect("resume state kept");
    assert!(kept.total_downloaded() >= 1024 * 1024);
    // Space freed: the same download goes on from where it was and the file is whole.
    std::fs::remove_file(&filler).unwrap();
    go.notify_one();
    let r = download(&reqwest::Client::new(), &url, &out, &one_connection(), CancellationToken::new(), None).await;
    assert_eq!(r.unwrap(), DownloadOutcome::Completed);
    let data = std::fs::read(&out).unwrap();
    assert_eq!(data.len() as u64, SIZE);
    assert!(data.iter().enumerate().all(|(i, b)| *b == byte(i as u64)), "every byte right");
    let _ = std::fs::remove_file(&out);
}

/// T-16 (b): a folder + name far over Windows' old 260 limit (378 characters) still saves: the half file, its state
/// and the finished file, and the hidden work folder goes again. (WinDM also shortens names to fit, `fit_name`; this
/// is the case where the folder itself is that long.)
#[tokio::test]
async fn t16b_a_path_over_260_characters_saves() {
    let url = server(64 * 1024).await;
    let dir = common::TempDir::new("windm-save-long");
    let mut folder = dir.to_path_buf();
    for i in 0..6 {
        folder = folder.join(format!("{i}-{}", "f".repeat(40)));
    }
    std::fs::create_dir_all(&folder).unwrap();
    let out = folder.join(format!("{}.bin", "n".repeat(60)));
    assert!(out.as_os_str().len() > 300);
    let r = download(&reqwest::Client::new(), &url, &out, &DownloadOptions::default(), CancellationToken::new(), None).await;
    assert_eq!(r.unwrap(), DownloadOutcome::Completed);
    assert_eq!(std::fs::metadata(&out).unwrap().len(), 64 * 1024);
    assert!(!windm_core::state::work_dir_for(&out).exists());
}
