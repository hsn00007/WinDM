mod framing;
mod install;
mod protocol;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use windm_core::ipc::LOCAL_CONTROL_PORT;
use windm_core::{download, guess_filename, DownloadOptions, DownloadOutcome};
use protocol::{Incoming, Outgoing};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;
use tokio::sync::{mpsc, Mutex};
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

/// How a download is actually being carried out: downloaded by this process
/// itself, or handed off to an already-running WinDM over the local
/// control port (see `docs/local-control-protocol.md`). Either way `Cancel`
/// and graceful shutdown need to reach the right place.
enum ActiveDownload {
    Local { cancel: CancellationToken, task: JoinHandle<()> },
    Relayed { cancel_tx: mpsc::UnboundedSender<()>, task: JoinHandle<()> },
}

impl ActiveDownload {
    fn cancel(&self) {
        match self {
            ActiveDownload::Local { cancel, .. } => cancel.cancel(),
            ActiveDownload::Relayed { cancel_tx, .. } => {
                let _ = cancel_tx.send(());
            }
        }
    }

    fn into_task(self) -> JoinHandle<()> {
        match self {
            ActiveDownload::Local { task, .. } => task,
            ActiveDownload::Relayed { task, .. } => task,
        }
    }
}

type ActiveMap = Arc<Mutex<HashMap<String, ActiveDownload>>>;

#[tokio::main]
async fn main() {
    // Chrome launches the host with its own positional args (the extension's
    // origin, and on Windows a parent window handle) that we must tolerate
    // and ignore. Only explicitly dispatch our own `install` subcommand;
    // anything else falls through to the normal native-messaging loop.
    let argv: Vec<String> = std::env::args().collect();
    if argv.get(1).map(String::as_str) == Some("install") {
        run_install(&argv[2..]);
        return;
    }

    init_logging();
    tracing::info!("windm-nmhost starting");

    let (out_tx, out_rx) = mpsc::unbounded_channel::<Outgoing>();
    let writer_task = tokio::spawn(run_writer(out_rx));

    let active: ActiveMap = Arc::new(Mutex::new(HashMap::new()));

    let mut stdin = tokio::io::stdin();
    loop {
        let raw: Option<serde_json::Value> = match framing::read_message(&mut stdin).await {
            Ok(m) => m,
            Err(e) if e.kind() == std::io::ErrorKind::InvalidData => {
                // Not JSON at all: the frame was read whole, so the next one can still be read.
                note_bad_request(&format!("not JSON: {e}"), None);
                continue;
            }
            Err(e) => {
                tracing::error!("reading from stdin: {e}");
                break;
            }
        };
        let Some(raw) = raw else {
            tracing::info!("stdin closed (extension disconnected); shutting down");
            break;
        };
        // A request with a value of the wrong kind (a size with a decimal point, a number where text belongs) used to
        // end the helper: every request waiting with it then showed "WinDM didn't answer" (owner's Edge, Instagram,
        // 2026-12-02). Now that one request gets an answer that says why, and the helper keeps going.
        let msg: Incoming = match serde_json::from_value(raw.clone()) {
            Ok(m) => m,
            Err(e) => {
                note_bad_request(&e.to_string(), Some(&raw));
                if let Some(reply) = bad_request_reply(&raw, &e.to_string()) {
                    let _ = out_tx.send(reply);
                }
                continue;
            }
        };
        // Requests WinDM answers (qualities, video, grab, prefs…) each run on their own task: a quality lookup (yt-dlp,
        // up to 120 s) must not hold back the next message. Before, the add-on's early lookup on hover kept a quality
        // click waiting until the add-on gave up ("WinDM didn't answer", owner's test 2026-12-01). Replies carry their
        // request's id, so their order doesn't matter. Downloads and Cancel stay in order (a Cancel must find its
        // download registered).
        if matches!(msg, Incoming::Download { .. } | Incoming::Cancel { .. } | Incoming::Ping) {
            handle_message(msg, active.clone(), out_tx.clone()).await;
        } else {
            tokio::spawn(handle_message(msg, active.clone(), out_tx.clone()));
        }
    }

    shutdown_gracefully(active).await;
    drop(out_tx);
    let _ = writer_task.await;
}

/// Logging must never touch stdout: that channel is the Native Messaging
/// wire format, and a stray log line would corrupt every message after it.
fn init_logging() {
    let filter = tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "windm_nmhost=info".into());
    tracing_subscriber::fmt().with_env_filter(filter).with_writer(std::io::stderr).init();
}

async fn run_writer(mut rx: mpsc::UnboundedReceiver<Outgoing>) {
    let mut stdout = tokio::io::stdout();
    while let Some(msg) = rx.recv().await {
        if let Err(e) = framing::write_message(&mut stdout, &msg).await {
            // A reply over the browser's size cap is refused before anything is written: skip only that one.
            if e.kind() == std::io::ErrorKind::InvalidData {
                note_bad_request(&format!("reply not sent: {e}"), None);
                continue;
            }
            tracing::error!("writing to stdout: {e}");
            break;
        }
    }
}

/// The answer to a request the helper couldn't read: an error for its id, so the add-on shows why at once.
fn bad_request_reply(raw: &serde_json::Value, why: &str) -> Option<Outgoing> {
    let id = raw.get("id")?.as_str()?.to_string();
    Some(Outgoing::Error { id, message: format!("WinDM couldn't read this request from the add-on ({why}). Update the add-on (Reload) and try again.") })
}

/// One line in WinDM's logs folder (`helper.log`): the browser drops the helper's own output, so this is the only
/// place a refused request can be seen. The request's type and field names only, never their values (cookies).
fn note_bad_request(why: &str, raw: Option<&serde_json::Value>) {
    tracing::error!("bad request: {why}");
    let Some(dir) = std::env::var_os("APPDATA").map(|a| PathBuf::from(a).join("WinDM").join("logs")) else { return };
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("helper.log");
    if std::fs::metadata(&path).map(|m| m.len() > 512 * 1024).unwrap_or(false) {
        let _ = std::fs::remove_file(&path);
    }
    let what = raw
        .map(|r| {
            let kind = r.get("type").and_then(|t| t.as_str()).unwrap_or("?");
            let fields: Vec<&str> = r.as_object().map(|o| o.keys().map(String::as_str).collect()).unwrap_or_default();
            format!("{kind} [{}]", fields.join(", "))
        })
        .unwrap_or_default();
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let line = format!("{secs} refused {what}: {why}\n");
    use std::io::Write;
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
        let _ = f.write_all(line.as_bytes());
    }
}

async fn handle_message(msg: Incoming, active: ActiveMap, out_tx: mpsc::UnboundedSender<Outgoing>) {
    match msg {
        Incoming::Hello { .. } | Incoming::HelloChallenge { .. } | Incoming::HelloProof { .. } => {} // only WinDM's own control port uses these
        Incoming::Ping => {
            let _ = out_tx.send(Outgoing::Pong);
        }
        Incoming::Cancel { id } => {
            let guard = active.lock().await;
            if let Some(d) = guard.get(&id) {
                d.cancel();
            }
        }
        request @ (Incoming::Grab { .. } | Incoming::Links { .. } | Incoming::Formats { .. } | Incoming::Video { .. } | Incoming::Svgs { .. } | Incoming::Gif { .. } | Incoming::Prefs { .. } | Incoming::SetPrefs { .. }) => {
            let (id, wait) = match &request {
                // Reading a video's qualities runs yt-dlp (and may fetch it the first time).
                Incoming::Formats { id, .. } => (id.clone(), 120),
                Incoming::Grab { id, .. } | Incoming::Links { id, .. } | Incoming::Video { id, .. } | Incoming::Svgs { id, .. } | Incoming::Gif { id, .. } => (id.clone(), 10),
                // Settings sync: quick, and the add-on keeps its last copy when WinDM isn't running.
                Incoming::Prefs { id, .. } | Incoming::SetPrefs { id, .. } => (id.clone(), 3),
                _ => unreachable!(),
            };
            let reply = forward_once(&request, wait).await.unwrap_or(Outgoing::Error {
                id,
                message: "WinDM isn't running. Open WinDM and try again.".into(),
            });
            let _ = out_tx.send(reply);
        }
        Incoming::Download { id, url, filename, directory, connections, session } => {
            {
                let guard = active.lock().await;
                if guard.contains_key(&id) {
                    let _ = out_tx.send(Outgoing::Error {
                        id,
                        message: "a download with this id is already running".into(),
                    });
                    return;
                }
            }

            if let Some((cancel_tx, task)) =
                try_relay_to_gui(id.clone(), url.clone(), filename.clone(), directory.clone(), connections, session.clone(), active.clone(), out_tx.clone()).await
            {
                active.lock().await.insert(id, ActiveDownload::Relayed { cancel_tx, task });
                return;
            }

            let output_path = resolve_output_path(&url, filename, directory);
            let cancel = CancellationToken::new();
            let _ = out_tx.send(Outgoing::Started { id: id.clone(), total_size: None });

            let task_id = id.clone();
            let task_cancel = cancel.clone();
            let task_active = active.clone();
            let task_out = out_tx.clone();
            let task = tokio::spawn(async move {
                run_one_download(task_id.clone(), url, output_path, connections, task_cancel, task_out).await;
                task_active.lock().await.remove(&task_id);
            });

            active.lock().await.insert(id, ActiveDownload::Local { cancel, task });
        }
    }
}

/// The OS downloads folder, falling back to `~/Downloads` (creating it if
/// needed) when `dirs::download_dir()` can't tell — which happens on any
/// Linux system with no `~/.config/user-dirs.dirs`, not just unusual ones.
/// Only falls all the way back to a temp dir if there's no home directory
/// to put a Downloads folder in at all.
fn default_download_dir() -> PathBuf {
    if let Some(d) = dirs::download_dir() {
        return d;
    }
    if let Some(home) = dirs::home_dir() {
        let d = home.join("Downloads");
        if std::fs::create_dir_all(&d).is_ok() {
            return d;
        }
    }
    std::env::temp_dir()
}

fn resolve_output_path(url: &str, filename: Option<String>, directory: Option<String>) -> PathBuf {
    let dir = directory.map(PathBuf::from).unwrap_or_else(default_download_dir);
    let name = filename.unwrap_or_else(|| guess_filename(url));
    dir.join(name)
}

async fn run_one_download(
    id: String,
    url: String,
    output_path: PathBuf,
    connections: Option<usize>,
    cancel: CancellationToken,
    out_tx: mpsc::UnboundedSender<Outgoing>,
) {
    let mut opts = DownloadOptions::default();
    if let Some(n) = connections {
        opts.max_connections = n.clamp(1, 32);
    }

    let (progress_tx, mut progress_rx) = tokio::sync::watch::channel((0u64, None::<u64>));
    let progress_id = id.clone();
    let progress_out = out_tx.clone();
    let progress_task = tokio::spawn(async move {
        loop {
            if progress_rx.changed().await.is_err() {
                break;
            }
            let (downloaded, total_size) = *progress_rx.borrow();
            let _ = progress_out.send(Outgoing::Progress { id: progress_id.clone(), downloaded, total_size });
        }
    });

    let client = match reqwest::Client::builder().user_agent("windm/0.1").build() {
        Ok(c) => c,
        Err(e) => {
            let _ = out_tx.send(Outgoing::Error { id, message: format!("building http client: {e}") });
            progress_task.abort();
            return;
        }
    };

    let result = download(&client, &url, &output_path, &opts, cancel, Some(progress_tx)).await;
    progress_task.abort();

    match result {
        Ok(DownloadOutcome::Completed) => {
            let _ = out_tx.send(Outgoing::Completed { id, path: output_path.display().to_string() });
        }
        Ok(DownloadOutcome::Paused) => {
            let _ = out_tx.send(Outgoing::Paused { id });
        }
        Err(e) => {
            let _ = out_tx.send(Outgoing::Error { id, message: e.to_string() });
        }
    }
}

/// Sends one request to the running app and returns its first reply.
/// Connect to the running WinDM. If it isn't running, start it (it's
/// installed next to this host) and wait up to 15 seconds for it, so it opens
/// when the browser hands it a download.
async fn connect_app(launch: bool) -> Option<TcpStream> {
    let mut s = connect_raw(launch).await?;
    // The secret WinDM keeps in a file only this user can read. It never crosses the port (launch review M2): the app
    // proves it knows it first, so a program that took the port before WinDM gets no links and no cookies.
    let token = windm_core::ipc::read_token()?;
    windm_core::ipc::client_handshake(&mut s, &token).await?;
    Some(s)
}

/// Starts WinDM so it outlives this helper. Firefox runs its helper inside a Windows job and closes everything in it
/// when the helper stops; a child leaves the job only with CREATE_BREAKAWAY_FROM_JOB (MDN, "Chrome incompatibilities",
/// native messaging). If the job doesn't allow leaving, start it the plain way as before. WinDM gets no copy of this
/// helper's stdin/stdout: those are the browser's message pipe, which must close when the helper stops.
fn start_app(app: &std::path::Path) -> Option<()> {
    use std::process::{Command, Stdio};
    let plain = || {
        let mut c = Command::new(app);
        c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        c
    };
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        if plain().creation_flags(CREATE_BREAKAWAY_FROM_JOB | CREATE_NEW_PROCESS_GROUP).spawn().is_ok() {
            return Some(());
        }
    }
    plain().spawn().ok().map(|_| ())
}

async fn connect_raw(launch: bool) -> Option<TcpStream> {
    let try_once = || async { tokio::time::timeout(Duration::from_millis(300), TcpStream::connect(("127.0.0.1", LOCAL_CONTROL_PORT))).await.ok()?.ok() };
    if let Some(s) = try_once().await {
        return Some(s);
    }
    if !launch {
        return None;
    }
    let dir = std::env::current_exe().ok()?.parent()?.to_path_buf();
    let app = ["WinDM.exe", "windm.exe", "windm"].iter().map(|n| dir.join(n)).find(|p| p.is_file())?;
    start_app(&app)?;
    for _ in 0..60 {
        tokio::time::sleep(Duration::from_millis(250)).await;
        if let Some(s) = try_once().await {
            return Some(s);
        }
    }
    None
}

async fn forward_once(request: &Incoming, wait_secs: u64) -> Option<Outgoing> {
    // Browsing alone (an early quality lookup) never opens WinDM.
    let stream = connect_app(!matches!(request, Incoming::Formats { early: true, .. })).await?;
    let (read_half, mut write_half) = stream.into_split();
    let mut line = serde_json::to_string(request).ok()?;
    line.push('\n');
    write_half.write_all(line.as_bytes()).await.ok()?;
    write_half.flush().await.ok()?;
    let reply = tokio::time::timeout(Duration::from_secs(wait_secs), BufReader::new(read_half).lines().next_line()).await.ok()?.ok()??;
    serde_json::from_str(&reply).ok()
}

/// Tries to hand this download off to an already-running WinDM
/// instance over the local control port. `None` means no GUI is listening
/// (or the connection otherwise failed) and the caller should fall back to
/// downloading it in this process, exactly as it always did.
async fn try_relay_to_gui(
    id: String,
    url: String,
    filename: Option<String>,
    directory: Option<String>,
    connections: Option<usize>,
    session: Option<windm_core::ipc::BrowserSession>,
    active: ActiveMap,
    out_tx: mpsc::UnboundedSender<Outgoing>,
) -> Option<(mpsc::UnboundedSender<()>, JoinHandle<()>)> {
    let stream = connect_app(true).await?;
    let (read_half, mut write_half) = stream.into_split();
    let mut lines = BufReader::new(read_half).lines();

    let request = windm_core::ipc::Request::Download { id: id.clone(), url, filename, directory, connections, session };
    let mut line = serde_json::to_string(&request).ok()?;
    line.push('\n');
    write_half.write_all(line.as_bytes()).await.ok()?;
    write_half.flush().await.ok()?;

    tracing::info!("handing download {id} off to an already-running WinDM");
    let (cancel_tx, mut cancel_rx) = mpsc::unbounded_channel::<()>();
    let task_active = active;
    let task_id = id.clone();
    let task = tokio::spawn(async move {
        loop {
            tokio::select! {
                line = lines.next_line() => {
                    match line {
                        Ok(Some(l)) => match serde_json::from_str::<Outgoing>(&l) {
                            Ok(response) => {
                                let terminal = matches!(response, Outgoing::Completed { .. } | Outgoing::Paused { .. } | Outgoing::Error { .. });
                                let _ = out_tx.send(response);
                                if terminal {
                                    break;
                                }
                            }
                            Err(e) => {
                                tracing::warn!("bad response from WinDM: {e}");
                                break;
                            }
                        },
                        _ => break, // GUI closed the connection (e.g. it's exiting)
                    }
                }
                _ = cancel_rx.recv() => {
                    let cancel_line = serde_json::to_string(&windm_core::ipc::Request::Cancel { id: task_id.clone() }).unwrap_or_default() + "\n";
                    if write_half.write_all(cancel_line.as_bytes()).await.is_err() {
                        break;
                    }
                }
            }
        }
        task_active.lock().await.remove(&task_id);
    });

    Some((cancel_tx, task))
}

async fn shutdown_gracefully(active: ActiveMap) {
    let entries: Vec<ActiveDownload> = {
        let mut guard = active.lock().await;
        guard.drain().map(|(_, d)| d).collect()
    };
    if entries.is_empty() {
        return;
    }
    tracing::info!("cancelling {} in-flight download(s) before exit", entries.len());
    for e in &entries {
        e.cancel();
    }
    let join_all = futures_util::future::join_all(entries.into_iter().map(ActiveDownload::into_task));
    if tokio::time::timeout(Duration::from_secs(10), join_all).await.is_err() {
        tracing::warn!("some downloads didn't finish checkpointing within 10s at shutdown");
    }
}

fn run_install(args: &[String]) {
    let mut browser: Option<install::Browser> = None;
    let mut extension_id: Option<String> = None;
    let mut binary_path: Option<PathBuf> = None;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--browser" => {
                browser = args.get(i + 1).and_then(|s| install::Browser::parse(s));
                i += 2;
            }
            "--extension-id" => {
                extension_id = args.get(i + 1).cloned();
                i += 2;
            }
            "--binary-path" => {
                binary_path = args.get(i + 1).map(PathBuf::from);
                i += 2;
            }
            other => {
                eprintln!("unrecognized install argument: {other}");
                i += 1;
            }
        }
    }

    let Some(browser) = browser else {
        eprintln!("usage: windm-nmhost install --browser <chrome|chromium|edge|firefox> --extension-id <id> [--binary-path <path>]");
        std::process::exit(2);
    };
    let Some(extension_id) = extension_id else {
        eprintln!("--extension-id is required (see chrome://extensions after loading the unpacked extension)");
        std::process::exit(2);
    };
    let binary_path = match binary_path {
        Some(p) => p,
        None => match std::env::current_exe() {
            Ok(p) => p,
            Err(e) => {
                eprintln!("could not determine this binary's own path: {e}");
                std::process::exit(1);
            }
        },
    };

    match install::install(browser, &extension_id, &binary_path) {
        Ok(path) => println!("Native messaging host manifest installed at {}", path.display()),
        Err(e) => {
            eprintln!("install failed: {e}");
            std::process::exit(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_it_cant_read_gets_an_error_for_its_id() {
        // Owner's Edge, 2026-12-02: one value of the wrong kind used to end the helper ("WinDM didn't answer").
        let raw = serde_json::json!({ "type": "video", "id": "v7", "url": "https://x/", "quality": "best", "size": 1234.5 });
        let err = serde_json::from_value::<Incoming>(raw.clone()).unwrap_err();
        match bad_request_reply(&raw, &err.to_string()) {
            Some(Outgoing::Error { id, message }) => {
                assert_eq!(id, "v7");
                assert!(message.contains("floating point"), "{message}");
            }
            other => panic!("{other:?}"),
        }
        assert!(bad_request_reply(&serde_json::json!({ "type": "video" }), "x").is_none());
    }
}
