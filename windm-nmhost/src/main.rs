mod framing;
mod install;
mod protocol;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use windm_core::ipc::LOCAL_CONTROL_PORT;
use protocol::{Incoming, Outgoing};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;
use tokio::sync::{mpsc, Mutex};
use tokio::task::JoinHandle;

/// A download handed off to the running WinDM over the local control port (see `docs/local-control-protocol.md`), so
/// `Cancel` and graceful shutdown reach it. (Until #22 the helper downloaded a file itself, with no window and no entry
/// in WinDM's list, when WinDM couldn't be reached; now the browser keeps such a file.)
struct ActiveDownload {
    cancel_tx: mpsc::UnboundedSender<()>,
    task: JoinHandle<()>,
}

impl ActiveDownload {
    fn cancel(&self) {
        let _ = self.cancel_tx.send(());
    }

    fn into_task(self) -> JoinHandle<()> {
        self.task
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
        if matches!(msg, Incoming::Download { .. } | Incoming::Cancel { .. }) {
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
            let _ = out_tx.send(Outgoing::Pong { app: Some(app_state().await.into()) });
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
                // WinDM busy (many downloads, a slow disk) may take more than a few seconds; the add-on keeps waiting
                // while WinDM runs (#22), so this is only the last word.
                Incoming::Grab { id, .. } | Incoming::Links { id, .. } | Incoming::Video { id, .. } | Incoming::Svgs { id, .. } | Incoming::Gif { id, .. } => (id.clone(), 60),
                // Settings sync: quick, and the add-on keeps its last copy when WinDM isn't running.
                Incoming::Prefs { id, .. } | Incoming::SetPrefs { id, .. } => (id.clone(), 3),
                _ => unreachable!(),
            };
            let reply = match forward_once(&request, wait).await {
                Ok(reply) => reply,
                Err(why) => Outgoing::Error { id, message: why.message().into() },
            };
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

            match try_relay_to_gui(id.clone(), url, filename, directory, connections, session, active.clone(), out_tx.clone()).await {
                Ok((cancel_tx, task)) => {
                    active.lock().await.insert(id, ActiveDownload { cancel_tx, task });
                }
                // The add-on resumes the browser's own copy on an error, so nothing is lost.
                Err(why) => {
                    let _ = out_tx.send(Outgoing::Error { id, message: why.message().into() });
                }
            }
        }
    }
}

/// Why a request couldn't get WinDM's answer. The add-on shows the message.
#[derive(Debug, PartialEq)]
enum NoReply {
    /// WinDM isn't running, and this request may not start it (settings sync, an early quality lookup).
    NotRunning,
    /// WinDM was started but didn't open its control port within 15 s.
    DidntStart,
    /// WinDM is running but didn't answer within the request's time.
    Busy,
}

impl NoReply {
    fn message(&self) -> &'static str {
        match self {
            NoReply::NotRunning => "WinDM isn't running. Open WinDM and try again.",
            NoReply::DidntStart => "WinDM didn't start. Open WinDM and try again.",
            NoReply::Busy => "WinDM is busy and didn't answer in time. Try again.",
        }
    }
}

/// Only something the person did in the browser starts WinDM (#22, owner 2026-12-19): a download handed over, Download
/// video and its quality lookup, grab, links, SVGs, GIF, and a change made in the add-on's pop-up (it must reach WinDM,
/// or WinDM's older copy would undo it at the next sync). What the add-on asks by itself (its settings at every browser
/// start, the early quality lookup while browsing) never starts it: it keeps its stored copy instead.
fn may_start(request: &Incoming) -> bool {
    match request {
        Incoming::Prefs { .. } | Incoming::Formats { early: true, .. } | Incoming::Ping | Incoming::Cancel { .. } => false,
        Incoming::Hello { .. } | Incoming::HelloChallenge { .. } | Incoming::HelloProof { .. } => false,
        _ => true,
    }
}

/// Connect to the running WinDM. If it isn't running and `launch` allows it, start it hidden in the tray (it's installed
/// next to this helper) and wait up to 15 seconds for it.
async fn connect_app(launch: bool) -> Result<TcpStream, NoReply> {
    let mut s = connect_raw(launch).await?;
    // The secret WinDM keeps in a file only this user can read. It never crosses the port (launch review M2): the app
    // proves it knows it first, so a program that took the port before WinDM gets no links and no cookies.
    let token = windm_core::ipc::read_token().ok_or(NoReply::NotRunning)?;
    windm_core::ipc::client_handshake(&mut s, &token).await.ok_or(NoReply::NotRunning)?;
    Ok(s)
}

/// The argument that starts WinDM hidden in the tray (`pcside::TRAY_ARG` in the app): the main window opens only when the
/// person clicks WinDM's own icon (owner, 2026-12-19). Its per-download windows still show.
const TRAY_ARG: &str = "--tray";

/// True while this helper is waiting for a WinDM it started, so a second request doesn't start another copy, and the
/// add-on's "is it running?" check hears "starting" instead of "off".
static STARTING: AtomicBool = AtomicBool::new(false);

/// What the add-on hears when its request takes long (#22): "running", "starting" or "off".
async fn app_state() -> &'static str {
    if STARTING.load(Ordering::SeqCst) {
        return "starting";
    }
    if port_open().await.is_some() {
        "running"
    } else {
        "off"
    }
}

/// A plain connection to WinDM's control port (closed again at once: WinDM drops a connection without its secret).
async fn port_open() -> Option<TcpStream> {
    tokio::time::timeout(Duration::from_millis(300), TcpStream::connect(("127.0.0.1", LOCAL_CONTROL_PORT))).await.ok()?.ok()
}

/// Starts WinDM so it outlives this helper. Firefox runs its helper inside a Windows job and closes everything in it
/// when the helper stops; a child leaves the job only with CREATE_BREAKAWAY_FROM_JOB (MDN, "Chrome incompatibilities",
/// native messaging). If the job doesn't allow leaving, start it the plain way as before. WinDM gets no copy of this
/// helper's stdin/stdout: those are the browser's message pipe, which must close when the helper stops.
fn start_app(app: &std::path::Path) -> Option<()> {
    use std::process::{Command, Stdio};
    let plain = || {
        let mut c = Command::new(app);
        c.arg(TRAY_ARG).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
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
    // Linux: a process group of its own, so the browser stopping this helper's group never takes WinDM with it.
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        if plain().process_group(0).spawn().is_ok() {
            return Some(());
        }
    }
    plain().spawn().ok().map(|_| ())
}

async fn connect_raw(launch: bool) -> Result<TcpStream, NoReply> {
    if let Some(s) = port_open().await {
        return Ok(s);
    }
    if !launch && !STARTING.load(Ordering::SeqCst) {
        return Err(NoReply::NotRunning);
    }
    // Only the first request starts WinDM; the others wait for that same start.
    if STARTING.compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst).is_ok() {
        let started = (|| {
            let dir = std::env::current_exe().ok()?.parent()?.to_path_buf();
            let beside = ["WinDM.exe", "windm.exe", "windm"].iter().map(|n| dir.join(n)).find(|p| p.is_file());
            // Linux: WinDM is an AppImage somewhere else; it writes its path next to this helper's folder
            // (`~/.local/share/WinDM/app-path`, sys/linux.rs in the app).
            let app = beside.or_else(|| app_path_file(&dir))?;
            start_app(&app)
        })();
        if started.is_none() {
            STARTING.store(false, Ordering::SeqCst);
            return Err(NoReply::DidntStart);
        }
        let s = wait_for_port().await;
        STARTING.store(false, Ordering::SeqCst);
        return s.ok_or(NoReply::DidntStart);
    }
    wait_for_port().await.ok_or(NoReply::DidntStart)
}

/// The AppImage path WinDM wrote for this helper (Linux): `<helper's folder>/../app-path`.
fn app_path_file(helper_dir: &std::path::Path) -> Option<std::path::PathBuf> {
    if cfg!(windows) {
        return None;
    }
    let text = std::fs::read_to_string(helper_dir.parent()?.join("app-path")).ok()?;
    Some(std::path::PathBuf::from(text.trim())).filter(|p| p.is_file())
}

async fn wait_for_port() -> Option<TcpStream> {
    for _ in 0..60 {
        tokio::time::sleep(Duration::from_millis(250)).await;
        if let Some(s) = port_open().await {
            return Some(s);
        }
    }
    None
}

async fn forward_once(request: &Incoming, wait_secs: u64) -> Result<Outgoing, NoReply> {
    let stream = connect_app(may_start(request)).await?;
    let (read_half, mut write_half) = stream.into_split();
    let mut line = serde_json::to_string(request).map_err(|_| NoReply::Busy)?;
    line.push('\n');
    write_half.write_all(line.as_bytes()).await.map_err(|_| NoReply::Busy)?;
    write_half.flush().await.map_err(|_| NoReply::Busy)?;
    match tokio::time::timeout(Duration::from_secs(wait_secs), BufReader::new(read_half).lines().next_line()).await {
        Ok(Ok(Some(reply))) => serde_json::from_str(&reply).map_err(|_| NoReply::Busy),
        // WinDM closed the connection without an answer (it's quitting): it may well be gone now.
        Ok(_) => Err(if port_open().await.is_some() { NoReply::Busy } else { NoReply::NotRunning }),
        Err(_) => Err(NoReply::Busy),
    }
}

/// Hands this download to WinDM over the local control port, starting WinDM in the tray if it isn't running. An error
/// means WinDM couldn't take it: the add-on then lets the browser download it.
async fn try_relay_to_gui(
    id: String,
    url: String,
    filename: Option<String>,
    directory: Option<String>,
    connections: Option<usize>,
    session: Option<windm_core::ipc::BrowserSession>,
    active: ActiveMap,
    out_tx: mpsc::UnboundedSender<Outgoing>,
) -> Result<(mpsc::UnboundedSender<()>, JoinHandle<()>), NoReply> {
    let stream = connect_app(true).await?;
    let (read_half, mut write_half) = stream.into_split();
    let mut lines = BufReader::new(read_half).lines();

    let request = windm_core::ipc::Request::Download { id: id.clone(), url, filename, directory, connections, session };
    let mut line = serde_json::to_string(&request).map_err(|_| NoReply::Busy)?;
    line.push('\n');
    write_half.write_all(line.as_bytes()).await.map_err(|_| NoReply::Busy)?;
    write_half.flush().await.map_err(|_| NoReply::Busy)?;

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

    Ok((cancel_tx, task))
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
        eprintln!("usage: windm-nmhost install --browser <chrome|chromium|edge|brave|firefox> --extension-id <id> [--binary-path <path>]");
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

    #[test]
    fn only_what_the_person_does_starts_windm() {
        // #22: opening Edge (settings sync) or browsing (early lookup) must not start WinDM.
        let parse = |j: serde_json::Value| serde_json::from_value::<Incoming>(j).unwrap();
        assert!(!may_start(&parse(serde_json::json!({ "type": "prefs", "id": "p" }))));
        assert!(!may_start(&parse(serde_json::json!({ "type": "formats", "id": "f", "url": "u", "early": true }))));
        assert!(!may_start(&parse(serde_json::json!({ "type": "ping" }))));
        assert!(may_start(&parse(serde_json::json!({ "type": "formats", "id": "f", "url": "u" }))));
        assert!(may_start(&parse(serde_json::json!({ "type": "grab", "id": "g", "url": "u", "kind": "video" }))));
        assert!(may_start(&parse(serde_json::json!({ "type": "set_prefs", "id": "s", "takeover": false }))));
    }

    #[tokio::test]
    async fn a_background_request_never_starts_windm() {
        // Nothing listens on the control port in a test run unless WinDM is open on this PC.
        if port_open().await.is_some() {
            return;
        }
        let prefs = parse_prefs();
        assert_eq!(forward_once(&prefs, 1).await.unwrap_err(), NoReply::NotRunning);
        assert!(!STARTING.load(Ordering::SeqCst));
        assert_eq!(app_state().await, "off");
    }

    fn parse_prefs() -> Incoming {
        serde_json::from_value(serde_json::json!({ "type": "prefs", "id": "p" })).unwrap()
    }
}
