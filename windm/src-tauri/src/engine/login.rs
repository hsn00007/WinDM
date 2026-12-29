//! Sign-in for downloads (phase 7, Round G; owner's answers 2026-11-30): an FTP / SFTP server or a site (HTTP 401)
//! that asks for a user name and password gets a small "Sign in" window like the Download file window. The login is
//! kept in memory for that download until WinDM closes (Pause / Resume work; after a restart Resume asks again) and
//! never written anywhere. FTP / FTPS / SFTP downloads themselves run here too (`crate::remote`).

use crate::lock::Lock;
use super::*;

impl Engine {
    /// The sign-in window for a download; `wrong` = the last user name / password was refused.
    pub(super) fn ask_login(&self, task: &Task, wrong: bool) {
        let host = host_of(&task.url).unwrap_or_default();
        let kind = match url::Url::parse(&task.url).map(|u| u.scheme().to_string()).unwrap_or_default().as_str() {
            "sftp" => "SFTP",
            "ftp" | "ftps" | "ftpes" => "FTP",
            _ => "site",
        };
        let payload = serde_json::json!({ "taskId": task.id, "host": host, "name": task.file_name, "kind": kind, "wrong": wrong });
        // A window of its own each time: after a refused sign-in the answer comes back before the last window has
        // closed itself, and reusing that one showed nothing.
        static ASKS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let window = format!("{}-{}", task.id, ASKS.fetch_add(1, Ordering::Relaxed));
        self.window_payloads.locked().insert(window.clone(), payload);
        crate::open_small_window(&self.app, "login", &window, "Sign in · WinDM", 480.0, 300.0);
    }

    /// Sign in pressed: keep the login for this download (memory only) and try again.
    pub fn sign_in(self: &Arc<Self>, id: &str, user: String, password: String) -> Result<(), String> {
        if self.task(id).is_none() {
            return Err("Download not found".into());
        }
        self.logins.locked().insert(id.to_string(), (user, password));
        self.resume(id);
        Ok(())
    }

    /// The login the sign-in window gave for this download, if any.
    pub(super) fn login_for(&self, id: &str) -> Option<(String, String)> {
        self.logins.locked().get(id).cloned()
    }

    /// An HTTP download whose server answered 401: forget a refused login and ask.
    pub(super) fn site_wants_login(&self, task: &Task) {
        let wrong = self.logins.locked().remove(&task.id).is_some();
        self.ask_login(task, wrong);
    }

    pub(super) async fn run_remote(self: Arc<Self>, task: Task, cancel: CancellationToken) {
        let id = task.id.clone();
        let result = match task.path.parent().map(std::fs::create_dir_all).transpose() {
            Err(e) => Err(format!("Couldn't create the folder: {e}")),
            Ok(_) => {
                let job = crate::remote::Job {
                    url: &task.url,
                    output: &task.path,
                    login: self.login_for(&id),
                    cancel,
                    limiters: vec![self.limiter.clone(), self.task_limiter(&task)],
                    idle: Duration::from_secs(self.settings().server_wait_secs.clamp(5, 600)),
                };
                let last: std::sync::Mutex<Option<(Instant, u64)>> = std::sync::Mutex::new(None);
                let r = crate::remote::download(job, |done, total| {
                    let now = Instant::now();
                    let speed = {
                        let mut l = last.locked();
                        match *l {
                            Some((t0, d0)) if now.duration_since(t0) >= Duration::from_millis(500) => {
                                *l = Some((now, done));
                                Some(done.saturating_sub(d0) as f64 / now.duration_since(t0).as_secs_f64())
                            }
                            None => {
                                *l = Some((now, done));
                                None
                            }
                            _ => None,
                        }
                    };
                    self.update(&id, |t| {
                        t.downloaded = done;
                        t.total = total;
                        if let Some(s) = speed {
                            t.speed = s;
                        }
                        if t.stage.as_deref() == Some("Connecting") {
                            t.stage = None;
                        }
                    });
                })
                .await;
                match r {
                    Ok(done) => Ok(done),
                    Err(e) => {
                        use crate::remote::RemoteError as R;
                        if matches!(e, R::NeedsLogin | R::WrongLogin) {
                            self.logins.locked().remove(&id);
                            self.ask_login(&task, matches!(e, R::WrongLogin));
                        }
                        Err(e.text(&task.url))
                    }
                }
            }
        };
        self.finish_checked(&id, result).await;
    }
}
