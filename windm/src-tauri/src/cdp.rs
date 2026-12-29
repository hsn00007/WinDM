//! Edge through its DevTools protocol (CDP), for what Edge's command-line switches can't do: a PDF at desktop width
//! as one long page (v1.8 test #70: `--print-to-pdf` prints on Letter paper, 816 px wide, so sites showed their
//! phone / tablet layout).
//! Protocol: https://chromedevtools.github.io/devtools-protocol/tot/Page/#method-printToPDF
//! (`Emulation.setDeviceMetricsOverride`, `Page.getLayoutMetrics`, `Page.captureSnapshot`).
//! WebSocket: tokio-tungstenite https://github.com/snapview/tokio-tungstenite (MIT).

use std::path::Path;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use tokio_tungstenite::tungstenite::{protocol::WebSocketConfig, Message};

/// The width WinDM's page pictures use (`--window-size=1366,…` in site.rs).
pub const DESKTOP_WIDTH: u32 = 1366;

type Ws = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

struct Page {
    ws: Ws,
    next: u64,
}

impl Page {
    /// Send one command and wait for its answer (events in between are skipped, `want` events are returned).
    async fn call(&mut self, method: &str, params: Value) -> Result<Value, String> {
        self.next += 1;
        let id = self.next;
        let msg = json!({ "id": id, "method": method, "params": params }).to_string();
        self.ws.send(Message::text(msg)).await.map_err(|e| format!("Edge stopped answering: {e}"))?;
        loop {
            let reply = self.read().await?;
            if reply["id"].as_u64() == Some(id) {
                if let Some(err) = reply.get("error") {
                    return Err(format!("Edge couldn't do {method}: {}", err["message"].as_str().unwrap_or("unknown error")));
                }
                return Ok(reply["result"].clone());
            }
        }
    }

    async fn read(&mut self) -> Result<Value, String> {
        loop {
            match self.ws.next().await {
                Some(Ok(Message::Text(t))) => {
                    let v: Value = serde_json::from_str(t.as_str()).map_err(|e| e.to_string())?;
                    // A page's alert / confirm / prompt holds the page until it's answered, and nobody sees it here: it's
                    // closed with Cancel (S-36: Save as PNG waited 90 s for an alert).
                    // https://chromedevtools.github.io/devtools-protocol/tot/Page/#method-handleJavaScriptDialog
                    if v["method"].as_str() == Some("Page.javascriptDialogOpening") {
                        self.next += 1;
                        let msg = json!({ "id": self.next, "method": "Page.handleJavaScriptDialog", "params": { "accept": false } }).to_string();
                        self.ws.send(Message::text(msg)).await.map_err(|e| format!("Edge stopped answering: {e}"))?;
                    }
                    return Ok(v);
                }
                Some(Ok(_)) => continue,
                Some(Err(e)) => return Err(format!("Edge stopped answering: {e}")),
                None => return Err("Edge closed the connection".into()),
            }
        }
    }

    /// Wait until `event` arrives or `limit` passes (a page that never finishes loading is still saved).
    async fn wait_for(&mut self, event: &str, limit: Duration) {
        let _ = tokio::time::timeout(limit, async {
            while let Ok(v) = self.read().await {
                if v["method"].as_str() == Some(event) {
                    break;
                }
            }
        })
        .await;
    }
}

/// Open `url` in a headless Edge (`exe`, its own profile in `profile`) at desktop width, loaded and scrolled once
/// so pictures that load on scroll are there, then run `f` on it.
async fn with_page<T>(exe: &Path, profile: &Path, url: &str, extra: &[String], f: impl AsyncFnOnce(&mut Page) -> Result<T, String>) -> Result<T, String> {
    let mut cmd = crate::tools::command(exe);
    cmd.args(["--headless", "--disable-gpu", "--hide-scrollbars", "--no-first-run", "--no-default-browser-check", "--disable-extensions", "--remote-debugging-port=0"])
        .arg(format!("--user-data-dir={}", profile.display()))
        .args(extra)
        .arg("about:blank")
        .kill_on_drop(true);
    let mut child = cmd.spawn().map_err(|e| format!("Edge couldn't start: {e}"))?;
    let result = async {
        // Edge writes its port into DevToolsActivePort in the profile folder once it listens.
        let port_file = profile.join("DevToolsActivePort");
        let mut port = None;
        for _ in 0..120 {
            if let Some(p) = std::fs::read_to_string(&port_file).ok().and_then(|s| s.lines().next().and_then(|l| l.trim().parse::<u16>().ok())) {
                port = Some(p);
                break;
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        let port = port.ok_or("Edge didn't open its DevTools port within 30 seconds")?;
        let list: Vec<Value> = reqwest::Client::builder()
            .no_proxy()
            .build()
            .map_err(|e| e.to_string())?
            .get(format!("http://127.0.0.1:{port}/json/list"))
            .send()
            .await
            .map_err(|e| format!("Couldn't reach Edge: {e}"))?
            .text()
            .await
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .ok_or("Couldn't read Edge's page list")?;
        let ws_url = list.iter().find(|t| t["type"] == "page").and_then(|t| t["webSocketDebuggerUrl"].as_str()).ok_or("Edge has no page open")?.to_string();
        let config = WebSocketConfig::default().max_message_size(None).max_frame_size(None);
        let (ws, _) = tokio_tungstenite::connect_async_with_config(ws_url, Some(config), false).await.map_err(|e| format!("Couldn't connect to Edge: {e}"))?;
        let mut page = Page { ws, next: 0 };
        page.call("Page.enable", json!({})).await?;
        page.call("Emulation.setDeviceMetricsOverride", json!({ "width": DESKTOP_WIDTH, "height": 900, "deviceScaleFactor": 1, "mobile": false })).await?;
        // The page as it looks on screen, not its print style (which often hides parts or goes narrow).
        page.call("Emulation.setEmulatedMedia", json!({ "media": "screen" })).await?;
        page.call("Page.navigate", json!({ "url": url })).await?;
        page.wait_for("Page.loadEventFired", Duration::from_secs(45)).await;
        let scroll = "(async () => { const h = () => document.documentElement.scrollHeight; \
            for (let y = 0; y < h() && y < 40000; y += 700) { window.scrollTo(0, y); await new Promise(r => setTimeout(r, 120)); } \
            window.scrollTo(0, 0); await new Promise(r => setTimeout(r, 800)); })()";
        let _ = tokio::time::timeout(Duration::from_secs(30), page.call("Runtime.evaluate", json!({ "expression": scroll, "awaitPromise": true }))).await;
        f(&mut page).await
    }
    .await;
    let _ = child.kill().await;
    result
}

/// The page as one long PDF page at desktop width, with its colors and pictures (owner, v1.8 test #70).
pub async fn page_pdf(exe: &Path, profile: &Path, url: &str, extra: &[String]) -> Result<Vec<u8>, String> {
    use base64::Engine as _;
    with_page(exe, profile, url, extra, async |page| {
        let m = page.call("Page.getLayoutMetrics", json!({})).await?;
        let size = if m["cssContentSize"].is_object() { &m["cssContentSize"] } else { &m["contentSize"] };
        // The tallest of the layout size and the document's scroll height, plus a little room: a page a few pixels
        // taller than measured put its last lines on a second page (owner, v1.9.2 test #133).
        let scroll = page
            .call("Runtime.evaluate", json!({ "expression": "Math.max(document.documentElement.scrollHeight, document.body ? document.body.scrollHeight : 0)", "returnByValue": true }))
            .await
            .ok()
            .and_then(|r| r["result"]["value"].as_f64())
            .unwrap_or(0.0);
        let height = size["height"].as_f64().unwrap_or(900.0).max(scroll).max(100.0) + 32.0;
        // A PDF page can't be taller than 200 inches: a longer page is shrunk to fit one page instead of going on
        // to a second one (owner: "one long page", like the PNG).
        let scale = (200.0 * 96.0 / height).clamp(0.1, 1.0);
        let r = page
            .call(
                "Page.printToPDF",
                json!({
                    "printBackground": true,
                    "scale": scale,
                    "paperWidth": DESKTOP_WIDTH as f64 * scale / 96.0,
                    "paperHeight": (height * scale / 96.0).min(200.0),
                    "marginTop": 0, "marginBottom": 0, "marginLeft": 0, "marginRight": 0,
                    "preferCSSPageSize": false,
                    "displayHeaderFooter": false,
                }),
            )
            .await?;
        let data = r["data"].as_str().ok_or("Edge made no PDF")?;
        base64::engine::general_purpose::STANDARD.decode(data).map_err(|e| e.to_string())
    })
    .await
}

/// The page as a PNG at desktop width in a 12,000 px tall window, as Edge's `--screenshot` made it (site.rs cuts the
/// empty part below the page off). Through DevTools since S-36: the switch can't close a page's alert.
/// https://chromedevtools.github.io/devtools-protocol/tot/Page/#method-captureScreenshot
pub async fn page_png(exe: &Path, profile: &Path, url: &str, extra: &[String]) -> Result<Vec<u8>, String> {
    use base64::Engine as _;
    with_page(exe, profile, url, extra, async |page| {
        page.call("Emulation.setDeviceMetricsOverride", json!({ "width": DESKTOP_WIDTH, "height": 12000, "deviceScaleFactor": 1, "mobile": false })).await?;
        // The page lays itself out again at the new height first.
        tokio::time::sleep(Duration::from_millis(500)).await;
        let r = page.call("Page.captureScreenshot", json!({ "format": "png" })).await?;
        let data = r["data"].as_str().ok_or("Edge made no picture")?;
        base64::engine::general_purpose::STANDARD.decode(data).map_err(|e| e.to_string())
    })
    .await
}

/// The page as one MHTML file: the page as the browser built it, with every picture and style inside, so it opens
/// offline in Edge looking like the site (owner, v1.8 test #71: the plain HTML was only 70–80 % right).
pub async fn page_mhtml(exe: &Path, profile: &Path, url: &str, extra: &[String]) -> Result<String, String> {
    with_page(exe, profile, url, extra, async |page| {
        let r = page.call("Page.captureSnapshot", json!({ "format": "mhtml" })).await?;
        r["data"].as_str().map(str::to_string).filter(|d| !d.is_empty()).ok_or_else(|| "Edge made no MHTML".to_string())
    })
    .await
}

/// The page's HTML as the browser built it (for Grab SVGs). Through DevTools like `page_png`: Edge's `--dump-dom`
/// switch waits forever on a page's alert() (full test N-9: ~90 s until WinDM's time-out on the test page).
pub async fn page_dom(exe: &Path, profile: &Path, url: &str, extra: &[String]) -> Result<String, String> {
    with_page(exe, profile, url, extra, async |page| {
        let r = page.call("Runtime.evaluate", json!({ "expression": "document.documentElement.outerHTML", "returnByValue": true })).await?;
        r["result"]["value"].as_str().map(str::to_string).filter(|d| d.contains('<')).ok_or_else(|| "Edge gave no page".to_string())
    })
    .await
}

#[cfg(test)]
mod tests {
    /// Full test N-9: a page that calls alert() still gives its HTML (the alert is closed). Runs the real Edge:
    /// `cargo test -p windm n9 -- --ignored`.
    #[tokio::test]
    #[ignore]
    async fn n9_page_with_alert_gives_its_html() {
        let exe = std::path::PathBuf::from(r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe");
        let work = crate::test_dir::TempDir::new("WinDM-cdp-test-dom");
        let started = std::time::Instant::now();
        let html = super::page_dom(&exe, &work.join("profile"), "data:text/html,<script>alert(1)</script><svg id=s></svg><p>after</p>", &[]).await.unwrap();
        assert!(html.contains("id=\"s\"") && html.contains("after"), "{html}");
        assert!(started.elapsed().as_secs() < 30, "took {:?}", started.elapsed());
    }

    /// Runs the real Edge: `cargo test -p windm cdp -- --ignored`. Writes the PDF to the temp folder.
    #[tokio::test]
    #[ignore]
    async fn pdf_is_desktop_width() {
        let exe = std::path::PathBuf::from(r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe");
        let work = crate::test_dir::TempDir::new("WinDM-cdp-test-pdf");
        let pdf = super::page_pdf(&exe, &work.join("profile"), "https://www.rust-lang.org/", &[]).await.unwrap();
        let out = std::env::temp_dir().join("windm-cdp-test.pdf");
        std::fs::write(&out, &pdf).unwrap();
        let text = String::from_utf8_lossy(&pdf);
        // 1366 px = 1024.5 pt wide (Edge rounds up a little), and one long page.
        assert!(text.contains("/MediaBox [0 0 1025"), "page size: {:?}", text.find("/MediaBox").map(|i| &text[i..i + 40]));
        assert_eq!(text.matches("/Type /Page
").count() + text.matches("/Type /Page/").count() + text.matches("/Type /Page ").count(), 1, "one page");
    }

    /// A very long page (taller than a PDF page can be) still comes out as one page.
    #[tokio::test]
    #[ignore]
    async fn very_long_page_is_one_pdf_page() {
        let exe = std::path::PathBuf::from(r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe");
        let work = crate::test_dir::TempDir::new("WinDM-cdp-test-long");
        let pdf = super::page_pdf(&exe, &work.join("profile"), "https://doc.rust-lang.org/std/vec/struct.Vec.html", &[]).await.unwrap();
        let text = String::from_utf8_lossy(&pdf);
        let pages = text.matches("/Type /Page\n").count() + text.matches("/Type /Page/").count() + text.matches("/Type /Page ").count() + text.matches("/Type /Page\r").count();
        assert_eq!(pages, 1, "one page");
    }

    #[tokio::test]
    #[ignore]
    async fn mhtml_has_the_page() {
        let exe = std::path::PathBuf::from(r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe");
        let work = crate::test_dir::TempDir::new("WinDM-cdp-test-mhtml");
        let m = super::page_mhtml(&exe, &work.join("profile"), "https://example.com/", &[]).await.unwrap();
        assert!(m.contains("Content-Type: multipart/related") && m.contains("Example Domain"));
    }
}
