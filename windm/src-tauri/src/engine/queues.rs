//! Queues, the scheduler and the "when done" actions (close / sleep / shut down).

use crate::lock::Lock;
use super::*;

impl Engine {
    /// queues.json, or the Main queue (taking over the old daily start/pause
    /// times from Settings the first time).
    /// Also the ids of repeating queues that were running when WinDM closed: they start again by themselves (row 19).
    pub(super) fn load_queues(s: &Settings) -> (Vec<Queue>, Vec<String>) {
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
        let resume = after_restart(&mut queues);
        (queues, resume)
    }

    /// Row 19 (owner, 2026-12-27): repeating queues that were running when WinDM closed start again by themselves a
    /// moment after the start (the torrent session and the windows are up by then); the main window says so with a
    /// toast ("Queue X started again", `take_resumed_queues`).
    pub(super) fn resume_queues(self: &Arc<Self>, ids: Vec<String>) {
        if ids.is_empty() {
            return;
        }
        let engine = self.clone();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(Duration::from_secs(2)).await;
            let mut any = false;
            for id in ids {
                let name = engine.queues().into_iter().find(|q| q.id == id).map(|q| q.name);
                if let Some(name) = name {
                    if engine.start_queue(&id) {
                        engine.resumed.locked().push(name);
                        any = true;
                    }
                }
            }
            if any {
                let _ = engine.app.emit("queues-resumed", ());
            }
        });
    }

    /// Names of queues that started again after the restart, each given once (the main window's toast).
    pub fn take_resumed_queues(&self) -> Vec<String> {
        std::mem::take(&mut *self.resumed.locked())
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

    /// Create or change a queue (a new one gets an id here). Refused, with the words the Scheduler shows, when its start
    /// and stop times are the same (7.10) or another queue has its name (7.11).
    pub fn put_queue(self: &Arc<Self>, q: Queue) -> Result<Queue, String> {
        let q = {
            let mut queues = self.queues.locked();
            let at = queues.iter().position(|x| x.id == q.id && !q.id.is_empty());
            let q = stored_queue(q, at.map(|i| &queues[i]));
            if let Some(problem) = queue_problem(&q, &queues) {
                return Err(problem.into());
            }
            match at {
                Some(i) => queues[i] = q.clone(),
                None => queues.push(q.clone()),
            }
            q
        };
        self.save_queues();
        self.schedule();
        Ok(q)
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
        let running: std::collections::HashSet<String> = self.queues().into_iter().filter(|q| q.running).map(|q| q.id).collect();
        let to_running = queue.as_ref().is_some_and(|q| running.contains(q));
        // Torrents can be in queues too (owner, 2026-11-28, pop-ups plan part 2).
        for t in self.tasks.locked().iter_mut().filter(|t| ids.contains(&t.id)) {
            let from_running = t.queue.as_ref().is_some_and(|q| running.contains(q));
            t.queue = queue.clone();
            t.status = status_after_move(t.status, from_running, queue.as_deref(), to_running);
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
        {
            let mut queues = self.queues.locked();
            let Some(q) = queues.iter_mut().find(|q| q.id == id) else { return false };
            q.running = true;
            q.next_run = None;
        }
        for t in self.tasks.locked().iter_mut().filter(|t| t.queue.as_deref() == Some(id)) {
            if matches!(t.status, Status::Paused | Status::Failed) {
                super::runners::note_failed_join(t);
                t.status = Status::Queued;
                t.error = None;
            }
        }
        self.download_started();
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
        let left = queue_left(id, self.tasks().iter().map(|t| (t.queue.as_deref(), t.status)));
        if left == QueueLeft::Busy {
            return;
        }
        if left == QueueLeft::Paused {
            // A file was paused (fix 2, owner's decision): the queue stops like Stop, without its "when finished"
            // action, notice or repeat; only files that finished or failed by themselves finish a queue.
            let stopped = self.queues.locked().iter_mut().find(|q| q.id == id && q.running).map(|q| {
                q.running = false;
                q.next_run = None;
            });
            if stopped.is_some() {
                self.save_queues();
            }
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
        let countdown = self.countdowns.start();
        let _ = self.app.emit("pending-action", Pending { title, action: action.to_string(), seconds: 60 });
        let engine = self.clone();
        let action = action.to_string();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(Duration::from_secs(60)).await;
            if engine.countdowns.fire(&countdown) {
                engine.do_action(&action);
            }
        });
    }

    pub fn cancel_queue_action(&self) {
        self.countdowns.cancel();
    }

    /// A new or resumed download cancels a running countdown, and the app says so (owner's decision for fix 1).
    pub(super) fn download_started(&self) {
        if self.countdowns.download_started() {
            let _ = self.app.emit("pending-action-cancelled", "A download started.");
        }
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
            // Linux: systemctl suspend / poweroff.
            #[cfg(target_os = "linux")]
            "sleep" | "shutdown" => crate::sys::linux::power(action),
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
            let (stop_now, start_now) = schedule_due(&q, weekday, &hm);
            if stop_now && fire(format!("{}:stop", q.id)) {
                self.stop_queue(&q.id);
                continue;
            }
            if start_now && fire(format!("{}:start", q.id)) {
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
                let mut tasks = self.tasks.locked();
                let Some(i) = next_to_start(&tasks, &queues, max) else { return };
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

    /// Downloads running now outside a running queue: what "Downloads at the same time" counts (never the Site
    /// grabber's files, T-5).
    pub(super) fn busy_outside_queues(&self) -> usize {
        let running: Vec<String> = self.queues().into_iter().filter(|q| q.running).map(|q| q.id).collect();
        self.tasks()
            .iter()
            .filter(|t| t.status == Status::Downloading && !t.grabber && !t.queue.as_ref().is_some_and(|q| running.contains(q)))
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
            // T-5: the Site grabber's files never wait for the limit, so they never bring this window.
            if t.hidden || t.grabber || t.status != Status::Queued || t.queue.is_some() || engine.busy_outside_queues() < engine.settings().max_concurrent.max(1) {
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

/// The waiting download `schedule` starts next, if one may start now: one in a running queue up to that queue's
/// "files at the same time", any other up to "Downloads at the same time" (`max`). T-5 (owner, 2026-12-29): the Site
/// grabber's files have no limit (all start at once) and don't count toward it.
pub(super) fn next_to_start(tasks: &[Task], queues: &[Queue], max: usize) -> Option<usize> {
    let running_queue = |t: &Task| t.queue.as_ref().and_then(|q| queues.iter().find(|x| &x.id == q && x.running));
    let busy = |q: Option<&str>| {
        tasks
            .iter()
            .filter(|t| t.status == Status::Downloading)
            .filter(|t| match q {
                Some(id) => running_queue(t).is_some_and(|x| x.id == id),
                None => running_queue(t).is_none() && !t.grabber,
            })
            .count()
    };
    tasks.iter().position(|t| {
        t.status == Status::Queued
            && match running_queue(t) {
                Some(q) => busy(Some(&q.id)) < q.max_concurrent.max(1),
                None => t.grabber || busy(None) < max,
            }
    })
}

#[cfg(test)]
mod grabber_limit_tests {
    use super::*;

    fn task(id: &str, status: &str, grabber: bool) -> Task {
        serde_json::from_value(serde_json::json!({ "id": id, "url": "https://example.com/a.png", "fileName": "a.png", "path": "a.png", "category": "images",
            "status": status, "downloaded": 0, "total": null, "error": null, "connections": 1, "addedAt": 1, "completedAt": null, "grabber": grabber }))
        .unwrap()
    }

    /// Start what `schedule` would start, one after the other, and say which ones run.
    fn run_all(mut tasks: Vec<Task>, max: usize) -> Vec<String> {
        while let Some(i) = next_to_start(&tasks, &[], max) {
            tasks[i].status = Status::Downloading;
        }
        tasks.iter().filter(|t| t.status == Status::Downloading).map(|t| t.id.clone()).collect()
    }

    /// T-5: with "Downloads at the same time" = 2, every Site grabber file starts at once; normal downloads keep the
    /// limit, and the running grabber files don't take their places.
    #[test]
    fn t_5_grabber_files_skip_the_limit_and_dont_count() {
        let mut tasks: Vec<Task> = (0..5).map(|i| task(&format!("g{i}"), "queued", true)).collect();
        tasks.extend((0..3).map(|i| task(&format!("n{i}"), "queued", false)));
        assert_eq!(run_all(tasks, 2), ["g0", "g1", "g2", "g3", "g4", "n0", "n1"]);
        // Two normal downloads already running: a new grabber file still starts, a normal one waits.
        let tasks = vec![task("a", "downloading", false), task("b", "downloading", false), task("n", "queued", false), task("g", "queued", true)];
        assert_eq!(next_to_start(&tasks, &[], 2), Some(3));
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

/// The close / sleep / shut-down countdowns (fixes 1 and 3). Each has its own token: one shared "cancelled" flag was
/// cleared by the next countdown or queue start, which brought a cancelled countdown back.
#[derive(Default)]
pub(super) struct Countdowns(Mutex<Vec<CancellationToken>>);

/// One countdown, from `Countdowns::start`.
pub(super) struct Countdown(CancellationToken);

impl Countdowns {
    /// A countdown begins.
    pub(super) fn start(&self) -> Countdown {
        let token = CancellationToken::new();
        let mut list = self.0.locked();
        list.retain(|t| !t.is_cancelled());
        list.push(token.clone());
        Countdown(token)
    }

    /// Its 60 seconds are over: true when its action should run now (it wasn't cancelled).
    pub(super) fn fire(&self, c: &Countdown) -> bool {
        let _list = self.0.locked();
        if c.0.is_cancelled() {
            return false;
        }
        c.0.cancel(); // over: nothing left to cancel
        true
    }

    /// Cancel every running countdown: true when one was running.
    pub(super) fn cancel(&self) -> bool {
        let mut any = false;
        for t in self.0.locked().drain(..) {
            any |= !t.is_cancelled();
            t.cancel();
        }
        any
    }

    /// A new or resumed download cancels a running countdown (owner's decision for fix 1): true when it did.
    pub(super) fn download_started(&self) -> bool {
        self.cancel()
    }
}

#[cfg(test)]
mod countdown_tests {
    use super::*;

    #[test]
    fn fix_1_a_download_started_during_the_countdown_cancels_it() {
        let c = Countdowns::default();
        let all_done = c.start();
        assert!(c.download_started(), "the app says the countdown was cancelled");
        assert!(!c.fire(&all_done), "the PC must not shut down under a running download");
    }

    #[test]
    fn fix_1_a_download_without_a_countdown_says_nothing() {
        let c = Countdowns::default();
        assert!(!c.download_started());
        let done = c.start();
        assert!(c.fire(&done), "a countdown nobody cancelled still runs its action");
        assert!(!c.download_started(), "a countdown whose action already ran isn't cancelled again");
    }

    #[test]
    fn fix_3_a_cancelled_countdown_stays_cancelled_when_another_begins() {
        let c = Countdowns::default();
        let first = c.start();
        c.cancel();
        let second = c.start();
        assert!(!c.fire(&first), "the cancelled countdown came back");
        assert!(c.fire(&second));
    }

    #[test]
    fn fix_3_a_cancelled_countdown_stays_cancelled_when_a_queue_starts() {
        let c = Countdowns::default();
        let first = c.start();
        c.cancel();
        c.download_started(); // what start_queue does now (it cleared the shared flag before)
        assert!(!c.fire(&first), "the cancelled countdown came back");
    }

    #[test]
    fn cancel_stops_every_running_countdown() {
        let c = Countdowns::default();
        let (a, b) = (c.start(), c.start());
        assert!(c.cancel());
        assert!(!c.fire(&a) && !c.fire(&b));
        assert!(!c.cancel(), "nothing left to cancel");
    }
}

/// What a running queue has left (fix 2).
#[derive(Debug, PartialEq)]
pub(super) enum QueueLeft {
    /// A file still downloads or waits.
    Busy,
    /// Nothing runs, but a file was paused: the queue didn't finish by itself.
    Paused,
    /// Every file finished or failed by itself.
    Done,
}

/// A queue as put_queue keeps it: limits in range, days 0–6 once each, a name; `existing` is the queue it changes
/// (None: a new one, which gets its id here).
fn stored_queue(mut q: Queue, existing: Option<&Queue>) -> Queue {
    q.max_concurrent = q.max_concurrent.clamp(1, 10);
    q.repeat_minutes = q.repeat_minutes.clamp(1, 7 * 24 * 60);
    q.days.retain(|d| *d < 7);
    q.days.sort_unstable();
    q.days.dedup();
    if q.name.trim().is_empty() {
        q.name = "Queue".into();
    }
    match existing {
        Some(existing) => {
            q.running = existing.running;
            // A changed Repeat number moves the waiting round at once (row 19, owner 2026-12-27): it counts from
            // when the queue finished, not from the old gap.
            q.next_run = if q.repeat_enabled { existing.next_run.map(|at| moved_round(at, existing.repeat_minutes, q.repeat_minutes)) } else { None };
        }
        // A new queue starts from the defaults with only its name (fix 7.05: "New queue" and Download later's new
        // queue sent the picked / Main queue, whose days, times and limit it kept).
        None => q = Queue { id: uuid::Uuid::new_v4().to_string(), name: q.name, ..Queue::default() },
    }
    q
}

/// The Scheduler's answers (7.10, 7.11), shown under the box and not logged (`commands::tasks::engine_words`).
pub const SAME_TIMES: &str = "Start and stop can't be the same time";
pub const QUEUE_NAME_TAKEN: &str = "A queue with this name already exists";

/// Why a queue as it would be stored can't be kept, in the Scheduler's words; `queues` are all queues now (the one it
/// changes among them). 7.10 (owner, 2026-12-27): start and stop at the same minute, both switched on (the start came
/// 15 s late and the stop never came). 7.11: a name another queue has (they couldn't be told apart in Move to queue);
/// compared without spaces around it and without upper / lower case, as Windows compares file names.
fn queue_problem(q: &Queue, queues: &[Queue]) -> Option<&'static str> {
    if q.start_enabled && q.stop_enabled && q.start_time == q.stop_time {
        return Some(SAME_TIMES);
    }
    let name = q.name.trim().to_lowercase();
    if queues.iter().any(|x| x.id != q.id && x.name.trim().to_lowercase() == name) {
        return Some(QUEUE_NAME_TAKEN);
    }
    None
}

#[cfg(test)]
mod queue_problem_tests {
    use super::*;

    fn two() -> Vec<Queue> {
        vec![Queue::default(), Queue { id: "n".into(), name: "nite".into(), ..Queue::default() }]
    }

    /// 7.10: equal start and stop times are refused when both are on; with one switched off they can't clash.
    #[test]
    fn s7_10_equal_start_and_stop_times_are_refused() {
        let same = Queue { start_enabled: true, stop_enabled: true, start_time: "01:16".into(), stop_time: "01:16".into(), ..Queue::default() };
        assert_eq!(queue_problem(&same, &two()), Some("Start and stop can't be the same time"));
        assert_eq!(queue_problem(&Queue { stop_enabled: false, ..same.clone() }, &two()), None);
        assert_eq!(queue_problem(&Queue { stop_time: "01:17".into(), ..same }, &two()), None);
    }

    /// 7.11: a name another queue has is refused (also in other upper / lower case or with spaces); the queue's own
    /// name, kept while something else changes, is fine.
    #[test]
    fn s7_11_a_name_another_queue_has_is_refused() {
        let qs = two();
        let main_as_nite = Queue { name: "nite".into(), ..Queue::default() };
        assert_eq!(queue_problem(&main_as_nite, &qs), Some("A queue with this name already exists"));
        assert_eq!(queue_problem(&Queue { name: " Nite ".into(), ..Queue::default() }, &qs), Some("A queue with this name already exists"));
        let new_one = Queue { id: "new".into(), name: "Main queue".into(), ..Queue::default() };
        assert_eq!(queue_problem(&new_one, &qs), Some("A queue with this name already exists"));
        assert_eq!(queue_problem(&qs[1].clone(), &qs), None, "its own name");
        assert_eq!(queue_problem(&Queue { name: "day".into(), ..Queue::default() }, &qs), None);
    }
}

/// A waiting round at `at` set `old` minutes after the queue finished, moved to `new` minutes after it.
fn moved_round(at: u64, old: u32, new: u32) -> u64 {
    at.saturating_sub(old as u64 * 60_000) + new as u64 * 60_000
}

#[cfg(test)]
mod new_queue_tests {
    use super::*;

    /// Fix 7.05: a new queue made while another was picked starts from the defaults, with only its own name; before,
    /// it had the picked queue's days (Monday only), 11 PM, 1:17 AM and its limit.
    #[test]
    fn fix_7_05_a_new_queue_does_not_copy_the_picked_queue() {
        let picked = Queue {
            id: "nite".into(),
            name: "nite".into(),
            max_concurrent: 5,
            start_time: "23:00".into(),
            stop_time: "01:17".into(),
            days: vec![0],
            repeat_minutes: 90,
            ..Queue::default()
        };
        // What "New queue" sends: the picked queue with no id, a new name and the switches off.
        let sent = Queue { id: String::new(), name: "Queue 2".into(), start_enabled: false, stop_enabled: false, repeat_enabled: false, on_done: "nothing".into(), ..picked };
        let made = stored_queue(sent, None);
        let d = Queue::default();
        assert!(!made.id.is_empty() && made.id != "nite" && made.id != MAIN_QUEUE);
        assert_eq!(made.name, "Queue 2");
        assert_eq!(made.days, d.days, "the picked queue's days were copied");
        assert_eq!((made.start_time.as_str(), made.stop_time.as_str()), (d.start_time.as_str(), d.stop_time.as_str()), "its times were copied");
        assert_eq!(made.max_concurrent, d.max_concurrent, "its limit was copied");
        assert_eq!(made.repeat_minutes, d.repeat_minutes);
    }

    /// Changing a queue still keeps what was sent (in range) and its running state.
    #[test]
    fn fix_7_05_changing_a_queue_keeps_its_settings() {
        let old = Queue { id: "q".into(), running: true, ..Queue::default() };
        let sent = Queue { id: "q".into(), name: "nite".into(), days: vec![3, 0, 3, 9], start_time: "23:00".into(), max_concurrent: 50, ..Queue::default() };
        let kept = stored_queue(sent, Some(&old));
        assert_eq!((kept.id.as_str(), kept.name.as_str(), kept.start_time.as_str()), ("q", "nite", "23:00"));
        assert_eq!(kept.days, vec![0, 3]);
        assert_eq!(kept.max_concurrent, 10);
        assert!(kept.running);
    }
}

/// A download's status after it moved to queue `to` (None: out of every queue) (S-30). A waiting one that left a running
/// queue, or went into a queue that isn't running, waits stopped again (as "Download later" adds it), instead of
/// starting at once next to the queue; in a running queue it waits for its turn there. Running ones are left alone.
pub(super) fn status_after_move(status: Status, from_running: bool, to: Option<&str>, to_running: bool) -> Status {
    if status == Status::Queued && !to_running && (from_running || to.is_some()) {
        return Status::Paused;
    }
    status
}

#[cfg(test)]
mod move_tests {
    use super::*;

    #[test]
    fn s30_a_waiting_file_taken_out_of_a_running_queue_does_not_start() {
        assert_eq!(status_after_move(Status::Queued, true, None, false), Status::Paused, "taken out of a running queue");
        assert_eq!(status_after_move(Status::Queued, true, Some("b"), false), Status::Paused, "moved to a stopped queue");
        assert_eq!(status_after_move(Status::Queued, false, Some("b"), false), Status::Paused, "a waiting download put in a stopped queue");
        assert_eq!(status_after_move(Status::Queued, true, Some("b"), true), Status::Queued, "waits for its turn in the other running queue");
        assert_eq!(status_after_move(Status::Queued, false, None, false), Status::Queued, "not in a queue before or after");
        assert_eq!(status_after_move(Status::Downloading, true, None, false), Status::Downloading, "a running one keeps running");
        assert_eq!(status_after_move(Status::Paused, true, None, false), Status::Paused);
        assert_eq!(status_after_move(Status::Completed, true, None, false), Status::Completed);
    }
}

/// What queue `id` has left, from its downloads' (queue, status).
pub(super) fn queue_left<'a>(id: &str, tasks: impl IntoIterator<Item = (Option<&'a str>, Status)>) -> QueueLeft {
    let mine: Vec<Status> = tasks.into_iter().filter(|(q, _)| *q == Some(id)).map(|(_, s)| s).collect();
    if mine.iter().any(|s| matches!(s, Status::Queued | Status::Downloading)) {
        return QueueLeft::Busy;
    }
    if mine.contains(&Status::Paused) {
        return QueueLeft::Paused;
    }
    QueueLeft::Done
}

#[cfg(test)]
mod queue_done_tests {
    use super::*;

    #[test]
    fn fix_2_pausing_the_last_file_does_not_finish_the_queue() {
        let tasks = [(Some("q"), Status::Completed), (Some("q"), Status::Paused), (None, Status::Downloading)];
        assert_eq!(queue_left("q", tasks), QueueLeft::Paused);
    }

    #[test]
    fn fix_2_a_queue_whose_files_finished_or_failed_is_done() {
        let tasks = [(Some("q"), Status::Completed), (Some("q"), Status::Failed), (Some("other"), Status::Paused)];
        assert_eq!(queue_left("q", tasks), QueueLeft::Done);
        assert_eq!(queue_left("q", [(Some("q"), Status::Completed), (Some("q"), Status::Queued)]), QueueLeft::Busy);
        assert_eq!(queue_left("q", [(Some("q"), Status::Paused), (Some("q"), Status::Downloading)]), QueueLeft::Busy);
        assert_eq!(queue_left("q", [(Some("q"), Status::Seeding)]), QueueLeft::Done, "a torrent is done for its queue once downloaded");
    }
}

/// Queues as WinDM starts: none is running yet, and a repeating queue keeps its next round (fix 19: it stopped for
/// good after a restart); a time already past runs at the next check. Returns the repeating queues that were running
/// when WinDM closed: they start again by themselves (row 19, owner 2026-12-27); other queues start again only by
/// their schedule or by hand.
fn after_restart(queues: &mut [Queue]) -> Vec<String> {
    let mut resume = Vec::new();
    for q in queues {
        if q.running && q.repeat_enabled {
            resume.push(q.id.clone());
        }
        q.running = false;
        if !q.repeat_enabled {
            q.next_run = None;
        }
    }
    resume
}

#[cfg(test)]
mod restart_tests {
    use super::*;

    /// Fix 19: a repeating queue waiting for its next round still has it after a restart (a time already past runs at
    /// the next schedule check, within a minute).
    #[test]
    fn fix_19_a_repeating_queue_keeps_its_next_round_after_a_restart() {
        let mut qs = vec![Queue { repeat_enabled: true, next_run: Some(1_000), running: false, ..Queue::default() }];
        after_restart(&mut qs);
        assert_eq!(qs[0].next_run, Some(1_000), "the repeat was lost");
    }

    /// A running queue without repeat starts again only by its schedule or by hand; a queue without repeat has no
    /// next round.
    #[test]
    fn fix_19_running_queues_stop_and_queues_without_repeat_have_no_next_round() {
        let mut qs = vec![
            Queue { running: true, ..Queue::default() },
            Queue { id: "q2".into(), repeat_enabled: false, next_run: Some(1_000), ..Queue::default() },
        ];
        assert!(after_restart(&mut qs).is_empty(), "a queue without repeat started again by itself");
        assert!(!qs[0].running);
        assert_eq!(qs[1].next_run, None);
    }

    /// Row 19: a repeating queue that was running when WinDM closed is given back to start again by itself; one that
    /// was waiting for its round is not (its round still comes).
    #[test]
    fn row_19_a_repeating_queue_running_at_close_starts_again() {
        let mut qs = vec![
            Queue { id: "night".into(), repeat_enabled: true, running: true, ..Queue::default() },
            Queue { id: "waits".into(), repeat_enabled: true, next_run: Some(5_000), ..Queue::default() },
        ];
        assert_eq!(after_restart(&mut qs), vec!["night".to_string()]);
        assert!(!qs[0].running, "it is started by start_queue, which also queues its files");
        assert_eq!(qs[1].next_run, Some(5_000));
    }

    /// Row 19: a changed Repeat number moves the waiting round at once, counted from when the queue finished.
    #[test]
    fn row_19_a_changed_repeat_number_moves_the_next_round() {
        let finished = 10_000_000;
        let old = Queue { id: "q".into(), repeat_enabled: true, repeat_minutes: 120, next_run: Some(finished + 120 * 60_000), ..Queue::default() };
        let sent = Queue { repeat_minutes: 5, next_run: None, ..old.clone() };
        assert_eq!(stored_queue(sent, Some(&old)).next_run, Some(finished + 5 * 60_000), "the round stayed 2 hours away");
        let same = Queue { name: "renamed".into(), ..old.clone() };
        assert_eq!(stored_queue(same, Some(&old)).next_run, old.next_run, "an unchanged number keeps the round");
        let off = Queue { repeat_enabled: false, ..old.clone() };
        assert_eq!(stored_queue(off, Some(&old)).next_run, None);
        let waiting_none = Queue { next_run: None, ..old.clone() };
        assert_eq!(stored_queue(Queue { repeat_minutes: 5, ..waiting_none.clone() }, Some(&waiting_none)).next_run, None, "no round waiting: none is made");
    }
}

/// (stop, start): whether a queue's schedule stops or starts it at this minute (weekday 0 = Monday, hm "HH:MM").
/// A stop time before the start time ends the night that began the day before (fix 20: start 11 PM, stop 1 AM,
/// days Monday stops on Tuesday at 1 AM; before, it was checked against Tuesday and never came).
pub(super) fn schedule_due(q: &Queue, weekday: u8, hm: &str) -> (bool, bool) {
    let today = q.days.contains(&weekday);
    let overnight = q.start_enabled && q.stop_time < q.start_time;
    let stop_day = if overnight { q.days.contains(&((weekday + 6) % 7)) } else { today };
    (q.stop_enabled && stop_day && hm == q.stop_time, q.start_enabled && today && hm == q.start_time)
}

#[cfg(test)]
mod schedule_tests {
    use super::*;

    fn night(days: Vec<u8>) -> Queue {
        Queue { start_enabled: true, start_time: "23:00".into(), stop_enabled: true, stop_time: "01:17".into(), days, ..Queue::default() }
    }

    /// Fix 20: start 11 PM, stop 1:17 AM, days Monday: it stops on Tuesday at 1:17 (the night that began on Monday).
    #[test]
    fn fix_20_a_stop_after_midnight_belongs_to_the_night_before() {
        let q = night(vec![0]);
        assert_eq!(schedule_due(&q, 1, "01:17"), (true, false), "Monday night's queue didn't stop on Tuesday at 1:17");
        assert_eq!(schedule_due(&q, 0, "01:17"), (false, false), "Monday 1:17 ends Sunday's night, which isn't scheduled");
        assert_eq!(schedule_due(&q, 0, "23:00"), (false, true));
        assert_eq!(schedule_due(&q, 1, "23:00"), (false, false));
        // Sunday night (day 6) stops on Monday (day 0).
        assert_eq!(schedule_due(&night(vec![6]), 0, "01:17"), (true, false));
    }

    /// A stop later on the same day, or a stop without a start, still goes by today's day list.
    #[test]
    fn fix_20_a_stop_on_the_same_day_is_unchanged() {
        let day = Queue { start_enabled: true, start_time: "02:00".into(), stop_enabled: true, stop_time: "08:00".into(), days: vec![0], ..Queue::default() };
        assert_eq!(schedule_due(&day, 0, "08:00"), (true, false));
        assert_eq!(schedule_due(&day, 1, "08:00"), (false, false));
        let stop_only = Queue { stop_enabled: true, stop_time: "01:00".into(), days: vec![0], ..Queue::default() };
        assert_eq!(schedule_due(&stop_only, 0, "01:00"), (true, false));
        assert_eq!(schedule_due(&stop_only, 1, "01:00"), (false, false));
    }
}
