//! Local control port (127.0.0.1:47235, `windm-core::ipc`): the browser
//! extension's native messaging host (`windm-nmhost`) hands captured
//! downloads to the running WinDM here. Ported from WinDM.

use crate::lock::Lock;
use std::path::PathBuf;
use std::time::Duration;

use windm_core::ipc::{MediaFormat, Request, Response, LOCAL_CONTROL_PORT};

/// The id of the download the browser connection follows.
struct Task {
    id: String,
}
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};

use crate::engine::{Shared, Status};

/// The control-port secret: created once, kept in a file only this user can read
/// (`windm_core::ipc::token_path`). The browser helper sends it as its first line.
fn ensure_token() -> Option<String> {
    if let Some(t) = windm_core::ipc::read_token() {
        return Some(t);
    }
    let path = windm_core::ipc::token_path()?;
    std::fs::create_dir_all(path.parent()?).ok()?;
    let token = format!("{}{}", uuid::Uuid::new_v4().simple(), uuid::Uuid::new_v4().simple());
    std::fs::write(&path, &token).ok()?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
    }
    Some(token)
}

pub fn spawn(engine: Shared) {
    let Some(token) = ensure_token() else {
        tracing::warn!("control port not started: couldn't create its secret");
        return;
    };
    tauri::async_runtime::spawn(async move {
        let listener = match TcpListener::bind(("127.0.0.1", LOCAL_CONTROL_PORT)).await {
            Ok(l) => l,
            Err(e) => {
                tracing::warn!("control port unavailable: {e}");
                return;
            }
        };
        while let Ok((stream, _)) = listener.accept().await {
            tauri::async_runtime::spawn(handle(stream, engine.clone(), token.clone()));
        }
    });
}

async fn handle(stream: TcpStream, engine: Shared, token: String) {
    let (read, mut write) = stream.into_split();
    let mut lines = BufReader::new(read).lines();
    // Security: the first line must be Hello with the secret; anything else
    // (another program, a web page posting to 127.0.0.1) is dropped silently.
    let hello = tokio::time::timeout(Duration::from_secs(5), lines.next_line()).await;
    let Ok(Ok(Some(hello))) = hello else { return };
    // Since v1.9.3 (launch review M2) both sides prove they know the secret without sending it.
    if !windm_core::ipc::server_handshake(&hello, &mut lines, &mut write, &token).await {
        return;
    }
    // A helper that never sends its request would hold the connection open forever.
    let Ok(Ok(Some(first))) = tokio::time::timeout(Duration::from_secs(30), lines.next_line()).await else { return };
    // Activity (owner, #144): what the browser extension asked for, with the site only.
    if let Ok(v) = serde_json::from_str::<serde_json::Value>(&first) {
        let kind = v["type"].as_str().unwrap_or("request");
        if !matches!(kind, "ping" | "hello" | "hello_challenge" | "hello_proof") {
            crate::errors::note(&engine.app_handle(), "Browser", v["url"].as_str().unwrap_or(""), &format!("Extension: {kind}"));
        }
    }
    let request: Request = match serde_json::from_str(&first) {
        Ok(r) => r,
        Err(e) => {
            crate::errors::report(&engine.app_handle(), "Browser", "extension", &format!("bad request: {e}"), true);
            let _ = send(&mut write, &Response::Error { id: String::new(), message: format!("bad request: {e}") }).await;
            return;
        }
    };
    match request {
        Request::Hello { .. } | Request::HelloChallenge { .. } | Request::HelloProof { .. } => {}
        Request::Ping => {
            let _ = send(&mut write, &Response::Pong { app: Some("running".into()) }).await;
        }
        Request::Prefs { id, browser } => {
            *ADDON_SEEN.locked() = Some((browser.unwrap_or_else(|| "the browser".into()), crate::engine::now_ms_pub()));
            let s = engine.settings();
            let _ = send(&mut write, &prefs_reply(id, s)).await;
        }
        Request::SetPrefs { id, takeover, skip_sites, types, min_size_kb } => {
            let mut s = engine.settings();
            if let Some(on) = takeover {
                s.browser_takeover = on;
            }
            if let Some(list) = skip_sites {
                s.skip_sites = clean_sites(list);
            }
            if let Some(list) = types {
                s.browser_types = clean_types(list);
            }
            if let Some(kb) = min_size_kb {
                s.browser_min_kb = kb;
            }
            engine.set_settings(s.clone());
            use tauri::Emitter;
            let _ = engine.app_handle().emit("settings-changed", &s);
            let _ = send(&mut write, &prefs_reply(id, s)).await;
        }
        Request::Cancel { id } => engine.pause(&id),
        Request::Grab { id, url, kind } if kind == "torrent" || url.starts_with("magnet:") => {
            // A page can start a .torrent / magnet download without a click. Like file downloads, it waits for the
            // Add torrent window ("Ask before downloading", on by default) instead of joining a swarm by itself
            // (launch review H3).
            if engine.settings().confirm_browser_downloads {
                use tauri::Emitter;
                let app = engine.app_handle();
                let _ = crate::show_main(&app);
                let _ = app.emit("open-torrent", url);
                let _ = send(&mut write, &Response::Accepted { id }).await;
                return;
            }
            let reply = match engine.add_torrent(url.clone(), None, None, None, true).await {
                Ok(_) => Response::Accepted { id },
                Err(message) => {
                    crate::errors::report(&engine.app_handle(), "Torrents", &url, &message, true);
                    Response::Error { id, message }
                }
            };
            let _ = crate::show_main(&engine.app_handle());
            let _ = send(&mut write, &reply).await;
        }
        // The extension pop-up (phase 8): "Open WinDM", "Settings" (› Browser) and "Grab page" (Site grabber).
        Request::Grab { id, url, kind } if matches!(kind.as_str(), "app" | "settings" | "page") => {
            use tauri::Emitter;
            let app = engine.app_handle();
            let _ = crate::show_main(&app);
            match kind.as_str() {
                "settings" => {
                    let _ = app.emit("open-settings", "browser");
                }
                "page" => {
                    let _ = app.emit("open-grab", url);
                }
                _ => {}
            }
            let _ = send(&mut write, &Response::Accepted { id }).await;
        }
        Request::Grab { id, url, .. } => {
            // A video page from the browser: WinDM opens its "Download video"
            // window (quality, folder, queue) for it.
            use tauri::Emitter;
            let app = engine.app_handle();
            let _ = crate::show_main(&app);
            let _ = app.emit("open-video", url);
            let _ = send(&mut write, &Response::Accepted { id }).await;
        }
        Request::Links { id, page, urls, names } => {
            use tauri::Emitter;
            let app = engine.app_handle();
            let _ = crate::show_main(&app);
            let links: Vec<serde_json::Value> = urls
                .iter()
                .enumerate()
                .map(|(i, u)| serde_json::json!({ "url": u, "name": names.get(i).cloned().unwrap_or_default() }))
                .collect();
            let _ = app.emit("open-links", serde_json::json!({ "page": page, "links": links }));
            let _ = send(&mut write, &Response::Accepted { id }).await;
        }
        Request::Formats { id, url, cookies, early, referer, user_agent, headers, full, stream } => {
            crate::media::remember_page(&url, referer.as_deref(), user_agent.as_deref(), None, &headers);
            // T-1: the add-on's second lookup, with youtube.com's cookies after the bot check: kept as soon as it comes
            // (not only once it has its answer), so a quality picked meanwhile, the Download video window's lookup and
            // the started download use them too.
            if let Some(c) = cookies.as_ref().filter(|_| crate::media::is_youtube(&url)) {
                engine.remember_yt_cookies(&url, c.clone());
            }
            // yt-dlp's lookup, as always (also behind a quick answer, NEXT_CHANGES §19 step 2).
            let ytdlp = {
                let (engine, url, cookies) = (engine.clone(), url.clone(), cookies.clone());
                async move {
                    engine.ensure_tools(&crate::engine::Engine::video_tools(&url, false), None).await?;
                    let file = cookies.as_deref().and_then(|t| crate::media::CookieFile::new(t, &url));
                    crate::media::analyze_video_cached(&url, file.as_ref().map(|c| c.path())).await
                }
            };
            // A caught stream list: WinDM reads it itself first (≈ 1 s) and yt-dlp runs behind it; the add-on then
            // asks again with `full` for yt-dlp's answer. Anything unsure gets None here and goes the old way.
            let quick = if stream && !full && engine.settings().fast_quality_list { crate::media::quick_lookup(&url, cookies.as_deref()).await } else { None };
            let fast = quick.is_some();
            let result = match quick {
                Some(info) => {
                    let u = url.clone();
                    tokio::spawn(async move {
                        let _ = crate::media::full_answer(&u, ytdlp).await;
                    });
                    Ok(info)
                }
                None if full => crate::media::full_answer(&url, ytdlp).await,
                None => ytdlp.await,
            };
            let reply = match result {
                Err(e) if e.starts_with(crate::media::BOT_CHECK) => {
                    if cookies.is_none() && engine.settings().youtube_cookies_on_block && crate::media::is_youtube(&url) {
                        engine.asked_yt_cookies(&url); // T-1: the add-on asks again with them
                        Response::NeedsCookies { id }
                    } else {
                        Response::Error { id, message: engine.bot_check_text(cookies.is_some(), false) }
                    }
                }
                Ok(info) => {
                    if let (Some(c), false) = (cookies, fast) {
                        engine.remember_yt_cookies(&url, c); // for this video's download only
                    }
                    Response::Formats {
                    id,
                    title: info.title,
                    thumbnail: info.thumbnail,
                    site: info.site,
                    // video qualities, then the audio choices (best audio and each stream)
                    // The menu's audio row says MP3: its size is the MP3's, from the length (Edge test 2026-11-29).
                    formats: {
                        let mp3 = crate::media::mp3_size(info.duration);
                        info.qualities
                            .into_iter()
                            .filter(|q| q.id != "audio")
                            .chain(info.audios.into_iter().map(|mut a| {
                                a.size = mp3.or(a.size);
                                a
                            }))
                            .map(|q| MediaFormat { id: q.id, label: q.label, size: q.size })
                            .collect()
                    },
                    fast,
                    }
                }
                Err(message) => Response::Error { id, message },
            };
            // Early lookups (page open / hover) fail quietly; the click shows the error.
            if let (false, Response::Error { message, .. }) = (early, &reply) {
                crate::errors::report(&engine.app_handle(), "Video", &url, message, true);
            }
            let _ = send(&mut write, &reply).await;
        }
        Request::Video { id, url, quality, title, thumbnail, site, label, size, streams, cookies, referer, user_agent, headers, formats } => {
            if referer.is_some() {
                crate::media::remember_page(&url, referer.as_deref(), user_agent.as_deref(), title.as_deref(), &headers);
            }
            if let Some(c) = cookies {
                engine.remember_yt_cookies(&url, c);
            }
            // NEXT_CHANGES 22: the add-on's "Download transcript" row: a normal row in the list (owner, 2026-12-28),
            // only the .txt, into WinDM\Video; no window to answer.
            if quality == crate::media::TRANSCRIPT {
                let task = engine.add_media(crate::engine::Kind::Video, url.clone(), quality.clone(), title.clone(), thumbnail.clone(), site.clone(), None, true, None, Default::default());
                use tauri::Emitter;
                let _ = engine.app_handle().emit("windm-added", &task.file_name);
                let _ = send(&mut write, &Response::Accepted { id }).await;
                return;
            }
            // Picked on the page: WinDM shows its confirm window (owner), then the download window.
            let app = engine.app_handle();
            // Only the small Download video window opens (owner: dialogs first).
            // The quality was picked on the page, so it starts at once in the background, hidden until the window
            // is answered (owner, 2026-11-25: "only pre-start the files that are confirmed").
            let extras = crate::media::VideoExtras { streams: Some(streams.clone()).filter(|s| !s.is_empty()), size, ..Default::default() };
            let pre = engine.add_media(crate::engine::Kind::Video, url.clone(), quality.clone(), title.clone(), thumbnail.clone(), site.clone(), None, true, None, extras);
            engine.set_hidden(&pre.id, true);
            let payload = serde_json::json!({ "id": id, "url": url, "quality": quality, "title": title, "thumbnail": thumbnail, "site": site, "label": label, "size": size, "streams": streams, "taskId": pre.id, "folder": pre.path, "formats": formats });
            engine.window_payloads.locked().insert(id.clone(), payload);
            crate::open_small_window(&app, "video", &id, "Download video · WinDM", 580.0, 360.0);
            let _ = send(&mut write, &Response::Accepted { id }).await;
        }
        Request::Svgs { id, page, title, items } => {
            use tauri::Emitter;
            let app = engine.app_handle();
            let grab = serde_json::json!({ "page": page, "title": title, "items": items, "at": crate::engine::now_ms_pub() });
            *engine.last_svgs.locked() = Some(grab.clone());
            crate::site::save_svg_grab(&grab); // kept for the table of past grabs
            let _ = crate::show_main(&app);
            let _ = app.emit("open-svgs", grab);
            let _ = send(&mut write, &Response::Accepted { id }).await;
        }
        Request::Gif { id, url, page, name } => {
            // Saved like any download, into Downloads\GIFs & Stickers\<site>.
            let site = crate::engine::host_of(&page).unwrap_or_else(|| "other".into());
            let dir = engine.grab_folder("GIFs & Stickers", &site);
            let task = engine.add(url, name, Some(dir), None, true, None, None);
            use tauri::Emitter;
            let _ = engine.app_handle().emit("gif-saved", &task.id);
            let _ = send(&mut write, &Response::Accepted { id }).await;
        }
        Request::Download { id: client_id, url, filename, directory: _, connections: _, session } => {
            // Security: a folder sent over the port is never used; downloads go to the
            // download folder or to one the user picks in WinDM's own window.
            let directory: Option<String> = None;
            // v1.6: thunder:// flashget:// qqdl:// links become their real link.
            let url = crate::links::unwrap_or_same(&url);
            // The same link handed over again within a few seconds (a browser retry, its history
            // replayed) follows the download already started instead of opening a second one.
            if let Some(t) = engine.tasks().into_iter().find(|t| t.url == url && crate::engine::now_ms_pub().saturating_sub(t.added_at) < 10_000) {
                let _ = send(&mut write, &Response::Started { id: client_id.clone(), total_size: t.total }).await;
                return;
            }
            let app = engine.app_handle();
            let task_id = if engine.settings().confirm_browser_downloads {
                // "Download file info" window first. The browser drops its own copy
                // once WinDM answers, so answer now and wait for the window.
                let (tx, rx) = tokio::sync::oneshot::channel();
                let confirm_id = uuid::Uuid::new_v4().to_string();
                engine.confirms.locked().insert(confirm_id.clone(), tx);
                // Only the small Download file window opens; WinDM's main window stays where it is.
                // The window gets the name, size and type the browser knows; the cookies stay in
                // WinDM (pending_sessions) and are attached when the download is added.
                let (size, mime) = session.as_ref().map(|s| (s.size, s.mime.clone())).unwrap_or((None, None));
                // FEEDBACK #2: the download starts at once in the background, hidden from the lists until the
                // window is answered (owner, 2026-11-25); Cancel deletes it again.
                if let Some(s) = session.clone() {
                    engine.pending_sessions.locked().insert(confirm_id.clone(), s);
                }
                let pre = engine.add_with_session(url.clone(), filename.clone(), None, true, None, session.clone());
                engine.set_hidden(&pre.id, true);
                engine.window_payloads.locked().insert(confirm_id.clone(), serde_json::json!({ "id": confirm_id, "url": url, "fileName": filename, "size": size, "mime": mime, "taskId": pre.id, "folder": pre.path.parent() }));
                crate::open_small_window(&app, "confirm", &confirm_id, "Download file · WinDM", 580.0, 340.0);
                let _ = send(&mut write, &Response::Started { id: client_id.clone(), total_size: None }).await;
                let answer = rx.await;
                engine.window_payloads.locked().remove(&confirm_id);
                engine.pending_sessions.locked().remove(&confirm_id);
                if engine.task(&pre.id).is_some_and(|t| t.hidden) {
                    engine.remove(&pre.id, true); // the window closed without an answer
                }
                match answer {
                    Ok(Some((task_id, true))) => task_id,
                    Ok(Some(_)) => {
                        let _ = send(&mut write, &Response::Paused { id: client_id }).await; // "Download later"
                        return;
                    }
                    _ => {
                        let _ = send(&mut write, &Response::Error { id: client_id, message: "Cancelled".into() }).await;
                        return;
                    }
                }
            } else {
                // The name is already in the folder and no window is open: ask in a File already exists window of its
                // own, or use the remembered choice (owner, 2026-11-28, pop-ups plan part 4).
                let mut told = false;
                let mut old = None;
                if engine.existing_file(filename.clone(), &url, None).is_some() {
                    // The browser drops its own copy once WinDM answers, so answer now (like the Download file window).
                    let _ = send(&mut write, &Response::Started { id: client_id.clone(), total_size: None }).await;
                    told = true;
                    let choice = match engine.settings().on_file_exists.as_str() {
                        "ask" => {
                            let (tx, rx) = tokio::sync::oneshot::channel();
                            let ask_id = uuid::Uuid::new_v4().to_string();
                            engine.exists_asks.locked().insert(ask_id.clone(), tx);
                            crate::notify::send(&engine.app_handle(), &engine.settings(), crate::notify::Event::NeedsYou, &format!("{} is already in its folder", filename.as_deref().unwrap_or("A file")));
                            let found = engine.existing_file(filename.clone(), &url, None);
                            let name = |p: &std::path::Path| p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                            if let Some((old, free)) = found {
                                engine.window_payloads.locked().insert(
                                    ask_id.clone(),
                                    serde_json::json!({ "id": ask_id, "name": name(&old), "folder": old.parent(), "renamed": name(&free), "category": crate::engine::category_of(&name(&old)) }),
                                );
                            }
                            crate::open_small_window(&app, "exists", &ask_id, "File already exists · WinDM", 500.0, 260.0);
                            let answer = rx.await.unwrap_or_else(|_| "skip".into());
                            engine.window_payloads.locked().remove(&ask_id);
                            answer
                        }
                        other => {
                            // 6.15: Settings says Skip: the main window says so (the browser only gets an error).
                            if other == "skip" {
                                let name = engine.existing_file(filename.clone(), &url, None).and_then(|(old, _)| old.file_name().map(|n| n.to_string_lossy().to_string()));
                                let _ = tauri::Emitter::emit(&app, "windm-skipped", name.unwrap_or_default());
                            }
                            other.to_string()
                        }
                    };
                    if choice == "overwrite" {
                        old = engine.existing_file(filename.clone(), &url, None).map(|(o, _)| o);
                    } else if choice != "rename" {
                        let _ = send(&mut write, &Response::Error { id: client_id, message: "Skipped: the file is already there".into() }).await;
                        return;
                    }
                }
                let task = engine.add_with_session(url, filename, directory.map(PathBuf::from), true, None, session);
                engine.replace_when_done(&task.id, old);
                if engine.settings().show_download_window {
                    crate::open_small_window(&app, "dl", &task.id, &format!("{} · WinDM", task.file_name), 460.0, 440.0);
                }
                if !told {
                    let _ = send(&mut write, &Response::Started { id: client_id.clone(), total_size: None }).await;
                }
                task.id
            };
            let task = Task { id: task_id };
            let mut interval = tokio::time::interval(Duration::from_millis(250));
            loop {
                tokio::select! {
                    _ = interval.tick() => {
                        let Some(t) = engine.task(&task.id) else { break };
                        let (response, terminal) = match t.status {
                            Status::Queued | Status::Downloading => (Response::Progress { id: client_id.clone(), downloaded: t.downloaded, total_size: t.total }, false),
                            Status::Completed | Status::Seeding => (Response::Completed { id: client_id.clone(), path: t.path.display().to_string() }, true),
                            Status::Paused => (Response::Paused { id: client_id.clone() }, true),
                            Status::Failed => (Response::Error { id: client_id.clone(), message: t.error.unwrap_or_default() }, true),
                        };
                        if send(&mut write, &response).await.is_err() || terminal { break; }
                    }
                    line = lines.next_line() => match line {
                        Ok(Some(l)) => if let Ok(Request::Cancel { .. }) = serde_json::from_str::<Request>(&l) { engine.pause(&task.id) },
                        _ => break,
                    }
                }
            }
        }
    }
}

async fn send(write: &mut (impl AsyncWriteExt + Unpin), response: &Response) -> std::io::Result<()> {
    let mut line = serde_json::to_string(response).unwrap_or_default();
    line.push('\n');
    write.write_all(line.as_bytes()).await?;
    write.flush().await
}

/// When the add-on last asked for its settings, and from which browser (Settings › Browser shows "Connected in Edge").
pub static ADDON_SEEN: std::sync::Mutex<Option<(String, u64)>> = std::sync::Mutex::new(None);

/// Sites to skip as plain host names: lower case, no scheme, path or leading "*." / ".", no doubles.
/// The add-on's settings as WinDM keeps them (Settings › Browser).
fn prefs_reply(id: String, s: crate::engine::Settings) -> Response {
    Response::Prefs { id, takeover: s.browser_takeover, video_button: s.video_button, skip_sites: s.skip_sites, types: s.browser_types, min_size_kb: s.browser_min_kb }
}

/// "ZIP, .exe *.mp4" → ["zip", "exe", "mp4"]: file extensions in small letters, each once.
pub fn clean_types(list: Vec<String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for word in list.iter().flat_map(|w| w.split(|c: char| c.is_whitespace() || c == ',' || c == ';')) {
        let t = word.trim().trim_start_matches('*').trim_start_matches('.').to_lowercase();
        if !t.is_empty() && t.len() <= 8 && t.chars().all(|c| c.is_ascii_alphanumeric()) && !out.contains(&t) {
            out.push(t);
        }
    }
    out
}

pub fn clean_sites(list: Vec<String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for raw in list {
        let mut h = raw.trim().to_lowercase();
        if let Some(i) = h.find("://") {
            h = h[i + 3..].to_string();
        }
        let h = h.split(['/', '?', '#']).next().unwrap_or("");
        // 6.09: links are matched by host name only, so a user name or a port never matched: drop them.
        let h = h.rsplit('@').next().unwrap_or("");
        let h = if h.starts_with('[') { h.split_inclusive(']').next().unwrap_or("") } else { h.split(':').next().unwrap_or("") };
        let h = h.trim_start_matches("*.").trim_start_matches('.').to_string();
        if !h.is_empty() && !h.contains(char::is_whitespace) && !out.contains(&h) {
            out.push(h);
        }
    }
    out
}

#[cfg(test)]
mod site_tests {
    /// A-3 / REVIEW test place 3: the same cases as the screen's `siteNames` (windm/test/twins.json, run by `npm test`).
    #[test]
    fn same_cases_as_the_screen() {
        let t: serde_json::Value = serde_json::from_str(include_str!("../../test/twins.json")).unwrap();
        for case in t["siteNames"].as_array().unwrap() {
            let (input, want) = (case[0].as_str().unwrap(), case[1].as_array().unwrap());
            let want: Vec<&str> = want.iter().map(|w| w.as_str().unwrap()).collect();
            assert_eq!(super::clean_sites(vec![input.into()]), want, "{input:?}");
        }
    }

    #[test]
    fn sites_are_plain_host_names() {
        let got = super::clean_sites(vec!["https://Example.com/a?b".into(), "*.cdn.example.net".into(), "example.com".into(), "  ".into()]);
        assert_eq!(got, vec!["example.com".to_string(), "cdn.example.net".to_string()]);
    }

    /// 6.09: links are matched by host name (WinDM's copied links, the add-on's skipped sites), so a port or a user
    /// name kept in the list never matched.
    #[test]
    fn fix_6_09_sites_lose_their_port_and_user_name() {
        let got = super::clean_sites(vec!["127.0.0.1:8791".into(), "http://user@site.com:8080/x".into(), "localhost:99".into(), "[::1]:8080".into(), "site.com".into()]);
        assert_eq!(got, vec!["127.0.0.1", "site.com", "localhost", "[::1]"]);
    }

    #[test]
    fn file_types_are_plain_extensions() {
        let got = super::clean_types(vec!["ZIP, .exe *.mp4".into(), "zip".into(), "not a/type".into(), "tar.gz".into()]);
        assert_eq!(got, vec!["zip", "exe", "mp4", "not"]);
    }
}
