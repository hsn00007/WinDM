//! T-15 gap (session 4): stream pieces behind a fake picture when FFmpeg reads the stream links itself (the fallback
//! of `media::run_streams`, used when WinDM's own engine got no data). FFmpeg can't skip the picture, so for a second
//! try it reads through this relay on 127.0.0.1: the relay fetches each link, gives HLS lists back with their links
//! pointing at the relay too, and strips the picture in front of a piece with the same cleaner as WinDM's own engine
//! (`windm_core::cover`). Everything else passes through as it came. Only links WinDM handed out are served (a random
//! key in every address), and the relay stops when FFmpeg is done.

use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

/// The relay; it stops when dropped.
pub struct CleanProxy {
    base: String,
    links: Arc<Mutex<Vec<String>>>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for CleanProxy {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// The most of a piece held back to look for where its media starts (only for a piece that starts with a picture).
const LOOK_AHEAD: usize = 16 << 20;

impl CleanProxy {
    pub async fn start(client: reqwest::Client) -> std::io::Result<Self> {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let port = listener.local_addr()?.port();
        let key = windm_core::ipc::new_nonce();
        let base = format!("http://127.0.0.1:{port}/{key}/");
        let links = Arc::new(Mutex::new(Vec::new()));
        let (b, l) = (base.clone(), links.clone());
        let task = tokio::spawn(async move {
            while let Ok((sock, _)) = listener.accept().await {
                let (client, b, l) = (client.clone(), b.clone(), l.clone());
                tokio::spawn(async move {
                    let _ = serve(sock, client, &b, &l).await;
                });
            }
        });
        Ok(CleanProxy { base, links, task })
    }

    /// The relay's address for `url`.
    pub fn link(&self, url: &str) -> String {
        link_in(&self.base, &self.links, url, None)
    }
}

/// Registers `url` and gives its relay address. The address ends in a file name FFmpeg accepts for a stream piece
/// (it refuses pieces named like pictures): the link's own ending when it's a media one, else `ext` (".ts", or
/// ".m4s" in a list with an init piece), else ".m3u8" / the link's own for a top-level link.
fn link_in(base: &str, links: &Mutex<Vec<String>>, url: &str, ext: Option<&str>) -> String {
    let mut list = links.lock().unwrap_or_else(|e| e.into_inner());
    let n = list.iter().position(|u| u == url).unwrap_or_else(|| {
        list.push(url.to_string());
        list.len() - 1
    });
    let last = url.split(['?', '#']).next().unwrap_or_default().rsplit('/').next().unwrap_or_default();
    let own = last.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    const MEDIA: &[&str] = &["ts", "m4s", "mp4", "m4a", "m4v", "aac", "mp3", "ac3", "ec3", "vtt", "webm", "mkv", "cmfv", "cmfa", "m3u8", "key"];
    let ext = if MEDIA.contains(&own.as_str()) { own } else { ext.unwrap_or("ts").to_string() };
    format!("{base}{n}/piece.{ext}")
}

/// An HLS list with every link (piece, key, init piece, other lists) pointing at the relay. `url` is where the list
/// came from (relative links resolve against it).
fn rewrite(text: &str, url: &str, base: &str, links: &Mutex<Vec<String>>) -> String {
    let Ok(from) = url::Url::parse(url) else { return text.to_string() };
    let abs = |l: &str| from.join(l.trim()).map(|u| u.to_string()).ok();
    let fmp4 = text.contains("#EXT-X-MAP");
    let piece_ext = if fmp4 { "m4s" } else { "ts" };
    let mut out = String::with_capacity(text.len() * 2);
    for line in text.lines() {
        let t = line.trim();
        if t.is_empty() {
            out.push_str(line);
        } else if !t.starts_with('#') {
            // A piece, or another list (a master list's qualities).
            let is_list = t.split('?').next().unwrap_or_default().ends_with(".m3u8") || text.contains("#EXT-X-STREAM-INF");
            match abs(t) {
                Some(u) => out.push_str(&link_in(base, links, &u, Some(if is_list { "m3u8" } else { piece_ext }))),
                None => out.push_str(line),
            }
        } else if let Some(i) = t.find("URI=\"") {
            let (head, rest) = t.split_at(i + 5);
            match rest.find('"') {
                Some(j) => {
                    let ext = if t.starts_with("#EXT-X-KEY") || t.starts_with("#EXT-X-SESSION-KEY") {
                        "key"
                    } else if t.starts_with("#EXT-X-MAP") {
                        "mp4"
                    } else {
                        "m3u8"
                    };
                    match abs(&rest[..j]) {
                        Some(u) => {
                            out.push_str(head);
                            out.push_str(&link_in(base, links, &u, Some(ext)));
                            out.push_str(&rest[j..]);
                        }
                        None => out.push_str(line),
                    }
                }
                None => out.push_str(line),
            }
        } else {
            out.push_str(line);
        }
        out.push('\n');
    }
    out
}

/// One request from FFmpeg (one per connection).
async fn serve(mut sock: TcpStream, client: reqwest::Client, base: &str, links: &Mutex<Vec<String>>) -> std::io::Result<()> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
        let n = sock.read(&mut chunk).await?;
        if n == 0 || buf.len() > 64 * 1024 {
            return Ok(());
        }
        buf.extend_from_slice(&chunk[..n]);
    }
    let req = String::from_utf8_lossy(&buf).to_string();
    let path = req.split_whitespace().nth(1).unwrap_or_default();
    let key_path = base.split_once("127.0.0.1").and_then(|(_, r)| r.split_once('/')).map(|(_, p)| format!("/{p}")).unwrap_or_default();
    let n: Option<usize> = path.strip_prefix(&key_path).and_then(|r| r.split('/').next()).and_then(|n| n.parse().ok());
    let Some(url) = n.and_then(|n| links.lock().unwrap_or_else(|e| e.into_inner()).get(n).cloned()) else {
        return sock.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await;
    };
    let head = |name: &str| req.lines().find_map(|l| l.split_once(':').filter(|(k, _)| k.trim().eq_ignore_ascii_case(name)).map(|(_, v)| v.trim().to_string()));
    // FFmpeg asks for "bytes=0-" (the whole thing) every time: that's no range here, so lists and whole pieces can be
    // looked at. A real range (a jump into a plain file) passes through.
    let range = head("range").filter(|r| r.replace(' ', "").to_ascii_lowercase() != "bytes=0-");
    let mut up = client.get(&url);
    for h in ["user-agent", "accept"] {
        if let Some(v) = head(h) {
            up = up.header(h, v);
        }
    }
    if let Some(r) = &range {
        up = up.header("range", r);
    }
    let mut resp = match up.send().await {
        Ok(r) => r,
        Err(_) => return sock.write_all(b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await,
    };
    let status = resp.status();
    if !status.is_success() {
        return sock.write_all(format!("HTTP/1.1 {} {}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n", status.as_u16(), status.canonical_reason().unwrap_or("")).as_bytes()).await;
    }
    let final_url = resp.url().to_string();
    let header = |name: reqwest::header::HeaderName| resp.headers().get(name).and_then(|v| v.to_str().ok()).map(str::to_string);
    let (length, content_range, accept_ranges) = (header(reqwest::header::CONTENT_LENGTH), header(reqwest::header::CONTENT_RANGE), header(reqwest::header::ACCEPT_RANGES));
    let mut first = resp.chunk().await.ok().flatten().map(|b| b.to_vec()).unwrap_or_default();

    // An HLS list: its links point at the relay too.
    if range.is_none() && first.starts_with(b"#EXTM3U") {
        while let Ok(Some(c)) = resp.chunk().await {
            first.extend_from_slice(&c);
        }
        let text = rewrite(&String::from_utf8_lossy(&first), &final_url, base, links);
        sock.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/vnd.apple.mpegurl\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", text.len()).as_bytes()).await?;
        return sock.write_all(text.as_bytes()).await;
    }

    // A whole piece that starts with a picture: only its media goes on (no length then: it ends when the relay closes).
    let mut start = 0;
    if range.is_none() && status == reqwest::StatusCode::OK && windm_core::cover::picture_at_start(&first) {
        while first.len() < LOOK_AHEAD {
            match resp.chunk().await {
                Ok(Some(c)) => first.extend_from_slice(&c),
                _ => break,
            }
        }
        start = windm_core::cover::media_start(&first);
    }
    let mut head_out = format!("HTTP/1.1 {} {}\r\nConnection: close\r\n", status.as_u16(), status.canonical_reason().unwrap_or(""));
    if start == 0 {
        for (k, v) in [("Content-Length", &length), ("Content-Range", &content_range), ("Accept-Ranges", &accept_ranges)] {
            if let Some(v) = v {
                head_out.push_str(&format!("{k}: {v}\r\n"));
            }
        }
    }
    head_out.push_str("\r\n");
    sock.write_all(head_out.as_bytes()).await?;
    sock.write_all(&first[start..]).await?;
    while let Ok(Some(c)) = resp.chunk().await {
        sock.write_all(&c).await?;
    }
    sock.shutdown().await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bmp(n: usize) -> Vec<u8> {
        let mut b = b"BM".to_vec();
        b.extend((n as u32).to_le_bytes());
        b.extend((6..n).map(|i| (i % 200) as u8));
        b
    }

    /// MPEG-TS packets: sync byte every 188 bytes.
    fn ts(packets: usize, tag: u8) -> Vec<u8> {
        (0..packets).flat_map(|p| std::iter::once(0x47).chain((1..188).map(move |i| tag.wrapping_add((p + i) as u8)))).collect()
    }

    /// A site with a master list, a media list and two covered TS pieces named like pictures.
    async fn site() -> String {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            loop {
                let (mut sock, _) = listener.accept().await.unwrap();
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 4096];
                    let n = sock.read(&mut buf).await.unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]).to_string();
                    let path = req.split_whitespace().nth(1).unwrap_or("/").to_string();
                    let body: Vec<u8> = match path.as_str() {
                        "/master.m3u8" => b"#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=800000\nv/list.m3u8?tok=1\n".to_vec(),
                        "/v/list.m3u8?tok=1" => b"#EXTM3U\n#EXT-X-TARGETDURATION:4\n#EXTINF:4,\nimg/0001.png?tok=1\n#EXTINF:4,\n/v/img/0002.png\n#EXT-X-ENDLIST\n".to_vec(),
                        "/v/img/0001.png?tok=1" => [bmp(3000), ts(20, 1)].concat(),
                        "/v/img/0002.png" => [bmp(5000), ts(20, 2)].concat(),
                        _ => {
                            let _ = sock.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n").await;
                            return;
                        }
                    };
                    let h = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                    let _ = sock.write_all(h.as_bytes()).await;
                    let _ = sock.write_all(&body).await;
                });
            }
        });
        format!("http://{addr}/master.m3u8")
    }

    async fn get(url: &str) -> (u16, Vec<u8>) {
        let r = reqwest::get(url).await.unwrap();
        (r.status().as_u16(), r.bytes().await.unwrap().to_vec())
    }

    #[tokio::test]
    async fn t15_the_relay_rewrites_lists_and_strips_fake_pictures() {
        let master = site().await;
        let proxy = CleanProxy::start(reqwest::Client::new()).await.unwrap();
        let top = proxy.link(&master);
        assert!(top.ends_with("/piece.m3u8"));
        let (_, m) = get(&top).await;
        let m = String::from_utf8(m).unwrap();
        let list_link = m.lines().find(|l| l.starts_with("http://127.0.0.1")).expect("quality list through the relay").to_string();
        let (_, list) = get(&list_link).await;
        let list = String::from_utf8(list).unwrap();
        let pieces: Vec<&str> = list.lines().filter(|l| !l.starts_with('#')).collect();
        assert_eq!(pieces.len(), 2);
        // Named like media pieces, not pictures (FFmpeg refuses .png pieces).
        assert!(pieces.iter().all(|p| p.starts_with("http://127.0.0.1") && p.ends_with("/piece.ts")), "{list}");
        assert_eq!(get(pieces[0]).await.1, ts(20, 1));
        assert_eq!(get(pieces[1]).await.1, ts(20, 2));
        // A link WinDM didn't hand out isn't served.
        assert_eq!(get(&top.replace("/0/piece.m3u8", "/99/piece.ts")).await.0, 404);
        let other_key = top.rsplitn(3, '/').nth(2).unwrap().to_string() + "x/0/piece.m3u8";
        assert_eq!(get(&other_key).await.0, 404);
    }

    /// FFmpeg on PATH (the test is skipped without it).
    fn ffmpeg() -> Option<std::path::PathBuf> {
        let name = if cfg!(windows) { "ffmpeg.exe" } else { "ffmpeg" };
        std::env::var_os("PATH").and_then(|p| std::env::split_paths(&p).map(|d| d.join(name)).find(|f| f.is_file()))
    }

    /// With real FFmpeg: a stream whose pieces hide behind a BMP picture and are named ".png" fails when FFmpeg reads
    /// the site itself, and joins into a playable MP4 through the relay (what `media::run_streams` does on its second
    /// try).
    #[tokio::test]
    async fn t15_ffmpeg_reads_a_covered_stream_through_the_relay() {
        let Some(ff) = ffmpeg() else {
            eprintln!("no ffmpeg on PATH: skipped");
            return;
        };
        let dir = crate::test_dir::TempDir::new("windm-relay-ffmpeg");
        // Two real 2-second TS pieces.
        let made = std::process::Command::new(&ff)
            .args(["-y", "-hide_banner", "-loglevel", "error", "-f", "lavfi", "-i", "testsrc=size=160x120:rate=10", "-t", "4", "-c:v", "mpeg2video", "-f", "hls", "-hls_time", "2", "-hls_list_size", "0"])
            .arg(dir.join("real.m3u8"))
            .status()
            .unwrap();
        assert!(made.success());
        let mut files: std::collections::HashMap<String, Vec<u8>> = std::collections::HashMap::new();
        let mut list = String::from("#EXTM3U\n#EXT-X-TARGETDURATION:2\n#EXT-X-MEDIA-SEQUENCE:0\n");
        for n in 0..2 {
            let piece = std::fs::read(dir.join(format!("real{n}.ts"))).unwrap();
            files.insert(format!("/p/{n}.png"), [bmp(4000 + n * 7), piece].concat());
            list.push_str(&format!("#EXTINF:2.0,\n/p/{n}.png\n"));
        }
        list.push_str("#EXT-X-ENDLIST\n");
        files.insert("/list.m3u8".into(), list.into_bytes());
        let files = Arc::new(files);
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            loop {
                let (mut sock, _) = listener.accept().await.unwrap();
                let files = files.clone();
                tokio::spawn(async move {
                    let mut buf = Vec::new();
                    let mut c = [0u8; 2048];
                    while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
                        let n = sock.read(&mut c).await.unwrap_or(0);
                        if n == 0 {
                            return;
                        }
                        buf.extend_from_slice(&c[..n]);
                    }
                    let req = String::from_utf8_lossy(&buf).to_string();
                    let path = req.split_whitespace().nth(1).unwrap_or("/").to_string();
                    match files.get(&path) {
                        Some(b) => {
                            let _ = sock.write_all(format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", b.len()).as_bytes()).await;
                            let _ = sock.write_all(b).await;
                        }
                        None => {
                            let _ = sock.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await;
                        }
                    }
                });
            }
        });
        let site = format!("http://{addr}/list.m3u8");
        let join = |input: String, out: std::path::PathBuf| {
            let ff = ff.clone();
            tokio::task::spawn_blocking(move || {
                std::process::Command::new(ff)
                    .args(["-y", "-hide_banner", "-loglevel", "error", "-protocol_whitelist", "http,https,tls,tcp,crypto", "-i", &input, "-c", "copy"])
                    .arg(&out)
                    .output()
                    .unwrap()
            })
        };
        let direct = join(site.clone(), dir.join("direct.mp4")).await.unwrap();
        assert!(!direct.status.success() || std::fs::metadata(dir.join("direct.mp4")).map_or(true, |m| m.len() < 1000), "FFmpeg alone can't read the covered pieces");
        let proxy = CleanProxy::start(reqwest::Client::new()).await.unwrap();
        let relayed = join(proxy.link(&site), dir.join("relayed.mp4")).await.unwrap();
        assert!(relayed.status.success(), "{}", String::from_utf8_lossy(&relayed.stderr));
        assert!(std::fs::metadata(dir.join("relayed.mp4")).unwrap().len() > 1000);
    }
}
