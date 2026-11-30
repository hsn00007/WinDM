//! Page grabber: list the files linked from a web page (and, optionally,
//! from the pages it links to on the same site), like IDM's Site Grabber.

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
    let start = Url::parse(start.trim()).map_err(|_| "That isn't a web address.".to_string())?;
    if !matches!(start.scheme(), "http" | "https") {
        return Err("Use an http:// or https:// address.".into());
    }
    let host = start.host_str().unwrap_or("").to_string();
    let client = crate::engine::client();
    let mut queue = VecDeque::from([(start.clone(), 0u32)]);
    let mut seen_pages = HashSet::from([start.as_str().to_string()]);
    let mut seen_files = HashSet::new();
    let mut links = Vec::new();
    let mut pages = 0;
    let mut first_error = None;

    while let Some((page, level)) = queue.pop_front() {
        if pages >= MAX_PAGES || links.len() >= MAX_LINKS {
            break;
        }
        let resp = match client.get(page.clone()).timeout(Duration::from_secs(20)).send().await {
            Ok(r) if r.status().is_success() => r,
            Ok(r) => {
                first_error.get_or_insert(format!("The site answered {}.", r.status()));
                continue;
            }
            Err(e) => {
                first_error.get_or_insert(e.to_string());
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
    }
    if pages == 0 {
        return Err(first_error.unwrap_or_else(|| "That address isn't a web page.".into()));
    }

    fill_sizes(&client, &mut links).await;
    Ok(GrabResult { links, pages })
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

    #[test]
    fn decodes_names() {
        assert_eq!(file_name(&Url::parse("https://x.com/a/My%20File.zip?x=1").unwrap()), "My File.zip");
        assert_eq!(file_name(&Url::parse("https://x.com/").unwrap()), "x.com");
    }
}
