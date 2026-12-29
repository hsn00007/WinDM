//! The runners: one per kind of download (file, video / music), then `finish` and what runs after a download.

use crate::lock::Lock;
use super::*;

impl Engine {
    pub(super) async fn run(self: Arc<Self>, task: Task, cancel: CancellationToken) {
        // Fix 14: "My own proxy" with an empty or wrong address stops the download with a clear error, before anything
        // goes out (it used to go out without the proxy, without a word).
        if let Some(why) = proxy_stop_message() {
            return self.finish(&task.id, Err(why));
        }
        if task.kind != Kind::File {
            return self.run_media(task, cancel).await;
        }
        if crate::remote::is_remote(&task.url) {
            return self.run_remote(task, cancel).await; // FTP / FTPS / SFTP (Round G)
        }
        let id = task.id.clone();
        let mut opts = DownloadOptions::default();
        opts.max_connections = task.connections;
        opts.retry_for = Duration::from_secs(self.settings().retry_minutes.max(1) * 60);
        opts.idle_timeout = Duration::from_secs(self.settings().server_wait_secs.clamp(5, 600));
        opts.rate_limiter = Some(self.limiter.clone());
        opts.task_limiter = Some(self.task_limiter(&task));
        opts.on_wait = Some(self.wait_hook(&id));
        opts.servers = Some(self.servers.clone());
        opts.on_server_busy = Some(self.busy_hook(&id));

        let result = match task.path.parent().map(std::fs::create_dir_all).transpose() {
            Err(e) => Err(format!("Couldn't create the folder: {e}")),
            Ok(_) => {
                let (tx, mut rx) = tokio::sync::watch::channel((0u64, None::<u64>));
                let progress_engine = self.clone();
                let progress_id = id.clone();
                let progress = tokio::spawn(async move {
                    let mut last: Option<(Instant, u64)> = None;
                    while rx.changed().await.is_ok() {
                        let (done, total) = *rx.borrow();
                        let mut tasks = progress_engine.tasks.locked();
                        if let Some(t) = tasks.iter_mut().find(|t| t.id == progress_id) {
                            let now = Instant::now();
                            match last {
                                Some((t0, d0)) if now.duration_since(t0) >= Duration::from_millis(500) => {
                                    let dt = now.duration_since(t0).as_secs_f64();
                                    t.speed = done.saturating_sub(d0) as f64 / dt;
                                    last = Some((now, done));
                                }
                                None => last = Some((now, done)),
                                _ => {}
                            }
                            if done > t.downloaded && t.stage.as_deref().is_some_and(|s| s == "Connecting" || is_waiting(s) || s == CHANGED) {
                                t.stage = None; // bytes are arriving
                            }
                            t.downloaded = done;
                            t.total = total;
                        }
                    }
                });
                let session = progress_engine_session(&self, &id);
                let login = self.login_for(&id);
                // The Sign in window's login wins over one written in the link (it answers a refused one).
                let link = match (&login, url::Url::parse(&task.url)) {
                    (Some(_), Ok(mut u)) if !u.username().is_empty() => {
                        let _ = u.set_username("");
                        let _ = u.set_password(None);
                        u.to_string()
                    }
                    _ => task.url.clone(),
                };
                let client = client_with_login(session.as_ref(), login);
                let mut r = download(&client, &link, &task.path, &opts, cancel.clone(), Some(tx.clone())).await;
                if matches!(r, Err(windm_core::WindmError::ContentChanged)) {
                    // Owner (FEEDBACK #46): another size on the server = another file; start over by itself and say so.
                    remove_part(&task.path);
                    self.update(&id, |t| {
                        t.stage = Some(CHANGED.into());
                        t.downloaded = 0;
                    });
                    r = download(&client, &link, &task.path, &opts, cancel.clone(), Some(tx.clone())).await;
                }
                // Drive sent a web page where the file should be (FEEDBACK #175): its virus-scan page has a Download
                // link of its own (with a uuid), which is tried once; its limit page says why, in Drive's words.
                let mut drive_says = None;
                let mut drive_page_title: Option<String> = None;
                if matches!(r, Err(windm_core::WindmError::WebPage)) {
                    match crate::links::drive_page(&client, &task.url).await {
                        crate::links::DrivePage::Link(link) if link != task.url => {
                            self.update(&id, |t| t.url = link.clone());
                            r = download(&client, &link, &task.path, &opts, cancel, Some(tx)).await;
                        }
                        crate::links::DrivePage::Says(text) => drive_says = Some(text),
                        crate::links::DrivePage::Titled(title) => drive_page_title = Some(title),
                        _ => {}
                    }
                }
                progress.abort();
                // The site asks for a user name and password (HTTP 401): the Sign in window (Round G).
                let wants_login = matches!(&r, Err(windm_core::WindmError::BadStatus(s, _)) if s.as_u16() == 401);
                if wants_login {
                    self.site_wants_login(&task);
                }
                // A failed download that can't go on (no byte ranges, or the link is gone) has no use for its part
                // file: delete it now (owner, FEEDBACK #174). One that can go on keeps it for Retry.
                if r.as_ref().err().is_some_and(|e| cannot_continue(e, &task.path)) {
                    remove_part(&task.path);
                    self.update(&id, |t| t.downloaded = 0);
                }
                r.map_err(|e| match (e, drive_says) {
                    (windm_core::WindmError::WebPage, Some(text)) => format!("Google Drive says: {text} What's downloaded so far is kept: use Retry later."),
                    (windm_core::WindmError::WebPage, None) if drive_page_title.is_some() => format!(
                        "Google Drive sent its page \"{}\" instead of the file. What's downloaded so far is kept: use Retry later, or open the link in your browser.",
                        drive_page_title.as_deref().unwrap_or_default()
                    ),
                    (windm_core::WindmError::WebPage, None) => "The site sent a web page instead of the file (a sign-in, warning or download-limit page). What's downloaded so far is kept: use Retry later, or start this download from your browser.".into(),
                    (windm_core::WindmError::BadStatus(s, _), _) if s.as_u16() == 401 => {
                        format!("{} asks for a user name and password. Use Retry to sign in.", host_of(&task.url).unwrap_or_default())
                    }
                    (e, _) => plain_error(&e, opts.retry_for),
                })
            }
        };

        self.finish_checked(&id, result.map(|o| o == DownloadOutcome::Completed)).await;
    }

    /// [`finish`](Self::finish) for a file, after its checksum (when one was given) is checked: a wrong checksum is a
    /// failed download, so "Download complete" never shows first (S-5), and a bad file never replaces the old one
    /// (Overwrite). The match is noted under the download ("SHA-256 checksum matches").
    pub(super) async fn finish_checked(self: &Arc<Self>, id: &str, result: Result<bool, String>) {
        let result = match (result, self.task(id)) {
            (Ok(true), Some(t)) if t.kind == Kind::File && not_a_file(&t.path).is_none() && t.checksum.is_some() => {
                self.update(id, |x| x.stage = Some("Checking checksum".into()));
                let (p, expected) = (t.path.clone(), t.checksum.clone().unwrap_or_default());
                match tauri::async_runtime::spawn_blocking(move || crate::post::verify_checksum(&p, &expected)).await.unwrap_or_else(|e| Err(e.to_string())) {
                    Ok(algo) => {
                        self.update(id, |x| x.post = Some(format!("{algo} checksum matches")));
                        Ok(true)
                    }
                    Err(e) => Err(e),
                }
            }
            (r, _) => r,
        };
        self.finish(id, result);
    }

    pub(super) async fn run_media(self: Arc<Self>, task: Task, cancel: CancellationToken) {
        use crate::media::{self, Event};
        use crate::tools::Tool;
        let id = task.id.clone();
        let needed_tools = Self::video_tools(&task.url, true);
        let needed: &[Tool] = &needed_tools;
        // #25: what the page sent with a caught video, kept with the download (Retry, resume after a restart).
        let kept_cookies = self.restore_page_session(&task);
        let cookie_text = self.yt_cookies_for(&task.url).or(kept_cookies);
        let quality = task.quality.clone().unwrap_or_else(|| "best".into());
        let link = task.url.clone();
        let result = async {
            // Pause while the video tools come in stops the wait (the run counts as paused below); the tools'
            // half download is kept and continues on the next try.
            tokio::select! {
                r = self.ensure_tools(needed, Some(&id)) => r?,
                _ = cancel.cancelled() => return Ok(()),
            }
            std::fs::create_dir_all(&task.path).map_err(|e| format!("Couldn't create the folder: {e}"))?;
            if task.kind != Kind::Video {
                return Err("Photo posts aren't supported any more. Paste the link again to save its video.".to_string());
            }
            // T-15: everything was downloaded and only the join failed: join again from the saved files, no new lookup.
            if let Some(r) = self.join_saved(&task, &cancel).await {
                return r;
            }
            // Keep the last progress on screen while yt-dlp starts again (it
            // continues its .part files and then reports real progress).
            self.update(&id, |t| t.stage = Some("Connecting".into()));
            let emit = |ev: Event| {
                self.update(&id, |t| match ev {
                    Event::Progress { downloaded, total, speed } => {
                        t.downloaded = downloaded;
                        t.total = total;
                        t.speed = speed;
                    }
                    Event::Stage(s) => t.stage = Some(s),
                    Event::File(p) => {
                        t.file_name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                        t.path = p;
                    }
                })
            };
            // NEXT_CHANGES 22: the add-on's "Download transcript" row: only "<video name>.txt", no video.
            if quality == media::TRANSCRIPT {
                let cookies = cookie_text.as_deref().and_then(|t| media::CookieFile::new(t, &task.url));
                let cookies = cookies.as_ref().map(|c| c.path());
                let info_cache = data_dir().join("cache").join(format!("{id}.info.json"));
                media::prime_info_cache(&task.url, &info_cache);
                let info = media::info_json(&task.url, &info_cache, cookies).await?;
                let name = match task.video_name.clone() {
                    Some(n) => n,
                    None => {
                        let n = media::free_stem(&task.path, &media::video_base(Some(&info), task.number, None).unwrap_or_else(|| "video".into()), "txt");
                        self.update(&id, |t| t.video_name = Some(n.clone()));
                        n
                    }
                };
                let out = task.path.join(format!("{name}.txt"));
                emit(Event::Stage("Saving transcript".into()));
                let work = data_dir().join("cache").join(format!("transcript-{id}"));
                media::save_transcript(&task.url, &info, &out, &work, cookies, cancel.clone()).await?;
                let _ = std::fs::remove_file(&info_cache);
                let size = out.metadata().map(|m| m.len()).unwrap_or(0);
                emit(Event::Progress { downloaded: size, total: Some(size), speed: 0.0 });
                emit(Event::File(out));
                return Ok(());
            }
            if let Some(streams) = task.streams.as_ref().filter(|s| !s.is_empty()) {
                let total = task.total;
                let ext = if quality.starts_with("audio") { "m4a" } else { "mp4" };
                // WinDM's own engine first (resumable, Round M3); FFmpeg reading the links itself is the fallback.
                match self.run_streams_direct(&task, streams, ext, &cancel).await {
                    // Failed before any data arrived (a server that refuses WinDM's requests): FFmpeg tries, as before.
                    Some(Err(_)) if !cancel.is_cancelled() && self.task(&id).is_none_or(|t| t.downloaded == 0) => {
                        remove_video_work(&task.path, &task.id);
                    }
                    Some(r) => return r,
                    None => {}
                }
                return media::run_streams(streams, &task.path, &task.file_name, ext, total, cancel.clone(), emit).await;
            }
            let info_cache = data_dir().join("cache").join(format!("{id}.info.json"));
            let cookies = cookie_text.as_deref().and_then(|t| media::CookieFile::new(t, &task.url));
            let mut task = task;
            // Quick list (NEXT_CHANGES §19 step 2): the qualities came from WinDM's own read of the stream list and
            // yt-dlp's answer isn't in yet. WinDM's own engine downloads the picked streams at once; when that gets
            // no bytes, the site is remembered and the old yt-dlp way below takes over by itself.
            let quick_ok = task.clip.is_none() && task.subs.is_none() && matches!(task.format.as_deref(), None | Some("mp4")) && !quality.starts_with("audio");
            if let (true, true, Some(quick)) = (quick_ok, self.settings().fast_quality_list, media::quick_info(&task.url)) {
                let mut info = (*quick).clone();
                if let (Some(text), Some(list)) = (cookie_text.as_deref(), info["formats"].as_array_mut()) {
                    for f in list.iter_mut().filter(|f| f["cookies"].is_null()) {
                        if let Some(c) = f["url"].as_str().and_then(|u| media::cookie_field(text, u)) {
                            f["cookies"] = c.into();
                        }
                    }
                }
                if task.video_name.is_none() {
                    if let Some(base) = media::video_base(Some(&info), task.number, None) {
                        let name = media::free_stem(&task.path, &base, "mp4");
                        self.update(&id, |t| t.video_name = Some(name.clone()));
                        task.video_name = Some(name);
                    }
                }
                match self.run_video_direct_with(&task, &quality, &info, None, &cancel).await {
                    Some(Ok(())) => return Ok(()),
                    _ if cancel.is_cancelled() => return Ok(()),
                    Some(Err(e)) if self.task(&id).is_some_and(|t| t.downloaded > 0) => return Err(e),
                    // No stream of the quick list fits this pick (not the site's fault): the old way, nothing remembered.
                    None => {}
                    Some(Err(e)) => {
                        // Remembered only when the server refused or sent something else; a lost connection (no network
                        // for a moment) isn't the site's fault. Either way the old way takes over now.
                        let refused = !(e.starts_with("http request failed") || e.contains("connection stayed down") || e.starts_with("io error"));
                        if refused {
                            media::quick_failed(&task.url);
                        }
                        remove_video_work(&task.path, &id);
                        self.update(&id, |t| {
                            t.stage = Some("Connecting".into());
                            t.downloaded = 0;
                            t.total = None;
                        });
                    }
                }
            }
            // FEEDBACK #17: start from the lookup the window already made.
            media::prime_info_cache(&task.url, &info_cache);
            // One name for both ways of downloading (owner, 2026-11-28): the one File already exists settled, or on
            // the first run "Title [id]" (+ " (1)" when that's already in the folder). Kept for Resume.
            if task.video_name.is_none() {
                if let Some(ext) = media::video_ext(&quality, task.format.as_deref()) {
                    let info = if task.song.is_some() { None } else { media::info_json(&task.url, &info_cache, cookies.as_ref().map(|c| c.path())).await.ok() };
                    if let Some(base) = media::video_base(info.as_ref(), task.number, task.song.as_ref()) {
                        let name = media::free_stem(&task.path, &base, ext);
                        self.update(&id, |t| t.video_name = Some(name.clone()));
                        task.video_name = Some(name);
                    }
                }
            }
            let extras = media::VideoExtras { clip: task.clip.clone(), subs: task.subs.clone(), format: task.format.clone(), streams: None, size: task.total.filter(|_| task.clip.is_none()), number: task.number, song: task.song.clone(), name: task.video_name.clone(), overwrite: false, transcript: false, tags: self.settings().cover_tags };
            // FEEDBACK #18: plain video + audio streams with WinDM's own engine (several connections each).
            // (Not for a server that lets only a browser in: WinDM's own requests would be refused; yt-dlp acts like Chrome.)
            let plain = task.clip.is_none() && task.subs.is_none() && matches!(task.format.as_deref(), None | Some("mp4")) && !media::needs_chrome(&task.url);
            if plain {
                if let Some(r) = self.run_video_direct(&task, &quality, &info_cache, cookies.as_ref().map(|c| c.path()), &cancel).await {
                    return r;
                }
            }
            // Only yt-dlp gets its own part of the limit; WinDM's own engine above shares the file limiter. Reserving it
            // for every video left files and direct videos 512 B/s (v1.8 test #61).
            let limit = self.video_share(&id, task.speed_limit_kbps * 1024);
            let work = video_work_dir(&task.path, &id).map_err(|e| format!("Couldn't create the folder: {e}"))?;
            let run = || media::run_video(&task.url, &quality, &extras, &task.path, &work, limit, &info_cache, cookies.as_ref().map(|c| c.path()), cancel.clone(), &emit);
            let mut result = run().await;
            // YouTube changed and the error says a newer yt-dlp may fix it: update yt-dlp (at most once a day) and try
            // once more (owner, 2026-11-30).
            if let Err(e) = &result {
                if !cancel.is_cancelled() && media::is_youtube(&task.url) && media::newer_ytdlp_may_fix(e) {
                    emit(media::Event::Stage("Updating yt-dlp".into()));
                    if self.update_ytdlp_after_failure(&id).await && !cancel.is_cancelled() {
                        emit(media::Event::Stage("Connecting".into()));
                        result = run().await;
                    }
                }
            }
            result?;
            if !cancel.is_cancelled() {
                remove_video_work(&task.path, &id); // yt-dlp's piece files (FEEDBACK #41)
            }
            // A Spotify song: Spotify's title, artist, album, track number and cover go into the file.
            if let (Some(tags), false, true) = (task.song.clone(), cancel.is_cancelled(), self.settings().cover_tags) {
                let mut tags = tags;
                if tags.album.is_none() || tags.track.is_none() {
                    let (album, track) = crate::spotify::song_details(&tags.id).await;
                    tags.album = tags.album.or(album);
                    tags.track = tags.track.or(track);
                }
                if let Some(path) = self.task(&id).map(|t| t.path).filter(|p| p.is_file()) {
                    self.update(&id, |t| t.stage = Some("Adding song details".into()));
                    if let Err(e) = media::tag_audio(&path, &tags).await {
                        crate::errors::report(&self.app_handle(), "Music", &task.url, &e, false);
                    }
                }
            }
            Ok(())
        }
        .await;
        // T-1: the bot check without cookies while the add-on is fetching youtube.com's cookies for this link (the
        // quality was picked before its second lookup finished): once more, with them.
        if cookie_text.is_none() && media::is_youtube(&link) && !cancel.is_cancelled() && matches!(&result, Err(e) if e.starts_with(media::BOT_CHECK)) {
            let cookies = tokio::select! {
                c = self.wait_yt_cookies(&link) => c,
                _ = cancel.cancelled() => None,
            };
            if let (Some(_), Some(again)) = (cookies, self.task(&id)) {
                self.update(&id, |t| t.stage = Some("Connecting".into()));
                return Box::pin(self.run_media(again, cancel)).await;
            }
        }
        let result = match result {
            Err(e) if e.starts_with(media::BOT_CHECK) => Err(self.bot_check_text(cookie_text.is_some(), true)),
            other => other,
        };
        // NEXT_CHANGES 22: "Also download the transcript" (it may be ticked after the hidden early start began).
        if result.is_ok() && !cancel.is_cancelled() && quality != media::TRANSCRIPT && self.task(&id).is_some_and(|t| t.transcript) {
            self.save_transcript_for(&id, cookie_text.as_deref(), &cancel).await;
        }
        let outcome = match result {
            _ if cancel.is_cancelled() => Ok(false),
            Ok(()) => Ok(true),
            Err(e) => Err(e),
        };
        self.finish(&id, outcome);
        // T-10 (owner, 2026-12-29): the add-on's "Download transcript" has no progress window (the file is small), but
        // when it ends the download window opens straight at its end: "Download complete" with Open / Open folder, or
        // the same window with the error. Follows Settings › "Show Download complete window".
        if quality == media::TRANSCRIPT && !cancel.is_cancelled() && self.settings().show_complete_window {
            if let Some(t) = self.task(&id).filter(|t| matches!(t.status, Status::Completed | Status::Failed)) {
                crate::open_small_window(&self.app, "dl", &id, &format!("{} · WinDM", t.file_name), 460.0, 440.0);
            }
        }
    }

    /// The finished video's English transcript as "<its name>.txt" beside it (NEXT_CHANGES 22; a renamed video
    /// "name (1).mp4" gets "name (1).txt"). It never fails the video: no English → the warning pop-up, any other
    /// problem → the Error log's pop-up.
    pub(super) async fn save_transcript_for(self: &Arc<Self>, id: &str, cookie_text: Option<&str>, cancel: &CancellationToken) {
        use crate::media;
        use tauri::Emitter;
        let Some(task) = self.task(id) else { return };
        if !task.path.is_file() {
            return;
        }
        let out = task.path.with_extension("txt");
        let cookies = cookie_text.and_then(|t| media::CookieFile::new(t, &task.url));
        let cookies = cookies.as_ref().map(|c| c.path());
        let stage = task.stage.clone();
        self.update(id, |t| t.stage = Some("Saving transcript".into()));
        let info_cache = data_dir().join("cache").join(format!("{id}.info.json"));
        let work = data_dir().join("cache").join(format!("transcript-{id}"));
        let result = match media::info_json(&task.url, &info_cache, cookies).await {
            Ok(info) => media::save_transcript(&task.url, &info, &out, &work, cookies, cancel.clone()).await,
            Err(e) => Err(e),
        };
        let _ = std::fs::remove_file(&info_cache);
        self.update(id, |t| t.stage = stage.clone());
        match result {
            Ok(()) => {
                let name = out.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                self.update(id, |t| t.post = Some(format!("Transcript saved: {name}")));
            }
            Err(_) if cancel.is_cancelled() => {}
            Err(e) if e == media::NO_TRANSCRIPT => {
                let _ = self.app.emit("transcript-missing", &task.file_name);
            }
            Err(e) => crate::errors::report_titled(&self.app_handle(), "Video", &task.url, &e, "Couldn't save the transcript"),
        }
    }

    /// FEEDBACK #18 / #16: a video whose video and sound are plain https files (YouTube) is downloaded by WinDM's
    /// own engine, each file with several connections and resumable, then joined by FFmpeg; one progress with the
    /// real total. Since Round M1 also HLS streams (pieces, AES-128, resumable; `windm_core::hls`), since Round M2
    /// DASH streams (`windm_core::dash`). None = not possible here (live, DRM, no FFmpeg, lookup failed): yt-dlp
    /// downloads it as before.
    pub(super) async fn run_video_direct(self: &Arc<Self>, task: &Task, quality: &str, info_cache: &Path, cookies: Option<&Path>, cancel: &CancellationToken) -> Option<Result<(), String>> {
        let info = crate::media::info_json(&task.url, info_cache, cookies).await.ok()?;
        self.run_video_direct_with(task, quality, &info, Some(info_cache), cancel).await
    }

    /// `run_video_direct` from a lookup already in hand (yt-dlp's, or WinDM's quick read of a caught stream list).
    async fn run_video_direct_with(self: &Arc<Self>, task: &Task, quality: &str, info: &serde_json::Value, info_cache: Option<&Path>, cancel: &CancellationToken) -> Option<Result<(), String>> {
        use crate::media;
        let (video, audio) = media::pick_streams(info["formats"].as_array()?, quality)?;
        crate::tools::exe(crate::tools::Tool::Ffmpeg)?;
        let work = video_work_dir(&task.path, &task.id).ok()?;
        let mut files: Vec<(serde_json::Value, PathBuf)> = Vec::new();
        for (name, f) in std::iter::once(("video", video)).chain(audio.map(|a| ("audio", a))) {
            // An HLS stream's pieces are joined into one file of the stream's own kind (TS or fragmented MP4);
            // FFmpeg reads what it is (Round M1).
            let ext = if media::is_hls(&f) || media::is_dash(&f) { "stream" } else { f["ext"].as_str().unwrap_or("bin") };
            let path = work.join(format!("{name}.{ext}"));
            files.push((f, path));
        }
        let title = format!("{}{}", media::number_prefix(task.number), media::title_with_id(info));
        let out = match task.video_name.as_deref() {
            Some(name) => task.path.join(format!("{name}.mp4")),
            None => media::free_name(&task.path, &title, "mp4"),
        };
        self.fetch_and_join(task, files, out, info_cache, cancel).await
    }

    /// A reel the browser was playing (Instagram: its video and sound tracks as plain MP4 files): downloaded by
    /// WinDM's own engine like any file (several connections, limits, Pause / Resume continue), then joined by FFmpeg
    /// (Round M3; before, FFmpeg read the links itself and started over after a pause). None = FFmpeg is missing:
    /// the caller lets FFmpeg read them as before.
    pub(super) async fn run_streams_direct(self: &Arc<Self>, task: &Task, streams: &[String], ext: &str, cancel: &CancellationToken) -> Option<Result<(), String>> {
        crate::tools::exe(crate::tools::Tool::Ffmpeg)?;
        let work = video_work_dir(&task.path, &task.id).ok()?;
        let mut files = Vec::new();
        let names: &[&str] = if ext == "m4a" { &["audio"] } else { &["video", "audio"] }; // "Sound only": one track
        for (name, s) in names.iter().zip(streams.iter()) {
            let url = crate::media::web_url(s).ok()?;
            files.push((serde_json::json!({ "url": url, "protocol": "https" }), work.join(format!("{name}.mp4"))));
        }
        if files.is_empty() {
            return None;
        }
        // One name for the whole run (Resume finds the same one): set on the first run.
        let out = match task.video_name.as_deref() {
            Some(name) => task.path.join(format!("{name}.{ext}")),
            None => {
                let out = crate::media::free_name(&task.path, &task.file_name, ext);
                let stem = out.file_stem().map(|s| s.to_string_lossy().to_string());
                self.update(&task.id, |t| t.video_name = stem.clone());
                out
            }
        };
        self.fetch_and_join(task, files, out, None, cancel).await
    }

    /// Downloads `files` (yt-dlp formats or plain links, each to its path) with WinDM's own engine, one progress for
    /// all, then FFmpeg joins them into `out`. None = a stream only yt-dlp can do (checked before anything starts).
    async fn fetch_and_join(self: &Arc<Self>, task: &Task, files: Vec<(serde_json::Value, PathBuf)>, out: PathBuf, info_cache: Option<&Path>, cancel: &CancellationToken) -> Option<Result<(), String>> {
        use crate::media;
        let size_of = |f: &serde_json::Value| f["filesize"].as_u64().or_else(|| f["filesize_approx"].as_u64());
        let id = task.id.clone();
        self.update(&id, |t| t.stage = Some("Downloading".into()));
        let mut opts = DownloadOptions::default();
        opts.max_connections = self.settings().connections;
        opts.retry_for = Duration::from_secs(self.settings().retry_minutes.max(1) * 60);
        opts.idle_timeout = Duration::from_secs(self.settings().server_wait_secs.clamp(5, 600));
        opts.rate_limiter = Some(self.limiter.clone());
        opts.task_limiter = Some(self.task_limiter(task));
        opts.on_wait = Some(self.wait_hook(&id));
        opts.servers = Some(self.servers.clone());
        opts.on_server_busy = Some(self.busy_hook(&id));
        // A DASH track WinDM can't do (live, DRM, several parts): yt-dlp downloads the whole video, before any file
        // here starts (else a finished picture file would leave the sound failing on every Resume). Round M2.
        for (f, _) in &files {
            if media::is_dash(f) {
                let client = crate::engine::client_for_format(f);
                let (url, want) = (f["manifest_url"].as_str()?, media::dash_want(f));
                let check = tokio::select! {
                    _ = cancel.cancelled() => return Some(Ok(())), // paused while looking
                    c = windm_core::dash::check(&client, url, &want) => c,
                };
                if let Err(windm_core::WindmError::Unsupported(_)) = check {
                    return None;
                }
            }
        }
        let mut before = 0u64; // bytes of the files already finished
        let planned = task.total.filter(|&p| p > 0);
        for (i, (f, path)) in files.iter().enumerate() {
            // A DASH track's link is its playlist (Round M2).
            let url = if media::is_dash(f) { f["manifest_url"].as_str()? } else { f["url"].as_str()? };
            let later: u64 = files[i + 1..].iter().filter_map(|(g, _)| size_of(g)).sum();
            let later_unknown = files[i + 1..].iter().any(|(g, _)| size_of(g).is_none());
            let state = DownloadState::state_path_for(path);
            if path.exists() && !state.exists() {
                before += path.metadata().map(|m| m.len()).unwrap_or(0); // finished in an earlier run
                continue;
            }
            // Resuming with a fresh lookup: same file, new link.
            // (Not for a DASH track: its link is the playlist, not the file.)
            if let (false, Ok(Some(mut st))) = (media::is_dash(f), DownloadState::load(path)) {
                if st.url != url {
                    st.url = url.to_string();
                    let _ = st.save();
                }
            }
            let (tx, mut rx) = tokio::sync::watch::channel((0u64, None::<u64>));
            let engine = self.clone();
            let pid = id.clone();
            let progress = tokio::spawn(async move {
                let mut last: Option<(Instant, u64)> = None;
                while rx.changed().await.is_ok() {
                    let (done, total) = *rx.borrow();
                    let done = before + done;
                    // One bar over both files (v1.8 test #62), with the server's real size (2026-11-30).
                    let total = video_total(done, before, total, later, later_unknown, planned);
                    let now = Instant::now();
                    let speed = match last {
                        Some((t0, d0)) if now.duration_since(t0) >= Duration::from_millis(500) => {
                            last = Some((now, done));
                            Some(done.saturating_sub(d0) as f64 / now.duration_since(t0).as_secs_f64())
                        }
                        None => {
                            last = Some((now, done));
                            None
                        }
                        _ => None,
                    };
                    engine.update(&pid, |t| {
                        if let Some(sp) = speed {
                            t.speed = sp;
                        }
                        if done > t.downloaded && t.stage.as_deref().is_some_and(is_waiting) {
                            t.stage = Some("Downloading".into()); // the network is back
                        }
                        t.downloaded = done;
                        t.total = total.or(t.total);
                    });
                }
            });
            let client = crate::engine::client_for_format(f);
            let r = if media::is_hls(f) {
                windm_core::hls::download_hls_from(&client, url, f["manifest_url"].as_str(), path, &opts, cancel.clone(), Some(tx)).await
            } else if media::is_dash(f) {
                windm_core::dash::download_dash(&client, url, &media::dash_want(f), path, &opts, cancel.clone(), Some(tx)).await
            } else {
                download(&client, url, path, &opts, cancel.clone(), Some(tx)).await
            };
            progress.abort();
            match r {
                // Live, protected (DRM) or in several parts: yt-dlp tries it, as before Rounds M1 / M2.
                Err(windm_core::WindmError::Unsupported(_)) if before == 0 => return None,
                Ok(DownloadOutcome::Completed) => before += path.metadata().map(|m| m.len()).unwrap_or(0),
                Ok(DownloadOutcome::Paused) => return Some(Ok(())),
                Err(e) => {
                    // Old links (403) or a changed file: the next Resume looks the video up again; a changed file
                    // starts over.
                    if let Some(c) = info_cache {
                        let _ = std::fs::remove_file(c);
                    }
                    if matches!(e, windm_core::WindmError::ContentChanged) {
                        let _ = std::fs::remove_file(&state);
                        let _ = std::fs::remove_file(path);
                    }
                    return Some(Err(e.to_string()));
                }
            }
        }
        let paths: Vec<PathBuf> = files.into_iter().map(|(_, p)| p).collect();
        // Everything is downloaded: noted, so a failed join is tried again from these files (T-15).
        if let Some(work) = paths[0].parent() {
            let _ = std::fs::write(work.join(JOIN_NOTE), serde_json::to_vec(&JoinNote { files: paths.clone(), out: out.clone() }).unwrap_or_default());
        }
        Some(self.join_files(task, &paths, &out, info_cache, cancel).await)
    }

    /// FFmpeg joins the downloaded `files` (video, then sound) into `out`. A stream file that starts with a fake
    /// picture (a download from before T-15, or a site WinDM's piece check missed) is cleaned into a copy first; the
    /// downloaded file stays as it is until the join worked.
    async fn join_files(self: &Arc<Self>, task: &Task, files: &[PathBuf], out: &Path, info_cache: Option<&Path>, cancel: &CancellationToken) -> Result<(), String> {
        let id = task.id.clone();
        self.update(&id, |t| {
            t.stage = Some("Joining".into());
            t.speed = 0.0;
        });
        let mut inputs = Vec::new();
        let mut cleaned = Vec::new();
        for f in files {
            let is_stream = f.extension().is_some_and(|e| e == "stream");
            let clean = if is_stream {
                let f2 = f.clone();
                tokio::task::spawn_blocking(move || windm_core::cover::clean_file(&f2)).await.ok().and_then(|r| r.ok()).flatten()
            } else {
                None
            };
            match clean {
                Some((c, _)) => {
                    inputs.push(c.clone());
                    cleaned.push(c);
                }
                None => inputs.push(f.clone()),
            }
        }
        let r = crate::media::join_streams(&inputs[0], inputs.get(1).map(PathBuf::as_path), out, cancel.clone()).await;
        for c in &cleaned {
            let _ = std::fs::remove_file(c);
        }
        if cancel.is_cancelled() {
            return Ok(());
        }
        if let Err(e) = r {
            return Err(format!("Couldn't join the video and sound: {e}"));
        }
        remove_video_work(&task.path, &task.id);
        if let Some(c) = info_cache {
            let _ = std::fs::remove_file(c);
        }
        let size = out.metadata().map(|m| m.len()).unwrap_or(0);
        self.update(&id, |t| {
            t.file_name = out.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            t.path = out.to_path_buf();
            t.downloaded = size;
            t.total = Some(size);
        });
        Ok(())
    }

    /// A video whose files were all downloaded and only the join failed (its work folder has the join note, see
    /// `note_failed_join`): joined again from them. None = nothing saved to join (the usual run goes on).
    async fn join_saved(self: &Arc<Self>, task: &Task, cancel: &CancellationToken) -> Option<Result<(), String>> {
        let work = task.path.join(".windm").join(&task.id);
        let note: JoinNote = serde_json::from_slice(&std::fs::read(work.join(JOIN_NOTE)).ok()?).ok()?;
        if note.files.is_empty() || !note.files.iter().all(|f| f.is_file()) {
            let _ = std::fs::remove_file(work.join(JOIN_NOTE));
            return None;
        }
        Some(self.join_files(task, &note.files, &note.out, None, cancel).await)
    }

    /// Record how a run ended: Ok(true) completed, Ok(false) paused.
    pub(super) fn finish(self: &Arc<Self>, id: &str, result: Result<bool, String>) {
        self.active.locked().remove(id);
        self.task_limiters.locked().remove(id);
        self.video_shares.locked().remove(id);
        if let Some(url) = self.task(id).map(|t| t.url) {
            self.yt_cookies.locked().remove(&url);
        }
        // A "finished" file that is empty, or a web page where a file was expected, is not a
        // download (owner: Drive "Download complete · 0 B"). The site usually wanted a sign-in
        // or a confirmation that only the browser has.
        let result = match (result, self.task(id)) {
            (Ok(true), Some(t)) if t.kind == Kind::File => match failed_file_check(&t.path) {
                Some(why) => Err(why),
                None => Ok(true),
            },
            (r, _) => r,
        };
        if matches!(result, Ok(true)) {
            self.drop_session(id);
        }
        let mut log_detail = None;
        let mut replaced = None;
        let finished = {
            let mut tasks = self.tasks.locked();
            let Some(t) = tasks.iter_mut().find(|t| t.id == id) else { return }; // removed while running
            t.speed = 0.0;
            t.stage = None;
            match result {
                Ok(true) => {
                    t.status = Status::Completed;
                    t.completed_at = Some(now_ms());
                    // Overwrite the old file (owner, 2026-11-28): only now, so a failed download never costs the old
                    // one. If it can't be replaced (open in another app), the new file keeps its "name (1)".
                    if let Some(old) = t.replaces.take().filter(|o| *o != t.path) {
                        if t.path.is_file() && std::fs::rename(&t.path, &old).is_ok() {
                            t.file_name = old.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                            t.path = old;
                            replaced = Some(t.path.clone());
                        }
                    }
                    if let Ok(m) = std::fs::metadata(&t.path) {
                        if m.is_file() {
                            t.downloaded = m.len();
                            t.total = Some(m.len());
                        }
                    }
                }
                Ok(false) => t.status = Status::Paused,
                Err(message) => {
                    t.status = Status::Failed;
                    // The row shows the plain first line; the Error log also gets the technical detail under it.
                    t.error = Some(message.lines().next().unwrap_or_default().to_string());
                    log_detail = Some(message);
                }
            }
            let done = t.clone();
            // The old file was overwritten: its finished row would show the same file twice (owner, 2026-11-29).
            if let Some(path) = &replaced {
                tasks.retain(|x| x.id == done.id || !(x.status == Status::Completed && &x.path == path));
            }
            done
        };
        if finished.status != Status::Paused {
            let _ = self.app.emit("task-finished", &finished);
        }
        match finished.status {
            Status::Completed => crate::notify::send(&self.app, &self.settings(), crate::notify::Event::Finished, &finished.file_name),
            Status::Failed => crate::notify::send(&self.app, &self.settings(), crate::notify::Event::Failed, &finished.file_name),
            _ => {}
        }
        // Activity (owner, #144): site only, no file names or links.
        match finished.status {
            Status::Completed => {
                let size = finished.total.map(|n| format!(" ({})", format_bytes(n))).unwrap_or_default();
                crate::errors::note(&self.app, super::queues::area_of(finished.kind), &finished.url, &format!("Download finished{size}"));
            }
            Status::Failed => crate::errors::note(&self.app, super::queues::area_of(finished.kind), &finished.url, &format!("Download failed: {}", finished.error.as_deref().unwrap_or("unknown error"))),
            _ => {}
        }
        if finished.status == Status::Failed {
            self.report_error(&finished, log_detail.as_deref().or(finished.error.as_deref()).unwrap_or("Download failed"));
        }
        self.save();
        self.schedule();
        // Unzipping runs after this; "Remove finished downloads: Right away" waits for it (S-15: the row went before
        // the unzip, so its "Couldn't extract" note was never seen).
        let extracting = finished.status == Status::Completed && self.settings().extract_archives;
        if matches!(finished.status, Status::Completed | Status::Failed) {
            self.check_all_done();
            if finished.status == Status::Completed && !extracting {
                self.sweep_finished();
            }
        }
        if extracting {
            // Extraction runs first (the checksum was checked before, `finish_checked`); the "when finished" choices
            // follow once it's done.
            let engine = self.clone();
            let t = finished.clone();
            tauri::async_runtime::spawn(async move { engine.after_download(t).await });
            if let Some(q) = finished.queue.clone() {
                self.check_queue_done(&q);
            }
            return;
        }
        if finished.status == Status::Completed {
            if finished.open_when_done {
                open_path(&finished.path, false);
            } else if finished.reveal_when_done {
                open_path(&finished.path, true);
            }
            if finished.shutdown_when_done {
                self.pending_action(format!("{} finished", finished.file_name), "shutdown");
            }
        }
        if let Some(q) = finished.queue.clone() {
            self.check_queue_done(&q);
        }
    }

    /// After a download finishes: extract an archive, as Settings say. The checksum's note (`finish_checked`) stays
    /// first.
    pub(super) async fn after_download(self: Arc<Self>, t: Task) {
        let s = self.settings();
        let mut notes: Vec<String> = t.checksum.as_ref().and(t.post.clone()).into_iter().collect();
        let path = t.path.clone();
        if s.extract_archives && path.is_file() && crate::post::is_archive(&path) {
            self.update(&t.id, |x| x.stage = Some("Extracting".into()));
            match crate::post::extract(&path).await {
                Ok(done) => notes.push(done),
                // S-15: a failed unzip is said in the Error log too, not only in the row's note, and a toast of its
                // own says so with the Error log button (owner, 2026-12-27).
                Err(why) => {
                    crate::errors::report_titled(&self.app, super::queues::area_of(t.kind), &t.file_name, &why, &unpack_failed_title(&t.file_name));
                    notes.push(why);
                }
            }
        }
        let note = notes.join(" · ");
        self.update(&t.id, |x| {
            x.stage = None;
            x.post = (!note.is_empty()).then(|| note.clone());
        });
        self.save();
        self.sweep_finished();
        if t.open_when_done {
            open_path(&t.path, false);
        } else if t.reveal_when_done {
            open_path(&t.path, true);
        }
        if t.shutdown_when_done {
            self.pending_action(format!("{} finished", t.file_name), "shutdown");
        }
    }
}

/// In a video's work folder once all its files are downloaded: what FFmpeg joins, into which file (T-15).
const JOIN_NOTE: &str = "join.json";

#[derive(serde::Serialize, serde::Deserialize)]
struct JoinNote {
    files: Vec<PathBuf>,
    out: PathBuf,
}

/// A video that failed with "Couldn't join the video and sound" before the join note existed (before T-15): its
/// downloaded files are all in its work folder (`video.*`, then `audio.*`), so Retry joins them again instead of
/// downloading. Called when Retry / Resume starts it; does nothing when the note is there or nothing was saved.
pub(super) fn note_failed_join(t: &Task) {
    if !matches!(t.kind, Kind::Video | Kind::Social) || !t.error.as_deref().is_some_and(|e| e.starts_with("Couldn't join the video and sound")) {
        return;
    }
    let work = t.path.join(".windm").join(&t.id);
    if work.join(JOIN_NOTE).exists() {
        return;
    }
    let Ok(dir) = std::fs::read_dir(&work) else { return };
    let found: Vec<PathBuf> = dir.flatten().map(|e| e.path()).filter(|p| p.is_file()).collect();
    let pick = |stem: &str| found.iter().find(|p| p.file_stem().is_some_and(|s| s == stem) && !p.extension().is_some_and(|e| e == "json" || e == "clean" || e == "part")).cloned();
    let files: Vec<PathBuf> = [pick("video"), pick("audio")].into_iter().flatten().collect();
    // A half-downloaded part left (pieces, a part file) means a download didn't finish: leave it to the usual run.
    let unfinished = std::fs::read_dir(work.join(".windm")).is_ok_and(|mut d| d.next().is_some());
    if files.is_empty() || unfinished {
        return;
    }
    let ext = if files.len() == 1 && files[0].file_stem().is_some_and(|s| s == "audio") { "m4a" } else { "mp4" };
    let out = match t.video_name.as_deref() {
        Some(name) => t.path.join(format!("{name}.{ext}")),
        None => crate::media::free_name(&t.path, t.file_name.rsplit_once('.').map_or(t.file_name.as_str(), |(s, _)| s), ext),
    };
    let _ = std::fs::write(work.join(JOIN_NOTE), serde_json::to_vec(&JoinNote { files, out }).unwrap_or_default());
}

/// S-15: the toast's title for an archive that didn't unpack.
fn unpack_failed_title(file: &str) -> String {
    format!("Couldn't unpack {file}")
}

/// A failed download that Retry can't continue: the server gives no byte ranges, or the link is gone (404 / 410).
fn cannot_continue(e: &windm_core::WindmError, path: &Path) -> bool {
    match e {
        windm_core::WindmError::BadStatus(status, _) if matches!(status.as_u16(), 404 | 410) => true,
        _ => DownloadState::load(path).ok().flatten().is_some_and(|s| !s.supports_range),
    }
}

/// A request that got no answer, in plain words (downloads, and the Site grabber's page since 5.11).
/// Part B (row 14 note): a broken own proxy is named, not "no connection" (Add download's check, Site grabber).
pub(crate) fn unreachable_words(h: &reqwest::Error) -> String {
    unreachable_text(h, proxy_stop_message())
}

pub(crate) fn unreachable_text(h: &reqwest::Error, proxy_stop: Option<String>) -> String {
    if let Some(stop) = proxy_stop {
        return stop;
    }
    let why = if h.is_timeout() { "it took too long" } else if h.is_connect() { "no connection" } else { "network error" };
    format!("Couldn't reach the site ({why}).")
}

/// T-16 (d): the finished file stayed locked by another program (WinDM waited about 30 s).
pub(crate) const FILE_LOCKED: &str = "The file is downloaded, but another program (often a virus scanner) kept it locked, so WinDM couldn't give it its name. Use Retry in a moment: nothing is downloaded again.";

/// T-16 (e): a file bigger than its drive's file system holds (FAT32 USB sticks: 4 GB), before it starts (`size`
/// known) or when it got there.
pub(crate) fn too_big_for_drive(size: Option<u64>, max: u64, fs: &str) -> String {
    let limit = format_bytes(max + 1);
    let what = match size {
        Some(n) => format!("This file is {}, but the drive it's saved on uses {fs}, which can't hold a file over {limit}.", format_bytes(n)),
        None => format!("The file reached {limit}, the most a {fs} drive can hold in one file."),
    };
    format!("{what} Save it to a folder on another drive, or format the drive as exFAT or NTFS (that erases it).")
}

/// T-16 (c): a download stopped by a full drive.
pub(crate) const DISK_FULL: &str = "The disk is full. What's downloaded so far is kept: free some space and use Retry.";

/// The engine's error in plain words, with its technical text on a second line for the Error log (owner,
/// FEEDBACK #162, docs/WORDING.md §5).
pub(crate) fn plain_error(e: &windm_core::WindmError, retry_for: Duration) -> String {
    use windm_core::WindmError as E;
    let plain = match e {
        E::BadStatus(s, _) if s.as_u16() == 403 => "The site refused the download (403). The link may have expired: get a new one from the page.".to_string(),
        E::BadStatus(s, _) if matches!(s.as_u16(), 404 | 410) => format!("The file isn't there any more ({}).", s.as_u16()),
        // Round H: the proxy wants a login (or refused the saved one).
        E::BadStatus(s, _) if s.as_u16() == 407 => "Your proxy asks for a user name and password (407). Add them in Settings › Advanced › Proxy.".to_string(),
        E::BadStatus(s, _) => format!("The site answered {} instead of the file.", s.as_u16()),
        E::SegmentFailed(_) => "The connection kept failing. What's downloaded is kept: use Retry.".to_string(),
        E::Http(h) => unreachable_words(h),
        // Round I: the site limits connections and kept saying so even to one.
        E::TooManyRequests(_) => "The site says too many downloads are coming from this PC (429). What's downloaded so far is kept: use Retry in a few minutes.".to_string(),
        E::ConnectionLost => format!("No connection for {} minutes, so it paused. Resume continues it.", retry_for.as_secs().div_ceil(60)),
        // Full test N-8: its folder was deleted while it downloaded; never shown as finished.
        E::FileRemoved => return "The file was deleted while it downloaded (its folder was removed). Use Retry to download it again.".to_string(),
        // T-16 (d): another program held the finished file for longer than WinDM waits.
        E::FileLocked => return FILE_LOCKED.to_string(),
        // T-16 (e): a USB stick formatted FAT32 holds no file over 4 GB.
        E::TooBigForDrive { size, max, fs } => return too_big_for_drive(*size, *max, fs),
        E::Io(io) if windm_core::disk::is_too_large(io) => too_big_for_drive(None, u32::MAX as u64, "FAT32"),
        // T-16 (c): the drive filled up (a write failed), or a new download wouldn't fit.
        E::DiskFull => return DISK_FULL.to_string(),
        E::Io(io) if windm_core::disk::is_full(io) => DISK_FULL.to_string(),
        E::NoSpace { needed, free } => {
            return format!("Not enough space on the disk: this file needs {}, only {} is free. Free some space and use Retry.", format_bytes(*needed), format_bytes(*free))
        }
        other => return other.to_string(),
    };
    format!("{plain}\n{e}")
}

/// The size shown for a video downloaded as plain files (`run_video_direct`): the files already done (`before`) + the
/// current file's size from its server (`file_total`) + the later files' sizes from the lookup (`later`). The
/// picker's estimate (`planned`) is only used where a size is unknown, and never below what's known or downloaded.
/// Before 2026-11-30 the estimate always won: a too-low one (YouTube said 61.5 MB for a 91.2 MB file) made the row
/// show 100 % with the size growing with every byte.
fn video_total(done: u64, before: u64, file_total: Option<u64>, later: u64, later_unknown: bool, planned: Option<u64>) -> Option<u64> {
    match file_total {
        Some(t) => {
            let known = before + t + later;
            Some(if later_unknown { planned.map_or(known, |p| p.max(known)) } else { known }.max(done))
        }
        None => planned.map(|p| p.max(done)),
    }
}

#[cfg(test)]
mod video_total_tests {
    use super::video_total;
    const MB: u64 = 1_000_000;

    #[test]
    fn the_servers_size_wins_over_a_low_estimate() {
        // Owner's 360p video, 2026-11-30: YouTube estimated 61.5 MB, the server's file is 91.2 MB, 81 MB done.
        // Before the fix the row showed "81 MB, 100 %" and grew with every byte.
        assert_eq!(video_total(81 * MB, 0, Some(91_207_792), 0, false, Some(61_500_000)), Some(91_207_792));
    }

    #[test]
    fn video_and_sound_add_up() {
        // Video file done (40 MB), sound file 5 MB of 10 MB: one bar over both.
        assert_eq!(video_total(45 * MB, 40 * MB, Some(10 * MB), 0, false, Some(48 * MB)), Some(50 * MB));
        // While the video downloads, the sound file's size (from the picker) is added.
        assert_eq!(video_total(5 * MB, 0, Some(40 * MB), 10 * MB, false, Some(48 * MB)), Some(50 * MB));
    }

    #[test]
    fn the_estimate_helps_only_when_a_size_is_unknown() {
        // The server doesn't say the size: the picker's estimate, never below what's downloaded.
        assert_eq!(video_total(5 * MB, 0, None, 0, false, Some(48 * MB)), Some(48 * MB));
        assert_eq!(video_total(60 * MB, 0, None, 0, false, Some(48 * MB)), Some(60 * MB));
        // The sound file's size is unknown: the estimate covers it, but never below the real sizes known so far.
        assert_eq!(video_total(5 * MB, 0, Some(40 * MB), 0, true, Some(48 * MB)), Some(48 * MB));
        assert_eq!(video_total(5 * MB, 0, Some(40 * MB), 0, true, Some(30 * MB)), Some(40 * MB));
        assert_eq!(video_total(5 * MB, 0, None, 0, false, None), None);
    }
}

#[cfg(test)]
mod s15_tests {
    /// S-15 (owner, 2026-12-27): a failed unzip gets a toast with words of its own, not "Download failed".
    #[test]
    fn s15_a_failed_unzip_toast_names_the_file() {
        assert_eq!(super::unpack_failed_title("pack.zip"), "Couldn't unpack pack.zip");
    }
}

/// A size the way the list shows it (`formatBytes` in api.ts: 1024 per KB, one decimal). Full test N-6: Activity said
/// "3.1 MB" for a file the list showed as 2.9 MB.
pub(crate) fn format_bytes(n: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let (mut v, mut i) = (n as f64, 0);
    while v >= 1024.0 && i < UNITS.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    if i == 0 { format!("{v:.0} {}", UNITS[i]) } else { format!("{v:.1} {}", UNITS[i]) }
}

#[cfg(test)]
mod n8_tests {
    // Full test N-6: Activity counts sizes like the list (1024), so one file shows one size everywhere.
    #[test]
    fn n6_sizes_match_the_list() {
        assert_eq!(super::format_bytes(3_072_000), "2.9 MB");
        assert_eq!(super::format_bytes(512_000), "500.0 KB");
        assert_eq!(super::format_bytes(20), "20 B");
        assert_eq!(super::format_bytes(30_000_000), "28.6 MB");
    }

    // Full test N-8: a download whose file was deleted while it downloaded fails with plain words (never "complete").
    #[test]
    fn n8_file_removed_has_plain_words() {
        let text = super::plain_error(&windm_core::WindmError::FileRemoved, std::time::Duration::from_secs(300));
        assert_eq!(text, "The file was deleted while it downloaded (its folder was removed). Use Retry to download it again.");
    }

    // T-16 (e): a file too big for a FAT32 USB stick, before it starts and when it gets there, in plain words.
    #[test]
    fn t16e_too_big_for_a_fat32_drive_has_plain_words() {
        use windm_core::WindmError as E;
        let wait = std::time::Duration::from_secs(300);
        let before = super::plain_error(&E::TooBigForDrive { size: Some(5 * 1024 * 1024 * 1024), max: u32::MAX as u64, fs: "FAT32" }, wait);
        assert_eq!(before, "This file is 5.0 GB, but the drive it's saved on uses FAT32, which can't hold a file over 4.0 GB. Save it to a folder on another drive, or format the drive as exFAT or NTFS (that erases it).");
        let at = super::plain_error(&E::TooBigForDrive { size: None, max: u32::MAX as u64, fs: "FAT32" }, wait);
        assert!(at.starts_with("The file reached 4.0 GB, the most a FAT32 drive can hold in one file."));
    }

    // T-16 (d): a finished file another program kept locked, in plain words.
    #[test]
    fn t16d_locked_file_has_plain_words() {
        let text = super::plain_error(&windm_core::WindmError::FileLocked, std::time::Duration::from_secs(300));
        assert!(text.starts_with("The file is downloaded, but another program (often a virus scanner) kept it locked"));
    }

    // T-16 (c): a full drive, and a new download too big for the drive, in plain words.
    #[test]
    fn t16c_full_disk_has_plain_words() {
        use windm_core::WindmError as E;
        let wait = std::time::Duration::from_secs(300);
        assert_eq!(super::plain_error(&E::DiskFull, wait), super::DISK_FULL);
        let io = E::Io(std::io::Error::from(std::io::ErrorKind::StorageFull));
        assert!(super::plain_error(&io, wait).starts_with("The disk is full. What's downloaded so far is kept"));
        let text = super::plain_error(&E::NoSpace { needed: 5 * 1024 * 1024 * 1024, free: 1024 * 1024 * 1024 }, wait);
        assert_eq!(text, "Not enough space on the disk: this file needs 5.0 GB, only 1.0 GB is free. Free some space and use Retry.");
    }
}

#[cfg(test)]
mod join_again_tests {
    use super::*;

    fn failed_video(folder: &Path, error: &str) -> Task {
        serde_json::from_value(serde_json::json!({ "id": "v1", "kind": "video", "url": "https://example.com/watch", "fileName": "Some video",
            "path": folder, "category": "videos", "status": "failed", "downloaded": 1000, "total": 1000, "error": error, "connections": 1,
            "addedAt": 1, "completedAt": null, "videoName": "Some video [x1]" }))
        .unwrap()
    }

    /// T-15 (2): a video that failed in the join before the join note existed gets one when Retry starts it, so the
    /// next run joins its saved files instead of downloading again; nothing happens for other failures or for a
    /// download that hadn't finished.
    #[test]
    fn t15_a_failed_join_is_noted_for_retry() {
        let dir = crate::test_dir::TempDir::new("windm-join-again");
        let work = dir.join(".windm").join("v1");
        std::fs::create_dir_all(&work).unwrap();
        std::fs::write(work.join("video.stream"), b"BMxx").unwrap();
        std::fs::write(work.join("audio.stream"), b"BMyy").unwrap();

        note_failed_join(&failed_video(&dir, "The connection kept failing."));
        assert!(!work.join(JOIN_NOTE).exists(), "another failure: no note");

        std::fs::create_dir_all(work.join(".windm").join("audio.stream.hls")).unwrap();
        note_failed_join(&failed_video(&dir, "Couldn't join the video and sound: Stopped with exit code -22"));
        assert!(!work.join(JOIN_NOTE).exists(), "pieces still downloading: no note");
        std::fs::remove_dir_all(work.join(".windm")).unwrap();
        std::fs::create_dir_all(work.join(".windm")).unwrap(); // an empty one is left after the pieces are joined

        note_failed_join(&failed_video(&dir, "Couldn't join the video and sound: Stopped with exit code -22"));
        let note: JoinNote = serde_json::from_slice(&std::fs::read(work.join(JOIN_NOTE)).unwrap()).unwrap();
        assert_eq!(note.files, vec![work.join("video.stream"), work.join("audio.stream")]);
        assert_eq!(note.out, dir.join("Some video [x1].mp4"));
        assert_eq!(std::fs::read(work.join("video.stream")).unwrap(), b"BMxx", "saved data untouched");
    }

    /// T-15 (2): a stream joined from pieces with fake BMP headers (the owner's failed download) is cleaned and joins
    /// with FFmpeg. Needs FFmpeg on PATH (skipped otherwise).
    #[test]
    fn t15_a_covered_stream_joins_after_cleaning() {
        let ffmpeg = if cfg!(windows) { "ffmpeg.exe" } else { "ffmpeg" };
        let Some(ffmpeg) = std::env::var_os("PATH").and_then(|p| std::env::split_paths(&p).map(|d| d.join(ffmpeg)).find(|f| f.is_file())) else {
            eprintln!("FFmpeg not on PATH: skipped");
            return;
        };
        let dir = crate::test_dir::TempDir::new("windm-join-covered");
        let ts = dir.join("plain.ts");
        let ok = std::process::Command::new(&ffmpeg)
            .args(["-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i", "testsrc=size=160x90:rate=25", "-f", "lavfi", "-i", "sine=frequency=440"])
            .args(["-t", "3", "-c:v", "mpeg2video", "-c:a", "aac", "-f", "mpegts"])
            .arg(&ts)
            .status()
            .unwrap()
            .success();
        assert!(ok, "sample made");
        let data = std::fs::read(&ts).unwrap();
        let packets = data.len() / 188;
        let mut covered = Vec::new();
        for (i, chunk) in data[..packets * 188].chunks(188 * 40).enumerate() {
            covered.extend_from_slice(b"BM\x36\x0c\0\0\0\0\0\0\x36\0\0\0\x28\0\0\0");
            covered.extend((0..150 + i).map(|k| (k * 7 % 251) as u8));
            covered.extend_from_slice(chunk);
        }
        let saved = dir.join("video.stream");
        std::fs::write(&saved, &covered).unwrap();
        let join = |input: &Path, out: &Path| {
            std::process::Command::new(&ffmpeg).args(["-hide_banner", "-loglevel", "error", "-y", "-i"]).arg(input).args(["-c", "copy"]).arg(out).output().unwrap()
        };
        let before = join(&saved, &dir.join("before.mp4"));
        assert!(!before.status.success(), "the covered file fails like the owner's");
        let (clean, dropped) = windm_core::cover::clean_file(&saved).unwrap().expect("cleaned");
        assert!(dropped > 0);
        let after = join(&clean, &dir.join("after.mp4"));
        assert!(after.status.success(), "joins after cleaning: {}", String::from_utf8_lossy(&after.stderr));
        assert_eq!(std::fs::read(&clean).unwrap(), &data[..packets * 188]);
    }
}
