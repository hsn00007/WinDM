//! What the browser handed over with a download (cookies, referrer), YouTube's bot-check cookies, video tools.

use crate::lock::Lock;
use super::*;

/// T-1: how long an add-on's "needs cookies" answer counts, and how long a lookup waits for those cookies.
const COOKIES_ASKED_FOR: Duration = Duration::from_secs(120);
const COOKIES_WAIT: Duration = Duration::from_secs(20);

/// T-1: `get`'s cookies now, or (only when they were `asked` for) as soon as they come, up to `total`.
pub(crate) async fn wait_for_cookies(asked: bool, get: impl Fn() -> Option<String>, total: Duration, step: Duration) -> Option<String> {
    if let Some(c) = get() {
        return Some(c);
    }
    if !asked {
        return None;
    }
    let end = Instant::now() + total;
    while Instant::now() < end {
        tokio::time::sleep(step).await;
        if let Some(c) = get() {
            return Some(c);
        }
    }
    None
}

#[cfg(test)]
mod t1_tests {
    use super::*;
    use std::sync::Arc;

    /// T-1: cookies that come a moment after the bot check are used; with no add-on asked, nothing is waited for.
    #[tokio::test]
    async fn t_1_waits_for_the_add_ons_cookies_only_when_they_were_asked_for() {
        let kept: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
        let k = kept.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(60)).await;
            *k.locked() = Some("cookies".into());
        });
        let got = wait_for_cookies(true, || kept.locked().clone(), Duration::from_secs(2), Duration::from_millis(10)).await;
        assert_eq!(got.as_deref(), Some("cookies"));
        // Not asked: no wait, even though cookies would come.
        let none: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
        let start = Instant::now();
        assert_eq!(wait_for_cookies(false, || none.locked().clone(), Duration::from_secs(2), Duration::from_millis(10)).await, None);
        assert!(start.elapsed() < Duration::from_millis(50));
        // Asked but none come: gives up after the wait.
        let start = Instant::now();
        assert_eq!(wait_for_cookies(true, || none.locked().clone(), Duration::from_millis(80), Duration::from_millis(10)).await, None);
        assert!(start.elapsed() >= Duration::from_millis(80));
        // Kept already: at once, asked or not.
        assert_eq!(wait_for_cookies(false, || Some("k".into()), Duration::from_secs(2), Duration::from_millis(10)).await.as_deref(), Some("k"));
    }
}

impl Engine {
    pub(super) fn session_path(id: &str) -> PathBuf {
        let safe: String = id.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').collect();
        data_dir().join("sessions").join(format!("{safe}.bin"))
    }

    /// Keep a download's browser session (encrypted with DPAPI on Windows) so it can
    /// resume after a restart. Removed when the download finishes or is deleted.
    pub fn attach_session(&self, task_id: &str, session: &windm_core::ipc::BrowserSession) {
        if session.cookie.is_none() && session.referrer.is_none() && session.user_agent.is_none() && session.headers.is_empty() && session.cookie_file.is_none() && !session.chrome {
            return;
        }
        if let Ok(json) = serde_json::to_vec(session) {
            let _ = crate::secure::save(&Self::session_path(task_id), &json);
        }
    }

    pub fn session_of(&self, task_id: &str) -> Option<windm_core::ipc::BrowserSession> {
        serde_json::from_slice(&crate::secure::load(&Self::session_path(task_id))?).ok()
    }

    pub fn drop_session(&self, task_id: &str) {
        let _ = std::fs::remove_file(Self::session_path(task_id));
    }

    /// Add a download that uses the browser's session: added paused, the session saved,
    /// then started, so no request ever goes out without it.
    #[allow(clippy::too_many_arguments)]
    pub fn add_with_session(
        self: &Arc<Self>,
        url: String,
        file_name: Option<String>,
        directory: Option<PathBuf>,
        start: bool,
        queue: Option<String>,
        session: Option<windm_core::ipc::BrowserSession>,
    ) -> Task {
        let Some(session) = session else { return self.add(url, file_name, directory, None, start, queue, None) };
        let task = self.add(url, file_name, directory, None, false, queue.clone(), None);
        self.attach_session(&task.id, &session);
        if let Some(size) = session.size {
            self.update(&task.id, |t| t.total = t.total.or(Some(size)));
        }
        if start && queue.is_none() {
            self.resume(&task.id);
            self.limit_check(&task.id); // Download limit reached, like any other download added with start
        }
        self.task(&task.id).unwrap_or(task)
    }

    /// A video caught in the browser (#25): the Referer, User-Agent and player headers it was asked with, and its
    /// site's cookies, are kept with the download (encrypted, like a file download's session), so Retry and resume
    /// after a restart ask for it the same way. Never YouTube's cookies (its bot-check cookies are never stored).
    pub(super) fn keep_page_session(&self, task: &Task) {
        let Some(page) = crate::media::page_info(&task.url) else { return };
        let cookie_file = if crate::media::is_youtube(&task.url) { None } else { self.yt_cookies_for(&task.url) };
        let chrome = crate::media::needs_chrome(&task.url);
        let session = windm_core::ipc::BrowserSession { referrer: page.referer, user_agent: page.user_agent, headers: page.headers, cookie_file, chrome, ..Default::default() };
        self.attach_session(&task.id, &session);
    }

    /// A video download's kept session (see `keep_page_session`) back in memory for yt-dlp; its cookies file text.
    pub(super) fn restore_page_session(&self, task: &Task) -> Option<String> {
        let s = self.session_of(&task.id)?;
        crate::media::remember_page(&task.url, s.referrer.as_deref(), s.user_agent.as_deref(), None, &s.headers);
        if s.chrome {
            crate::media::mark_chrome(&task.url);
        }
        s.cookie_file
    }

    /// Keep youtube.com cookies for one video (see `yt_cookies`).
    pub fn remember_yt_cookies(&self, url: &str, text: String) {
        let mut map = self.yt_cookies.locked();
        map.retain(|_, (_, at)| at.elapsed() < Duration::from_secs(2 * 3600));
        map.insert(url.to_string(), (text, Instant::now()));
    }

    /// T-1: the add-on was told this link needs youtube.com's cookies (it sends them in a second lookup).
    pub fn asked_yt_cookies(&self, url: &str) {
        let mut map = self.yt_cookies_asked.locked();
        map.retain(|_, at| at.elapsed() < COOKIES_ASKED_FOR);
        map.insert(url.to_string(), Instant::now());
    }

    /// T-1 (owner's log, 2026-12-29): a quality picked in the add-on's menu before its second lookup (the one with
    /// youtube.com's cookies, after the bot check) had finished carried no cookies, so the Download video window's
    /// lookup and the started download hit the bot check too. After a bot check without cookies: the cookies kept for
    /// this link, or, when the add-on was asked for them in the last 2 minutes, those it sends within 20 s. None: no
    /// cookies are coming (a link pasted in WinDM), the error stays as it was.
    pub async fn wait_yt_cookies(&self, url: &str) -> Option<String> {
        let asked = self.yt_cookies_asked.locked().get(url).is_some_and(|at| at.elapsed() < COOKIES_ASKED_FOR);
        wait_for_cookies(asked, || self.yt_cookies_for(url), COOKIES_WAIT, Duration::from_millis(250)).await
    }

    pub fn yt_cookies_for(&self, url: &str) -> Option<String> {
        let map = self.yt_cookies.locked();
        map.get(url).filter(|(_, at)| at.elapsed() < Duration::from_secs(2 * 3600)).map(|(t, _)| t.clone())
    }

    /// Tools a video link needs: Deno too for YouTube.
    pub fn video_tools(url: &str, ffmpeg: bool) -> Vec<crate::tools::Tool> {
        use crate::tools::Tool;
        let mut v = vec![Tool::YtDlp];
        if ffmpeg {
            v.push(Tool::Ffmpeg);
        }
        if crate::media::is_youtube(url) {
            v.push(Tool::Deno);
        }
        v
    }

    /// YouTube's bot check in WinDM's words.
    pub fn bot_check_text(&self, used_cookies: bool, from_app: bool) -> String {
        if used_cookies {
            "YouTube is still blocking this network, even with your browser's YouTube session. Try again later or on another network.".into()
        } else if from_app && self.settings().youtube_cookies_on_block {
            "YouTube wants to check this network. Open the video in your browser and use WinDM's Download video button there, or try again later.".into()
        } else {
            "YouTube wants to check this network. Try again later or on another network.".into()
        }
    }
}
