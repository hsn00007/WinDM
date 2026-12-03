//! Commands for videos, music (Spotify) and links (what a link is, where it opens).

use crate::lock::Lock;
use std::path::PathBuf;

use serde::Serialize;
use tauri::State;

use crate::engine::{self, Kind, Shared, Task};
use crate::*;

/// A Spotify song / album / playlist (phase 4).
#[tauri::command]
pub async fn spotify_read(url: String) -> Result<spotify::SpotifyInfo, String> {
    spotify::read(&url).await
}

/// The same song on YouTube Music (same length).
#[tauri::command]
pub async fn spotify_find(artists: String, title: String, duration: f64) -> Result<Option<spotify::Match>, String> {
    spotify::find(&artists, &title, duration).await
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LinkInfo {
    /// The link as WinDM downloads it (v1.6: wrapped links unwrapped, arXiv → the PDF).
    url: String,
    file_name: String,
    size: Option<u64>,
    resumable: bool,
    category: String,
}

#[tauri::command]
pub async fn analyze_video(engine: State<'_, Shared>, url: String) -> Result<media::VideoInfo, String> {
    engine.ensure_tools(&engine::Engine::video_tools(&url, false), None).await?;
    let text = engine.yt_cookies_for(&url);
    let cookies = text.as_deref().and_then(|t| media::CookieFile::new(t, &url));
    media::analyze_video_cached(&url, cookies.as_ref().map(|c| c.path())).await.map_err(|e| {
        if e.starts_with(media::BOT_CHECK) { engine.bot_check_text(text.is_some(), true) } else { e }
    })
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub fn add_media(
    engine: State<Shared>,
    kind: Kind,
    url: String,
    quality: String,
    title: Option<String>,
    thumbnail: Option<String>,
    source: Option<String>,
    directory: Option<String>,
    start: bool,
    queue: Option<String>,
    extras: Option<media::VideoExtras>,
) -> Task {
    let directory = directory.filter(|d| !d.trim().is_empty()).map(PathBuf::from);
    let extras = engine.music_default(&quality, extras.unwrap_or_default());
    engine.add_media(kind, url, quality, title, thumbnail, source, directory, start, queue, extras)
}

#[tauri::command]
pub async fn analyze_playlist(engine: State<'_, Shared>, url: String) -> Result<media::PlaylistInfo, String> {
    engine.ensure_tools(&engine::Engine::video_tools(&url, false), None).await?;
    media::analyze_playlist(&url).await.map_err(|e| if e.starts_with(media::BOT_CHECK) { engine.bot_check_text(false, true) } else { e })
}

/// Download (or re-download, to update) the video and social tools.
#[tauri::command]
pub async fn install_tools(engine: State<'_, Shared>, force: bool) -> Result<tools::ToolsStatus, String> {
    if force && cfg!(windows) {
        for name in ["yt-dlp.exe", "ffmpeg.exe", "ffprobe.exe", "deno.exe"] {
            let _ = std::fs::remove_file(tools::dir().join(name));
        }
    }
    engine.ensure_tools(&[tools::Tool::YtDlp, tools::Tool::Ffmpeg, tools::Tool::Deno], None).await?;
    Ok(tools::status())
}

/// Settings › Video tools › Check tools: each tool's version and whether it starts (`--version`), with the reason
/// when it doesn't.
#[derive(serde::Serialize)]
pub struct ToolCheck {
    tool: &'static str,
    version: Option<String>,
    error: Option<String>,
}

#[tauri::command]
pub async fn check_tools() -> Vec<ToolCheck> {
    let mut out = Vec::new();
    for tool in [tools::Tool::YtDlp, tools::Tool::Ffmpeg, tools::Tool::Deno] {
        let r = tools::version(tool).await;
        out.push(ToolCheck { tool: tool.name(), version: r.as_ref().ok().cloned(), error: r.err() });
    }
    out
}

#[tauri::command]
pub async fn analyze_url(engine: State<'_, Shared>, url: String, confirm_id: Option<String>, file_name: Option<String>) -> Result<LinkInfo, String> {
    // FTP / FTPS / SFTP (Round G): the name from the link; the size shows once it starts (the server may want a
    // sign-in first).
    if crate::remote::is_remote(&url) {
        let file_name = file_name.filter(|n| !n.trim().is_empty()).map(|n| windm_core::ipc::clean_file_name(&n)).unwrap_or_else(|| windm_core::guess_filename(&url));
        return Ok(LinkInfo { category: engine::category_of(&file_name).to_string(), url, file_name, size: None, resumable: true });
    }
    // A browser download waiting in "Download file": ask with the browser's session.
    let session = confirm_id.and_then(|c| engine.pending_sessions.locked().get(&c).cloned());
    let resolved = links::resolve(&url).await?;
    let url = links::drive_direct(&resolved.url).unwrap_or(resolved.url);
    if session.is_none() && links::needs_browser_sign_in(&url).await {
        return Err(format!("{}{}", links::NEEDS_BROWSER, url));
    }
    // In plain words, like the download list (owner, 2026-11-29: Add download showed "http request failed: …").
    let info = match windm_core::probe(&engine::client_with(session.as_ref()), &url).await {
        // The site asks for a sign-in (HTTP 401): the download asks for it when it starts (Round G).
        Err(windm_core::WindmError::BadStatus(s, _)) if s.as_u16() == 401 => windm_core::TargetInfo { total_size: None, supports_range: false, etag: None, last_modified: None, file_name: None, is_html: false },
        r => r.map_err(|e| engine::runners::plain_error(&e, std::time::Duration::ZERO).lines().next().unwrap_or_default().to_string())?,
    };
    // The browser's own file name wins over what the link alone says (owner §20).
    // A browser name without an extension ("download") is a placeholder: the server's own name is better (FEEDBACK #34).
    let file_name = file_name
        .filter(|n| !n.trim().is_empty() && (n.contains('.') || info.file_name.is_none()))
        .or(resolved.file_name)
        .or(info.file_name.clone())
        .map(|n| windm_core::ipc::clean_file_name(&n))
        .unwrap_or_else(|| windm_core::guess_filename(&url));
    Ok(LinkInfo {
        url,
        category: engine::category_of(&file_name).to_string(),
        file_name,
        size: info.total_size,
        resumable: info.supports_range,
    })
}

/// Opens a web link in the default browser (a Drive file that needs the browser's sign-in, FEEDBACK #33).
/// Only http(s) links; the link goes to ShellExecuteW as one string, never through a command line.
#[tauri::command]
pub fn open_in_browser(url: String) -> Result<(), String> {
    let ok = reqwest::Url::parse(&url).is_ok_and(|u| matches!(u.scheme(), "https" | "http"));
    if !ok {
        return Err("Not a web link".into());
    }
    // v1.8 test #54: `explorer.exe <link>` opens the Documents folder on current Windows 11, so the shell's own
    // "open" is used (the default browser), the way Windows opens a link anywhere else.
    #[cfg(windows)]
    {
        use windows::core::{w, HSTRING};
        use windows::Win32::UI::Shell::ShellExecuteW;
        use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
        let r = unsafe { ShellExecuteW(None, w!("open"), &HSTRING::from(url.as_str()), None, None, SW_SHOWNORMAL) };
        if r.0 as isize <= 32 {
            return Err("Couldn't open the browser".into());
        }
    }
    #[cfg(not(windows))]
    std::process::Command::new("xdg-open").arg(&url).spawn().map_err(|e| e.to_string())?;
    Ok(())
}

/// v1.6: a wrapped link (thunder://, flashget://, qqdl://) or an arXiv paper as the link WinDM downloads.
#[tauri::command]
pub async fn resolve_link(url: String) -> Result<serde_json::Value, String> {
    let r = links::resolve(&url).await?;
    Ok(serde_json::json!({ "url": r.url, "fileName": r.file_name }))
}

/// What a copied link points to (owner §4: a website opens in Site grabber, a file in Download file).
/// Returns the server's content type ("text/html", "application/zip"…), or "" when it can't tell.
#[tauri::command]
pub async fn link_type(url: String) -> Result<String, String> {
    let client = engine::client();
    let ct = |r: &reqwest::Response| {
        r.headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .map(|v| v.split(';').next().unwrap_or("").trim().to_ascii_lowercase())
            .unwrap_or_default()
    };
    if let Ok(r) = client.head(&url).send().await {
        if r.status().is_success() {
            return Ok(ct(&r));
        }
    }
    // Some servers refuse HEAD: ask for the first byte only; the body is never read.
    let r = client.get(&url).header(reqwest::header::RANGE, "bytes=0-0").send().await.map_err(|e| e.to_string())?;
    // An error page isn't the link's real type: let the Download file window show the error.
    Ok(if r.status().is_success() { ct(&r) } else { String::new() })
}
