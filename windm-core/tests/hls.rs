//! Round M1: HLS streams in WinDM's own engine, against a local stream server. Pieces (some AES-128 encrypted, one
//! with a byte range) are joined in order; a paused download continues with only the pieces it doesn't have.

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;
use windm_core::hls::{download_hls, pieces_dir};
use windm_core::{DownloadOptions, DownloadOutcome};

const PIECES: usize = 12;
const KEY: [u8; 16] = *b"0123456789abcdef";

fn plain(i: usize) -> Vec<u8> {
    (0..200_000 + i * 1000).map(|j| ((i * 31 + j) % 251) as u8).collect()
}

fn encrypt(data: &[u8], seq: u64) -> Vec<u8> {
    use cbc::cipher::{block_padding::Pkcs7, BlockModeEncrypt, KeyIvInit};
    let mut iv = [0u8; 16];
    iv[8..].copy_from_slice(&seq.to_be_bytes());
    let mut buf = vec![0u8; data.len() + 16];
    cbc::Encryptor::<aes::Aes128>::new(&KEY.into(), &iv.into()).encrypt_padded_b2b::<Pkcs7>(data, &mut buf).unwrap().to_vec()
}

/// Files the server has: a master list, the piece list (pieces 0–5 encrypted with the sequence number as IV, 6–11
/// plain; piece 11 is served from `big.bin` with a byte range), the key and the pieces. Each piece is sent slowly.
fn files() -> HashMap<String, Vec<u8>> {
    let mut f = HashMap::new();
    let mut list = String::from("#EXTM3U\n#EXT-X-VERSION:4\n#EXT-X-TARGETDURATION:4\n#EXT-X-MEDIA-SEQUENCE:100\n#EXT-X-KEY:METHOD=AES-128,URI=\"key.bin\"\n");
    for i in 0..PIECES {
        if i == 6 {
            list.push_str("#EXT-X-KEY:METHOD=NONE\n");
        }
        list.push_str("#EXTINF:4.0,\n");
        if i == 11 {
            list.push_str(&format!("#EXT-X-BYTERANGE:{}@100\nbig.bin\n", plain(i).len()));
            let mut big = vec![9u8; 100];
            big.extend(plain(i));
            big.extend(vec![9u8; 50]);
            f.insert("/v/big.bin".into(), big);
        } else {
            list.push_str(&format!("p{i}.ts\n"));
            let data = if i < 6 { encrypt(&plain(i), 100 + i as u64) } else { plain(i) };
            f.insert(format!("/v/p{i}.ts"), data);
        }
    }
    list.push_str("#EXT-X-ENDLIST\n");
    f.insert("/v/index.m3u8".into(), list.into_bytes());
    f.insert("/master.m3u8".into(), b"#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=100000,RESOLUTION=320x180\nv/missing.m3u8\n#EXT-X-STREAM-INF:BANDWIDTH=900000,RESOLUTION=1280x720\nv/index.m3u8\n".to_vec());
    f.insert("/v/key.bin".into(), KEY.to_vec());
    f
}

async fn server() -> (String, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let files = Arc::new(files());
    let piece_gets = Arc::new(AtomicUsize::new(0));
    let out = piece_gets.clone();
    tokio::spawn(async move {
        loop {
            let (mut sock, _) = listener.accept().await.unwrap();
            let (files, piece_gets) = (files.clone(), piece_gets.clone());
            tokio::spawn(async move {
                loop {
                    let mut buf = Vec::new();
                    let mut chunk = [0u8; 2048];
                    while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
                        let n = sock.read(&mut chunk).await.unwrap_or(0);
                        if n == 0 {
                            return;
                        }
                        buf.extend_from_slice(&chunk[..n]);
                    }
                    let req = String::from_utf8_lossy(&buf).to_string();
                    let path = req.split_whitespace().nth(1).unwrap_or("/").to_string();
                    let Some(body) = files.get(&path) else {
                        let _ = sock.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n").await;
                        continue;
                    };
                    let range = req.lines().find_map(|l| l.to_lowercase().strip_prefix("range: bytes=").map(str::to_string));
                    let (status, part) = match range {
                        Some(r) => {
                            let (a, b) = r.trim().split_once('-').unwrap();
                            let (a, b): (usize, usize) = (a.parse().unwrap(), b.parse().unwrap());
                            ("206 Partial Content", &body[a..=b])
                        }
                        None => ("200 OK", &body[..]),
                    };
                    if path.ends_with(".ts") || path.ends_with(".bin") && !path.ends_with("key.bin") {
                        piece_gets.fetch_add(1, Ordering::SeqCst);
                    }
                    let h = format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\n\r\n", part.len());
                    if sock.write_all(h.as_bytes()).await.is_err() {
                        return;
                    }
                    for c in part.chunks(32 * 1024) {
                        if sock.write_all(c).await.is_err() {
                            return;
                        }
                        tokio::time::sleep(Duration::from_millis(15)).await;
                    }
                }
            });
        }
    });
    (format!("http://{addr}"), out)
}

fn expected() -> Vec<u8> {
    (0..PIECES).flat_map(plain).collect()
}

fn out_path(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("windm-hls-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join(name);
    let _ = std::fs::remove_file(&p);
    let _ = std::fs::remove_dir_all(pieces_dir(&p));
    p
}

#[tokio::test]
async fn downloads_decrypts_and_joins_a_stream_from_its_master_list() {
    let (base, _) = server().await;
    let out = out_path("master.ts");
    let opts = DownloadOptions { max_connections: 4, ..Default::default() };
    let r = download_hls(&reqwest::Client::new(), &format!("{base}/master.m3u8"), &out, &opts, CancellationToken::new(), None).await;
    assert_eq!(r.unwrap(), DownloadOutcome::Completed);
    assert!(std::fs::read(&out).unwrap() == expected(), "joined stream differs");
    assert!(!pieces_dir(&out).exists(), "pieces cleaned up");
}

#[tokio::test]
async fn a_paused_stream_continues_with_the_pieces_it_lacks() {
    let (base, gets) = server().await;
    let out = out_path("resume.ts");
    let url = format!("{base}/v/index.m3u8");
    let opts = DownloadOptions { max_connections: 2, ..Default::default() };
    let cancel = CancellationToken::new();
    let c2 = cancel.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(500)).await;
        c2.cancel();
    });
    let (tx, rx) = tokio::sync::watch::channel((0u64, None::<u64>));
    let r = download_hls(&reqwest::Client::new(), &url, &out, &opts, cancel, Some(tx)).await;
    assert_eq!(r.unwrap(), DownloadOutcome::Paused);
    let kept = std::fs::read_dir(pieces_dir(&out)).unwrap().filter(|e| e.as_ref().unwrap().path().extension().is_some_and(|x| x == "piece")).count();
    assert!(kept > 0 && kept < PIECES, "some pieces kept: {kept}");
    assert!(rx.borrow().1.is_some(), "a total was estimated");
    let before = gets.load(Ordering::SeqCst);

    let r = download_hls(&reqwest::Client::new(), &url, &out, &opts, CancellationToken::new(), None).await;
    assert_eq!(r.unwrap(), DownloadOutcome::Completed);
    assert!(std::fs::read(&out).unwrap() == expected(), "joined stream differs");
    let again = gets.load(Ordering::SeqCst) - before;
    assert!(again <= PIECES - kept + 2, "fetched {again} pieces again, {kept} were kept");
}
