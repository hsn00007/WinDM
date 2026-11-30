//! Commands for the Site grabber: pages, SVGs, GIFs and saved sites.

use crate::lock::Lock;
use tauri::State;

use crate::engine::{self, Shared};
use crate::*;

#[tauri::command]
pub fn list_folder_grabs(engine: State<Shared>, kind: String) -> Vec<serde_json::Value> {
    if !matches!(kind.as_str(), "Link Grabber" | "SVG Grabber" | "GIFs") {
        return vec![];
    }
    site::list_folder_grabs(&engine, &kind)
}

#[tauri::command]
pub fn list_grab_files(engine: State<Shared>, kind: String, site: String) -> Result<Vec<serde_json::Value>, String> {
    if !matches!(kind.as_str(), "Link Grabber" | "SVG Grabber" | "GIFs") {
        return Err("unknown folder".into());
    }
    site::list_grab_files(&engine, &kind, &site)
}

#[tauri::command]
pub fn list_svg_grabs() -> Vec<serde_json::Value> {
    site::list_svg_grabs()
}

#[tauri::command]
pub fn get_svg_grab(id: String) -> Result<serde_json::Value, String> {
    site::get_svg_grab(&id)
}

#[tauri::command]
pub fn delete_svg_grab(id: String) -> Result<(), String> {
    site::delete_svg_grab(&id)
}

#[tauri::command]
pub async fn save_page(engine: State<'_, Shared>, url: String, format: String) -> Result<String, String> {
    site::save_page(&engine, &url, &format).await
}

#[tauri::command]
pub async fn page_shot(url: String) -> Result<String, String> {
    site::page_shot(&url).await
}

#[tauri::command]
pub async fn grab_svgs(engine: State<'_, Shared>, url: String) -> Result<serde_json::Value, String> {
    let grab = site::grab_svgs(&url).await?;
    *engine.last_svgs.locked() = Some(grab.clone());
    Ok(grab)
}

#[tauri::command]
pub fn saved_sites(engine: State<Shared>) -> Vec<serde_json::Value> {
    site::saved_sites(&engine)
}

#[tauri::command]
pub fn site_files(engine: State<Shared>, site: String) -> Result<Vec<serde_json::Value>, String> {
    site::site_files(&engine, &site)
}

#[tauri::command]
pub fn hide_site(site: String) -> Result<(), String> {
    site::hide_site(&site)
}

#[tauri::command]
pub async fn copy_files(paths: Vec<String>) -> Result<(), String> {
    site::copy_files(&paths).await
}

#[tauri::command]
pub fn copy_files_to(paths: Vec<String>, dir: String) -> Result<usize, String> {
    site::copy_files_to(&paths, &dir)
}

/// The last SVGs the extension sent (SVG grabber page).
#[tauri::command]
pub fn last_svgs(engine: State<Shared>) -> Option<serde_json::Value> {
    engine.last_svgs.locked().clone()
}

/// A file made in WinDM (SVG, PNG, WebP…): text, or base64 for binary data.
#[derive(serde::Deserialize)]
pub struct NewFile {
    name: String,
    data: String,
    #[serde(default)]
    base64: bool,
}

fn clean_name(name: &str) -> String {
    name.chars().map(|c| if r#"<>:"/\\|?*"#.contains(c) || c.is_control() { '_' } else { c }).collect()
}

/// `name` in `dir`, or "stem (1).ext", "stem (2).ext"… when taken.
fn free_path(dir: &std::path::Path, clean: &str) -> std::path::PathBuf {
    let (stem, ext) = match clean.rsplit_once('.') {
        Some((a, b)) if !a.is_empty() => (a.to_string(), format!(".{b}")),
        _ => (clean.to_string(), String::new()),
    };
    let mut path = dir.join(clean);
    let mut n = 1;
    while path.exists() {
        path = dir.join(format!("{stem} ({n}){ext}"));
        n += 1;
    }
    path
}

fn known_kind(kind: &str) -> Result<(), String> {
    if matches!(kind, "SVG Grabber" | "Link Grabber" | "GIFs" | "GIFs & Stickers") { Ok(()) } else { Err("unknown folder".into()) }
}

/// Which of these names are already in Downloads\<kind>\<site> (File already exists for saved SVGs, owner
/// 2026-11-28 late): name, folder and the "name (1)" a rename would use, like `file_exists`.
#[tauri::command]
pub fn existing_names(engine: State<Shared>, kind: String, site: String, names: Vec<String>) -> Result<Vec<serde_json::Value>, String> {
    known_kind(&kind)?;
    let dir = engine.grab_folder(&kind, &site);
    Ok(names
        .iter()
        .map(|n| clean_name(n))
        .filter(|n| dir.join(n).is_file())
        .map(|n| {
            let renamed = free_path(&dir, &n).file_name().map(|x| x.to_string_lossy().to_string()).unwrap_or_default();
            serde_json::json!({ "name": n, "folder": dir.display().to_string(), "renamed": renamed })
        })
        .collect())
}

/// Save files into Downloads\<kind>\<site> and return that folder. `on_exists` for a name already there: "rename"
/// (default, "name (1)"), "overwrite" or "skip" (the File already exists answer, owner 2026-11-28 late).
#[tauri::command]
pub fn save_files(engine: State<Shared>, kind: String, site: String, files: Vec<NewFile>, on_exists: Option<String>) -> Result<String, String> {
    use base64::Engine as _;
    known_kind(&kind)?;
    let dir = engine.grab_folder(&kind, &site);
    for f in files {
        let clean = clean_name(&f.name);
        let taken = dir.join(&clean).exists();
        let path = match on_exists.as_deref() {
            Some("skip") if taken => continue,
            Some("overwrite") => dir.join(&clean),
            _ => free_path(&dir, &clean),
        };
        let bytes = if f.base64 { base64::engine::general_purpose::STANDARD.decode(f.data.as_bytes()).map_err(|e| e.to_string())? } else { f.data.into_bytes() };
        std::fs::write(&path, bytes).map_err(|e| e.to_string())?;
    }
    Ok(dir.display().to_string())
}

/// Downloads\<kind>\<site>, created (Link Grabber saves there by default).
#[tauri::command]
pub fn grab_folder(engine: State<Shared>, kind: String, site: String) -> String {
    engine.grab_folder(&kind, &site).display().to_string()
}

/// Open a folder in File Explorer.
#[tauri::command]
pub fn open_folder(engine: State<Shared>, path: String) -> Result<(), String> {
    let p = std::path::Path::new(&path);
    if !engine.may_open(p) {
        return Err("WinDM only opens its own downloads and folders".into());
    }
    engine::open_path(p, false);
    Ok(())
}

/// Where GIFs are saved: WinDM\Site grabber\GIFs & stickers (owner, 2026-11-28), and the older WinDM\GIFs and
/// Downloads\GIFs & Stickers (old files stay where they are).
pub fn gif_roots(engine: &Shared) -> Vec<std::path::PathBuf> {
    let mut roots = site::kind_roots(engine, "GIFs");
    roots.push(engine.settings().download_dir.join("GIFs & Stickers"));
    roots
}

/// Saved GIFs and stickers (WinDM\GIFs\<site>\…), newest first.
#[tauri::command]
pub fn list_gifs(engine: State<Shared>) -> Vec<serde_json::Value> {
    let mut out = Vec::new();
    for site in gif_roots(&engine).iter().flat_map(|root| std::fs::read_dir(root).into_iter().flatten().flatten()).filter(|e| e.path().is_dir()) {
        for f in std::fs::read_dir(site.path()).into_iter().flatten().flatten() {
            let p = f.path();
            let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
            if !matches!(ext.as_str(), "gif" | "webp" | "png" | "apng" | "jpg" | "jpeg" | "mp4" | "webm") {
                continue;
            }
            let meta = f.metadata().ok();
            out.push(serde_json::json!({
                "path": p.display().to_string(),
                "name": p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(),
                "site": site.file_name().to_string_lossy(),
                "size": meta.as_ref().map(|m| m.len()).unwrap_or(0),
                "modified": meta.and_then(|m| m.modified().ok()).and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_millis() as u64).unwrap_or(0),
            }));
        }
    }
    out.sort_by(|a, b| b["modified"].as_u64().cmp(&a["modified"].as_u64()));
    out
}

/// A saved GIF/sticker as a data URL for the gallery (only files in the GIFs & Stickers folder).
#[tauri::command]
pub fn read_media(engine: State<Shared>, path: String) -> Result<String, String> {
    use base64::Engine as _;
    let p = std::path::PathBuf::from(&path).canonicalize().map_err(|e| e.to_string())?;
    // Only files WinDM saved in its grab folders (GIFs, Link Grabber, SVG Grabber), for previews.
    let mut roots: Vec<std::path::PathBuf> = gif_roots(&engine);
    roots.extend(site::GRAB_KINDS.iter().flat_map(|k| site::kind_roots(&engine, k)));
    if !roots.iter().filter_map(|r| r.canonicalize().ok()).any(|r| p.starts_with(r)) {
        return Err("not a saved grab".into());
    }
    let bytes = std::fs::read(&p).map_err(|e| e.to_string())?;
    if bytes.len() > 40 * 1024 * 1024 {
        return Err("too big to show".into());
    }
    let mime = match p.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase().as_str() {
        "gif" => "image/gif",
        "webp" => "image/webp",
        "png" | "apng" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "svg" => "image/svg+xml",
        "pdf" => "application/pdf", // saved site preview (v1.8 test #76)
        _ => "application/octet-stream",
    };
    Ok(format!("data:{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes)))
}

/// Page grabber: the files linked from a page (and its same-site pages up to `depth`).
#[tauri::command]
pub async fn grab_page(url: String, depth: u32) -> Result<grabber::GrabResult, String> {
    grabber::grab(&url, depth.min(2)).await
}

/// Sizes and categories for links handed over by the browser extension.
#[tauri::command]
pub async fn describe_links(urls: Vec<String>) -> Vec<grabber::GrabbedLink> {
    grabber::describe(urls).await
}
