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
    // Linux: the messages name the Chrome-type browser used instead of Edge.
    #[cfg(target_os = "linux")]
    return site::save_page(&engine, &url, &format).await.map_err(crate::sys::linux::browser_words);
    #[cfg_attr(target_os = "linux", allow(unreachable_code))]
    site::save_page(&engine, &url, &format).await
}

#[tauri::command]
pub async fn page_shot(url: String) -> Result<String, String> {
    #[cfg(target_os = "linux")]
    return site::page_shot(&url).await.map_err(crate::sys::linux::browser_words);
    #[cfg_attr(target_os = "linux", allow(unreachable_code))]
    site::page_shot(&url).await
}

#[tauri::command]
pub async fn grab_svgs(engine: State<'_, Shared>, url: String) -> Result<serde_json::Value, String> {
    #[cfg(target_os = "linux")]
    let grab = site::grab_svgs(&url).await.map_err(crate::sys::linux::browser_words)?;
    #[cfg(not(target_os = "linux"))]
    let grab = site::grab_svgs(&url).await?;
    *engine.last_svgs.locked() = Some(grab.clone());
    Ok(grab)
}

#[tauri::command]
pub fn saved_sites(engine: State<Shared>, hidden: Option<Vec<serde_json::Value>>) -> Vec<serde_json::Value> {
    site::saved_sites(&engine, &hidden.unwrap_or_default())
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
    let n = site::copy_files_to(&paths, &dir)?;
    picked_folder(std::path::Path::new(&dir));
    Ok(n)
}

/// 5.16 (owner, 2026-12-27 evening): folders the user picked for copies this run (GIFs › Download): their toast's
/// Open folder may open them wherever they are. Only the folder itself, never a file in it (`may_open` still guards
/// every other path).
static PICKED_FOLDERS: std::sync::Mutex<Vec<std::path::PathBuf>> = std::sync::Mutex::new(Vec::new());
fn picked_folder(dir: &std::path::Path) {
    if let Ok(real) = dir.canonicalize() {
        let mut all = PICKED_FOLDERS.lock().unwrap_or_else(|e| e.into_inner());
        if !all.contains(&real) {
            all.push(real);
        }
    }
}
fn is_picked_folder(path: &std::path::Path) -> bool {
    path.is_dir() && path.canonicalize().is_ok_and(|real| PICKED_FOLDERS.lock().unwrap_or_else(|e| e.into_inner()).contains(&real))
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

/// `name` in `dir`, or "stem (1).ext", "stem (2).ext"… when taken ("a (1).tar.gz", fix 3.12).
fn free_path(dir: &std::path::Path, clean: &str) -> std::path::PathBuf {
    let mut path = dir.join(clean);
    let mut n = 1;
    while path.exists() {
        path = dir.join(windm_core::ipc::numbered_name(clean, n));
        n += 1;
    }
    path
}

fn known_kind(kind: &str) -> Result<(), String> {
    if matches!(kind, "SVG Grabber" | "Link Grabber" | "GIFs" | "GIFs & Stickers") { Ok(()) } else { Err("unknown folder".into()) }
}

/// The Site grabber's Save to: why WinDM can't save the picked files in `path`, or None (5.13: the downloads were
/// added and each one failed). Empty = the site's own folder in the download folder, checked in Settings (6.03).
#[tauri::command]
pub fn save_to_problem(path: String) -> Option<String> {
    let dir = std::path::Path::new(path.trim());
    if dir.as_os_str().is_empty() {
        return None;
    }
    if !dir.is_absolute() {
        return Some("Type the folder's whole path, or pick one with Browse.".into());
    }
    engine::folder_problem(dir)
}

/// Which of these names are already in Downloads\<kind>\<site> (File already exists for saved SVGs, owner
/// 2026-11-28 late): name, folder and the "name (1)" a rename would use, like `file_exists`.
#[tauri::command]
pub fn existing_names(engine: State<Shared>, kind: String, site: String, names: Vec<String>, page: Option<String>) -> Result<Vec<serde_json::Value>, String> {
    known_kind(&kind)?;
    let dir = engine.grab_page_folder(&kind, &site, page.as_deref());
    Ok(names
        .iter()
        .map(|n| clean_name(n))
        .filter(|n| dir.join(n).is_file())
        .map(|n| {
            let renamed = free_path(&dir, &n).file_name().map(|x| x.to_string_lossy().to_string()).unwrap_or_default();
            serde_json::json!({ "name": n, "folder": dir.display().to_string(), "renamed": renamed, "category": crate::engine::category_of(&n) })
        })
        .collect())
}

/// Where `save_files` saved: the folder and the names the files really got (5.06: "svg-1.svg saved" was said for a file
/// that became "svg-1 (2).svg").
#[derive(serde::Serialize)]
pub struct Saved {
    folder: String,
    names: Vec<String>,
}

/// Save files into Downloads\<kind>\<site> and return that folder. `on_exists` for a name already there: "rename"
/// (default, "name (1)"), "overwrite" or "skip" (the File already exists answer, owner 2026-11-28 late).
#[tauri::command]
pub fn save_files(engine: State<Shared>, kind: String, site: String, files: Vec<NewFile>, on_exists: Option<String>, page: Option<String>) -> Result<Saved, String> {
    known_kind(&kind)?;
    let dir = engine.grab_page_folder(&kind, &site, page.as_deref());
    let names = write_files(&dir, files, on_exists.as_deref())?;
    Ok(Saved { folder: dir.display().to_string(), names })
}

/// Writes the files; returns the names they got, in order (a skipped file has none).
fn write_files(dir: &std::path::Path, files: Vec<NewFile>, on_exists: Option<&str>) -> Result<Vec<String>, String> {
    use base64::Engine as _;
    // Fix 5: a name this save already wrote is not an "old file": the next file with it gets "name (1)".
    // Part B: the nth file with one name stands for "name (n)", the name the first save gave it, so Overwrite on a
    // repeat save replaces "photo (1).svg" instead of adding "photo (2).svg" each time.
    let mut written = std::collections::HashSet::new();
    let mut seen = std::collections::HashMap::<String, u32>::new();
    let mut names = Vec::new();
    for f in files {
        let clean = clean_name(&f.name);
        let nth = seen.entry(clean.clone()).or_insert(0);
        let target = if *nth == 0 { dir.join(&clean) } else { dir.join(windm_core::ipc::numbered_name(&clean, *nth)) };
        *nth += 1;
        let ours = written.contains(&target);
        let taken = target.exists();
        let path = match on_exists {
            Some("skip") if taken && !ours => continue,
            Some("overwrite") if !ours => target,
            _ => free_path(dir, &clean),
        };
        written.insert(path.clone());
        let bytes = if f.base64 { base64::engine::general_purpose::STANDARD.decode(f.data.as_bytes()).map_err(|e| e.to_string())? } else { f.data.into_bytes() };
        std::fs::write(&path, bytes).map_err(|e| e.to_string())?;
        names.push(path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default());
    }
    Ok(names)
}

/// Downloads\<kind>\<site>, created (Link Grabber saves there by default); with `page` (its address) that page's own
/// folder in it (T-4).
#[tauri::command]
pub fn grab_folder(engine: State<Shared>, kind: String, site: String, page: Option<String>) -> String {
    engine.grab_page_folder(&kind, &site, page.as_deref()).display().to_string()
}

/// Open a folder in File Explorer.
#[tauri::command]
pub fn open_folder(engine: State<Shared>, path: String, reveal: Option<bool>) -> Result<(), String> {
    let p = std::path::Path::new(&path);
    if !engine.may_open(p) && !is_picked_folder(p) {
        return Err("WinDM only opens its own downloads and folders".into());
    }
    engine::open_path(p, shows_in_folder(p, reveal.unwrap_or(false)));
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
pub async fn grab_page(app: tauri::AppHandle, url: String, depth: u32) -> Result<grabber::GrabResult, String> {
    use tauri::Emitter;
    // 5.08: "Pages checked: N, files found: M" while it looks.
    let going = grabber::not_stopped();
    grabber::grab_with(&url, depth.min(2), |pages, files| {
        let _ = app.emit("grab-progress", serde_json::json!({ "pages": pages, "files": files }));
        going()
    })
    .await
}

/// 5.08: Stop on the Site grabber: the grab running now ends and answers with what it found.
#[tauri::command]
pub fn stop_grab() {
    grabber::stop();
}

/// Sizes and categories for links handed over by the browser extension.
#[tauri::command]
pub async fn describe_links(urls: Vec<String>) -> Vec<grabber::GrabbedLink> {
    grabber::describe(urls).await
}

/// "Open folder" / "Show in folder" (`folder`) or "Open": true = show the file selected in its folder (fix 26: both
/// opened the file). A folder opens itself.
fn shows_in_folder(path: &std::path::Path, folder: bool) -> bool {
    folder && !path.is_dir()
}

#[cfg(test)]
mod save_to_tests {
    use super::save_to_problem;

    /// 5.13: a Save to folder WinDM can't save in, or a folder name without its path, started the downloads ("4 files
    /// downloading") and each one failed. Now the folder is checked first.
    #[test]
    fn fix_5_13_a_save_to_folder_windm_cant_save_in_is_refused() {
        let base = crate::test_dir::TempDir::new("windm-5-13");
        let file = base.join("a file, not a folder");
        std::fs::write(&file, b"x").unwrap();
        assert_eq!(save_to_problem("  ".into()), None, "empty: the site's own folder");
        assert!(save_to_problem("pictures".into()).is_some_and(|w| w.contains("whole path")), "a name without its path");
        let blocked = file.join("below");
        assert!(save_to_problem(blocked.to_string_lossy().into()).is_some_and(|w| w.starts_with("WinDM can't save files in this folder")));
        // A good folder, also one made now, is fine, and nothing of the check is left in it.
        let new = base.join("new folder");
        assert_eq!(save_to_problem(new.to_string_lossy().into()), None);
        assert_eq!(std::fs::read_dir(&new).unwrap().count(), 0);
        // A folder without write permission (Linux; skipped when the test runs as root, who may write anyway).
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let locked = base.join("locked");
            std::fs::create_dir_all(&locked).unwrap();
            std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o555)).unwrap();
            if std::fs::write(locked.join("try"), b"").is_err() {
                assert!(save_to_problem(locked.to_string_lossy().into()).is_some(), "folder without permission");
            }
            std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
    }
}

#[cfg(test)]
mod open_tests {
    use super::shows_in_folder;

    /// Fix 26: Show in folder / Open folder on a saved file shows it in its folder instead of opening the file; on a
    /// folder it opens that folder; Open still opens the file. Only the decision is tested: no window opens.
    #[test]
    fn fix_26_show_in_folder_on_a_file_shows_its_folder() {
        let dir = crate::test_dir::TempDir::new("windm-fix26");
        let file = dir.join("photo one.png");
        std::fs::write(&file, b"x").unwrap();
        assert!(shows_in_folder(&file, true), "Show in folder on a file");
        assert!(!shows_in_folder(&dir, true), "Open folder on a folder opens it");
        assert!(!shows_in_folder(&file, false), "Open on a file opens it");
        assert!(shows_in_folder(&dir.join("gone.png"), true), "a file that's gone: its folder");
    }
}

#[cfg(test)]
mod save_tests {
    use super::*;

    fn svg(name: &str, data: &str) -> NewFile {
        NewFile { name: name.into(), data: data.into(), base64: false }
    }

    fn read(dir: &std::path::Path, name: &str) -> Option<String> {
        std::fs::read_to_string(dir.join(name)).ok()
    }

    /// Fix 5: two different files with the same name in one save are both kept, whatever the File already exists
    /// answer; Overwrite and Skip only act on files that were there before.
    #[test]
    fn fix_5_same_names_in_one_save_are_all_kept() {
        for answer in ["overwrite", "skip", "rename"] {
            let dir = crate::test_dir::TempDir::new(&format!("WinDM-save-test-{answer}"));
            std::fs::write(dir.join("old.svg"), "old").unwrap();
            write_files(&dir, vec![svg("photo.svg", "first"), svg("photo.svg", "second"), svg("old.svg", "new")], Some(answer)).unwrap();
            assert_eq!(read(&dir, "photo.svg").as_deref(), Some("first"), "{answer}");
            assert_eq!(read(&dir, "photo (1).svg").as_deref(), Some("second"), "{answer}");
            match answer {
                "overwrite" => assert_eq!(read(&dir, "old.svg").as_deref(), Some("new")),
                "skip" => assert_eq!((read(&dir, "old.svg").as_deref(), read(&dir, "old (1).svg")), (Some("old"), None)),
                _ => assert_eq!((read(&dir, "old.svg").as_deref(), read(&dir, "old (1).svg").as_deref()), (Some("old"), Some("new"))),
            }
        }
    }

    /// Fix 5 (part B): with Overwrite, saving the same two "photo.svg" again replaced photo.svg but added
    /// "photo (2).svg" each time; the second one now replaces "photo (1).svg".
    #[test]
    fn fix_5_a_repeat_save_replaces_name_1() {
        let dir = crate::test_dir::TempDir::new("WinDM-save-test-repeat");
        write_files(&dir, vec![svg("photo.svg", "a1"), svg("photo.svg", "b1")], Some("overwrite")).unwrap();
        let names = write_files(&dir, vec![svg("photo.svg", "a2"), svg("photo.svg", "b2")], Some("overwrite")).unwrap();
        assert_eq!(names, ["photo.svg", "photo (1).svg"]);
        assert_eq!((read(&dir, "photo.svg").as_deref(), read(&dir, "photo (1).svg").as_deref()), (Some("a2"), Some("b2")));
        assert_eq!(std::fs::read_dir(&*dir).unwrap().count(), 2, "no photo (2).svg");
        // Skip on a repeat leaves both.
        assert!(write_files(&dir, vec![svg("photo.svg", "a3"), svg("photo.svg", "b3")], Some("skip")).unwrap().is_empty());
    }

    /// 5.06: saving "svg-1.svg" from Edit SVG said "svg-1.svg saved" when the file became "svg-1 (2).svg".
    #[test]
    fn fix_5_06_a_save_tells_the_names_the_files_got() {
        let dir = crate::test_dir::TempDir::new("WinDM-save-test-names");
        std::fs::write(dir.join("svg-1.svg"), "old").unwrap();
        std::fs::write(dir.join("svg-1 (1).svg"), "old").unwrap();
        assert_eq!(write_files(&dir, vec![svg("svg-1.svg", "new")], Some("rename")).unwrap(), ["svg-1 (2).svg"]);
        assert_eq!(write_files(&dir, vec![svg("svg-1.svg", "newer")], Some("overwrite")).unwrap(), ["svg-1.svg"]);
        assert_eq!(write_files(&dir, vec![svg("svg-1.svg", "x"), svg("b.svg", "b")], Some("skip")).unwrap(), ["b.svg"]);
    }

    /// Fix 3.12: a second "a.tar.gz" in one save is "a (1).tar.gz", not "a.tar (1).gz".
    #[test]
    fn fix_3_12_a_second_tar_gz_is_numbered_before_its_ending() {
        let dir = crate::test_dir::TempDir::new("WinDM-save-test-tgz");
        write_files(&dir, vec![svg("a.tar.gz", "first"), svg("a.tar.gz", "second")], None).unwrap();
        assert_eq!(read(&dir, "a (1).tar.gz").as_deref(), Some("second"));
    }
}

#[cfg(test)]
mod picked_folder_tests {
    /// 5.16: a folder the GIFs were copied into opens (it was refused: "WinDM only opens its own downloads and
    /// folders"); the copies in it and other folders still don't.
    #[test]
    fn fix_5_16_the_picked_copy_folder_may_open() {
        let root = std::env::temp_dir().join(format!("windm-5-16-{}", std::process::id()));
        let (src, dest, other) = (root.join("src"), root.join("picked"), root.join("other"));
        for d in [&src, &dest, &other] {
            std::fs::create_dir_all(d).unwrap();
        }
        std::fs::write(src.join("a.gif"), b"GIF89a").unwrap();
        assert!(!super::is_picked_folder(&dest));
        assert_eq!(super::copy_files_to(vec![src.join("a.gif").display().to_string()], dest.display().to_string()), Ok(1));
        assert!(super::is_picked_folder(&dest));
        assert!(!super::is_picked_folder(&dest.join("a.gif")), "only the folder, not a file in it");
        assert!(!super::is_picked_folder(&other));
        let _ = std::fs::remove_dir_all(&root);
    }
}
