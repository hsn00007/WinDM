//! Site grabber helpers (owner, v1.4 plan C): past SVG grabs kept on disk so the table can
//! reopen them, saving a page as HTML / PDF / PNG, and copying GIFs as files.
//!
//! PDF and PNG use Microsoft Edge in headless mode (no window), which every Windows 11 PC
//! has: `--print-to-pdf` and `--screenshot` are Chromium's own command-line switches
//! (https://developer.chrome.com/docs/chromium/headless). Public pages only: no cookies.

use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use crate::engine::{data_dir, host_of, Engine};

fn grabs_dir() -> PathBuf {
    data_dir().join("svg-grabs")
}

/// Keep one grab the extension sent (SVG grabber), named by time.
pub fn save_svg_grab(grab: &Value) -> Option<String> {
    let dir = grabs_dir();
    std::fs::create_dir_all(&dir).ok()?;
    let id = format!("{}", grab["at"].as_u64().unwrap_or(0));
    std::fs::write(dir.join(format!("{id}.json")), serde_json::to_vec(grab).ok()?).ok()?;
    Some(id)
}

/// The table of past SVG grabs: site, how many, size, date. Newest first.
pub fn list_svg_grabs() -> Vec<Value> {
    let mut out: Vec<Value> = std::fs::read_dir(grabs_dir())
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let id = e.path().file_stem()?.to_string_lossy().to_string();
            let g: Value = serde_json::from_slice(&std::fs::read(e.path()).ok()?).ok()?;
            let items = g["items"].as_array().cloned().unwrap_or_default();
            let size: usize = items.iter().map(|i| i["svg"].as_str().map(str::len).unwrap_or(0)).sum();
            let page = g["page"].as_str().unwrap_or("").to_string();
            Some(json!({
                "id": id,
                "page": page,
                "title": g["title"],
                "site": host_of(&page).unwrap_or_else(|| "other".into()).trim_start_matches("www.").to_string(),
                "count": items.len(),
                "size": size,
                "at": g["at"],
            }))
        })
        .collect();
    out.sort_by(|a, b| b["at"].as_u64().cmp(&a["at"].as_u64()));
    out
}

fn safe_id(id: &str) -> Result<&str, String> {
    if !id.is_empty() && id.chars().all(|c| c.is_ascii_digit()) { Ok(id) } else { Err("bad id".into()) }
}

pub fn get_svg_grab(id: &str) -> Result<Value, String> {
    let bytes = std::fs::read(grabs_dir().join(format!("{}.json", safe_id(id)?))).map_err(|e| e.to_string())?;
    serde_json::from_slice(&bytes).map_err(|e| e.to_string())
}

/// Removes a grab from the table; saved files stay (owner).
pub fn delete_svg_grab(id: &str) -> Result<(), String> {
    std::fs::remove_file(grabs_dir().join(format!("{}.json", safe_id(id)?))).map_err(|e| e.to_string())
}

/// Edge on Windows; for development elsewhere, Chromium from PATH or WINDM_BROWSER.
fn browser() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("WINDM_BROWSER").map(PathBuf::from).filter(|p| p.is_file()) {
        return Some(p);
    }
    if cfg!(windows) {
        ["ProgramFiles(x86)", "ProgramFiles", "LocalAppData"]
            .iter()
            .filter_map(|v| std::env::var_os(v))
            .map(|d| PathBuf::from(d).join("Microsoft").join("Edge").join("Application").join("msedge.exe"))
            .find(|p| p.is_file())
    } else {
        // Linux: whichever Chromium-family browser is installed (Edge first, like on Windows).
        ["microsoft-edge", "microsoft-edge-stable", "chromium", "chromium-browser", "google-chrome", "google-chrome-stable", "brave-browser"]
            .iter()
            .filter_map(|n| std::env::var_os("PATH").and_then(|p| std::env::split_paths(&p).map(|d| d.join(n)).find(|f| f.is_file())))
            .next()
    }
}

fn unique(dir: &Path, stem: &str, ext: &str) -> PathBuf {
    let clean: String = stem.chars().map(|c| if r#"<>:"/\|?*"#.contains(c) || c.is_control() { '_' } else { c }).take(120).collect();
    let mut p = dir.join(format!("{clean}.{ext}"));
    let mut n = 1;
    while p.exists() {
        p = dir.join(format!("{clean} ({n}).{ext}"));
        n += 1;
    }
    p
}

/// Save a page into Link Grabber\<site>: "html" (one .mhtml file), "pdf" or "png" (whole page).
pub async fn save_page(engine: &Engine, url: &str, format: &str) -> Result<String, String> {
    let url = crate::media::web_url(url)?;
    let site = host_of(url).ok_or("Not a web link")?;
    let dir = engine.grab_page_folder("Link Grabber", &site, Some(url)); // T-4: the page's own folder
    let parsed = url::Url::parse(url).map_err(|e| e.to_string())?;
    // "site page-name": the last part of the address without its extension.
    let path = parsed.path().trim_matches('/');
    let path = path.rsplit_once('.').filter(|(_, ext)| ext.len() <= 5 && !ext.contains('/')).map(|(a, _)| a).unwrap_or(path);
    let stem = format!("{} {}", site.trim_start_matches("www."), path.replace('/', " ")).trim().to_string();
    if format == "html" {
        // One .mhtml file with everything inside (owner, v1.8 test #71), made by Edge like the PDF.
        let exe = browser().ok_or("Microsoft Edge wasn't found on this PC")?;
        let work = TempDir::new()?;
        let text = crate::cdp::page_mhtml(&exe, &work.0.join("profile"), url, &edge_extra_args()).await.map_err(|e| format!("Couldn't save the page as HTML. {e}"))?;
        let path = unique(&dir, &stem, "mhtml");
        std::fs::write(&path, text).map_err(|e| format!("Couldn't save the page as HTML: the file couldn't be put into {}: {e}", dir.display()))?;
        return Ok(path.display().to_string());
    }
    let ext = if format == "pdf" { "pdf" } else { "png" };
    let path = unique(&dir, &stem, ext);
    if ext == "pdf" {
        // Desktop width, one long page like the PNG (owner, v1.8 test #70), through Edge's DevTools.
        let exe = browser().ok_or("Microsoft Edge wasn't found on this PC")?;
        let work = TempDir::new()?;
        let bytes = crate::cdp::page_pdf(&exe, &work.0.join("profile"), url, &edge_extra_args()).await.map_err(|e| format!("Couldn't save the page as PDF. {e}"))?;
        std::fs::write(&path, bytes).map_err(|e| format!("Couldn't save the page as PDF: the file couldn't be put into {}: {e}", dir.display()))?;
        return Ok(path.display().to_string());
    }
    let bytes = png(url).await?;
    std::fs::write(&path, bytes).map_err(|e| format!("Couldn't save the page as PNG: the file couldn't be put into {}: {e}", dir.display()))?;
    let _ = crop_bottom(&path);
    Ok(path.display().to_string())
}

/// The page as a PNG, through Edge's DevTools like the PDF (S-36: Edge's `--screenshot` switch waited for a page's
/// alert until the 90 s limit). The words of a failure are the PDF's.
async fn png(url: &str) -> Result<Vec<u8>, String> {
    let exe = browser().ok_or("Microsoft Edge wasn't found on this PC")?;
    let work = TempDir::new()?;
    let made = tokio::time::timeout(std::time::Duration::from_secs(120), crate::cdp::page_png(&exe, &work.0.join("profile"), url, &edge_extra_args())).await;
    made.unwrap_or_else(|_| Err("Edge didn't finish within 120 seconds".into())).map_err(|e| format!("Couldn't save the page as PNG. {e}"))
}

/// Edge's result (the page as the browser built it, `--dump-dom`, for Grab SVGs); its temporary folder is removed when
/// this is dropped.
struct EdgeOutput {
    work: PathBuf,
    dom: String,
}
impl Drop for EdgeOutput {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.work);
    }
}

/// A temporary folder of its own (short path, no spaces, not inside OneDrive), removed when dropped.
struct TempDir(PathBuf);
impl TempDir {
    fn new() -> Result<Self, String> {
        let dir = std::env::temp_dir().join(format!("WinDM-page-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).map_err(|e| format!("Couldn't make a temporary folder: {e}"))?;
        Ok(Self(dir))
    }
}
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Edge switches every headless run needs: the proxy from Settings, and no sandbox on the Linux test machine.
fn edge_extra_args() -> Vec<String> {
    let mut args = Vec::new();
    // Chromium refuses to start as root with its sandbox (the test container runs as root); a normal Linux user keeps
    // it, like Edge on Windows.
    #[cfg(target_os = "linux")]
    if crate::sys::linux::is_root() {
        args.push("--no-sandbox".into());
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    args.push("--no-sandbox".into());
    if let Some(p) = crate::engine::proxy_arg() {
        // Edge can't take a proxy login on its command line (and it would be visible there): the address only.
        let p = crate::remote::split_login(&p).0.trim_end_matches('/').to_string();
        args.push(format!("--proxy-server={p}"));
    }
    args
}

/// Runs Edge without a window on a public page (no cookies). Edge writes into a short temporary folder first (no
/// spaces, not inside OneDrive); its own profile folder lives there too, so it never meets a running Edge.
/// On failure the error says what really happened: exit code, Edge's last lines and the command (owner: "Couldn't
/// save the page" alone said nothing). Also written to the log.
async fn edge(url: &str) -> Result<EdgeOutput, String> {
    let exe = browser().ok_or("Microsoft Edge wasn't found on this PC")?;
    let work = std::env::temp_dir().join(format!("WinDM-page-{}", uuid::Uuid::new_v4().simple()));
    std::fs::create_dir_all(&work).map_err(|e| format!("Couldn't make a temporary folder: {e}"))?;
    let mut result = EdgeOutput { work, dom: String::new() };
    let profile = result.work.join("profile");
    // Through DevTools (full test N-9): `--dump-dom` waited forever on a page's alert(), so Grab SVGs took 90 s.
    let page = crate::media::web_url(url)?.to_string();
    let started = std::time::Instant::now();
    let out = tokio::time::timeout(std::time::Duration::from_secs(90), crate::cdp::page_dom(&exe, &profile, &page, &edge_extra_args())).await;
    let took = started.elapsed().as_secs_f32();
    if let Ok(Ok(dom)) = &out {
        result.dom = dom.clone();
        return Ok(result);
    }
    let command = format!("\"{}\" (DevTools) {page}", exe.display());
    let detail = match &out {
        Err(_) => "Edge didn't finish within 90 seconds".to_string(),
        Ok(Err(e)) => format!("Edge couldn't read the page after {took:.1} s: {e}"),
        Ok(Ok(_)) => unreachable!(),
    };
    tracing::warn!("edge failed: {detail}. Command: {command}");
    // Plain first line for the screen; Edge's detail and the command under it, for the Error log (#162).
    Err(format!("Couldn't read the page: Edge couldn't save the page. Details are in the Error log.\n{detail}. Command: {command}"))
}

/// A picture of the page for the Site grabber's preview (a PNG as a data: URL; nothing is saved).
pub async fn page_shot(url: &str) -> Result<String, String> {
    use base64::Engine as _;
    let work = TempDir::new()?;
    let file = work.0.join("page.png");
    std::fs::write(&file, png(url).await.map_err(picture_words)?).map_err(|e| e.to_string())?;
    let _ = crop_bottom(&file);
    let bytes = std::fs::read(&file).map_err(|e| e.to_string())?;
    Ok(format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes)))
}

/// 5.11: the page picture is made, not saved: its failure (Error log) doesn't say "Couldn't save the page as PNG".
fn picture_words(e: String) -> String {
    e.replacen("Couldn't save the page as PNG", "Couldn't make the page picture", 1)
}

/// Grab SVGs from a link (v1.5): the page as Edge built it (or, without Edge, the page's HTML), its inline
/// `<svg>` drawings and the .svg files it links to. Kept like an extension grab, so it opens the SVG page.
pub async fn grab_svgs(url: &str) -> Result<Value, String> {
    let grab = collect_svgs(url).await?;
    save_svg_grab(&grab);
    Ok(grab)
}

/// The grab itself, not yet kept (the tests read it without writing into WinDM's data folder).
async fn collect_svgs(url: &str) -> Result<Value, String> {
    let html = match edge(url).await {
        Ok(out) => out.dom.clone(),
        Err(edge_error) => {
            let resp = crate::engine::client().get(url).send().await.map_err(|e| format!("{edge_error} Reading the page's HTML also failed: {e}"))?;
            if !resp.status().is_success() {
                return Err(format!("The site answered {}", resp.status()));
            }
            resp.text().await.map_err(|e| e.to_string())?
        }
    };
    collect_from_html(url, &html).await
}

/// The SVGs of page `url` whose HTML is `html` (Edge's, or the plain answer); fetches the linked files.
async fn collect_from_html(url: &str, html: &str) -> Result<Value, String> {
    let html = html.to_string();
    let title = between(&html, "<title", "</title>").map(|t| t.split_once('>').map(|(_, b)| b).unwrap_or(t).trim().to_string()).unwrap_or_default();
    let mut items: Vec<Value> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    // Linked .svg files (img src, link href, use href, object data, and CSS url(…) written in the page, S-37), each
    // file once (a sprite's "#star" and "#dot" are one file); SVGs inside data: links are read where they are.
    let base = url::Url::parse(url).map_err(|e| e.to_string())?;
    let mut linked: Vec<url::Url> = Vec::new();
    let mut in_place: Vec<String> = Vec::new();
    let mut values: Vec<String> = Vec::new();
    for attr in ["src=\"", "href=\"", "data=\""] {
        let mut rest = html.as_str();
        while let Some(i) = rest.find(attr) {
            rest = &rest[i + attr.len()..];
            let Some(end) = rest.find('"') else { break };
            values.push(crate::links::html_unescape(&rest[..end]));
        }
    }
    values.extend(css_urls(&html));
    // S-37 (owner, 2026-12-27): the page's own style files too, one request per .css file; their url(…) values are
    // read against the file's own address (a sprite or background written only there).
    for css in stylesheets(&base, &values) {
        let Ok(resp) = crate::engine::client().get(css.as_str()).send().await else { continue };
        if !resp.status().is_success() {
            continue;
        }
        let Ok(text) = resp.text().await else { continue };
        values.extend(css_urls(&text).into_iter().filter_map(|v| if v.starts_with("data:") { Some(v) } else { css.join(&v).ok().map(|u| u.to_string()) }));
    }
    for v in values {
        if let Some(svg) = data_svg(&v) {
            in_place.push(svg);
        } else if v.split(['?', '#']).next().unwrap_or("").to_ascii_lowercase().ends_with(".svg") {
            if let Ok(mut u) = base.join(&v) {
                u.set_fragment(None);
                if matches!(u.scheme(), "http" | "https") && !linked.contains(&u) {
                    linked.push(u);
                }
            }
        }
    }
    let mut files: Vec<(url::Url, String)> = Vec::new();
    for u in linked.into_iter().take(200) {
        let Ok(resp) = crate::engine::client().get(u.as_str()).send().await else { continue };
        if !resp.status().is_success() {
            continue;
        }
        let Ok(text) = resp.text().await else { continue };
        if text.contains("<svg") && text.len() <= 2_000_000 {
            files.push((u, text));
        }
    }
    for svg in inline_svgs(&html) {
        // An icon drawn from another file (`<use href="/sprite.svg#star">`) gets that drawing inside it (S-37).
        let svg = fill_external_uses(&svg, &base, &files);
        if svg.len() > 2_000_000 || !seen.insert(svg.clone()) {
            continue;
        }
        let n = items.len() + 1;
        items.push(json!({ "name": format!("svg-{n}.svg"), "svg": svg, "source": "inline" }));
    }
    for svg in in_place {
        if svg.len() > 2_000_000 || !seen.insert(svg.clone()) {
            continue;
        }
        let n = items.len() + 1;
        items.push(json!({ "name": format!("svg-{n}.svg"), "svg": svg, "source": "inline" }));
    }
    for (u, text) in files {
        // A sprite sheet draws nothing itself: its symbols, one SVG each, as the add-on's grab lists them (S-37).
        let symbols = sprite_symbols(&text);
        if !symbols.is_empty() {
            for (id, svg) in symbols {
                if seen.insert(svg.clone()) {
                    items.push(json!({ "name": format!("{}.svg", windm_core::ipc::clean_file_name(&id)), "svg": svg, "source": "sprite" }));
                }
            }
            continue;
        }
        if !seen.insert(text.clone()) {
            continue;
        }
        // The real name, not the link's %-encoded one (fix 12).
        let name = u.path_segments().and_then(|mut s| s.next_back()).filter(|n| !n.is_empty()).map(|_| windm_core::guess_filename(u.as_str())).unwrap_or_else(|| format!("svg-{}.svg", items.len() + 1));
        items.push(json!({ "name": name, "svg": text, "source": u.as_str() }));
    }
    if items.is_empty() {
        return Err("No SVGs were found on this page.".into());
    }
    let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0);
    Ok(json!({ "page": url, "title": if title.is_empty() { host_of(url).unwrap_or_default() } else { title }, "items": items, "at": at }))
}

fn between<'a>(s: &'a str, start: &str, end: &str) -> Option<&'a str> {
    let a = s.find(start)? + start.len();
    let b = s[a..].find(end)? + a;
    Some(&s[a..b])
}

/// The outermost `<svg …>…</svg>` elements of a page (nested ones stay inside their parent).
fn inline_svgs(html: &str) -> Vec<String> {
    let lower = html.to_ascii_lowercase();
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(start) = lower[i..].find("<svg").map(|p| p + i) {
        let mut depth = 0usize;
        let mut j = start;
        let mut end = None;
        while j < lower.len() {
            let open = lower[j..].find("<svg").map(|p| p + j);
            let close = lower[j..].find("</svg>").map(|p| p + j);
            match (open, close) {
                (Some(o), Some(c)) if o < c => {
                    depth += 1;
                    j = o + 4;
                }
                (_, Some(c)) => {
                    depth = depth.saturating_sub(1);
                    j = c + 6;
                    if depth == 0 {
                        end = Some(j);
                        break;
                    }
                }
                _ => break,
            }
        }
        let Some(e) = end else { break };
        let svg = &html[start..e];
        // a real drawing, not an empty <svg/> placeholder
        if svg.contains("<path") || svg.contains("<circle") || svg.contains("<rect") || svg.contains("<polygon") || svg.contains("<use") || svg.contains("<g") || svg.contains("<line") || svg.contains("<ellipse") || svg.contains("<polyline") || svg.contains("<text") || svg.contains("<image") {
            let svg = if svg.contains("xmlns=") { svg.to_string() } else { svg.replacen("<svg", "<svg xmlns=\"http://www.w3.org/2000/svg\"", 1) };
            out.push(svg);
        }
        i = e;
    }
    out
}

/// The SVG inside a `data:image/svg+xml` link (S-37), base64 or %-encoded; None for anything else.
fn data_svg(v: &str) -> Option<String> {
    use base64::Engine as _;
    let v = v.trim();
    if !v.get(..18)?.eq_ignore_ascii_case("data:image/svg+xml") {
        return None;
    }
    let (head, body) = v.split_once(',')?;
    let text = if head.to_ascii_lowercase().contains(";base64") {
        String::from_utf8(base64::engine::general_purpose::STANDARD.decode(body.trim()).ok()?).ok()?
    } else {
        percent_encoding::percent_decode_str(body).decode_utf8_lossy().into_owned()
    };
    text.contains("<svg").then_some(text)
}

/// S-37: the .css files among a page's links (`<link href="…css">`), each once, at most 30.
fn stylesheets(base: &url::Url, values: &[String]) -> Vec<url::Url> {
    let mut out: Vec<url::Url> = Vec::new();
    for v in values {
        if !v.split(['?', '#']).next().unwrap_or("").to_ascii_lowercase().ends_with(".css") {
            continue;
        }
        if let Ok(mut u) = base.join(v) {
            u.set_fragment(None);
            if matches!(u.scheme(), "http" | "https") && !out.contains(&u) && out.len() < 30 {
                out.push(u);
            }
        }
    }
    out
}

/// The `url(…)` values written in the page itself (style attributes, `<style>` blocks), without quotes (S-37).
fn css_urls(html: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = html;
    while let Some(i) = rest.find("url(") {
        rest = &rest[i + 4..];
        let Some(end) = rest.find(')') else { break };
        let v = crate::links::html_unescape(rest[..end].trim());
        let v = v.trim().trim_matches(['"', '\'']).trim();
        if !v.is_empty() {
            out.push(v.to_string());
        }
        rest = &rest[end + 1..];
    }
    out
}

/// The value of attribute `name` in an element's opening tag `tag` (`<symbol id="a" …>`).
fn attr<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let mut rest = tag;
    while let Some(i) = rest.find(name) {
        let before = rest[..i].chars().next_back();
        rest = &rest[i + name.len()..];
        if before.is_some_and(|c| c.is_whitespace()) {
            if let Some(v) = rest.trim_start().strip_prefix('=').map(str::trim_start) {
                let q = v.chars().next()?;
                if q == '"' || q == '\'' {
                    return v[1..].find(q).map(|e| &v[1..1 + e]);
                }
            }
        }
    }
    None
}

/// The element `<tag …>…</tag>` (or `<tag …/>`) that opens at `start`, with nested ones of the same name inside it.
fn element_at(text: &str, start: usize) -> Option<&str> {
    let name: String = text[start + 1..].chars().take_while(|c| !c.is_whitespace() && *c != '>' && *c != '/').collect();
    let open_end = text[start..].find('>')? + start;
    if text[..open_end].ends_with('/') {
        return Some(&text[start..=open_end]);
    }
    let (open, close) = (format!("<{name}"), format!("</{name}>"));
    let mut depth = 1usize;
    let mut j = open_end + 1;
    while depth > 0 {
        let c = text[j..].find(&close)? + j;
        // Opening tags of the same name before that close (`<g` but not `<glyph`).
        let mut k = j;
        while let Some(o) = text[k..c].find(&open).map(|p| p + k) {
            let next = text[o + open.len()..].chars().next();
            if next.is_some_and(|ch| ch.is_whitespace() || ch == '>' || ch == '/') {
                let tag_end = text[o..].find('>').map(|p| p + o).unwrap_or(o);
                if !text[..tag_end].ends_with('/') {
                    depth += 1;
                }
            }
            k = o + open.len();
        }
        depth -= 1;
        j = c + close.len();
    }
    Some(&text[start..j])
}

/// A sprite sheet's drawings (S-37): each `<symbol id=…>` as an SVG of its own, with its viewBox, when the file draws
/// nothing itself (only symbols and defs, so it showed as an empty picture); empty for any other SVG.
fn sprite_symbols(text: &str) -> Vec<(String, String)> {
    let mut symbols = Vec::new();
    let mut outside = text.to_string();
    for tag in ["<symbol", "<defs"] {
        while let Some(i) = outside.find(tag) {
            let Some(el) = element_at(&outside, i).map(str::to_string) else { break };
            if tag == "<symbol" {
                symbols.push(el.clone());
            }
            outside = outside.replacen(&el, "", 1);
        }
    }
    // Symbols inside <defs> were taken out with the <defs>: read them from the whole file.
    if symbols.is_empty() || ["<path", "<circle", "<rect", "<polygon", "<g", "<line", "<ellipse", "<polyline", "<text", "<image", "<use"].iter().any(|t| outside.contains(t)) {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(p) = text[i..].find("<symbol").map(|p| p + i) {
        let Some(el) = element_at(text, p) else { break };
        i = p + el.len();
        let open = &el[..el.find('>').unwrap_or(el.len())];
        let Some(id) = attr(open, "id") else { continue };
        let inner = el.get(open.len() + 1..el.len().saturating_sub("</symbol>".len())).unwrap_or("");
        let vb = attr(open, "viewBox").map(|v| format!(" viewBox=\"{v}\"")).unwrap_or_default();
        out.push((id.to_string(), format!("<svg xmlns=\"http://www.w3.org/2000/svg\"{vb}>{inner}</svg>")));
    }
    out
}

/// An inline SVG whose `<use href="file.svg#id">` points into a file this grab fetched (S-37: saved on its own it drew
/// nothing): the element is copied into the drawing's `<defs>` and the link points to it there.
fn fill_external_uses(svg: &str, base: &url::Url, files: &[(url::Url, String)]) -> String {
    let mut out = svg.to_string();
    let mut defs: Vec<(String, String)> = Vec::new();
    for attr_name in ["href=\"", "xlink:href=\""] {
        let mut from = 0;
        while let Some(i) = out[from..].find(attr_name).map(|p| p + from) {
            let v0 = i + attr_name.len();
            let Some(len) = out[v0..].find('"') else { break };
            let value = crate::links::html_unescape(&out[v0..v0 + len]);
            from = v0 + len;
            // `xlink:href` contains `href`: only whole attribute names.
            if attr_name == "href=\"" && out[..i].ends_with(':') {
                continue;
            }
            let Some((file, id)) = value.split_once('#').filter(|(f, id)| !f.is_empty() && !id.is_empty()) else { continue };
            let Ok(mut u) = base.join(file) else { continue };
            u.set_fragment(None);
            let Some((_, text)) = files.iter().find(|(f, _)| *f == u) else { continue };
            let Some(el) = text.find(&format!("id=\"{id}\"")).and_then(|p| text[..p].rfind('<')).and_then(|s| element_at(text, s)) else { continue };
            if !defs.iter().any(|(d, _)| d == id) {
                defs.push((id.to_string(), el.to_string()));
            }
            out.replace_range(v0..v0 + len, &format!("#{id}"));
            from = v0 + id.len() + 1;
        }
    }
    if defs.is_empty() {
        return out;
    }
    let Some(head_end) = out.find('>') else { return out };
    let block: String = defs.into_iter().map(|(_, el)| el).collect();
    out.insert_str(head_end + 1, &format!("<defs>{block}</defs>"));
    out
}

/// T-4: the folder name of a grabbed page (`Site grabber\<site>\<page>`): its address path without a short ending,
/// "/" as "-", e.g. example.com/blog/my-post.html → "blog-my-post"; the home page is "home". The same rule as
/// `pageFolder` in api.ts (test/twins.json runs the same cases on both).
pub fn page_folder(url: &str) -> String {
    let path = url::Url::parse(url).map(|u| u.path().to_string()).unwrap_or_default();
    let path = percent_encoding::percent_decode_str(&path).decode_utf8_lossy().to_string();
    let path = path.trim_matches('/');
    let path = path.rsplit_once('.').filter(|(_, ext)| ext.len() <= 5 && !ext.contains('/')).map(|(a, _)| a).unwrap_or(path);
    page_name(&path.replace('/', "-"))
}

/// T-4: a page folder name as the engine keeps it: no characters Windows refuses (nor "\" or "/"), at most 80
/// characters, no dots, spaces or dashes at the ends; "home" when nothing is left.
pub fn page_name(name: &str) -> String {
    let clean: String = name.chars().map(|c| if r#"<>:"/\|?*"#.contains(c) || c.is_control() { '_' } else { c }).collect();
    let clean = clean.split_whitespace().collect::<Vec<_>>().join(" ");
    let clean: String = clean.chars().take(80).collect();
    let clean = clean.trim_matches(|c: char| c == '.' || c == ' ' || c == '-');
    if clean.is_empty() { "home".into() } else { clean.to_string() }
}

/// The three folders the Site grabber saves into (owner: kept separate), shown together per site.
pub const GRAB_KINDS: [&str; 3] = ["Link Grabber", "SVG Grabber", "GIFs"];

fn hidden_path() -> PathBuf {
    data_dir().join("hidden-sites.json")
}
fn hidden_sites() -> std::collections::HashMap<String, u64> {
    std::fs::read(hidden_path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

/// Sidebar "Saved sites": every site with something saved in any of the three folders (or an SVG grab), how many
/// things and when the newest was saved. A site removed from the list comes back when something new is saved.
/// `hidden_files`: the files taken off a saved site's page (kept by the page, a path or `{path, at}`); the count is
/// the page's "N things saved" (5.14: it counted those files, and not a listed site's GIFs, which its page shows).
pub fn saved_sites(engine: &Engine, hidden_files: &[Value]) -> Vec<Value> {
    // count, size, newest (saved file or SVG grab), newest saved file
    let mut sites: std::collections::BTreeMap<String, (u64, u64, u64, u64)> = Default::default();
    // GIFs & stickers don't make a site a "saved site" (owner, v1.8 test #79); they have their own page.
    for kind in GRAB_KINDS.into_iter().filter(|k| *k != "GIFs") {
        for row in list_folder_grabs(engine, kind) {
            let e = sites.entry(row["site"].as_str().unwrap_or("").to_string()).or_default();
            e.0 += row["count"].as_u64().unwrap_or(0);
            e.1 += row["size"].as_u64().unwrap_or(0);
            e.2 = e.2.max(row["at"].as_u64().unwrap_or(0));
            e.3 = e.3.max(row["at"].as_u64().unwrap_or(0));
        }
    }
    for g in list_svg_grabs() {
        let e = sites.entry(g["site"].as_str().unwrap_or("").to_string()).or_default();
        e.2 = e.2.max(g["at"].as_u64().unwrap_or(0));
    }
    // A listed site's GIFs show on its page, so they count too (but don't make it a saved site or bring it back).
    for row in list_folder_grabs(engine, "GIFs") {
        if let Some(e) = sites.get_mut(row["site"].as_str().unwrap_or("")) {
            e.0 += row["count"].as_u64().unwrap_or(0);
            e.1 += row["size"].as_u64().unwrap_or(0);
        }
    }
    if !hidden_files.is_empty() {
        for (site, e) in sites.iter_mut().filter(|(site, _)| !site.is_empty()) {
            let files = site_files(engine, site).unwrap_or_default();
            e.0 = e.0.saturating_sub(hidden_count(&files, hidden_files));
        }
    }
    let mut out = listed_sites(sites, &hidden_sites());
    // T-4: each site's pages for the side bar, newest first, without the files taken off its page.
    for site in &mut out {
        let files = site_files(engine, site["site"].as_str().unwrap_or("")).unwrap_or_default();
        site["pages"] = json!(site_pages(&files, hidden_files));
    }
    out
}

/// T-4: the pages of a site's files (`site_files`): name, how many files (not those taken off its page) and the newest.
fn site_pages(files: &[Value], hidden: &[Value]) -> Vec<Value> {
    let mut pages: std::collections::BTreeMap<String, (u64, u64)> = Default::default();
    for f in files {
        let Some(page) = f["page"].as_str() else { continue };
        let e = pages.entry(page.to_string()).or_default();
        if hidden_count(std::slice::from_ref(f), hidden) == 0 {
            e.0 += 1;
        }
        e.1 = e.1.max(f["at"].as_u64().unwrap_or(0));
    }
    let mut out: Vec<Value> = pages.into_iter().filter(|(_, (n, _))| *n > 0).map(|(page, (count, at))| json!({ "page": page, "count": count, "at": at })).collect();
    out.sort_by(|a, b| b["at"].as_u64().cmp(&a["at"].as_u64()));
    out
}

/// The sites the side bar lists, newest first. A site taken off the list (`hidden`: site → when) comes back only when
/// a file was saved from it after that (5.18: Grab SVGs alone, which saves nothing, brought it back).
fn listed_sites(sites: std::collections::BTreeMap<String, (u64, u64, u64, u64)>, hidden: &std::collections::HashMap<String, u64>) -> Vec<Value> {
    let mut out: Vec<Value> = sites
        .into_iter()
        .filter(|(site, (_, _, _, saved))| !site.is_empty() && hidden.get(site).map_or(true, |h| saved > h))
        .map(|(site, (count, size, at, _))| json!({ "site": site, "count": count, "size": size, "at": at }))
        .collect();
    out.sort_by(|a, b| b["at"].as_u64().cmp(&a["at"].as_u64()));
    out
}

/// How many of a site's files (`site_files`) its page took off the list: by path, or by path and saved time (fix 8:
/// a file saved again, newer, is back). The same test as `isHidden` in sitegrabber.tsx.
fn hidden_count(files: &[Value], hidden: &[Value]) -> u64 {
    let off = |path: &str, at: u64| {
        hidden.iter().any(|h| match h {
            Value::String(p) => p == path,
            _ => h["path"].as_str() == Some(path) && h["at"].as_f64().is_some_and(|t| at as f64 <= t),
        })
    };
    files.iter().filter(|f| off(f["path"].as_str().unwrap_or(""), f["at"].as_u64().unwrap_or(0))).count() as u64
}

/// Everything saved from one site, from all three folders, with the folder it's in.
pub fn site_files(engine: &Engine, site: &str) -> Result<Vec<Value>, String> {
    let mut out = Vec::new();
    for kind in GRAB_KINDS {
        for mut f in list_grab_files(engine, kind, site)? {
            f["kind"] = json!(kind);
            out.push(f);
        }
    }
    out.sort_by(|a, b| b["at"].as_u64().cmp(&a["at"].as_u64()));
    Ok(out)
}

/// "Remove from list": the files stay on the PC (owner); the site shows again when something new is saved from it.
pub fn hide_site(site: &str) -> Result<(), String> {
    let mut hidden = hidden_sites();
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0);
    hidden.insert(site.to_string(), now);
    std::fs::write(hidden_path(), serde_json::to_vec(&hidden).map_err(|e| e.to_string())?).map_err(|e| e.to_string())
}

/// Cut the rows at the bottom that are all the same as the last row (empty space below the page).
fn crop_bottom(path: &Path) -> Result<(), String> {
    let decoder = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(path).map_err(|e| e.to_string())?));
    let mut reader = decoder.read_info().map_err(|e| e.to_string())?;
    let mut buf = vec![0; reader.output_buffer_size().ok_or("too big")?];
    let info = reader.next_frame(&mut buf).map_err(|e| e.to_string())?;
    let (w, h, line) = (info.width, info.height as usize, info.line_size);
    let last = &buf[(h - 1) * line..h * line];
    let mut keep = h;
    while keep > 1 && &buf[(keep - 1) * line..keep * line] == last {
        keep -= 1;
    }
    let keep = (keep + 16).min(h); // a little margin under the content
    if keep >= h {
        return Ok(());
    }
    let file = std::fs::File::create(path).map_err(|e| e.to_string())?;
    let mut enc = png::Encoder::new(std::io::BufWriter::new(file), w, keep as u32);
    enc.set_color(info.color_type);
    enc.set_depth(info.bit_depth);
    let mut writer = enc.write_header().map_err(|e| e.to_string())?;
    writer.write_image_data(&buf[..keep * line]).map_err(|e| e.to_string())
}

/// The GIF version of a GIF the site shows as WebP (Giphy: the same address ending in .gif), so it's saved as a GIF
/// and pastes moving in chat apps (owner, v1.8 test #78). Other links stay as they are.
pub fn gif_version(url: &str, name: Option<String>) -> (String, Option<String>) {
    let Ok(mut u) = url::Url::parse(url) else { return (url.to_string(), name) };
    let giphy = u.host_str().is_some_and(|h| h == "giphy.com" || h.ends_with(".giphy.com"));
    if !giphy || !u.path().to_ascii_lowercase().ends_with(".webp") {
        return (url.to_string(), name);
    }
    let path = format!("{}.gif", &u.path()[..u.path().len() - 5]);
    u.set_path(&path);
    let name = name.map(|n| match n.to_ascii_lowercase().strip_suffix(".webp") {
        Some(_) => format!("{}.gif", &n[..n.len() - 5]),
        None => n,
    });
    (u.to_string(), name)
}

/// Put files on the clipboard as files (like Ctrl+C in File Explorer), so a GIF pastes animated.
pub async fn copy_files(paths: &[String]) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    return crate::sys::linux::copy_files(paths).await;
    #[cfg_attr(target_os = "linux", allow(unreachable_code))]
    if !cfg!(windows) {
        return Err("Copying files works on Windows only".into());
    }
    let list = paths.iter().map(|p| format!("'{}'", p.replace('\'', "''"))).collect::<Vec<_>>().join(",");
    let mut cmd = crate::tools::command(Path::new("powershell.exe"));
    cmd.args(["-NoProfile", "-NonInteractive", "-Command", &format!("Set-Clipboard -LiteralPath {list}")]);
    let out = cmd.output().await.map_err(|e| e.to_string())?;
    if out.status.success() { Ok(()) } else { Err(String::from_utf8_lossy(&out.stderr).trim().to_string()) }
}

/// Save copies of files into a folder the user picked.
pub fn copy_files_to(paths: &[String], dir: &str) -> Result<usize, String> {
    let dir = PathBuf::from(dir);
    let mut n = 0;
    for p in paths {
        let src = PathBuf::from(p);
        let name = src.file_name().ok_or("bad file")?.to_string_lossy().to_string();
        let (stem, ext) = name.rsplit_once('.').map(|(a, b)| (a.to_string(), b.to_string())).unwrap_or((name.clone(), String::new()));
        let dest = if ext.is_empty() { dir.join(&name) } else { unique(&dir, &stem, &ext) };
        std::fs::copy(&src, dest).map_err(|e| e.to_string())?;
        n += 1;
    }
    Ok(n)
}

/// T-4: the page folders in a site's folder (`Site grabber\<site>\<page>`).
fn page_dirs(site_dir: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(site_dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect()
}

fn files_in(dir: &Path) -> Vec<(PathBuf, std::fs::Metadata)> {
    std::fs::read_dir(dir).into_iter().flatten().flatten().filter_map(|e| Some((e.path(), e.metadata().ok().filter(|m| m.is_file())?))).collect()
}

fn ms(m: &std::fs::Metadata) -> u64 {
    m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// One row per site folder in WinDM\<kind> (Link Grabber table): files, size, newest date.
/// The folders a kind of grab lives in, newest layout first (owner, 2026-11-28: WinDM\Site grabber\<site>), then the
/// older ones, which still show (old files stay where they are): WinDM\Link Grabber, WinDM\SVG Grabber, WinDM\GIFs.
/// Links and SVGs share the new folder, so it is listed once, under "Link Grabber".
pub fn kind_roots(engine: &Engine, kind: &str) -> Vec<PathBuf> {
    let root = engine.windm_root();
    let site = root.join(crate::engine::SITE_GRABBER);
    match kind {
        "Link Grabber" => vec![site, root.join("Link Grabber")],
        "SVG Grabber" => vec![root.join("SVG Grabber")],
        "GIFs" => vec![site.join(crate::engine::GIFS_FOLDER), root.join("GIFs")],
        _ => vec![],
    }
}

pub fn list_folder_grabs(engine: &Engine, kind: &str) -> Vec<Value> {
    let mut by_site: std::collections::BTreeMap<String, (String, Vec<(PathBuf, std::fs::Metadata)>)> = Default::default();
    for root in kind_roots(engine, kind) {
        for e in std::fs::read_dir(&root).into_iter().flatten().flatten().filter(|e| e.path().is_dir()) {
            let name = e.file_name().to_string_lossy().to_string();
            if name == crate::engine::GIFS_FOLDER && root.ends_with(crate::engine::SITE_GRABBER) {
                continue;
            }
            let entry = by_site.entry(name).or_insert_with(|| (e.path().display().to_string(), Vec::new()));
            entry.1.extend(files_in(&e.path()));
            // T-4: and the files of its pages' folders.
            for page in page_dirs(&e.path()) {
                entry.1.extend(files_in(&page));
            }
        }
    }
    let mut out: Vec<Value> = by_site
        .into_iter()
        .map(|(site, (folder, files))| {
            json!({
                "site": site,
                "folder": folder,
                "count": files.len(),
                "size": files.iter().map(|(_, m)| m.len()).sum::<u64>(),
                "at": files.iter().map(|(_, m)| ms(m)).max().unwrap_or(0),
            })
        })
        .filter(|v| v["count"].as_u64() != Some(0))
        .collect();
    out.sort_by(|a, b| b["at"].as_u64().cmp(&a["at"].as_u64()));
    out
}

/// The files of one site folder in WinDM\<kind>, newest first.
pub fn list_grab_files(engine: &Engine, kind: &str, site: &str) -> Result<Vec<Value>, String> {
    if site.contains(['/', '\\']) || site.starts_with('.') {
        return Err("bad site".into());
    }
    let mut out: Vec<Value> = Vec::new();
    for dir in kind_roots(engine, kind).into_iter().map(|root| root.join(site)) {
        // The site's own files (saved before T-4, or GIFs) have no page; a page folder's files carry its name.
        let pages = page_dirs(&dir).into_iter().map(|d| (d.file_name().map(|n| n.to_string_lossy().to_string()), d));
        for (page, folder) in std::iter::once((None, dir.clone())).chain(pages) {
            for (p, m) in files_in(&folder) {
                let mut f = json!({ "path": p.display().to_string(), "name": p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(), "size": m.len(), "at": ms(&m) });
                if let Some(page) = &page {
                    f["page"] = json!(page);
                }
                out.push(f);
            }
        }
    }
    out.sort_by(|a, b| b["at"].as_u64().cmp(&a["at"].as_u64()));
    Ok(out)
}

#[cfg(test)]
mod tests {
    /// A-3 / REVIEW test place 3: the same cases as the screen's `isHidden` (windm/test/twins.json, run by `npm test`).
    #[test]
    fn hidden_count_same_cases_as_the_screen() {
        let t: serde_json::Value = serde_json::from_str(include_str!("../../test/twins.json")).unwrap();
        for case in t["hidden"].as_array().unwrap() {
            let want = u64::from(case["off"].as_bool().unwrap());
            assert_eq!(super::hidden_count(&[case["file"].clone()], case["hidden"].as_array().unwrap()), want, "{case}");
        }
    }

    /// T-4: the page folder name, the same cases as the screen's `pageFolder` (test/twins.json).
    #[test]
    fn t_4_page_folder_same_cases_as_the_screen() {
        let t: serde_json::Value = serde_json::from_str(include_str!("../../test/twins.json")).unwrap();
        for case in t["pageFolder"].as_array().unwrap() {
            assert_eq!(super::page_folder(case[0].as_str().unwrap()), case[1].as_str().unwrap(), "{case}");
        }
    }

    /// T-4: a site's pages for the side bar: only files in a page folder, files taken off the page not counted, a
    /// page with nothing left not listed, newest first.
    #[test]
    fn t_4_site_pages_count_their_own_files() {
        let files = vec![
            json!({ "path": "/s/old.png", "at": 50 }),
            json!({ "path": "/s/home/a.png", "page": "home", "at": 100 }),
            json!({ "path": "/s/home/b.png", "page": "home", "at": 120 }),
            json!({ "path": "/s/blog/c.png", "page": "blog", "at": 300 }),
            json!({ "path": "/s/gone/d.png", "page": "gone", "at": 10 }),
        ];
        let hidden = vec![json!("/s/home/b.png"), json!({ "path": "/s/gone/d.png", "at": 10 })];
        assert_eq!(super::site_pages(&files, &hidden), vec![json!({ "page": "blog", "count": 1, "at": 300 }), json!({ "page": "home", "count": 1, "at": 120 })]);
    }

    use super::{gif_version, hidden_count, listed_sites, picture_words};
    use serde_json::json;

    /// 5.18: a site taken off the list came back after Grab SVGs, though nothing was saved.
    #[test]
    fn fix_5_18_a_removed_site_comes_back_only_when_something_is_saved() {
        // count, size, newest (saved file or SVG grab), newest saved file
        let sites = |saved: u64, grab: u64| std::collections::BTreeMap::from([("a.com".to_string(), (2, 10, saved.max(grab), saved)), ("b.com".to_string(), (1, 5, 50, 50))]);
        let names = |v: Vec<serde_json::Value>| v.iter().map(|s| s["site"].as_str().unwrap().to_string()).collect::<Vec<_>>();
        let hidden = std::collections::HashMap::from([("a.com".to_string(), 200)]);
        // Taken off at 200, then its SVGs grabbed at 300 (nothing saved): still off.
        assert_eq!(names(listed_sites(sites(100, 300), &hidden)), ["b.com"]);
        // A file saved at 250: back, with its newest time.
        let back = listed_sites(sites(250, 300), &hidden);
        assert_eq!(names(back.clone()), ["a.com", "b.com"]);
        assert_eq!(back[0]["at"], 300);
        // Never taken off: an SVG grab alone still lists a site (as before).
        assert_eq!(names(listed_sites(sites(0, 300), &Default::default())), ["a.com", "b.com"]);
    }

    /// 5.14: after taking files off a saved site's page, the side bar still counted them (17 there, 14 on the page).
    #[test]
    fn fix_5_14_files_taken_off_the_page_are_not_counted() {
        let files = vec![json!({ "path": "/s/a.png", "at": 100 }), json!({ "path": "/s/b.png", "at": 300 }), json!({ "path": "/s/c.png", "at": 50 })];
        assert_eq!(hidden_count(&files, &[]), 0);
        // Taken off at 200: a.png (saved at 100) is off; b.png was saved again later (300), so it's back.
        let hidden = vec![json!({ "path": "/s/a.png", "at": 200 }), json!({ "path": "/s/b.png", "at": 200 }), json!("/s/c.png"), json!({ "path": "/s/gone.png", "at": 1 })];
        assert_eq!(hidden_count(&files, &hidden), 2);
    }

    /// 5.11: the page picture's failure said "Couldn't save the page as PNG" in the Error log, though nobody saved.
    #[test]
    fn s37_icons_from_another_file_data_links_and_css() {
        use super::*;
        // data: links, %-encoded and base64
        assert_eq!(data_svg("data:image/svg+xml,%3Csvg%20viewBox%3D%220%200%201%201%22%3E%3C/svg%3E").as_deref(), Some("<svg viewBox=\"0 0 1 1\"></svg>"));
        assert_eq!(data_svg("data:image/svg+xml;base64,PHN2Zz48L3N2Zz4=").as_deref(), Some("<svg></svg>"));
        assert_eq!(data_svg("data:image/png;base64,AAAA"), None);
        // url(…) in style attributes (as Edge writes them, with &quot;) and <style> blocks
        let html = r#"<div style="background-image: url(&quot;/a.svg&quot;)"></div><style>.x{mask:url('b.svg#m')} .y{background:url(c.png)}</style>"#;
        assert_eq!(css_urls(html), vec!["/a.svg", "b.svg#m", "c.png"]);
        // a sprite sheet: one SVG per symbol; a normal drawing isn't a sheet
        let sheet = r#"<svg xmlns="http://www.w3.org/2000/svg"><symbol id="star" viewBox="0 0 24 24"><path d="M1 1"/></symbol><symbol id="dot" viewBox="0 0 8 8"><circle r="4"/></symbol></svg>"#;
        let syms = sprite_symbols(sheet);
        assert_eq!(syms.iter().map(|s| s.0.as_str()).collect::<Vec<_>>(), vec!["star", "dot"]);
        assert!(syms[0].1.starts_with("<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\">") && syms[0].1.contains(r#"<path d="M1 1"/>"#));
        assert!(sprite_symbols(r#"<svg><symbol id="a"><path/></symbol><path d="M0 0"/></svg>"#).is_empty(), "draws something itself");
        // <use href="/sprite.svg#star"> filled from the fetched file
        let base = url::Url::parse("https://example.com/page/").unwrap();
        let files = vec![(url::Url::parse("https://example.com/sprite.svg").unwrap(), sheet.to_string())];
        let icon = r#"<svg xmlns="http://www.w3.org/2000/svg" width="24"><use href="/sprite.svg#star"></use></svg>"#;
        let filled = fill_external_uses(icon, &base, &files);
        assert!(filled.contains(r##"<use href="#star">"##), "{filled}");
        assert!(filled.contains(r#"<defs><symbol id="star" viewBox="0 0 24 24"><path d="M1 1"/></symbol></defs>"#), "{filled}");
        assert!(!filled.contains("dot"), "only the symbol it uses");
        let other = r#"<svg><use xlink:href="/other.svg#x"></use></svg>"#;
        assert_eq!(fill_external_uses(other, &base, &files), other, "a file that wasn't fetched: left as it was");
    }

    /// A local site for the real-Edge tests, on 127.0.0.1: `pages` are (path, content type, body).
    async fn local_site(pages: Vec<(&'static str, &'static str, &'static str)>) -> String {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/", l.local_addr().unwrap());
        tokio::spawn(async move {
            while let Ok((mut c, _)) = l.accept().await {
                let pages = pages.clone();
                tokio::spawn(async move {
                    let mut buf = [0u8; 4096];
                    let n = c.read(&mut buf).await.unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]);
                    let path = req.split_whitespace().nth(1).unwrap_or("/").to_string();
                    let (status, kind, body) = pages.iter().find(|p| p.0 == path).map(|p| ("200 OK", p.1, p.2)).unwrap_or(("404 Not Found", "text/plain", ""));
                    let _ = c.write_all(format!("HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).await;
                });
            }
        });
        url
    }

    /// S-37 (owner, 2026-12-27 evening): SVGs written only in the page's .css file (a background, and a sprite icon
    /// read against the css file's own folder) are found; without Edge (the page's HTML is given).
    #[tokio::test]
    async fn s37_svgs_from_the_pages_css_files() {
        let css = r#".bg{background:url("img/bg.svg")} .i{mask:url('/sprite.svg#dot')} .p{background:url(pic.png)}"#;
        let bg = r#"<svg xmlns="http://www.w3.org/2000/svg"><rect width="4" height="4" fill="blue"/></svg>"#;
        let sprite = r#"<svg xmlns="http://www.w3.org/2000/svg"><symbol id="dot" viewBox="0 0 8 8"><circle r="4"/></symbol></svg>"#;
        let url = local_site(vec![("/s/site.css", "text/css", css), ("/s/img/bg.svg", "image/svg+xml", bg), ("/sprite.svg", "image/svg+xml", sprite)]).await;
        let html = r#"<html><head><link rel="stylesheet" href="/s/site.css"><link rel="stylesheet" href="/s/site.css?v=2#x"></head><body>none inline</body></html>"#;
        let base = url::Url::parse(&url).unwrap();
        assert_eq!(super::stylesheets(&base, &["/s/site.css".into(), "/s/site.css#x".into(), "a.png".into()]).len(), 1, "each file once");
        let grab = super::collect_from_html(&url, html).await.unwrap();
        let items = grab["items"].as_array().unwrap();
        assert!(items.iter().any(|i| i["name"] == "bg.svg"), "background from the css file's folder: {items:?}");
        assert!(items.iter().any(|i| i["name"] == "dot.svg" && i["source"] == "sprite"), "sprite named in the css: {items:?}");
        assert_eq!(items.len(), 2, "{items:?}");
    }

    /// A local page that shows an alert as it loads (S-36).
    async fn alert_page() -> String {
        local_site(vec![("/", "text/html", "<html><body style='background:#fff'><h1>Alert page</h1><script>alert('hello')</script><p>after</p></body></html>")]).await
    }

    /// S-37, runs the real Edge: `cargo test -p windm s37_grab -- --ignored`. A page with an icon from a sprite file,
    /// an SVG in a data: link and one as a CSS background.
    #[tokio::test]
    #[ignore]
    async fn s37_grab_svgs_finds_sprite_data_and_css_svgs() {
        let page = r#"<html><head><style>.bg{background-image:url("/bg.svg");width:10px;height:10px}</style></head><body>
            <svg width="24" height="24"><use href="/sprite.svg#star"></use></svg>
            <img src="data:image/svg+xml,%3Csvg%20xmlns%3D%22http%3A//www.w3.org/2000/svg%22%3E%3Crect%20width%3D%225%22%20height%3D%225%22/%3E%3C/svg%3E">
            <div class="bg"></div></body></html>"#;
        let sprite = r#"<svg xmlns="http://www.w3.org/2000/svg"><symbol id="star" viewBox="0 0 24 24"><path d="M12 2l3 7h7l-6 5 2 7-6-4-6 4 2-7-6-5h7z"/></symbol></svg>"#;
        let bg = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><circle cx="5" cy="5" r="5" fill="red"/></svg>"#;
        let url = local_site(vec![("/", "text/html", page), ("/sprite.svg", "image/svg+xml", sprite), ("/bg.svg", "image/svg+xml", bg)]).await;
        let grab = super::collect_svgs(&url).await.unwrap();
        let items = grab["items"].as_array().unwrap();
        let svgs: Vec<&str> = items.iter().map(|i| i["svg"].as_str().unwrap()).collect();
        assert!(svgs.iter().any(|s| s.contains(r##"href="#star""##) && s.contains("<defs><symbol id=\"star\"")), "the icon has its drawing: {svgs:?}");
        assert!(svgs.iter().any(|s| s.contains("<rect")), "the data: SVG: {svgs:?}");
        assert!(svgs.iter().any(|s| s.contains("fill=\"red\"")), "the CSS background: {svgs:?}");
        assert!(items.iter().any(|i| i["name"] == "star.svg" && i["source"] == "sprite"), "the sheet's symbol, not the empty sheet: {items:?}");
    }

    /// S-36, runs the real Edge: `cargo test -p windm s36 -- --ignored`. A page's alert no longer holds up the page
    /// picture (before: Edge waited for it until the 90 s limit).
    #[tokio::test]
    #[ignore]
    async fn s36_an_alert_does_not_hold_up_the_page_picture() {
        let url = alert_page().await;
        let started = std::time::Instant::now();
        let shot = super::page_shot(&url).await;
        let took = started.elapsed().as_secs();
        assert!(shot.as_deref().is_ok_and(|d| d.starts_with("data:image/png;base64,")), "{:?}", shot.err());
        assert!(took < 60, "took {took} s");
        // The picture, to look at: the page's heading and "after" (the script went on after the alert was closed).
        use base64::Engine as _;
        let png = base64::engine::general_purpose::STANDARD.decode(&shot.unwrap()["data:image/png;base64,".len()..]).unwrap();
        std::fs::write(std::env::temp_dir().join("windm-s36.png"), png).unwrap();
        // Save as HTML (and PDF) go the same way through DevTools.
        let work = super::TempDir::new().unwrap();
        let started = std::time::Instant::now();
        let m = crate::cdp::page_mhtml(&super::browser().unwrap(), &work.0.join("profile"), &url, &[]).await.unwrap();
        assert!(m.contains("after") && started.elapsed().as_secs() < 60);
    }

    #[test]
    fn fix_5_11_page_picture_failure_doesnt_say_saved() {
        let e = picture_words("Couldn't save the page as PNG: Edge couldn't save the page. Details are in the Error log.\nEdge didn't finish".into());
        assert_eq!(e, "Couldn't make the page picture: Edge couldn't save the page. Details are in the Error log.\nEdge didn't finish");
        assert_eq!(picture_words("Microsoft Edge wasn't found on this PC".into()), "Microsoft Edge wasn't found on this PC");
    }

    #[test]
    fn giphy_webp_becomes_gif() {
        let (u, n) = gif_version("https://media2.giphy.com/media/v1.abc/2neucQvRXgddx8K5rV/giphy.webp?cid=1&rid=giphy.webp", Some("2neucQvRXgddx8K5rV-giphy.webp".into()));
        assert_eq!(u, "https://media2.giphy.com/media/v1.abc/2neucQvRXgddx8K5rV/giphy.gif?cid=1&rid=giphy.webp");
        assert_eq!(n.as_deref(), Some("2neucQvRXgddx8K5rV-giphy.gif"));
        // Other sites and real GIFs stay as they are.
        assert_eq!(gif_version("https://example.com/a.webp", None).0, "https://example.com/a.webp");
        assert_eq!(gif_version("https://media.giphy.com/media/x/giphy.gif", None).0, "https://media.giphy.com/media/x/giphy.gif");
    }
}
