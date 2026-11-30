//! Special links WinDM turns into normal downloads (v1.6, owner's list from the Ghost Downloader comparison):
//! - wrapped links `thunder://`, `flashget://`, `qqdl://`: a normal link in base64
//!   (thunder: "AA" + link + "ZZ"; flashget: "[FLASHGET]" + link + "[FLASHGET]"; qqdl: the link);
//! - arXiv papers: `arxiv:1706.03762`, `1706.03762v7`, `hep-th/9901001`, arxiv.org/abs|pdf|html links, alphaxiv.org and
//!   huggingface.co/papers links → the PDF, named "<number> <title>.pdf" from the paper's page.
//! Rules read from Ghost Downloader 3's source (`features/wrapped_link_pack`, `features/arxiv_pack`,
//! https://github.com/XiaoYouChR/Ghost-Downloader-3); this is WinDM's own code.

use base64::Engine as _;

const WRAPPED: [&str; 3] = ["thunder", "flashget", "qqdl"];

fn scheme_of(s: &str) -> Option<String> {
    let (scheme, rest) = s.split_once(':')?;
    let ok = !scheme.is_empty() && scheme.chars().next()?.is_ascii_alphabetic() && scheme.chars().all(|c| c.is_ascii_alphanumeric() || "+.-".contains(c));
    (ok && !rest.is_empty()).then(|| scheme.to_ascii_lowercase())
}

/// `Some(link)` for a wrapped link (or an error saying it can't be read), `None` for any other link.
pub fn unwrap(url: &str) -> Option<Result<String, String>> {
    let url = url.trim();
    let scheme = scheme_of(url)?;
    if !WRAPPED.contains(&scheme.as_str()) {
        return None;
    }
    let bad = || Err("This link can't be read".to_string());
    let payload = url.split_once("://").map(|(_, p)| p).unwrap_or("");
    let payload = payload.split('&').next().unwrap_or("").trim_end_matches('/');
    let mut padded = payload.to_string();
    while padded.len() % 4 != 0 {
        padded.push('=');
    }
    let Ok(raw) = base64::engine::general_purpose::STANDARD.decode(padded.as_bytes()) else { return Some(bad()) };
    let text = String::from_utf8_lossy(&raw).to_string();
    let inner = match scheme.as_str() {
        "thunder" => match text.strip_prefix("AA").and_then(|t| t.strip_suffix("ZZ")) {
            Some(t) => t.to_string(),
            None => return Some(bad()),
        },
        "flashget" => text.trim_start_matches("[FLASHGET]").trim_end_matches("[/FLASHGET]").trim_end_matches("[FLASHGET]").to_string(),
        _ => text,
    };
    let inner = inner.trim().to_string();
    match scheme_of(&inner) {
        Some(s) if WRAPPED.contains(&s.as_str()) => Some(Err("A link wrapped twice isn't supported".into())),
        Some(_) => Some(Ok(inner)),
        None => Some(bad()),
    }
}

fn digits(s: &str, n: usize) -> bool {
    s.len() == n && s.bytes().all(|b| b.is_ascii_digit())
}
fn month_ok(yymm: &str) -> bool {
    matches!(yymm.get(2..4).and_then(|m| m.parse::<u8>().ok()), Some(1..=12))
}

/// Splits "1706.03762v7" / "hep-th/9901001v2" into (number, version) if it is an arXiv paper number.
fn arxiv_number(s: &str) -> Option<(String, String)> {
    let s = s.trim().trim_end_matches(".pdf").trim_end_matches('/');
    let (body, version) = match s.rfind('v') {
        Some(i) if i > 0 && s.len() > i + 1 && s[i + 1..].bytes().all(|b| b.is_ascii_digit()) && s.as_bytes()[i - 1].is_ascii_digit() => (&s[..i], &s[i..]),
        _ => (s, ""),
    };
    // new style: YYMM.NNNNN
    if let Some((a, b)) = body.split_once('.') {
        if !body.contains('/') && digits(a, 4) && month_ok(a) && (digits(b, 4) || digits(b, 5)) {
            return Some((body.to_string(), version.to_string()));
        }
    }
    // old style: archive(-sub)(.XX)/YYMMNNN (the subject class isn't part of the number: math.GT/… = math/…)
    if let Some((archive, serial)) = body.split_once('/') {
        let archive = archive.split('.').next().unwrap_or("");
        let archive_ok = !archive.is_empty() && archive.split('-').all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_lowercase()));
        if archive_ok && digits(serial, 7) && month_ok(serial) {
            return Some((format!("{archive}/{serial}"), version.to_string()));
        }
    }
    None
}

/// The arXiv paper a link or text points to, as (number, version).
pub fn arxiv(text: &str) -> Option<(String, String)> {
    let text = text.trim();
    if let Ok(u) = url::Url::parse(text) {
        if matches!(u.scheme(), "http" | "https") {
            let host = u.host_str()?.trim_start_matches("www.").to_ascii_lowercase();
            let path = u.path().trim_start_matches('/');
            return match host.as_str() {
                "arxiv.org" | "export.arxiv.org" => {
                    let (kind, rest) = path.split_once('/')?;
                    if !matches!(kind, "abs" | "pdf" | "html") {
                        return None;
                    }
                    // old-style numbers have one more "/"
                    arxiv_number(rest).or_else(|| arxiv_number(&rest.splitn(3, '/').take(2).collect::<Vec<_>>().join("/")))
                }
                "alphaxiv.org" => path.rsplit('/').find_map(arxiv_number),
                "huggingface.co" => path.strip_prefix("papers/").and_then(arxiv_number),
                _ => None,
            };
        }
        if u.scheme() != "arxiv" {
            return None;
        }
    }
    let bare = text.strip_prefix("arxiv:").or_else(|| text.strip_prefix("arXiv:")).unwrap_or(text);
    arxiv_number(bare)
}

/// "BERT: Pre-training…" → "1810.04805v2 BERT - Pre-training….pdf" (colons aren't allowed in Windows names).
fn arxiv_name(number: &str, version: &str, title: &str) -> String {
    let stem = format!("{}{version}", number.replace('/', ""));
    if title.is_empty() {
        return format!("{stem}.pdf");
    }
    let mut t = String::new();
    for (i, part) in title.split(':').enumerate() {
        if i > 0 {
            t.push_str(" - ");
        }
        t.push_str(part.trim());
    }
    windm_core::ipc::clean_file_name(&format!("{stem} {t}.pdf"))
}

fn html_unescape(s: &str) -> String {
    s.replace("&amp;", "&").replace("&quot;", "\"").replace("&#39;", "'").replace("&lt;", "<").replace("&gt;", ">")
}

/// A link as WinDM downloads it: wrapped links unwrapped, arXiv papers → their PDF with a name.
pub struct Resolved {
    pub url: String,
    pub file_name: Option<String>,
}

pub async fn resolve(url: &str) -> Result<Resolved, String> {
    let url = match unwrap(url) {
        Some(r) => r?,
        None => url.trim().to_string(),
    };
    let Some((number, version)) = arxiv(&url) else { return Ok(Resolved { url, file_name: None }) };
    let abs = format!("https://arxiv.org/abs/{number}{version}");
    // The title from the paper's page (citation_title); without it the name is just the number.
    let title = match crate::engine::client().get(&abs).send().await {
        Ok(r) if r.status().is_success() => r.text().await.ok().and_then(|page| {
            let i = page.find("name=\"citation_title\"")?;
            let rest = &page[i..];
            let c = rest.find("content=\"")? + 9;
            let end = rest[c..].find('"')?;
            Some(html_unescape(&rest[c..c + end]).split_whitespace().collect::<Vec<_>>().join(" "))
        }),
        _ => None,
    };
    Ok(Resolved { url: format!("https://arxiv.org/pdf/{number}{version}"), file_name: Some(arxiv_name(&number, &version, &title.unwrap_or_default())) })
}

/// For links that arrive without asking (browser, Aria2): wrapped links become their real link right away.
pub fn unwrap_or_same(url: &str) -> String {
    match unwrap(url) {
        Some(Ok(u)) => drive_direct(&u).unwrap_or(u),
        _ => drive_direct(url).unwrap_or_else(|| url.to_string()),
    }
}

/// A Google Drive file's share link (`drive.google.com/file/d/<id>/view`, `open?id=`, `uc?id=`) as its direct
/// download link (FEEDBACK #33). `confirm=t` skips the "can't scan this file for viruses" page of big files.
pub fn drive_direct(url: &str) -> Option<String> {
    let u = reqwest::Url::parse(url.trim()).ok()?;
    // pixeldrain's share page (pixeldrain.com/u/<id>) → the file itself (its API link; owner's test, 2026-11-28:
    // the page was saved as a file named after the id). https://pixeldrain.com/api
    if matches!(u.host_str()?, "pixeldrain.com" | "www.pixeldrain.com") {
        let mut path = u.path_segments()?;
        return match (path.next(), path.next()) {
            (Some("u"), Some(id)) if !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric()) => Some(format!("https://pixeldrain.com/api/file/{id}?download")),
            _ => None,
        };
    }
    if u.host_str()? != "drive.google.com" {
        return None;
    }
    let mut path = u.path_segments()?;
    let id = match (path.next(), path.next(), path.next()) {
        (Some("file"), Some("d"), Some(id)) => id.to_string(),
        (Some("open" | "uc"), _, _) => u.query_pairs().find(|(k, _)| k == "id")?.1.into_owned(),
        _ => return None,
    };
    let ok = !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    ok.then(|| format!("https://drive.usercontent.google.com/download?id={id}&export=download&confirm=t"))
}

/// Drive answers a file that needs a Google sign-in with a redirect to its sign-in page. WinDM never signs in
/// (owner's rule), so such a file is opened in the browser, whose download the extension hands over (FEEDBACK #33).
pub async fn needs_browser_sign_in(url: &str) -> bool {
    if !url.starts_with("https://drive.usercontent.google.com/") {
        return false;
    }
    let Ok(client) = reqwest::Client::builder().redirect(reqwest::redirect::Policy::none()).build() else { return false };
    match client.head(url).send().await {
        Ok(r) => r.headers().get(reqwest::header::LOCATION).and_then(|l| l.to_str().ok()).is_some_and(|l| l.contains("accounts.google.com")),
        Err(_) => false,
    }
}

/// What a Google Drive web page (sent where the file should be) says.
#[derive(Debug, PartialEq)]
pub enum DrivePage {
    /// The "can't scan this file for viruses" page: its Download button's link (with Drive's `uuid`), like gdown.
    Link(String),
    /// Drive's own message, e.g. "Too many users have viewed or downloaded this file recently".
    Says(String),
    /// Another page, by its title.
    Titled(String),
    Unknown,
}

/// Fetches the page Drive sends for `url` and reads it (FEEDBACK #175).
pub async fn drive_page(client: &reqwest::Client, url: &str) -> DrivePage {
    if !url.starts_with("https://drive.usercontent.google.com/") && !url.starts_with("https://drive.google.com/") {
        return DrivePage::Unknown;
    }
    let Ok(resp) = client.get(url).send().await else { return DrivePage::Unknown };
    if !windm_core::probe::is_html_type(resp.headers()) {
        return DrivePage::Unknown;
    }
    match resp.text().await {
        Ok(html) => read_drive_page(&html),
        Err(_) => DrivePage::Unknown,
    }
}

/// `name="value"` (or 'value') inside one tag.
fn attr(tag: &str, name: &str) -> Option<String> {
    let lower = tag.to_ascii_lowercase();
    let mut from = 0;
    while let Some(i) = lower[from..].find(&format!("{name}=")) {
        let at = from + i;
        from = at + name.len() + 1;
        if at > 0 && !lower.as_bytes()[at - 1].is_ascii_whitespace() {
            continue; // e.g. "data-name="
        }
        let rest = &tag[from..];
        let q = rest.chars().next()?;
        if q != '"' && q != '\'' {
            return None;
        }
        return rest[1..].find(q).map(|end| html_unescape(&rest[1..1 + end]));
    }
    None
}

pub fn read_drive_page(html: &str) -> DrivePage {
    if let Some(at) = html.find("id=\"download-form\"") {
        let start = html[..at].rfind("<form").unwrap_or(at);
        let end = html[start..].find("</form>").map_or(html.len(), |e| start + e);
        let form = &html[start..end];
        let open = &form[..form.find('>').unwrap_or(form.len())];
        if let Some(mut url) = attr(open, "action").and_then(|a| reqwest::Url::parse(&a).ok()) {
            let mut pairs: Vec<(String, String)> = url.query_pairs().into_owned().collect();
            for input in form.split("<input").skip(1) {
                let tag = &input[..input.find('>').unwrap_or(input.len())];
                if attr(tag, "type").as_deref() != Some("hidden") {
                    continue;
                }
                let (Some(name), Some(value)) = (attr(tag, "name"), attr(tag, "value")) else { continue };
                pairs.retain(|(k, _)| *k != name);
                pairs.push((name, value));
            }
            url.query_pairs_mut().clear().extend_pairs(pairs);
            if url.host_str().is_some_and(|h| h.ends_with("google.com")) {
                return DrivePage::Link(url.to_string());
            }
        }
    }
    if let Some(at) = html.find("uc-error-subcaption") {
        let rest = &html[at..];
        let text = rest.find('>').and_then(|o| rest[o + 1..].find("</").map(|c| &rest[o + 1..o + 1 + c]));
        if let Some(t) = text.map(|t| html_unescape(t.trim())).filter(|t| !t.is_empty()) {
            return DrivePage::Says(t);
        }
    }
    // Any other page: its title says what it is ("Google Drive - Quota exceeded", a sign-in page…), so the error can
    // name it instead of a general guess (owner, v1.9.8 test: Drive files didn't resume).
    let lower = html.to_ascii_lowercase();
    if let Some(start) = lower.find("<title>").map(|i| i + 7) {
        if let Some(len) = lower[start..].find("</title>") {
            let title = html_unescape(html[start..start + len].trim());
            if !title.is_empty() {
                return DrivePage::Titled(title.chars().take(120).collect());
            }
        }
    }
    DrivePage::Unknown
}

/// The error text the Add download window knows: open `<link>` in the browser.
pub const NEEDS_BROWSER: &str = "needs-browser:";

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn drive_virus_page_gives_its_download_link() {
        let html = r#"<html><body><form id="download-form" action="https://drive.usercontent.google.com/download" method="get"><input type="submit" class="goog-inline-block jfk-button" value="Download anyway"/><input type="hidden" name="id" value="AbC-1_x"><input type="hidden" name="export" value="download"><input type="hidden" name="confirm" value="t"><input type="hidden" name="uuid" value="1234-abcd"></form></body></html>"#;
        assert_eq!(read_drive_page(html), DrivePage::Link("https://drive.usercontent.google.com/download?id=AbC-1_x&export=download&confirm=t&uuid=1234-abcd".into()));
    }

    #[test]
    fn drive_limit_page_gives_its_words() {
        let html = r#"<html><p class="uc-error-caption">Sorry, you can&#39;t view or download this file at this time.</p><p class="uc-error-subcaption">Too many users have viewed or downloaded this file recently. Please try accessing the file again later.</p></html>"#;
        assert_eq!(read_drive_page(html), DrivePage::Says("Too many users have viewed or downloaded this file recently. Please try accessing the file again later.".into()));
        assert_eq!(read_drive_page("<html>sign in</html>"), DrivePage::Unknown);
        assert_eq!(read_drive_page("<html><head><title>Google Drive - Quota exceeded</title></head></html>"), DrivePage::Titled("Google Drive - Quota exceeded".into()));
    }


    fn b64(s: &str) -> String {
        base64::engine::general_purpose::STANDARD.encode(s)
    }

    #[test]
    fn drive_share_links_become_direct() {
        let d = "https://drive.usercontent.google.com/download?id=AbC-1_x&export=download&confirm=t";
        assert_eq!(drive_direct("https://drive.google.com/file/d/AbC-1_x/view?usp=drive_link").as_deref(), Some(d));
        assert_eq!(drive_direct("https://drive.google.com/open?id=AbC-1_x").as_deref(), Some(d));
        assert_eq!(drive_direct("https://drive.google.com/uc?export=download&id=AbC-1_x").as_deref(), Some(d));
        assert_eq!(drive_direct("https://drive.google.com/drive/folders/AbC"), None);
        assert_eq!(drive_direct("https://example.com/file/d/AbC/view"), None);
        assert_eq!(drive_direct("https://pixeldrain.com/u/AbCd1234").as_deref(), Some("https://pixeldrain.com/api/file/AbCd1234?download"));
        assert_eq!(drive_direct("https://pixeldrain.com/l/abc"), None);
        assert_eq!(unwrap_or_same("https://drive.google.com/file/d/AbC-1_x/view"), d);
    }

    #[test]
    fn wrapped_links() {
        let real = "https://example.com/file.zip";
        assert_eq!(unwrap(&format!("thunder://{}", b64(&format!("AA{real}ZZ")))).unwrap().unwrap(), real);
        assert_eq!(unwrap(&format!("flashget://{}&abc", b64(&format!("[FLASHGET]{real}[FLASHGET]")))).unwrap().unwrap(), real);
        assert_eq!(unwrap(&format!("qqdl://{}", b64(real))).unwrap().unwrap(), real);
        // without '=' padding, like many sites write them
        assert_eq!(unwrap(&format!("qqdl://{}", b64(real).trim_end_matches('='))).unwrap().unwrap(), real);
        assert!(unwrap("thunder://bm90LXdyYXBwZWQ=").unwrap().is_err());
        assert!(unwrap(&format!("qqdl://{}", b64(&format!("thunder://{}", b64("AAhttps://x.yZZ"))))).unwrap().is_err());
        assert!(unwrap(real).is_none());
        assert_eq!(unwrap(&format!("thunder://{}", b64("AAmagnet:?xt=urn:btih:abcZZ"))).unwrap().unwrap(), "magnet:?xt=urn:btih:abc");
    }

    #[test]
    fn arxiv_ids() {
        let a = |s: &str| arxiv(s).map(|(n, v)| format!("{n}{v}"));
        assert_eq!(a("1706.03762").as_deref(), Some("1706.03762"));
        assert_eq!(a("arxiv:1706.03762v7").as_deref(), Some("1706.03762v7"));
        assert_eq!(a("https://arxiv.org/abs/1706.03762").as_deref(), Some("1706.03762"));
        assert_eq!(a("https://arxiv.org/pdf/1706.03762v5.pdf").as_deref(), Some("1706.03762v5"));
        assert_eq!(a("https://arxiv.org/abs/hep-th/9901001v2").as_deref(), Some("hep-th/9901001v2"));
        assert_eq!(a("math.GT/0309136").as_deref(), Some("math/0309136"));
        assert_eq!(a("https://huggingface.co/papers/2401.00001").as_deref(), Some("2401.00001"));
        assert_eq!(a("https://www.alphaxiv.org/abs/2401.00001").as_deref(), Some("2401.00001"));
        assert_eq!(a("https://example.com/1706.03762"), None);
        assert_eq!(a("1713.03762"), None); // month 13
        assert_eq!(a("example.com"), None);
        assert_eq!(arxiv_name("1810.04805", "v2", "BERT: Pre-training of Deep"), "1810.04805v2 BERT - Pre-training of Deep.pdf");
        assert_eq!(arxiv_name("hep-th/9901001", "", ""), "hep-th9901001.pdf");
    }
}
