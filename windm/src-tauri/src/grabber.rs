//! Page grabber: list the files linked from a web page (and, optionally,
//! from the pages it links to on the same site).

use std::collections::{HashSet, VecDeque};
use std::time::Duration;

use serde::Serialize;
use url::Url;

/// One file found on the page(s).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GrabbedLink {
    pub url: String,
    pub name: String,
    pub ext: String,
    /// WinDM category: video, music, documents, compressed, programs, images, other.
    pub category: String,
    /// From a HEAD request; None if the server didn't say.
    pub size: Option<u64>,
    /// The page it was found on.
    pub page: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GrabResult {
    pub links: Vec<GrabbedLink>,
    pub pages: usize,
    /// 5.08: Stop was pressed; `links` are the files found until then.
    pub stopped: bool,
    /// 5.08: it ended at the page (100) or file (2000) limit with pages left to read.
    pub capped: bool,
}

/// 5.08: each Stop raises this; a grab stops when it changed since the grab began (a newer grab isn't stopped by an
/// older Stop, and a Stop never needs resetting).
static STOP: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
pub fn stop() {
    STOP.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
}
/// A check for one grab: true while no Stop came since this was made.
pub fn not_stopped() -> impl Fn() -> bool {
    let run = STOP.load(std::sync::atomic::Ordering::SeqCst);
    move || STOP.load(std::sync::atomic::Ordering::SeqCst) == run
}

/// 5.11: the words for a page the site answered with an error (the screen shows only this, no "0 files found").
fn status_words(status: reqwest::StatusCode) -> String {
    match status.as_u16() {
        404 | 410 => format!("This page doesn't exist ({}).", status.as_u16()),
        401 | 403 => format!("The site refused this page ({}).", status.as_u16()),
        _ => format!("The site answered {status}."),
    }
}

const MAX_PAGES: usize = 100;
const MAX_LINKS: usize = 2000;

/// Extensions that are web pages, not files.
/// A link is a file only when its extension is a known file format; anything
/// else ("", .html, .php, or a site name like ".../review/example.com") is a page.
fn is_page_ext(ext: &str) -> bool {
    crate::engine::category_of(&format!("x.{ext}")) == "other" && !OTHER_FILES.contains(&ext)
}

/// File formats WinDM has no category for, but that are still downloads.
const OTHER_FILES: &[&str] = &[
    "iso", "img", "bin", "apk", "torrent", "csv", "json", "srt", "vtt", "ttf", "otf", "woff2", "psd", "ai", "eps", "dwg", "stl", "obj",
    "fbx", "blend", "ics", "vcf", "xml", "md", "rtf", "ods", "odp", "key", "pages", "numbers", "mobi", "azw3", "cbz", "cbr", "m3u8", "mpd",
];

/// Values of href= / src= / data-src= attributes, in order. Plain scanner:
/// handles "double", 'single' and unquoted values.
pub fn attr_values(html: &str) -> Vec<String> {
    let lower = html.to_ascii_lowercase();
    let bytes = html.as_bytes();
    let mut out = Vec::new();
    for key in ["href", "src", "data-src"] {
        let mut from = 0;
        while let Some(pos) = lower[from..].find(key) {
            let start = from + pos;
            from = start + key.len();
            // must be a whole attribute name: preceded by whitespace
            if start == 0 || !(bytes[start - 1] as char).is_ascii_whitespace() {
                continue;
            }
            let mut i = from;
            while i < bytes.len() && (bytes[i] as char).is_ascii_whitespace() {
                i += 1;
            }
            if i >= bytes.len() || bytes[i] != b'=' {
                continue;
            }
            i += 1;
            while i < bytes.len() && (bytes[i] as char).is_ascii_whitespace() {
                i += 1;
            }
            if i >= bytes.len() {
                break;
            }
            let (value, end) = match bytes[i] {
                q @ (b'"' | b'\'') => match html[i + 1..].find(q as char) {
                    Some(n) => (&html[i + 1..i + 1 + n], i + 2 + n),
                    None => continue,
                },
                _ => {
                    let n = html[i..].find(|c: char| c.is_ascii_whitespace() || c == '>').unwrap_or(html.len() - i);
                    (&html[i..i + n], i + n)
                }
            };
            from = end;
            let v = value.trim().replace("&amp;", "&");
            if !v.is_empty() {
                out.push(v);
            }
        }
    }
    out
}

fn file_name(u: &Url) -> String {
    let last = u.path_segments().and_then(|mut s| s.next_back()).unwrap_or("");
    // %XX decoding of the last path segment
    let b = last.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(n) = u8::from_str_radix(&last[i + 1..i + 3], 16) {
                out.push(n);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    let name = String::from_utf8_lossy(&out).to_string();
    if name.is_empty() { u.host_str().unwrap_or("file").to_string() } else { name }
}

fn ext_of(name: &str) -> String {
    std::path::Path::new(name).extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase()
}

/// Fetch `start`, collect the file links, and follow page links on the same
/// host up to `depth` levels (0 = only this page).
pub async fn grab(start: &str, depth: u32) -> Result<GrabResult, String> {
    grab_with(start, depth, |_, _| true).await
}

/// The answer for a page link that isn't http(s) (a typed answer: not in the Error log, `commands::tasks::engine_words`).
pub const NOT_HTTP: &str = "Use an http:// or https:// address.";

/// `grab`, telling `progress(pages read, files found)` after each page (5.08); it answers false to stop there, and
/// the files found so far come back (`stopped`).
pub async fn grab_with(start: &str, depth: u32, mut progress: impl FnMut(usize, usize) -> bool) -> Result<GrabResult, String> {
    let mut stopped = false;
    let start = Url::parse(start.trim()).map_err(|_| crate::links::NOT_A_LINK.to_string())?;
    if !matches!(start.scheme(), "http" | "https") {
        return Err(NOT_HTTP.into());
    }
    let host = start.host_str().unwrap_or("").to_string();
    let client = crate::engine::client();
    let mut queue = VecDeque::from([(start.clone(), 0u32)]);
    let mut seen_pages = HashSet::from([start.as_str().to_string()]);
    let mut seen_files = HashSet::new();
    let mut links = Vec::new();
    let mut pages = 0;
    let mut first_error = None;

    let mut capped = false;
    while let Some((page, level)) = queue.pop_front() {
        if pages >= MAX_PAGES || links.len() >= MAX_LINKS {
            capped = true;
            break;
        }
        let resp = match client.get(page.clone()).timeout(Duration::from_secs(20)).send().await {
            Ok(r) if r.status().is_success() => r,
            Ok(r) => {
                first_error.get_or_insert(status_words(r.status()));
                continue;
            }
            Err(e) => {
                // 5.11: plain words on the first line (the screen), the technical text under it (Error log).
                first_error.get_or_insert(format!("{}\n{e}", crate::engine::runners::unreachable_words(&e)));
                continue;
            }
        };
        let is_html = resp.headers().get(reqwest::header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).is_none_or(|v| v.contains("html"));
        if !is_html {
            continue;
        }
        let base = resp.url().clone();
        let Ok(html) = resp.text().await else { continue };
        pages += 1;
        for v in attr_values(&html) {
            if v.starts_with('#') || v.starts_with("javascript:") || v.starts_with("mailto:") || v.starts_with("data:") {
                continue;
            }
            let Ok(mut u) = base.join(&v) else { continue };
            if !matches!(u.scheme(), "http" | "https") {
                continue;
            }
            u.set_fragment(None);
            let name = file_name(&u);
            // The extension comes from the path only: "https://site.com/" is a page,
            // not a ".com" file.
            let has_file = u.path_segments().and_then(|mut p| p.next_back()).is_some_and(|l| !l.is_empty());
            let ext = if has_file { ext_of(&name) } else { String::new() };
            if matches!(ext.as_str(), "css" | "js" | "json" | "xml" | "ico" | "woff" | "woff2" | "ttf") {
                continue; // page assets, not downloads
            }
            if is_page_ext(&ext) {
                if level < depth && u.host_str() == Some(host.as_str()) && seen_pages.insert(u.as_str().to_string()) {
                    queue.push_back((u, level + 1));
                }
                continue;
            }
            if seen_files.insert(u.as_str().to_string()) {
                links.push(GrabbedLink {
                    category: crate::engine::category_of(&name).to_string(),
                    url: u.to_string(),
                    name,
                    ext,
                    size: None,
                    page: base.to_string(),
                });
            }
        }
        if !progress(pages, links.len()) {
            stopped = true;
            break;
        }
    }
    if pages == 0 {
        return Err(first_error.unwrap_or_else(|| "That address isn't a web page.".into()));
    }

    // After a Stop the list comes at once, without sizes (each needs a request).
    if !stopped {
        fill_sizes(&client, &mut links).await;
    }
    Ok(GrabResult { links, pages, stopped, capped })
}

/// Links handed over by the browser extension: names, categories and sizes.
pub async fn describe(urls: Vec<String>) -> Vec<GrabbedLink> {
    let mut seen = HashSet::new();
    let mut links: Vec<GrabbedLink> = urls
        .into_iter()
        .filter_map(|v| Url::parse(&v).ok())
        .filter(|u| matches!(u.scheme(), "http" | "https") && seen.insert(u.as_str().to_string()))
        // files only: skip links to other web pages
        .filter(|u| u.path_segments().and_then(|mut p| p.next_back()).is_some_and(|l| !l.is_empty() && !is_page_ext(&ext_of(l))))
        .map(|u| {
            let name = file_name(&u);
            GrabbedLink { category: crate::engine::category_of(&name).to_string(), ext: ext_of(&name), url: u.to_string(), name, size: None, page: String::new() }
        })
        .collect();
    fill_sizes(&crate::engine::client(), &mut links).await;
    links
}

/// A file's size: HEAD Content-Length, or (servers that don't answer HEAD
/// with a length) the total in Content-Range of a one-byte GET.
async fn size_of(client: &reqwest::Client, url: &str) -> Option<u64> {
    if let Ok(r) = client.head(url).timeout(Duration::from_secs(8)).send().await {
        // content_length() is 0 for a HEAD reply (no body), so read the header.
        let len = r.headers().get(reqwest::header::CONTENT_LENGTH).and_then(|v| v.to_str().ok()).and_then(|v| v.parse::<u64>().ok());
        if r.status().is_success() && len.is_some_and(|n| n > 0) {
            return len;
        }
    }
    let r = client.get(url).header(reqwest::header::RANGE, "bytes=0-0").timeout(Duration::from_secs(8)).send().await.ok()?;
    let range = r.headers().get(reqwest::header::CONTENT_RANGE)?.to_str().ok()?;
    range.rsplit('/').next()?.parse().ok().filter(|&n: &u64| n > 0)
}

/// Sizes, 8 at a time.
async fn fill_sizes(client: &reqwest::Client, links: &mut [GrabbedLink]) {
    let sem = std::sync::Arc::new(tokio::sync::Semaphore::new(8));
    let mut jobs = Vec::new();
    for (i, l) in links.iter().enumerate() {
        let (client, url, sem) = (client.clone(), l.url.clone(), sem.clone());
        jobs.push(tokio::spawn(async move {
            let _permit = sem.acquire().await.ok()?;
            size_of(&client, &url).await.map(|n| (i, n))
        }));
    }
    for j in jobs {
        if let Ok(Some((i, n))) = j.await {
            links[i].size = Some(n);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_attributes() {
        let html = r#"<a href="a.zip">x</a><img src='b.png'> <a HREF=c.pdf>c</a><a data-href="no"> <video data-src="v.mp4"></video><a href="x?a=1&amp;b=2">"#;
        let v = attr_values(html);
        assert!(v.contains(&"a.zip".to_string()));
        assert!(v.contains(&"b.png".to_string()));
        assert!(v.contains(&"c.pdf".to_string()));
        assert!(v.contains(&"v.mp4".to_string()));
        assert!(v.contains(&"x?a=1&b=2".to_string()));
        assert!(!v.contains(&"no".to_string()));
    }

    #[test]
    fn site_names_are_pages() {
        assert!(is_page_ext("com"));
        assert!(is_page_ext("html"));
        assert!(is_page_ext(""));
        assert!(!is_page_ext("zip"));
        assert!(!is_page_ext("svg"));
        assert!(!is_page_ext("iso"));
    }

    /// 5.11: a site that can't be reached said "error sending request for url (…)". Now the plain words downloads
    /// use, with the technical text on a second line (Error log only). Port 1 on this PC refuses at once.
    #[tokio::test]
    async fn fix_5_11_unreachable_site_says_so_in_plain_words() {
        let e = grab("http://127.0.0.1:1/page", 0).await.err().expect("must fail");
        let first = e.lines().next().unwrap_or("");
        assert_eq!(first, "Couldn't reach the site (no connection).", "{e}");
        assert!(e.contains("127.0.0.1"), "technical detail kept on the next line: {e}");
    }

    /// A local site: "/" links to `n` pages "/p{i}.html", each with one file "/f{i}.zip"; "/gone" is a 404 and
    /// "/closed" a 403.
    async fn many_pages(n: usize) -> String {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/", l.local_addr().unwrap());
        tokio::spawn(async move {
            while let Ok((mut c, _)) = l.accept().await {
                tokio::spawn(async move {
                    let mut buf = [0u8; 4096];
                    let r = c.read(&mut buf).await.unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..r]).to_string();
                    let path = req.split_whitespace().nth(1).unwrap_or("/").to_string();
                    let (status, body) = match path.as_str() {
                        "/" => ("200 OK", (0..n).map(|i| format!("<a href=\"/p{i}.html\">p</a>")).collect::<String>()),
                        "/gone" => ("404 Not Found", String::new()),
                        "/closed" => ("403 Forbidden", String::new()),
                        p if p.starts_with("/p") => ("200 OK", format!("<a href=\"/f{}.zip\">f</a>", &p[2..p.len() - 5])),
                        _ => ("200 OK", String::new()),
                    };
                    let kind = if path.ends_with(".zip") { "application/zip" } else { "text/html" };
                    let _ = c.write_all(format!("HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).await;
                });
            }
        });
        url
    }

    /// 5.11 (owner, 2026-12-27 evening): a page the site answers with 404 / 403 says so in plain words (the screen
    /// shows only this). Before: "The site answered 404 Not Found."
    #[tokio::test]
    async fn fix_5_11_404_and_403_in_plain_words() {
        let site = many_pages(1).await;
        assert_eq!(grab(&format!("{site}gone"), 0).await.err().as_deref(), Some("This page doesn't exist (404)."));
        assert_eq!(grab(&format!("{site}closed"), 0).await.err().as_deref(), Some("The site refused this page (403)."));
    }

    /// 5.08: a two-level grab tells "pages checked / files found" after each page, says when it ended at the
    /// 100-page limit, and Stop keeps what was found until then.
    #[tokio::test]
    async fn fix_5_08_progress_limit_and_stop() {
        let site = many_pages(150).await;
        let mut seen = Vec::new();
        let r = grab_with(&site, 1, |p, f| {
            seen.push((p, f));
            true
        })
        .await
        .unwrap();
        assert_eq!(r.pages, MAX_PAGES);
        assert!(r.capped && !r.stopped);
        assert_eq!(seen.first(), Some(&(1, 0)), "the first page has no files, only pages");
        assert_eq!(seen.last(), Some(&(MAX_PAGES, MAX_PAGES - 1)));
        // Stop after 5 pages: those pages' files come back, not "capped".
        let r = grab_with(&site, 1, |p, _| p < 5).await.unwrap();
        assert_eq!((r.pages, r.links.len(), r.stopped, r.capped), (5, 4, true, false));
        // A small site isn't "capped".
        let small = many_pages(3).await;
        let r = grab_with(&small, 1, |_, _| true).await.unwrap();
        assert_eq!((r.pages, r.links.len(), r.capped), (4, 3, false));
    }

    #[test]
    fn decodes_names() {
        assert_eq!(file_name(&Url::parse("https://x.com/a/My%20File.zip?x=1").unwrap()), "My File.zip");
        assert_eq!(file_name(&Url::parse("https://x.com/").unwrap()), "x.com");
    }
}
