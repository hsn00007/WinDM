use std::time::{Duration, Instant};

use reqwest::Client;

use crate::error::{WindmError, Result};

#[derive(Debug, Clone)]
pub struct TargetInfo {
    pub total_size: Option<u64>,
    pub supports_range: bool,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
    /// The name the server gives the file (`Content-Disposition`), e.g. for `…/api/file/<id>?download` links
    /// (FEEDBACK #34).
    pub file_name: Option<String>,
    /// The server answered with a web page (`Content-Type: text/html`).
    pub is_html: bool,
}

/// Ask the server, without downloading anything, whether it will let us
/// fetch byte ranges and how big the file is. Some servers lie about
/// `Accept-Ranges`, so callers should still be ready for a 200 (not 206)
/// on the first ranged GET and fall back gracefully.
///
/// A "429 Too Many Requests" here is waited out for up to 20 s (the Add download window asks with this); a download
/// waits longer with [`probe_for`].
pub async fn probe(client: &Client, url: &str) -> Result<TargetInfo> {
    probe_for(client, url, Duration::from_secs(20), |_| {}).await
}

/// [`probe`], waiting out "429 Too Many Requests" (the site's Retry-After, else 2, 4, 8, 16, 30 s…) for up to
/// `budget`, like the download's pieces do (#24: an r2.dev link failed at once on its first request). `on_busy` runs
/// before each wait (with its length), so the list can say "the site is busy".
pub async fn probe_for(client: &Client, url: &str, budget: Duration, on_busy: impl Fn(Duration)) -> Result<TargetInfo> {
    let start = Instant::now();
    let mut tries = 0u32;
    loop {
        match probe_once(client, url).await {
            Err(WindmError::TooManyRequests(wait)) => {
                tries += 1;
                let backoff = wait.unwrap_or_else(|| Duration::from_secs(2u64.pow(tries.min(5)).min(30)));
                if start.elapsed() + backoff > budget {
                    return Err(WindmError::TooManyRequests(None));
                }
                on_busy(backoff);
                tokio::time::sleep(backoff).await;
            }
            r => return r,
        }
    }
}

/// HEAD first; a GET when HEAD isn't answered with OK (sites that refuse HEAD but send the file on GET), or when
/// HEAD's answer says nothing (an empty web page with no size: Google's download servers answer every HEAD like that
/// while GET gives the real answer, #24).
async fn probe_once(client: &Client, url: &str) -> Result<TargetInfo> {
    let resp = client.head(url).send().await?;
    if resp.status().is_success() {
        let info = read_headers(resp.headers(), false);
        if !(info.is_html && info.total_size.is_none()) {
            return Ok(info);
        }
    }
    probe_with_get(client, url).await
}

/// Asks for the file from its first byte and reads only the answer's headers; the body is never read (dropping the
/// answer closes it).
async fn probe_with_get(client: &Client, url: &str) -> Result<TargetInfo> {
    let resp = client.get(url).header(reqwest::header::RANGE, "bytes=0-").send().await?;
    let status = resp.status();
    if status == reqwest::StatusCode::TOO_MANY_REQUESTS {
        return Err(WindmError::TooManyRequests(retry_after(resp.headers())));
    }
    if !status.is_success() {
        return Err(WindmError::BadStatus(status, url.to_string()));
    }
    Ok(read_headers(resp.headers(), status == reqwest::StatusCode::PARTIAL_CONTENT))
}

/// The site's `Retry-After` in seconds (1–120), if it sent one.
pub fn retry_after(headers: &reqwest::header::HeaderMap) -> Option<Duration> {
    headers
        .get(reqwest::header::RETRY_AFTER)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.trim().parse::<u64>().ok())
        .map(|s| Duration::from_secs(s.clamp(1, 120)))
}

/// What a HEAD answer, or a GET answer for `bytes=0-` (`partial` = it came back as 206), says about the file.
fn read_headers(headers: &reqwest::header::HeaderMap, partial: bool) -> TargetInfo {
    // A 206 says the whole size after the slash: `Content-Range: bytes 0-999/1000`.
    let range_total = headers
        .get(reqwest::header::CONTENT_RANGE)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.rsplit_once('/'))
        .and_then(|(_, total)| total.trim().parse::<u64>().ok());

    let total_size = if partial {
        range_total
    } else {
        headers
            .get(reqwest::header::CONTENT_LENGTH)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.parse::<u64>().ok())
    }
    // Some servers answer HEAD with "Content-Length: 0" for a file that isn't empty (a GIF from the Site grabber
    // came out as an empty file, v1.8 test #75): 0 means "not known", and the download reads the real size.
    .filter(|&n| n > 0);

    let supports_range = (partial && range_total.is_some())
        || headers
            .get(reqwest::header::ACCEPT_RANGES)
            .and_then(|v| v.to_str().ok())
            .map(|v| v.eq_ignore_ascii_case("bytes"))
            .unwrap_or(false);

    let etag = headers
        .get(reqwest::header::ETAG)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.to_string());

    let last_modified = headers
        .get(reqwest::header::LAST_MODIFIED)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.to_string());

    let file_name = headers
        .get(reqwest::header::CONTENT_DISPOSITION)
        .and_then(|v| v.to_str().ok().map(String::from).or_else(|| Some(String::from_utf8_lossy(v.as_bytes()).into_owned())))
        .and_then(|v| disposition_name(&v));

    TargetInfo {
        total_size,
        supports_range,
        etag,
        last_modified,
        file_name,
        is_html: is_html_type(headers),
    }
}

/// `Content-Type: text/html` (or XHTML): a web page, not a file's bytes.
pub fn is_html_type(headers: &reqwest::header::HeaderMap) -> bool {
    headers
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(|v| v.trim_start().to_ascii_lowercase())
        .is_some_and(|v| v.starts_with("text/html") || v.starts_with("application/xhtml"))
}

/// The first bytes of a web page (`<!doctype html`, `<html`), not of a file.
pub fn looks_like_page(head: &[u8]) -> bool {
    let text = String::from_utf8_lossy(&head[..head.len().min(512)]).trim_start().to_ascii_lowercase();
    text.starts_with("<!doctype html") || text.starts_with("<html")
}

/// Whether the file being saved is itself a web page (`.html`, `.php`…): then an HTML answer is the file.
pub fn saves_a_page(path: &std::path::Path) -> bool {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    matches!(ext.as_str(), "html" | "htm" | "xhtml" | "mhtml" | "php" | "asp" | "aspx" | "jsp")
}

/// The file name in a `Content-Disposition` header: `filename*=UTF-8''<percent-encoded>` first, else
/// `filename="…"` (RFC 6266).
pub fn disposition_name(header: &str) -> Option<String> {
    let mut plain = None;
    for part in header.split(';').map(str::trim) {
        let Some((key, value)) = part.split_once('=') else { continue };
        match key.trim().to_ascii_lowercase().as_str() {
            "filename*" => {
                let encoded = value.trim().trim_matches('"');
                let encoded = encoded.split_once("''").map(|(_, v)| v).unwrap_or(encoded);
                let name = percent_decode(encoded);
                if !name.trim().is_empty() {
                    return Some(name);
                }
            }
            "filename" => plain = Some(value.trim().trim_matches('"').to_string()),
            _ => {}
        }
    }
    plain.filter(|n| !n.trim().is_empty())
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Some(v) = std::str::from_utf8(&b[i + 1..i + 3]).ok().and_then(|h| u8::from_str_radix(h, 16).ok()) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::disposition_name;

    #[test]
    fn reads_the_servers_file_name() {
        assert_eq!(disposition_name(r#"attachment; filename="Movie.2023.mkv""#).as_deref(), Some("Movie.2023.mkv"));
        assert_eq!(disposition_name("attachment; filename=\"a.zip\"; filename*=UTF-8''caf%C3%A9%20menu.pdf").as_deref(), Some("café menu.pdf"));
        assert_eq!(disposition_name("inline"), None);
    }
}
