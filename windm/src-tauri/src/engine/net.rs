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
    proxy_arg_for(&mode, &url)
}

/// Where requests go while "My own proxy" holds an empty or wrong address: a closed port on this PC, so they fail
/// instead of going out without the proxy (fix 14).
const NO_WAY_OUT: &str = "http://127.0.0.1:9";

pub(super) fn proxy_arg_for(mode: &str, url: &str) -> Option<String> {
    match mode {
        "none" => Some(String::new()),
        "custom" if proxy_url_problem(url).is_none() => Some(url.trim().to_string()),
        "custom" => Some(NO_WAY_OUT.to_string()),
        _ => None,
    }
}

/// Why a proxy address can't be used, in plain words (None = it can). Fix 14: an empty or wrong address used to be
/// skipped without a word, so downloads went out without the proxy. "host:port" alone counts as http://, like before.
pub fn proxy_url_problem(url: &str) -> Option<&'static str> {
    let url = url.trim();
    if url.is_empty() {
        return Some("Type your proxy's address, like http://127.0.0.1:8080.");
    }
    let bare = !url.contains("://");
    let full = if bare { format!("http://{url}") } else { url.to_string() };
    let ok = url::Url::parse(&full).is_ok_and(|u| {
        matches!(u.scheme(), "http" | "https" | "socks5" | "socks5h") && u.host_str().is_some_and(|h| !h.is_empty()) && (!bare || url.rsplit_once(':').is_some_and(|(_, p)| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit())))
    })
        && reqwest::Proxy::all(url).is_ok();
    (!ok).then_some("That isn't a proxy address WinDM can use. Type http://, https:// or socks5:// with the address and port, like http://127.0.0.1:8080.")
}

/// The proxy address to save: a changed one only when it can be used (fix 14: a wrong or empty one isn't saved; the
/// settings page says why). An unchanged one stays as it is, even when empty.
pub(super) fn keep_good_proxy_url(old: &str, new: String) -> String {
    if new.trim() != old.trim() && proxy_url_problem(&new).is_some() { old.to_string() } else { new }
}

/// The error for a download while "My own proxy" can't be used (fix 14), or None.
pub fn proxy_stop_message() -> Option<String> {
    let (mode, url) = PROXY.locked().clone();
    proxy_stop_for(&mode, &url)
}

fn proxy_stop_for(mode: &str, url: &str) -> Option<String> {
    let why = (mode == "custom").then(|| proxy_url_problem(url)).flatten()?;
    Some(format!("Nothing was downloaded: your own proxy in Settings › Advanced › Proxy can't be used. {why}"))
}

/// A client with the proxy from Settings, for code outside the engine that needs its own settings (redirects).
pub fn proxied(b: reqwest::ClientBuilder) -> reqwest::Client {
    let (mode, url) = PROXY.locked().clone();
    with_proxy(b, &mode, &url)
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
            let good = proxy_url_problem(url).is_none().then(|| reqwest::Proxy::all(url.trim()).ok()).flatten();
            b = b.proxy(good.unwrap_or_else(|| reqwest::Proxy::all(NO_WAY_OUT).expect("a fixed address")));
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

#[cfg(test)]
mod fix_14_tests {
    use super::*;

    /// A small web server on this PC that answers every request with "hello".
    fn local_server() -> String {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = format!("http://{}/", l.local_addr().unwrap());
        std::thread::spawn(move || {
            for s in l.incoming().flatten() {
                use std::io::{Read, Write};
                let mut s = s;
                let mut buf = [0u8; 1024];
                let _ = s.read(&mut buf);
                let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\nConnection: close\r\n\r\nhello");
            }
        });
        addr
    }

    #[tokio::test]
    async fn fix_14_a_broken_own_proxy_never_lets_a_download_go_out_without_it() {
        let site = local_server();
        for broken in ["", "   ", "not a proxy", "http://", "ftp://127.0.0.1:21", "localhost:abc"] {
            let c = with_proxy(reqwest::Client::builder().timeout(std::time::Duration::from_secs(5)), "custom", broken);
            let r = c.get(&site).send().await;
            assert!(r.is_err(), "proxy {broken:?}: the request went out without the proxy");
        }
        // A good proxy address still works the normal way (here: the local server itself is the proxy).
        let c = with_proxy(reqwest::Client::builder(), "custom", &site);
        assert_eq!(c.get("http://example.invalid/").send().await.unwrap().text().await.unwrap(), "hello");
    }

    /// Part B (row 14 note): with a broken own proxy, Add download's link check said "Couldn't reach the site (no
    /// connection)"; it names the proxy now, like the download itself.
    #[tokio::test]
    async fn fix_14_a_failed_request_names_the_broken_own_proxy() {
        let site = local_server();
        let c = with_proxy(reqwest::Client::builder().timeout(std::time::Duration::from_secs(5)), "custom", "");
        let e = c.get(&site).send().await.unwrap_err();
        let said = crate::engine::runners::unreachable_text(&e, proxy_stop_for("custom", ""));
        assert!(said.contains("your own proxy in Settings"), "{said}");
        // Without a broken own proxy it stays the plain words.
        assert!(crate::engine::runners::unreachable_text(&e, proxy_stop_for("custom", &site)).starts_with("Couldn't reach the site"));
        assert!(crate::engine::runners::unreachable_text(&e, proxy_stop_for("none", "")).starts_with("Couldn't reach the site"));
    }

    #[test]
    fn fix_14_yt_dlp_and_edge_never_fall_back_to_their_own_proxy() {
        for broken in ["", "not a proxy", "http://"] {
            let arg = proxy_arg_for("custom", broken);
            assert!(arg.as_deref().is_some_and(|a| proxy_url_problem(a).is_none() && a != broken), "{broken:?} gave {arg:?}");
        }
        assert_eq!(proxy_arg_for("custom", " http://10.0.0.1:8080 "), Some("http://10.0.0.1:8080".to_string()));
        assert_eq!(proxy_arg_for("none", ""), Some(String::new()));
        assert_eq!(proxy_arg_for("system", ""), None);
    }

    #[test]
    fn fix_14_which_addresses_count_as_good() {
        for good in ["http://127.0.0.1:8080", "https://proxy.example.com:443", "socks5://127.0.0.1:1080", "socks5h://h:1", "127.0.0.1:8080", "http://me:pw@host:3128", "h:80"] {
            assert_eq!(proxy_url_problem(good), None, "{good}");
        }
        for bad in ["", " ", "not a proxy", "http://", "ftp://h:21", "localhost:abc", "http://h:99999", "nonsense"] {
            assert!(proxy_url_problem(bad).is_some(), "{bad:?}");
        }
    }

    #[test]
    fn fix_14_a_wrong_or_empty_address_is_not_saved() {
        assert_eq!(keep_good_proxy_url("http://old:1", "http://new:2".into()), "http://new:2");
        assert_eq!(keep_good_proxy_url("http://old:1", "".into()), "http://old:1");
        assert_eq!(keep_good_proxy_url("http://old:1", "nonsense".into()), "http://old:1");
        // Unchanged (other settings saved while it's empty): kept as it is; downloads then stop with a clear error.
        assert_eq!(keep_good_proxy_url("", "".into()), "");
    }
}
