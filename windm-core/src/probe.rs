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
pub async fn probe(client: &Client, url: &str) -> Result<TargetInfo> {
    let resp = client.head(url).send().await?;

    if !resp.status().is_success() {
        return Err(WindmError::BadStatus(resp.status(), url.to_string()));
    }

    let headers = resp.headers();

    let total_size = headers
        .get(reqwest::header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<u64>().ok())
        // Some servers answer HEAD with "Content-Length: 0" for a file that isn't empty (a GIF from the Site grabber
        // came out as an empty file, v1.8 test #75): 0 means "not known", and the download reads the real size.
        .filter(|&n| n > 0);

    let supports_range = headers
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

    let is_html = is_html_type(headers);

    Ok(TargetInfo {
        total_size,
        supports_range,
        etag,
        last_modified,
        file_name,
        is_html,
    })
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
