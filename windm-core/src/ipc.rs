//! The WinDM control protocol: shared message types for both the browser
//! Native Messaging boundary (`windm-nmhost`, framed per Chrome/Firefox's
//! own wire format over stdio) and the local loopback control port
//! (WinDM, newline-delimited JSON over TCP). Same messages, two
//! different transports — see `docs/native-messaging-protocol.md` and
//! `docs/local-control-protocol.md`.

use serde::{Deserialize, Serialize};

/// The fixed loopback port WinDM listens on for download requests
/// from other WinDM processes (currently just `windm-nmhost`) on this same
/// machine, so a browser-captured download shows up in the one running GUI
/// instead of downloading invisibly in a detached helper process.
pub const LOCAL_CONTROL_PORT: u16 = 47235;

/// The browser's session for one download: its cookies for that link, the page it came
/// from, the browser's identity, and the name, size and type the browser already knows.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct BrowserSession {
    #[serde(default)]
    pub cookie: Option<String>,
    #[serde(default)]
    pub referrer: Option<String>,
    #[serde(default)]
    pub user_agent: Option<String>,
    #[serde(default)]
    pub size: Option<u64>,
    #[serde(default)]
    pub mime: Option<String>,
    /// Other headers the page's player sent with the request (Origin, a player's own `X-…` headers), name → value.
    /// Some video servers refuse requests without them (grabber part 1, #25).
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub headers: std::collections::BTreeMap<String, String>,
    /// A caught video's site cookies as a cookies file (Netscape text), kept with that download for Retry / resume
    /// (owner's cookie rule 2026-11-23). Never YouTube's (its bot-check cookies are never stored).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cookie_file: Option<String>,
    /// The video's server lets only a browser in: yt-dlp acts like Chrome for it (WinDM's `media::needs_chrome`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub chrome: bool,
}

/// Where WinDM keeps the control-port secret: `<data dir>\\WinDM\\control.token`
/// (`%APPDATA%` on Windows, readable only by this Windows user).
pub fn token_path() -> Option<std::path::PathBuf> {
    dirs::data_dir().map(|d| d.join("WinDM").join("control.token"))
}

/// The control-port secret, if WinDM has created it.
pub fn read_token() -> Option<String> {
    let t = std::fs::read_to_string(token_path()?).ok()?;
    let t = t.trim().to_string();
    (t.len() >= 32).then_some(t)
}

/// Compares two secrets in constant time.
pub fn token_matches(given: &str, expected: &str) -> bool {
    let (a, b) = (given.as_bytes(), expected.as_bytes());
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// A fresh random value for the control-port handshake (32 hex characters).
pub fn new_nonce() -> String {
    let mut b = [0u8; 16];
    // Without the OS random source there's no safe handshake; an all-zero nonce still never matches a stale proof
    // because the other side's nonce is random.
    let _ = getrandom::fill(&mut b);
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// Proof that one side knows the secret, without sending it (launch review M2): HMAC-SHA256(secret, role|client|server)
/// in hex. The browser helper checks the app's proof before it sends links or cookies, so a program that took the port
/// first learns nothing; the app checks the helper's proof as before.
pub fn handshake_proof(secret: &str, role: &str, client_nonce: &str, server_nonce: &str) -> String {
    hmac_sha256_hex(secret.as_bytes(), format!("{role}|{client_nonce}|{server_nonce}").as_bytes())
}

/// The app's half of the handshake (launch review M2). `first` is the connection's first line; `lines` / `write` are
/// the rest of it. True when the other side proved it knows `secret` (or sent the older plain `Hello` with it).
pub async fn server_handshake<R, W>(first: &str, lines: &mut tokio::io::Lines<R>, write: &mut W, secret: &str) -> bool
where
    R: tokio::io::AsyncBufRead + Unpin,
    W: tokio::io::AsyncWrite + Unpin,
{
    use tokio::io::AsyncWriteExt;
    match serde_json::from_str::<Request>(first) {
        Ok(Request::Hello { token }) => token_matches(&token, secret),
        Ok(Request::HelloChallenge { nonce: client }) if (16..=128).contains(&client.len()) => {
            let server = new_nonce();
            let proof = handshake_proof(secret, "server", &client, &server);
            let mut line = serde_json::to_string(&Response::Challenge { nonce: server.clone(), proof }).unwrap_or_default();
            line.push('\n');
            if write.write_all(line.as_bytes()).await.is_err() || write.flush().await.is_err() {
                return false;
            }
            let reply = tokio::time::timeout(std::time::Duration::from_secs(5), lines.next_line()).await;
            let Ok(Ok(Some(reply))) = reply else { return false };
            let expected = handshake_proof(secret, "client", &client, &server);
            matches!(serde_json::from_str::<Request>(&reply), Ok(Request::HelloProof { proof }) if token_matches(&proof, &expected))
        }
        _ => false,
    }
}

/// The browser helper's half: proves itself only after the app proved it knows `secret`, so a program that took the
/// port first gets nothing. Reads byte by byte, so nothing after the handshake is taken from the stream.
pub async fn client_handshake<S>(s: &mut S, secret: &str) -> Option<()>
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let client = new_nonce();
    let mut line = serde_json::to_string(&Request::HelloChallenge { nonce: client.clone() }).ok()?;
    line.push('\n');
    s.write_all(line.as_bytes()).await.ok()?;
    let read_line = async {
        let mut buf = Vec::new();
        let mut b = [0u8; 1];
        while buf.len() < 4096 {
            if s.read(&mut b).await.ok()? == 0 {
                return None;
            }
            if b[0] == b'\n' {
                return String::from_utf8(buf).ok();
            }
            buf.push(b[0]);
        }
        None
    };
    let reply = tokio::time::timeout(std::time::Duration::from_secs(5), read_line).await.ok()??;
    let Ok(Response::Challenge { nonce: server, proof }) = serde_json::from_str(&reply) else { return None };
    if !token_matches(&proof, &handshake_proof(secret, "server", &client, &server)) {
        tracing::warn!("the program on the WinDM port didn't prove it is WinDM; nothing was sent");
        return None;
    }
    let mut line = serde_json::to_string(&Request::HelloProof { proof: handshake_proof(secret, "client", &client, &server) }).ok()?;
    line.push('\n');
    s.write_all(line.as_bytes()).await.ok()
}

/// HMAC-SHA256 (RFC 2104) in hex.
fn hmac_sha256_hex(secret: &[u8], data: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let mut key = [0u8; 64];
    if secret.len() > 64 {
        key[..32].copy_from_slice(&Sha256::digest(secret));
    } else {
        key[..secret.len()].copy_from_slice(secret);
    }
    let pad = |x: u8| key.iter().map(|k| k ^ x).collect::<Vec<u8>>();
    let inner = Sha256::new().chain_update(pad(0x36)).chain_update(data).finalize();
    let outer = Sha256::new().chain_update(pad(0x5c)).chain_update(inner).finalize();
    outer.iter().map(|x| format!("{x:02x}")).collect()
}

/// A file name that is safe to save: no folders, no `..`, no characters or
/// names Windows refuses, no trailing dots or spaces, at most 200 characters.
/// A `/` or `\` becomes `_` like the other characters (fix 3.11: everything before the last slash used to be dropped).
pub fn clean_file_name(name: &str) -> String {
    let mut s: String = name
        .chars()
        .map(|c| if c.is_control() || r#"<>:"/\|?*"#.contains(c) { '_' } else { c })
        .collect();
    s = s.trim().trim_end_matches(['.', ' ']).to_string();
    if s.chars().count() > 200 {
        let (stem, ext) = match s.rsplit_once('.') {
            Some((a, b)) if b.len() <= 10 => (a.to_string(), format!(".{b}")),
            _ => (s.clone(), String::new()),
        };
        s = stem.chars().take(200 - ext.chars().count()).collect::<String>() + &ext;
    }
    let stem = s.split('.').next().unwrap_or("").to_ascii_uppercase();
    let reserved = ["CON", "PRN", "AUX", "NUL"].contains(&stem.as_str())
        || ((stem.starts_with("COM") || stem.starts_with("LPT")) && stem.len() == 4 && stem.as_bytes()[3].is_ascii_digit());
    if reserved {
        s = format!("_{s}");
    }
    if s.is_empty() || s == "." || s == ".." {
        "download".to_string()
    } else {
        s
    }
}

/// A name that came from a server, an aria2 client or a torrent (not typed in WinDM): only its last part after a `/` or
/// `\\` is kept, the way it was before fix 3.11 (owner, 2026-12-27, A-1: `Season 1/ep01.mkv` → `ep01.mkv`). Names the
/// user types keep everything (`clean_file_name`).
pub fn plain_file_name(name: &str) -> String {
    clean_file_name(name.rsplit(['/', '\\']).find(|s| !s.trim().is_empty()).unwrap_or(name))
}

/// `name` with " (n)" added for a name that is taken: "film (1).mkv", and "a (1).tar.gz" for a .tar.* file
/// (fix 3.12: it used to be "a.tar (1).gz").
pub fn numbered_name(name: &str, n: u32) -> String {
    let p = std::path::Path::new(name);
    let mut stem = p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| name.to_string());
    let mut ext = p.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    if !ext.is_empty() && stem.len() > 4 && stem.to_ascii_lowercase().ends_with(".tar") {
        ext = format!("{}{ext}", &stem[stem.len() - 4..]);
        stem.truncate(stem.len() - 4);
    }
    format!("{stem} ({n}){ext}")
}

/// T-16 (b): the longest full path (folder + name, UTF-16 units) a saved file gets on Windows. Windows' old limit is
/// 260 with the ending zero; WinDM itself saves longer paths fine, but many programs (Explorer's Show in folder,
/// players, the video tools on a PC without long-path support) can't open them. 20 are left for the hidden work
/// folder (`.windm\`) and the tools' half-file endings (`.f137.mp4.part`).
pub const MAX_FULL_PATH: usize = 240;
/// A shortened name keeps at least this many characters, however long the folder is.
const MIN_STEM: usize = 20;

/// `name` (already clean) shortened so `<dir>\<name>` stays within [`MAX_FULL_PATH`] on Windows, with `room` more
/// characters free for " (1)" added later. The ending (".mp4", ".tar.gz") is kept; the name is cut at its end. Other
/// systems have no such path limit: the name is returned as it is.
pub fn fit_name(dir: &std::path::Path, name: &str, room: usize) -> String {
    if !cfg!(windows) {
        return name.to_string();
    }
    fit_name_within(dir.to_string_lossy().encode_utf16().count() + 1, name, room, MAX_FULL_PATH)
}

/// [`fit_name`] for a folder of `dir_len` characters (with its separator) and a limit of `max` (tested everywhere).
pub fn fit_name_within(dir_len: usize, name: &str, room: usize, max: usize) -> String {
    let len = |s: &str| s.encode_utf16().count();
    if dir_len + len(name) + room <= max {
        return name.to_string();
    }
    let (stem, ext) = stem_and_ext(name);
    let keep = max.saturating_sub(dir_len + len(&ext) + room).max(MIN_STEM);
    let mut short = String::new();
    for c in stem.chars() {
        if len(&short) + c.len_utf16() > keep {
            break;
        }
        short.push(c);
    }
    let short = short.trim_end_matches(['.', ' ']);
    format!("{}{ext}", if short.is_empty() { "download" } else { short })
}

/// "a.tar.gz" → ("a", ".tar.gz"), "film.mkv" → ("film", ".mkv"), "README" → ("README", ""). A long "ending" (over 10
/// characters, a dot inside a title) isn't one.
fn stem_and_ext(name: &str) -> (String, String) {
    let p = std::path::Path::new(name);
    let mut stem = p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| name.to_string());
    let mut ext = p.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    if ext.chars().count() > 11 {
        return (name.to_string(), String::new());
    }
    if !ext.is_empty() && stem.len() > 4 && stem.to_ascii_lowercase().ends_with(".tar") {
        ext = format!("{}{ext}", &stem[stem.len() - 4..]);
        stem.truncate(stem.len() - 4);
    }
    (stem, ext)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Request {
    /// The first line of every connection: the secret from `token_path()`
    /// (security: without it WinDM refuses the connection, so other programs
    /// and web pages can't send it downloads).
    Hello {
        token: String,
    },
    /// The browser helper's first line since v1.9.3 (launch review M2): its random nonce. The app answers
    /// `Response::Challenge`, the helper checks it and sends `HelloProof`; the secret itself never crosses the port.
    HelloChallenge {
        nonce: String,
    },
    HelloProof {
        proof: String,
    },
    Download {
        id: String,
        url: String,
        filename: Option<String>,
        directory: Option<String>,
        connections: Option<usize>,
        /// What the browser knows about this download (owner, 2026-11-23: do what other
        /// download managers do so everything downloads). Cookies go only to this download.
        #[serde(default)]
        session: Option<BrowserSession>,
    },
    Cancel {
        id: String,
    },
    /// Grab media from a page URL with the app's video/social tools.
    /// `kind` is "video" or "social". Needs the app to be running.
    Grab {
        id: String,
        url: String,
        kind: String,
    },
    /// "Download all links" / "Download selected links" from the browser:
    /// the app shows them as a checklist. `names` (link texts) may be empty.
    Links {
        id: String,
        page: String,
        urls: Vec<String>,
        #[serde(default)]
        names: Vec<String>,
    },
    /// The qualities of a video page (with sizes), for the list under the
    /// extension's "Download video" button. Answered with `Formats`.
    Formats {
        id: String,
        url: String,
        /// youtube.com cookies (Netscape text), sent only after WinDM answered
        /// `NeedsCookies` (YouTube's bot check) and only for this one video.
        #[serde(default)]
        cookies: Option<String>,
        /// A stream the add-on caught on a site WinDM doesn't know by name (Round F): the page's address (sent as the
        /// referrer) and the browser's user agent, which some video servers check. Kept in memory for that link only.
        #[serde(default)]
        referer: Option<String>,
        #[serde(default)]
        user_agent: Option<String>,
        /// Origin and other non-standard headers the player sent with the stream's request (#25).
        #[serde(default)]
        headers: std::collections::BTreeMap<String, String>,
        /// A lookup started while browsing (FEEDBACK #1), not by a click: the host
        /// must not start WinDM for it.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        early: bool,
        /// Asked after a quick answer (`Response::Formats::fast`): wait for yt-dlp's full lookup of the same link.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        full: bool,
        /// The link is a stream list the add-on caught (not a page): WinDM may read it itself first (quick list).
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        stream: bool,
    },
    /// Download a video page in one quality (picked from that list).
    Video {
        id: String,
        url: String,
        quality: String,
        #[serde(default)]
        title: Option<String>,
        #[serde(default)]
        thumbnail: Option<String>,
        #[serde(default)]
        site: Option<String>,
        /// The quality's name and size as shown in the list ("720p", 210 MB).
        #[serde(default)]
        label: Option<String>,
        #[serde(default)]
        size: Option<u64>,
        /// Stream files the page played (Instagram video + sound), joined by WinDM.
        #[serde(default)]
        streams: Vec<String>,
        /// youtube.com cookies, only when the qualities needed them (see `Formats`); for a caught stream, its
        /// site's cookies.
        #[serde(default)]
        cookies: Option<String>,
        /// A stream the add-on caught on a site WinDM doesn't know by name (Round F): the page's address (sent as the
        /// referrer) and the browser's user agent, which some video servers check. Kept in memory for that link only.
        #[serde(default)]
        referer: Option<String>,
        #[serde(default)]
        user_agent: Option<String>,
        /// Origin and other non-standard headers the player sent with the stream's request (#25).
        #[serde(default)]
        headers: std::collections::BTreeMap<String, String>,
        /// The rows the page's menu showed: the Download video window lists them at once while WinDM's own lookup
        /// (yt-dlp) is still running (owner, 2026-12-20).
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        formats: Vec<MediaFormat>,
    },
    /// SVGs collected on a page (SVG grabber): WinDM shows them in its gallery.
    Svgs {
        id: String,
        page: String,
        #[serde(default)]
        title: String,
        items: Vec<SvgItem>,
    },
    /// Save a GIF or sticker (hover button / right-click on a page).
    Gif {
        id: String,
        url: String,
        page: String,
        #[serde(default)]
        name: Option<String>,
    },
    Ping,
    /// The add-on asks for its settings kept in WinDM (Settings › Browser, owner 2026-11-29). `browser` is the
    /// browser's name ("Edge", "Chrome") so WinDM can say where the add-on is connected.
    Prefs {
        id: String,
        #[serde(default)]
        browser: Option<String>,
    },
    /// The add-on's pop-up changed one of them (or brings its old skip list over once).
    SetPrefs {
        id: String,
        #[serde(default)]
        takeover: Option<bool>,
        #[serde(default)]
        skip_sites: Option<Vec<String>>,
        /// Only these file types / Smallest file to take (KB), since add-on 1.9.19.
        #[serde(default)]
        types: Option<Vec<String>>,
        #[serde(default)]
        min_size_kb: Option<u64>,
    },
}

/// One SVG from a page: a name (id, alt, file name…) and its markup.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SvgItem {
    pub name: String,
    pub svg: String,
    #[serde(default)]
    pub source: String,
}

/// One quality of a video, for `Response::Formats`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MediaFormat {
    pub id: String,
    pub label: String,
    pub size: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Response {
    /// The app's answer to `Request::HelloChallenge`: its own nonce and its proof (role "server").
    Challenge { nonce: String, proof: String },
    Started { id: String, total_size: Option<u64> },
    Progress { id: String, downloaded: u64, total_size: Option<u64> },
    Completed { id: String, path: String },
    Paused { id: String },
    Error { id: String, message: String },
    /// A Grab request was accepted.
    Accepted { id: String },
    /// Answer to `Request::Formats`.
    Formats {
        id: String,
        title: String,
        thumbnail: Option<String>,
        site: Option<String>,
        formats: Vec<MediaFormat>,
        /// WinDM read a caught stream's list itself (quick); yt-dlp still looks it up behind it, and the add-on asks
        /// again with `full` to get that answer.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        fast: bool,
    },
    /// Answer to `Request::Ping`. From the browser helper, `app` says whether WinDM itself can be reached: "running",
    /// "starting" (the helper has just started it) or "off" (#22: the add-on shows "not running" only for "off").
    Pong {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        app: Option<String>,
    },
    /// Answer to `Request::Prefs` / `Request::SetPrefs`: the add-on's settings as WinDM keeps them.
    Prefs {
        id: String,
        takeover: bool,
        video_button: bool,
        skip_sites: Vec<String>,
        #[serde(default)]
        types: Vec<String>,
        #[serde(default)]
        min_size_kb: u64,
    },
    /// YouTube showed its bot check: the extension may answer by sending the
    /// same request again with youtube.com cookies (owner's one exception).
    NeedsCookies { id: String },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn t16b_long_names_are_cut_to_fit_and_keep_their_ending() {
        // Fits: unchanged.
        assert_eq!(fit_name_within(100, "film.mkv", 0, 240), "film.mkv");
        // A 200-character name in a 100-character folder: cut to 240 in all, ending kept.
        let long = format!("{}.mkv", "a".repeat(196));
        let short = fit_name_within(100, &long, 0, 240);
        assert_eq!(short.chars().count(), 140);
        assert!(short.ends_with("aaa.mkv"));
        // Room for " (1)" is kept free; ".tar.gz" stays whole; a cut never ends on a dot or a space.
        assert_eq!(fit_name_within(230, "backup of the old server.tar.gz", 0, 240), "backup of the old se.tar.gz");
        assert_eq!(fit_name_within(200, &format!("{}.zip", "b".repeat(60)), 4, 240).chars().count(), 36);
        assert_eq!(fit_name_within(213, &format!("{}  . x.mp4", "c".repeat(20)), 0, 240), format!("{}.mp4", "c".repeat(20)));
        // A folder that is already too long still keeps 20 characters of the name.
        assert_eq!(fit_name_within(300, &format!("{}.pdf", "d".repeat(50)), 0, 240), format!("{}.pdf", "d".repeat(20)));
        // Characters outside the basic range (emoji: two UTF-16 units) are never split.
        let emoji = format!("{}.txt", "😀".repeat(100));
        assert!(fit_name_within(200, &emoji, 0, 240).starts_with("😀"));
    }

    #[test]
    fn clean_file_name_keeps_files_inside_their_folder() {
        // Fix 3.11: folders in a name become part of the name (`_`), never a folder.
        assert_eq!(clean_file_name("..\\..\\Windows\\evil.dll"), ".._.._Windows_evil.dll");
        assert_eq!(clean_file_name("C:\\Users\\me\\Startup\\run.exe"), "C__Users_me_Startup_run.exe");
        assert_eq!(clean_file_name("../../etc/passwd"), ".._.._etc_passwd");
        assert_eq!(clean_file_name(".."), "download");
        assert_eq!(clean_file_name("con.txt"), "_con.txt");
        assert_eq!(clean_file_name("COM1"), "_COM1");
        assert_eq!(clean_file_name("report. "), "report");
        assert_eq!(clean_file_name("a<b>c?.mkv"), "a_b_c_.mkv");
        assert_eq!(clean_file_name("The.Wind.Rises.mkv"), "The.Wind.Rises.mkv");
        assert!(clean_file_name(&"x".repeat(400)).len() <= 200);
    }

    /// Fix 3.11: a typed name with / or \ keeps everything before the slash; the slash becomes `_` like the other
    /// characters (and like Rename), so the file still stays inside its folder.
    #[test]
    fn fix_3_11_a_slash_becomes_underscore_and_nothing_is_dropped() {
        assert_eq!(clean_file_name(r#"p3 a<b>:"c/d\e\/f?*.iso"#), "p3 a_b___c_d_e__f__.iso");
        assert_eq!(clean_file_name("AC/DC - Thunder.mp3"), "AC_DC - Thunder.mp3");
        for bad in ["..\\..\\Windows\\evil.dll", "C:\\Users\\me\\Startup\\run.exe", "../../etc/passwd", "a/../b", "/", "\\"] {
            let n = clean_file_name(bad);
            assert!(!n.contains(['/', '\\']) && n != "." && n != ".." && !n.is_empty(), "{bad} → {n} could leave its folder");
        }
    }

    /// A-1: names from servers, aria2 and torrents keep only their last part; typed names keep everything.
    #[test]
    fn a1_names_not_typed_keep_their_last_part() {
        assert_eq!(plain_file_name("Season 1/ep01.mkv"), "ep01.mkv");
        assert_eq!(plain_file_name("a\\b\\c.zip"), "c.zip");
        assert_eq!(plain_file_name("dir/"), "dir");
        assert_eq!(plain_file_name("../../etc/passwd"), "passwd");
        assert_eq!(plain_file_name(".."), "download");
        assert_eq!(plain_file_name("film.mkv"), "film.mkv");
        assert_eq!(clean_file_name("Season 1/ep01.mkv"), "Season 1_ep01.mkv");
    }

    /// Fix 3.12: the number for a name that is taken goes before ".tar.gz" (and the other .tar.* endings), not into it.
    #[test]
    fn fix_3_12_the_number_goes_before_a_tar_ending() {
        assert_eq!(numbered_name("a.tar.gz", 1), "a (1).tar.gz");
        assert_eq!(numbered_name("linux-6.1.tar.xz", 2), "linux-6.1 (2).tar.xz");
        assert_eq!(numbered_name("b.TAR.BZ2", 1), "b (1).TAR.BZ2");
        assert_eq!(numbered_name("film.mkv", 1), "film (1).mkv");
        assert_eq!(numbered_name("README", 3), "README (3)");
        assert_eq!(numbered_name(".bashrc", 1), ".bashrc (1)");
        assert_eq!(numbered_name("x.tar", 1), "x (1).tar");
        assert_eq!(numbered_name("日本語.zip", 1), "日本語 (1).zip");
        assert_eq!(numbered_name("é.gz", 1), "é (1).gz");
    }

    #[test]
    fn handshake_proof_is_hmac_sha256() {
        // The well-known HMAC-SHA256 example (key "key").
        assert_eq!(
            hmac_sha256_hex(b"key", b"The quick brown fox jumps over the lazy dog"),
            "f7bc83f430538424b13298e6aa6fb143ef4d59a14946175997479dbc2d1a3cd8"
        );
        assert_ne!(handshake_proof("k", "server", "a", "b"), handshake_proof("k", "client", "a", "b"));
        assert_ne!(handshake_proof("k", "server", "a", "b"), handshake_proof("j", "server", "a", "b"));
        assert_ne!(new_nonce(), new_nonce());
        assert_eq!(new_nonce().len(), 32);
    }

    #[tokio::test]
    async fn the_handshake_works_both_ways_and_refuses_a_stranger() {
        use tokio::io::{AsyncBufReadExt, BufReader};
        async fn run(app_secret: &str, helper_secret: &str) -> (bool, bool) {
            let (mut helper, app) = tokio::io::duplex(8192);
            let app_secret = app_secret.to_string();
            let server = tokio::spawn(async move {
                let (r, mut w) = tokio::io::split(app);
                let mut lines = BufReader::new(r).lines();
                let first = lines.next_line().await.ok().flatten().unwrap_or_default();
                server_handshake(&first, &mut lines, &mut w, &app_secret).await
            });
            let client = client_handshake(&mut helper, helper_secret).await.is_some();
            drop(helper);
            (client, server.await.unwrap())
        }
        let secret = "s".repeat(40);
        assert_eq!(run(&secret, &secret).await, (true, true));
        // A program on the port without the secret: the helper stops before sending anything.
        assert_eq!(run(&"x".repeat(40), &secret).await, (false, false));
    }

    #[test]
    fn token_compare() {
        assert!(token_matches("abc", "abc"));
        assert!(!token_matches("abd", "abc"));
        assert!(!token_matches("ab", "abc"));
    }

    #[test]
    fn parses_download_request() {
        let json = r#"{"type":"download","id":"d1","url":"https://x/y","filename":null,"directory":null,"connections":null}"#;
        let msg: Request = serde_json::from_str(json).unwrap();
        match msg {
            Request::Download { id, url, .. } => {
                assert_eq!(id, "d1");
                assert_eq!(url, "https://x/y");
            }
            _ => panic!("wrong variant"),
        }
    }

    // An early quality lookup (sent while browsing) must never start WinDM; a click may.
    #[test]
    fn formats_request_is_early_only_when_marked() {
        let click: Request = serde_json::from_str(r#"{"type":"formats","id":"f1","url":"u"}"#).unwrap();
        assert!(matches!(click, Request::Formats { early: false, .. }));
        let early: Request = serde_json::from_str(r#"{"type":"formats","id":"f2","url":"u","early":true}"#).unwrap();
        assert!(matches!(early, Request::Formats { early: true, .. }));
        let full: Request = serde_json::from_str(r#"{"type":"formats","id":"f3","url":"u","full":true}"#).unwrap();
        assert!(matches!(full, Request::Formats { full: true, early: false, .. }));
        let quick = serde_json::to_value(Response::Formats { id: "f".into(), title: "t".into(), thumbnail: None, site: None, formats: vec![], fast: true }).unwrap();
        assert_eq!(quick["fast"], true);
    }

    #[test]
    fn parses_cancel_and_ping() {
        let cancel: Request = serde_json::from_str(r#"{"type":"cancel","id":"d1"}"#).unwrap();
        assert!(matches!(cancel, Request::Cancel { id } if id == "d1"));
        let ping: Request = serde_json::from_str(r#"{"type":"ping"}"#).unwrap();
        assert!(matches!(ping, Request::Ping));
    }

    #[test]
    fn response_round_trips_through_json() {
        let msg = Response::Progress { id: "d1".into(), downloaded: 10, total_size: Some(100) };
        let line = serde_json::to_string(&msg).unwrap();
        let back: Response = serde_json::from_str(&line).unwrap();
        assert!(matches!(back, Response::Progress { downloaded: 10, .. }));
    }
}
