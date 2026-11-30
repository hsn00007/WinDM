//! Queues, the scheduler and the "when done" actions (close / sleep / shut down).

use crate::lock::Lock;
use super::*;

impl Engine {
    /// queues.json, or the Main queue (taking over the old daily start/pause
    /// times from Settings the first time).
    pub(super) fn load_queues(s: &Settings) -> Vec<Queue> {
        let mut queues: Vec<Queue> = read_json("queues.json").unwrap_or_else(|| {
            vec![Queue {
                start_enabled: s.schedule_start_enabled,
                start_time: s.schedule_start.clone(),
                stop_enabled: s.schedule_stop_enabled,
                stop_time: s.schedule_stop.clone(),
                ..Queue::default()
            }]
        });
        if !queues.iter().any(|q| q.id == MAIN_QUEUE) {
            queues.insert(0, Queue::default());
        }
        for q in &mut queues {
            q.running = false; // queues start again by schedule or by hand
            q.next_run = None;
        }
        queues
    }

    pub fn queues(&self) -> Vec<Queue> {
        self.queues.locked().clone()
    }

    pub(super) fn save_queues(&self) {
        let mut qs = Vec::new();
        save_in_order("queues.json", || {
            qs = self.queues();
            qs.clone()
        });
        let _ = self.app.emit("queues", &qs);
        self.changed();
    }

    /// Create or change a queue (a new one gets an id here).
    pub fn put_queue(self: &Arc<Self>, mut q: Queue) -> Queue {
        q.max_concurrent = q.max_concurrent.clamp(1, 10);
        q.repeat_minutes = q.repeat_minutes.clamp(1, 7 * 24 * 60);
        q.days.retain(|d| *d < 7);
        q.days.sort_unstable();
        q.days.dedup();
        if q.name.trim().is_empty() {
            q.name = "Queue".into();
        }
        {
            let mut queues = self.queues.locked();
            if let Some(existing) = queues.iter_mut().find(|x| x.id == q.id && !q.id.is_empty()) {
                q.running = existing.running;
                q.next_run = if q.repeat_enabled { existing.next_run } else { None };
                *existing = q.clone();
            } else {
                q.id = uuid::Uuid::new_v4().to_string();
                q.running = false;
                q.next_run = None;
                queues.push(q.clone());
            }
        }
        self.save_queues();
        self.schedule();
        q
    }

    /// Delete a queue; its downloads stay in the list, outside any queue.
    pub fn delete_queue(&self, id: &str) {
        if id == MAIN_QUEUE {
            return;
        }
        self.queues.locked().retain(|q| q.id != id);
        for t in self.tasks.locked().iter_mut().filter(|t| t.queue.as_deref() == Some(id)) {
            t.queue = None;
        }
        self.save_queues();
        self.save();
    }

    /// Put downloads into a queue (or take them out with `None`).
    pub fn set_task_queue(self: &Arc<Self>, ids: &[String], queue: Option<String>) {
        let queue = queue.filter(|q| self.queues().iter().any(|x| &x.id == q));
        // Torrents can be in queues too (owner, 2026-11-28, pop-ups plan part 2).
        for t in self.tasks.locked().iter_mut().filter(|t| ids.contains(&t.id)) {
            t.queue = queue.clone();
        }
        // A running queue whose last downloads were taken out stops (the app asked first), instead of staying
        // "Running · 0 of 0 done" (owner, FEEDBACK #170).
        let used: std::collections::HashSet<String> = self.tasks.locked().iter().filter_map(|t| t.queue.clone()).collect();
        let stopped = {
            let mut queues = self.queues.locked();
            let mut any = false;
            for q in queues.iter_mut().filter(|q| q.running && !used.contains(&q.id)) {
                q.running = false;
                q.next_run = None;
                any = true;
            }
            any
        };
        if stopped {
            self.save_queues();
        }
        self.save();
        self.schedule();
    }

    /// Move a download up (-1) or down (+1) among the downloads of its queue.
    pub fn move_task(&self, id: &str, delta: i32) {
        {
            let mut tasks = self.tasks.locked();
            let Some(i) = tasks.iter().position(|t| t.id == id) else { return };
            let q = tasks[i].queue.clone();
            let same: Vec<usize> = tasks.iter().enumerate().filter(|(_, t)| t.queue == q).map(|(j, _)| j).collect();
            let Some(k) = same.iter().position(|&j| j == i) else { return };
            let target = k as i32 + delta;
            if target < 0 || target as usize >= same.len() {
                return;
            }
            tasks.swap(i, same[target as usize]);
        }
        self.save();
    }

    /// Start processing a queue: every unfinished download in it waits for
    /// its turn ("files at the same time").
    /// Returns false (and starts nothing) for a queue with no downloads in it, so it never flashes
    /// "Running · 0 of 0" (owner, FEEDBACK #171).
    pub fn start_queue(self: &Arc<Self>, id: &str) -> bool {
        if !self.tasks.locked().iter().any(|t| t.queue.as_deref() == Some(id)) {
            return false;
        }
        self.action_cancelled.store(false, Ordering::Release);
        {
            let mut queues = self.queues.locked();
            let Some(q) = queues.iter_mut().find(|q| q.id == id) else { return false };
            q.running = true;
            q.next_run = None;
        }
        for t in self.tasks.locked().iter_mut().filter(|t| t.queue.as_deref() == Some(id)) {
            if matches!(t.status, Status::Paused | Status::Failed) {
                t.status = Status::Queued;
                t.error = None;
            }
        }
        self.save_queues();
        self.save();
        self.schedule();
        self.check_queue_done(id);
        true
    }

    /// Stop a queue: its running and waiting downloads pause; no repeat.
    pub fn stop_queue(self: &Arc<Self>, id: &str) {
        {
            let mut queues = self.queues.locked();
            let Some(q) = queues.iter_mut().find(|q| q.id == id) else { return };
            q.running = false;
            q.next_run = None;
        }
        let ids: Vec<String> = self
            .tasks()
            .into_iter()
            .filter(|t| t.queue.as_deref() == Some(id) && matches!(t.status, Status::Queued | Status::Downloading))
            .map(|t| t.id)
            .collect();
        for t in ids {
            self.pause(&t);
        }
        self.save_queues();
    }

    /// When a running queue has nothing left to do: schedule its repeat, or
    /// do its "when finished" action.
    pub(super) fn check_queue_done(self: &Arc<Self>, id: &str) {
        let busy = self.tasks().iter().any(|t| t.queue.as_deref() == Some(id) && matches!(t.status, Status::Queued | Status::Downloading));
        if busy {
            return;
        }
        let q = {
            let mut queues = self.queues.locked();
            let Some(q) = queues.iter_mut().find(|q| q.id == id && q.running) else { return };
            q.running = false;
            q.next_run = q.repeat_enabled.then(|| now_ms() + q.repeat_minutes as u64 * 60_000);
            q.clone()
        };
        self.save_queues();
        let _ = self.app.emit("queue-finished", &q);
        crate::notify::send(&self.app, &self.settings(), crate::notify::Event::QueueFinished, &q.name);
        if !q.repeat_enabled && q.on_done != "nothing" {
            self.pending_action(format!("{} finished", q.name), &q.on_done);
        }
    }

    /// Close WinDM / sleep / shut down after 60 seconds, unless cancelled
    /// (the app shows a countdown banner with Cancel).
    pub(super) fn pending_action(self: &Arc<Self>, title: String, action: &str) {
        #[derive(Serialize, Clone)]
        struct Pending {
            title: String,
            action: String,
            seconds: u64,
        }
        self.action_cancelled.store(false, Ordering::Release);
        let _ = self.app.emit("pending-action", Pending { title, action: action.to_string(), seconds: 60 });
        let engine = self.clone();
        let action = action.to_string();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(Duration::from_secs(60)).await;
            if !engine.action_cancelled.load(Ordering::Acquire) {
                engine.do_action(&action);
            }
        });
    }

    pub fn cancel_queue_action(&self) {
        self.action_cancelled.store(true, Ordering::Release);
    }

    pub(super) fn do_action(&self, action: &str) {
        let run = |exe: &str, args: &[&str]| {
            let _ = std::process::Command::new(exe).args(args).spawn();
        };
        match action {
            "exit" => self.app.exit(0),
            // Windows: sleeps, or hibernates when hibernation is turned on.
            "sleep" if cfg!(windows) => run("rundll32.exe", &["powrprof.dll,SetSuspendState", "0,1,0"]),
            "shutdown" if cfg!(windows) => run("shutdown.exe", &["/s", "/t", "0"]),
            _ => {}
        }
    }

    /// A repeating queue's next round: finished files that changed on the
    /// server (size or Last-Modified) download again, then the queue starts.
    pub(super) async fn repeat_queue(self: &Arc<Self>, id: &str) {
        {
            let mut queues = self.queues.locked();
            let Some(q) = queues.iter_mut().find(|q| q.id == id) else { return };
            q.next_run = None;
        }
        let done: Vec<Task> = self.tasks().into_iter().filter(|t| t.queue.as_deref() == Some(id) && t.kind == Kind::File && t.status == Status::Completed).collect();
        for t in done {
            let Ok(info) = windm_core::probe(&client(), &t.url).await else { continue };
            let size_changed = matches!((info.total_size, t.total), (Some(a), Some(b)) if a != b);
            let newer = info
                .last_modified
                .as_deref()
                .and_then(|lm| chrono::DateTime::parse_from_rfc2822(lm).ok())
                .is_some_and(|lm| lm.timestamp_millis() as u64 > t.completed_at.unwrap_or(0));
            if size_changed || newer {
                let _ = std::fs::remove_file(&t.path);
                self.update(&t.id, |task| {
                    task.status = Status::Paused;
                    task.downloaded = 0;
                    task.total = None;
                    task.completed_at = None;
                });
            }
        }
        self.start_queue(id);
    }

    /// Each queue's start/stop times on its days, and repeats, in local time.
    pub(super) fn check_schedule(self: &Arc<Self>) {
        self.apply_limits(); // alternative-limit schedule
        use chrono::Datelike;
        let now = chrono::Local::now();
        let hm = now.format("%H:%M").to_string();
        let stamp = now.format("%Y-%m-%d %H:%M").to_string();
        let weekday = now.weekday().num_days_from_monday() as u8;
        let queues = self.queues();
        let fire = |key: String| {
            let mut fired = self.fired.locked();
            if fired.get(&key) == Some(&stamp) {
                return false;
            }
            fired.insert(key, stamp.clone());
            true
        };
        for q in queues {
            let today = q.days.contains(&weekday);
            if q.stop_enabled && today && hm == q.stop_time && fire(format!("{}:stop", q.id)) {
                self.stop_queue(&q.id);
                continue;
            }
            if q.start_enabled && today && hm == q.start_time && fire(format!("{}:start", q.id)) {
                self.start_queue(&q.id);
                continue;
            }
            if let Some(at) = q.next_run {
                if now_ms() >= at {
                    let engine = self.clone();
                    let id = q.id.clone();
                    tauri::async_runtime::spawn(async move { engine.repeat_queue(&id).await });
                }
            }
        }
    }

    /// Start waiting tasks: tasks of a running queue up to that queue's
    /// "files at the same time", everything else up to the global limit.
    /// One limit for files, videos, music and torrents together (owner, 2026-11-28, `docs/plans/limit-dialog.md`):
    /// a downloading torrent counts like a file, a seeding one doesn't (its status is Seeding). A torrent in a running
    /// queue counts toward the queue's limit and is done for the queue once it has downloaded.
    pub(super) fn schedule(self: &Arc<Self>) {
        let max = self.settings().max_concurrent;
        loop {
            let next = {
                let queues = self.queues.locked().clone();
                let running_queue = |t: &Task| t.queue.as_ref().and_then(|q| queues.iter().find(|x| &x.id == q && x.running));
                let mut tasks = self.tasks.locked();
                let busy = |q: Option<&str>| {
                    tasks
                        .iter()
                        .filter(|t| t.status == Status::Downloading)
                        .filter(|t| match q {
                            Some(id) => running_queue(t).is_some_and(|x| x.id == id),
                            None => running_queue(t).is_none(),
                        })
                        .count()
                };
                let pick = tasks.iter().position(|t| {
                    t.status == Status::Queued
                        && match running_queue(t) {
                            Some(q) => busy(Some(&q.id)) < q.max_concurrent.max(1),
                            None => busy(None) < max,
                        }
                });
                let Some(i) = pick else { return };
                let t = &mut tasks[i];
                t.status = Status::Downloading;
                t.speed = 0.0;
                // Shown at once (owner): the first bytes can take a few seconds.
                if t.kind != Kind::Torrent {
                    t.stage = Some("Connecting".into());
                }
                t.clone()
            };
            if next.kind == Kind::Torrent {
                self.changed();
                self.save();
                let engine = self.clone();
                tauri::async_runtime::spawn(async move { engine.torrent_start(&next).await });
                continue;
            }
            let cancel = CancellationToken::new();
            self.active.locked().insert(next.id.clone(), cancel.clone());
            self.changed();
            crate::errors::note(&self.app, area_of(next.kind), &next.url, "Download started");
            let engine = self.clone();
            tauri::async_runtime::spawn(async move { engine.run(next, cancel).await });
        }
    }

    /// Downloads running now outside a running queue: what "Downloads at the same time" counts.
    pub(super) fn busy_outside_queues(&self) -> usize {
        let running: Vec<String> = self.queues().into_iter().filter(|q| q.running).map(|q| q.id).collect();
        self.tasks()
            .iter()
            .filter(|t| t.status == Status::Downloading && !t.queue.as_ref().is_some_and(|q| running.contains(q)))
            .count()
    }

    /// "Download limit reached" (owner, 2026-11-28, `docs/plans/limit-dialog.md`): a download just added with "start"
    /// is still Waiting because the limit is full. One window at a time; it starts by itself when one finishes.
    /// Checked a moment later: a browser download is added, then hidden while its Download file window asks (that
    /// window's Start checks again, `answer_prestarted`). Async also because opening a window from a sync caller
    /// deadlocks on Windows (v1.8 test #64).
    pub(crate) fn limit_check(self: &Arc<Self>, id: &str) {
        let (engine, id) = (self.clone(), id.to_string());
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(Duration::from_millis(300)).await;
            let Some(t) = engine.task(&id) else { return };
            if t.hidden || t.status != Status::Queued || t.queue.is_some() || engine.busy_outside_queues() < engine.settings().max_concurrent.max(1) {
                return;
            }
            engine.window_payloads.locked().insert("now".into(), serde_json::json!({ "taskId": t.id }));
            // Already showing (a playlist or a page of links adds many at once): it says the newest one instead of
            // keeping old words (owner, 2026-11-29: it named a download that was running by then).
            if let Some(w) = tauri::Manager::get_webview_window(&engine.app, "limit-now") {
                let _ = tauri::Emitter::emit_to(&w, "limit-now", "payload-changed", ());
                return;
            }
            crate::open_small_window(&engine.app, "limit", "now", "Download limit reached · WinDM", 480.0, 300.0);
        });
    }
}

/// The Activity list's area for a download kind (owner, #144).
pub(super) fn area_of(kind: Kind) -> &'static str {
    match kind {
        Kind::File => "Downloader",
        Kind::Video | Kind::Social => "Video",
        Kind::Torrent => "Torrents",
    }
}
