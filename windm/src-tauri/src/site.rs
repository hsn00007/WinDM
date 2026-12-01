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
        ["chromium", "chromium-browser", "google-chrome"]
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
    let dir = engine.grab_folder("Link Grabber", &site);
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
    let tmp = edge(url, Capture::Png).await?;
    let moved = std::fs::rename(&tmp.file, &path).is_ok() || std::fs::copy(&tmp.file, &path).is_ok();
    drop(tmp);
    if !moved {
        return Err(format!("Couldn't save the page as {}: the file couldn't be put into {}", ext.to_uppercase(), dir.display()));
    }
    if ext == "png" {
        let _ = crop_bottom(&path);
    }
    Ok(path.display().to_string())
}

#[derive(Clone, Copy, PartialEq)]
enum Capture {
    Png,
    /// The page as the browser built it (`--dump-dom`), for Grab SVGs.
    Dom,
}

/// Edge's result in a temporary folder of its own, removed when this is dropped.
struct EdgeOutput {
    work: PathBuf,
    file: PathBuf,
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
    if !cfg!(windows) {
        args.push("--no-sandbox".into()); // development runs on Linux as root only; Edge on Windows keeps its sandbox
    }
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
async fn edge(url: &str, what: Capture) -> Result<EdgeOutput, String> {
    let exe = browser().ok_or("Microsoft Edge wasn't found on this PC")?;
    let ext = match what {
        Capture::Png => "png",
        Capture::Dom => "html",
    };
    let work = std::env::temp_dir().join(format!("WinDM-page-{}", uuid::Uuid::new_v4().simple()));
    std::fs::create_dir_all(&work).map_err(|e| format!("Couldn't make a temporary folder: {e}"))?;
    let mut result = EdgeOutput { file: work.join(format!("page.{ext}")), work, dom: String::new() };
    let profile = result.work.join("profile");
    let mut args: Vec<String> = vec![
        "--headless".into(),
        "--disable-gpu".into(),
        "--hide-scrollbars".into(),
        "--no-first-run".into(),
        "--no-default-browser-check".into(),
        "--disable-extensions".into(),
        format!("--user-data-dir={}", profile.display()),
        "--virtual-time-budget=8000".into(),
    ];
    args.extend(edge_extra_args());
    match what {
        Capture::Png => {
            // A tall window catches the whole page; the empty part below it is cut off afterwards.
            args.push("--window-size=1366,12000".into());
            args.push(format!("--screenshot={}", result.file.display()));
        }
        Capture::Dom => args.push("--dump-dom".into()),
    }
    args.push(crate::media::web_url(url)?.to_string());
    let mut cmd = crate::tools::command(&exe);
    cmd.args(&args);
    let started = std::time::Instant::now();
    let out = tokio::time::timeout(std::time::Duration::from_secs(90), cmd.output()).await;
    let took = started.elapsed().as_secs_f32();
    let ended_well = matches!(&out, Ok(Ok(o)) if o.status.success());
    if what == Capture::Dom {
        if let Ok(Ok(o)) = &out {
            result.dom = String::from_utf8_lossy(&o.stdout).to_string();
        }
        if ended_well && result.dom.contains('<') {
            return Ok(result);
        }
    } else {
        // Edge can finish writing just after its main process ends (only worth waiting for when it ended well).
        for _ in 0..if ended_well { 20 } else { 0 } {
            if result.file.is_file() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(250)).await;
        }
        if result.file.is_file() {
            return Ok(result);
        }
    }
    let command = format!("\"{}\" {}", exe.display(), args.iter().map(|a| if a.contains(' ') { format!("\"{a}\"") } else { a.clone() }).collect::<Vec<_>>().join(" "));
    let detail = match &out {
        Err(_) => "Edge didn't finish within 90 seconds".to_string(),
        Ok(Err(e)) => format!("Edge couldn't start: {e}"),
        Ok(Ok(o)) => {
            let text = format!("{}\n{}", String::from_utf8_lossy(&o.stderr), if what == Capture::Dom { String::new() } else { String::from_utf8_lossy(&o.stdout).to_string() });
            let lines: Vec<&str> = text.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
            let tail = lines[lines.len().saturating_sub(4)..].join(" | ");
            let code = o.status.code().map(|c| c.to_string()).unwrap_or_else(|| "none".into());
            format!("Edge ended with exit code {code} after {took:.1} s and made no file. Edge said: {}", if tail.is_empty() { "nothing" } else { &tail })
        }
    };
    tracing::warn!("edge failed: {detail}. Command: {command}");
    let doing = match what {
        Capture::Png => "save the page as PNG",
        Capture::Dom => "read the page",
    };
    // Plain first line for the screen; Edge's detail and the command under it, for the Error log (#162).
    Err(format!("Couldn't {doing}: Edge couldn't save the page. Details are in the Error log.\n{detail}. Command: {command}"))
}

/// A picture of the page for the Site grabber's preview (a PNG as a data: URL; nothing is saved).
pub async fn page_shot(url: &str) -> Result<String, String> {
    use base64::Engine as _;
    let out = edge(url, Capture::Png).await?;
    let _ = crop_bottom(&out.file);
    let bytes = std::fs::read(&out.file).map_err(|e| e.to_string())?;
    Ok(format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes)))
}

/// Grab SVGs from a link (v1.5): the page as Edge built it (or, without Edge, the page's HTML), its inline
/// `<svg>` drawings and the .svg files it links to. Kept like an extension grab, so it opens the SVG page.
pub async fn grab_svgs(url: &str) -> Result<Value, String> {
    let html = match edge(url, Capture::Dom).await {
        Ok(out) => out.dom.clone(),
        Err(edge_error) => {
            let resp = crate::engine::client().get(url).send().await.map_err(|e| format!("{edge_error} Reading the page's HTML also failed: {e}"))?;
            if !resp.status().is_success() {
                return Err(format!("The site answered {}", resp.status()));
            }
            resp.text().await.map_err(|e| e.to_string())?
        }
    };
    let title = between(&html, "<title", "</title>").map(|t| t.split_once('>').map(|(_, b)| b).unwrap_or(t).trim().to_string()).unwrap_or_default();
    let mut items: Vec<Value> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for svg in inline_svgs(&html) {
        if svg.len() > 2_000_000 || !seen.insert(svg.clone()) {
            continue;
        }
        let n = items.len() + 1;
        items.push(json!({ "name": format!("svg-{n}.svg"), "svg": svg, "source": "inline" }));
    }
    // Linked .svg files (img src, link href, use href, object data)
    let base = url::Url::parse(url).map_err(|e| e.to_string())?;
    let mut linked: Vec<url::Url> = Vec::new();
    for attr in ["src=\"", "href=\"", "data=\""] {
        let mut rest = html.as_str();
        while let Some(i) = rest.find(attr) {
            rest = &rest[i + attr.len()..];
            let Some(end) = rest.find('"') else { break };
            let v = &rest[..end];
            if v.split(['?', '#']).next().unwrap_or("").to_ascii_lowercase().ends_with(".svg") {
                if let Ok(u) = base.join(v) {
                    if matches!(u.scheme(), "http" | "https") && !linked.contains(&u) {
                        linked.push(u);
                    }
                }
            }
        }
    }
    for u in linked.into_iter().take(200) {
        let Ok(resp) = crate::engine::client().get(u.as_str()).send().await else { continue };
        if !resp.status().is_success() {
            continue;
        }
        let Ok(text) = resp.text().await else { continue };
        if !text.contains("<svg") || text.len() > 2_000_000 || !seen.insert(text.clone()) {
            continue;
        }
        let name = u.path_segments().and_then(|mut s| s.next_back().map(str::to_string)).filter(|n| !n.is_empty()).unwrap_or_else(|| format!("svg-{}.svg", items.len() + 1));
        items.push(json!({ "name": name, "svg": text, "source": u.as_str() }));
    }
    if items.is_empty() {
        return Err("No SVGs were found on this page.".into());
    }
    let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0);
    let grab = json!({ "page": url, "title": if title.is_empty() { host_of(url).unwrap_or_default() } else { title }, "items": items, "at": at });
    save_svg_grab(&grab);
    Ok(grab)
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
pub fn saved_sites(engine: &Engine) -> Vec<Value> {
    let mut sites: std::collections::BTreeMap<String, (u64, u64, u64)> = Default::default();
    // GIFs & stickers don't make a site a "saved site" (owner, v1.8 test #79); they have their own page.
    for kind in GRAB_KINDS.into_iter().filter(|k| *k != "GIFs") {
        for row in list_folder_grabs(engine, kind) {
            let e = sites.entry(row["site"].as_str().unwrap_or("").to_string()).or_default();
            e.0 += row["count"].as_u64().unwrap_or(0);
            e.1 += row["size"].as_u64().unwrap_or(0);
            e.2 = e.2.max(row["at"].as_u64().unwrap_or(0));
        }
    }
    for g in list_svg_grabs() {
        let e = sites.entry(g["site"].as_str().unwrap_or("").to_string()).or_default();
        e.2 = e.2.max(g["at"].as_u64().unwrap_or(0));
    }
    let hidden = hidden_sites();
    let mut out: Vec<Value> = sites
        .into_iter()
        .filter(|(site, (_, _, at))| !site.is_empty() && hidden.get(site).map_or(true, |h| at > h))
        .map(|(site, (count, size, at))| json!({ "site": site, "count": count, "size": size, "at": at }))
        .collect();
    out.sort_by(|a, b| b["at"].as_u64().cmp(&a["at"].as_u64()));
    out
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
    let mut out: Vec<Value> = kind_roots(engine, kind)
        .into_iter()
        .flat_map(|root| files_in(&root.join(site)))
        .map(|(p, m)| json!({ "path": p.display().to_string(), "name": p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(), "size": m.len(), "at": ms(&m) }))
        .collect();
    out.sort_by(|a, b| b["at"].as_u64().cmp(&a["at"].as_u64()));
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::gif_version;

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
