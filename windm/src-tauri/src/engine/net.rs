//! The proxy setting and the HTTP clients every download uses.

use crate::lock::Lock;
use super::*;

/// Proxy for every HTTP request WinDM makes (mode, url), from Settings. A custom proxy's login (Windows password
/// store, Round H) is put into the url here, in memory only.
pub(super) static PROXY: Mutex<(String, String)> = Mutex::new((String::new(), String::new()));
/// The browser name WinDM's own downloads send (Settings › Advanced, Round H).
static USER_AGENT: Mutex<String> = Mutex::new(String::new());

/// The browser names offered in Settings (current Edge / Chrome / Firefox for Windows, 2026-11).
pub fn user_agent_for(preset: &str, custom: &str) -> String {
    const CHROME: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/158.0.0.0 Safari/537.36";
    match preset {
        "edge" => format!("{CHROME} Edg/158.0.0.0"),
        "chrome" => CHROME.to_string(),
        "firefox" => "Mozilla/5.0 (Windows NT 10.0; Win64; x64; rv:160.0) Gecko/20100101 Firefox/160.0".to_string(),
        "custom" if !custom.trim().is_empty() && !custom.chars().any(char::is_control) => custom.trim().to_string(),
        _ => concat!("WinDM/", env!("CARGO_PKG_VERSION")).to_string(),
    }
}

pub(super) fn set_proxy(s: &Settings) {
    let mut url = s.proxy_url.trim().to_string();
    if s.proxy_mode == "custom" {
        if let (Some((user, pass)), Ok(mut u)) = (crate::credentials::proxy_login(), url::Url::parse(&url)) {
            if u.set_username(&user).is_ok() && u.set_password(Some(&pass)).is_ok() {
                url = u.to_string();
            }
        }
    }
    *PROXY.locked() = (s.proxy_mode.clone(), url);
    *USER_AGENT.locked() = user_agent_for(&s.user_agent, &s.user_agent_custom);
}

fn user_agent() -> String {
    let ua = USER_AGENT.locked().clone();
    if ua.is_empty() { concat!("WinDM/", env!("CARGO_PKG_VERSION")).to_string() } else { ua }
}

/// The proxy URL to give yt-dlp ("" = use none, None = its own default).
pub fn proxy_arg() -> Option<String> {
    let (mode, url) = PROXY.locked().clone();
    match mode.as_str() {
        "none" => Some(String::new()),
        "custom" if !url.trim().is_empty() => Some(url.trim().to_string()),
        _ => None,
    }
}

pub fn client() -> reqwest::Client {
    client_with(None)
}

/// A client for tool downloads (yt-dlp, FFmpeg, Deno): gives up when the server stops answering, so a stalled
/// download can't hold the tools lock forever (launch review M3).
pub fn tools_client() -> reqwest::Client {
    let (mode, url) = PROXY.locked().clone();
    let b = reqwest::Client::builder()
        .user_agent(concat!("WinDM/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(std::time::Duration::from_secs(20))
        .read_timeout(std::time::Duration::from_secs(60));
    with_proxy(b, &mode, &url)
}

/// A client that sends the browser's session for one download (cookie, page it came from,
/// browser identity), like other download managers do (owner, §21). Never logged.
pub fn client_with(session: Option<&windm_core::ipc::BrowserSession>) -> reqwest::Client {
    client_with_login(session, None)
}

/// `client_with`, plus a login from the Sign in window (Round G) sent as HTTP Basic sign-in. The HTTP library drops
/// it when a redirect leads to another site, and it is never saved (not in the resume file either).
pub fn client_with_login(session: Option<&windm_core::ipc::BrowserSession>, login: Option<(String, String)>) -> reqwest::Client {
    let (mode, url) = PROXY.locked().clone();
    let ua = session.and_then(|s| s.user_agent.clone()).unwrap_or_else(user_agent);
    let mut b = reqwest::Client::builder().user_agent(ua);
    if let Some(s) = session {
        let mut h = reqwest::header::HeaderMap::new();
        if let Some(v) = s.cookie.as_deref().and_then(|c| reqwest::header::HeaderValue::from_str(c).ok()) {
            h.insert(reqwest::header::COOKIE, v);
        }
        if let Some(v) = s.referrer.as_deref().and_then(|r| reqwest::header::HeaderValue::from_str(r).ok()) {
            h.insert(reqwest::header::REFERER, v);
        }
        for (k, v) in &crate::media::clean_headers(&s.headers) {
            if let (Ok(k), Ok(v)) = (reqwest::header::HeaderName::from_bytes(k.as_bytes()), reqwest::header::HeaderValue::from_str(v)) {
                h.insert(k, v);
            }
        }
        b = b.default_headers(h);
    }
    if let Some((user, pass)) = login {
        use base64::Engine as _;
        let token = base64::engine::general_purpose::STANDARD.encode(format!("{user}:{pass}"));
        if let Ok(mut v) = reqwest::header::HeaderValue::from_str(&format!("Basic {token}")) {
            v.set_sensitive(true);
            let mut h = reqwest::header::HeaderMap::new();
            h.insert(reqwest::header::AUTHORIZATION, v);
            b = b.default_headers(h);
        }
    }
    with_proxy(b, &mode, &url)
}

/// A client that sends a video stream's own request headers (from yt-dlp's lookup), FEEDBACK #18.
pub fn client_with_headers(headers: &serde_json::Value) -> reqwest::Client {
    let (mode, url) = PROXY.locked().clone();
    let mut h = reqwest::header::HeaderMap::new();
    for (k, v) in headers.as_object().into_iter().flatten() {
        if let (Ok(k), Some(Ok(v))) = (reqwest::header::HeaderName::from_bytes(k.as_bytes()), v.as_str().map(reqwest::header::HeaderValue::from_str)) {
            h.insert(k, v);
        }
    }
    with_proxy(reqwest::Client::builder().default_headers(h), &mode, &url)
}

/// The client for one yt-dlp format in WinDM's own engine: its request headers, and the site's cookies (yt-dlp's
/// `cookies`) in a cookie jar, so they only go to that site's addresses, never to another server the stream's pieces
/// or a redirect lead to (cookie rule: only that site gets its cookies). Round M3.
pub fn client_for_format(f: &serde_json::Value) -> reqwest::Client {
    let (mode, url) = PROXY.locked().clone();
    let mut h = reqwest::header::HeaderMap::new();
    for (k, v) in f["http_headers"].as_object().into_iter().flatten() {
        if k.eq_ignore_ascii_case("cookie") {
            continue; // only through the jar below
        }
        if let (Ok(k), Some(Ok(v))) = (reqwest::header::HeaderName::from_bytes(k.as_bytes()), v.as_str().map(reqwest::header::HeaderValue::from_str)) {
            h.insert(k, v);
        }
    }
    let mut b = reqwest::Client::builder().default_headers(h);
    let site = f["url"].as_str().or(f["manifest_url"].as_str()).and_then(|u| reqwest::Url::parse(u).ok());
    if let (Some(site), Some(text)) = (site, f["cookies"].as_str()) {
        let jar = reqwest::cookie::Jar::default();
        for c in crate::media::split_cookies(text) {
            jar.add_cookie_str(&c, &site);
        }
        b = b.cookie_provider(std::sync::Arc::new(jar));
    }
    with_proxy(b, &mode, &url)
}

pub(super) fn with_proxy(mut b: reqwest::ClientBuilder, mode: &str, url: &str) -> reqwest::Client {
    match mode {
        "none" => b = b.no_proxy(),
        "custom" => {
            if let Ok(p) = reqwest::Proxy::all(url.trim()) {
                b = b.proxy(p);
            }
        }
        _ => {} // system: Windows proxy settings (reqwest "system-proxy")
    }
    b.build().unwrap_or_else(|_| reqwest::Client::new())
}

impl Engine {
    /// The proxy (and its login) and the browser name again, after the proxy login changed (Round H).
    pub fn reapply_settings(&self) {
        set_proxy(&self.settings());
    }
}
