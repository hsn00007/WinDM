//! aria2-compatible JSON-RPC (phase 7, Round H; owner 2026-11-30: off by default, a switch, a secret code). Other
//! programs on this PC — add-ons made for aria2, the AriaNg page, scripts — send downloads to WinDM the way they'd
//! send them to aria2 (https://aria2.github.io/manual/en/html/aria2c.html#rpc-interface): HTTP POST to
//! http://127.0.0.1:<port>/jsonrpc, every call's first parameter "token:<secret code>".
//! Only 127.0.0.1 is listened on. Downloads added this way start at once in WinDM's own folders (the caller's `dir`
//! is not used; `out`, the referrer, cookies and browser name are). Removing a download through RPC never deletes
//! its file, and "purge" never clears WinDM's list.

use std::sync::{Arc, Mutex};

use serde_json::{json, Value};
use tauri::{AppHandle, Manager};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio_util::sync::CancellationToken;

use crate::engine::{Kind, Shared, Status, Task};
use crate::lock::Lock;

/// The running server: (port, secret code, stop token).
static SERVER: Mutex<Option<(u16, String, CancellationToken)>> = Mutex::new(None);
/// What Settings shows under the switch ("Ready on port 6800" or why not).
static STATE: Mutex<String> = Mutex::new(String::new());

pub fn state() -> String {
    STATE.locked().clone()
}

/// Starts, stops or restarts the server to match Settings.
pub fn apply(app: &AppHandle) {
    let engine: Shared = app.state::<Shared>().inner().clone();
    let s = engine.settings();
    let want = (s.rpc_enabled && !s.rpc_secret.is_empty()).then(|| (s.rpc_port, s.rpc_secret.clone()));
    let mut g = SERVER.locked();
    if g.as_ref().map(|(p, sec, _)| (*p, sec.clone())) == want {
        return;
    }
    if let Some((_, _, stop)) = g.take() {
        stop.cancel();
    }
    *STATE.locked() = String::new();
    if let Some((port, secret)) = want {
        let stop = CancellationToken::new();
        *g = Some((port, secret.clone(), stop.clone()));
        tauri::async_runtime::spawn(serve(engine, port, secret, stop));
    }
}

async fn serve(engine: Shared, port: u16, secret: String, stop: CancellationToken) {
    let listener = match tokio::net::TcpListener::bind(("127.0.0.1", port)).await {
        Ok(l) => l,
        Err(e) => {
            *STATE.locked() = format!("Port {port} can't be used ({e}). Another program (aria2?) may be using it.");
            return;
        }
    };
    *STATE.locked() = format!("Ready on port {port}");
    let secret = Arc::new(secret);
    loop {
        let conn = tokio::select! {
            _ = stop.cancelled() => return,
            c = listener.accept() => c,
        };
        let Ok((stream, _)) = conn else { continue };
        let (engine, secret) = (engine.clone(), secret.clone());
        tauri::async_runtime::spawn(async move {
            let _ = tokio::time::timeout(std::time::Duration::from_secs(30), handle(stream, engine, &secret)).await;
        });
    }
}

/// One HTTP request (Connection: close).
async fn handle(mut stream: tokio::net::TcpStream, engine: Shared, secret: &str) -> std::io::Result<()> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 8192];
    let head_end = loop {
        let n = stream.read(&mut chunk).await?;
        if n == 0 {
            return Ok(());
        }
        buf.extend_from_slice(&chunk[..n]);
        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break i + 4;
        }
        if buf.len() > 32 * 1024 {
            return reply(&mut stream, "431 Request Header Fields Too Large", "").await;
        }
    };
    let head = String::from_utf8_lossy(&buf[..head_end]).to_string();
    let mut lines = head.lines();
    let first = lines.next().unwrap_or_default();
    let mut parts = first.split_whitespace();
    let (method, path) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
    let length: usize = lines
        .filter_map(|l| l.split_once(':'))
        .find(|(k, _)| k.trim().eq_ignore_ascii_case("content-length"))
        .and_then(|(_, v)| v.trim().parse().ok())
        .unwrap_or(0);
    if method == "OPTIONS" {
        return reply(&mut stream, "204 No Content", "").await; // a web page's CORS check (AriaNg)
    }
    if method != "POST" || !path.starts_with("/jsonrpc") {
        return reply(&mut stream, "404 Not Found", "").await;
    }
    if length > 16 * 1024 * 1024 {
        return reply(&mut stream, "413 Payload Too Large", "").await;
    }
    while buf.len() < head_end + length {
        let n = stream.read(&mut chunk).await?;
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
    }
    let body = &buf[head_end..(head_end + length).min(buf.len())];
    let answer = match serde_json::from_slice::<Value>(body) {
        Ok(Value::Array(calls)) => {
            let mut out = Vec::new();
            for c in calls {
                out.push(call(&engine, secret, &c).await);
            }
            Value::Array(out)
        }
        Ok(c) => call(&engine, secret, &c).await,
        Err(_) => json!({ "jsonrpc": "2.0", "id": null, "error": { "code": -32700, "message": "Parse error" } }),
    };
    reply(&mut stream, "200 OK", &answer.to_string()).await
}

async fn reply(stream: &mut tokio::net::TcpStream, status: &str, body: &str) -> std::io::Result<()> {
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/json-rpc\r\nContent-Length: {}\r\nAccess-Control-Allow-Origin: *\r\n\
         Access-Control-Allow-Methods: POST, OPTIONS\r\nAccess-Control-Allow-Headers: Content-Type\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(head.as_bytes()).await?;
    stream.write_all(body.as_bytes()).await?;
    stream.flush().await
}

/// One JSON-RPC call → its answer object.
async fn call(engine: &Shared, secret: &str, c: &Value) -> Value {
    let id = c.get("id").cloned().unwrap_or(Value::Null);
    let method = c.get("method").and_then(Value::as_str).unwrap_or("");
    let params = c.get("params").and_then(Value::as_array).cloned().unwrap_or_default();
    match run(engine, secret, method, params).await {
        Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
        Err((code, message)) => json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } }),
    }
}

type RpcResult = Result<Value, (i64, String)>;

fn err(m: &str) -> (i64, String) {
    (1, m.to_string())
}

/// Takes the "token:<secret>" first parameter off (aria2's rule); a wrong or missing code is refused.
fn check_token(secret: &str, params: &mut Vec<Value>) -> Result<(), (i64, String)> {
    let first = params.first().and_then(Value::as_str).unwrap_or("");
    let given = first.strip_prefix("token:").unwrap_or("");
    if given.is_empty() || !windm_core::ipc::token_matches(given, secret) {
        return Err(err("Unauthorized"));
    }
    params.remove(0);
    Ok(())
}

fn run<'a>(engine: &'a Shared, secret: &'a str, method: &'a str, mut params: Vec<Value>) -> std::pin::Pin<Box<dyn std::future::Future<Output = RpcResult> + Send + 'a>> {
    Box::pin(async move {
        match method {
            "system.listMethods" => return Ok(json!(METHODS)),
            "system.listNotifications" => return Ok(json!([])),
            "system.multicall" => {
                let calls = params.first().and_then(Value::as_array).cloned().unwrap_or_default();
                let mut out = Vec::new();
                for c in calls {
                    let m = c.get("methodName").and_then(Value::as_str).unwrap_or("").to_string();
                    let p = c.get("params").and_then(Value::as_array).cloned().unwrap_or_default();
                    out.push(match run(engine, secret, &m, p).await {
                        Ok(v) => json!([v]),
                        Err((code, message)) => json!({ "code": code, "message": message }),
                    });
                }
                return Ok(Value::Array(out));
            }
            _ => {}
        }
        check_token(secret, &mut params)?;
        let gid_param = || params.first().and_then(Value::as_str).map(str::to_string).ok_or_else(|| err("No GID given"));
        match method {
            "aria2.getVersion" => Ok(json!({ "version": "1.37.0", "enabledFeatures": ["BitTorrent", "Firefox3 Cookie", "HTTPS", "Message Digest", "SFTP"] })),
            "aria2.getSessionInfo" => Ok(json!({ "sessionId": "windm" })),
            "aria2.addUri" => add_uri(engine, &params).await,
            "aria2.addTorrent" => add_torrent(engine, &params).await,
            "aria2.tellStatus" => {
                let t = find(engine, &gid_param()?)?;
                Ok(pick(status_of(&t), params.get(1)))
            }
            "aria2.getFiles" => Ok(status_of(&find(engine, &gid_param()?)?)["files"].clone()),
            "aria2.getUris" => Ok(status_of(&find(engine, &gid_param()?)?)["files"][0]["uris"].clone()),
            "aria2.getPeers" | "aria2.getServers" => Ok(json!([])),
            "aria2.tellActive" => Ok(list(engine, |s| matches!(s, Status::Downloading | Status::Seeding), 0, usize::MAX, params.first())),
            "aria2.tellWaiting" | "aria2.tellStopped" => {
                let offset = params.first().and_then(Value::as_i64).unwrap_or(0).max(0) as usize;
                let num = params.get(1).and_then(Value::as_u64).unwrap_or(1000) as usize;
                let waiting = method == "aria2.tellWaiting";
                Ok(list(engine, |s| if waiting { matches!(s, Status::Queued | Status::Paused) } else { matches!(s, Status::Completed | Status::Failed) }, offset, num, params.get(2)))
            }
            "aria2.pause" | "aria2.forcePause" => {
                let gid = gid_param()?;
                engine.pause(&find(engine, &gid)?.id);
                Ok(json!(gid))
            }
            "aria2.unpause" => {
                let gid = gid_param()?;
                engine.resume(&find(engine, &gid)?.id);
                Ok(json!(gid))
            }
            "aria2.remove" | "aria2.forceRemove" | "aria2.removeDownloadResult" => {
                let gid = gid_param()?;
                engine.remove(&find(engine, &gid)?.id, false); // never deletes the file
                Ok(json!(if method == "aria2.removeDownloadResult" { "OK".to_string() } else { gid }))
            }
            "aria2.pauseAll" | "aria2.forcePauseAll" => {
                engine.pause_all();
                Ok(json!("OK"))
            }
            "aria2.unpauseAll" => {
                engine.resume_all();
                Ok(json!("OK"))
            }
            "aria2.getGlobalStat" => {
                let tasks = visible(engine);
                let count = |f: &dyn Fn(Status) -> bool| tasks.iter().filter(|t| f(t.status)).count().to_string();
                let speed: f64 = tasks.iter().map(|t| t.speed).sum();
                let up: f64 = tasks.iter().map(|t| t.up_speed).sum();
                Ok(json!({
                    "downloadSpeed": (speed as u64).to_string(),
                    "uploadSpeed": (up as u64).to_string(),
                    "numActive": count(&|s| matches!(s, Status::Downloading | Status::Seeding)),
                    "numWaiting": count(&|s| matches!(s, Status::Queued | Status::Paused)),
                    "numStopped": count(&|s| matches!(s, Status::Completed | Status::Failed)),
                    "numStoppedTotal": count(&|s| matches!(s, Status::Completed | Status::Failed)),
                }))
            }
            "aria2.getOption" | "aria2.getGlobalOption" => Ok(json!({ "dir": engine.settings().download_dir })),
            // Accepted so aria2 programs don't stop, but WinDM's own settings stay as they are; purge never empties
            // WinDM's list.
            "aria2.changeOption" | "aria2.changeGlobalOption" | "aria2.changePosition" | "aria2.changeUri" | "aria2.saveSession" | "aria2.purgeDownloadResult" => Ok(json!("OK")),
            "aria2.shutdown" | "aria2.forceShutdown" => Err(err("WinDM doesn't close through RPC")),
            _ => Err(err(&format!("No such method: {method}"))),
        }
    })
}

const METHODS: &[&str] = &[
    "aria2.addUri", "aria2.addTorrent", "aria2.remove", "aria2.forceRemove", "aria2.pause", "aria2.pauseAll", "aria2.forcePause",
    "aria2.forcePauseAll", "aria2.unpause", "aria2.unpauseAll", "aria2.tellStatus", "aria2.getUris", "aria2.getFiles",
    "aria2.getPeers", "aria2.getServers", "aria2.tellActive", "aria2.tellWaiting", "aria2.tellStopped", "aria2.getOption",
    "aria2.changeOption", "aria2.getGlobalOption", "aria2.changeGlobalOption", "aria2.getGlobalStat",
    "aria2.purgeDownloadResult", "aria2.removeDownloadResult", "aria2.getVersion", "aria2.getSessionInfo",
    "aria2.saveSession", "system.multicall", "system.listMethods", "system.listNotifications",
];

/// aria2's download id: 16 hex characters (here: the start of WinDM's id).
fn gid(t: &Task) -> String {
    t.id.replace('-', "").chars().take(16).collect()
}

fn visible(engine: &Shared) -> Vec<Task> {
    engine.tasks().into_iter().filter(|t| !t.hidden).collect()
}

fn find(engine: &Shared, gid_text: &str) -> Result<Task, (i64, String)> {
    let g = gid_text.to_ascii_lowercase();
    visible(engine).into_iter().find(|t| gid(t) == g).ok_or_else(|| err(&format!("GID {gid_text} is not found")))
}

fn status_of(t: &Task) -> Value {
    let status = match t.status {
        Status::Downloading | Status::Seeding => "active",
        Status::Queued => "waiting",
        Status::Paused => "paused",
        Status::Completed => "complete",
        Status::Failed => "error",
    };
    let total = t.total.unwrap_or(0).to_string();
    let done = t.downloaded.to_string();
    let dir = t.path.parent().map(|p| p.display().to_string()).unwrap_or_default();
    let mut v = json!({
        "gid": gid(t),
        "status": status,
        "totalLength": total,
        "completedLength": done,
        "uploadLength": t.uploaded.to_string(),
        "downloadSpeed": (t.speed as u64).to_string(),
        "uploadSpeed": (t.up_speed as u64).to_string(),
        "connections": if t.status == Status::Downloading { t.connections.to_string() } else { "0".into() },
        "dir": dir,
        "files": [{
            "index": "1",
            "path": t.path.display().to_string(),
            "length": total,
            "completedLength": done,
            "selected": "true",
            "uris": if t.kind == Kind::Torrent { json!([]) } else { json!([{ "uri": t.url, "status": "used" }]) },
        }],
    });
    if t.status == Status::Failed {
        v["errorCode"] = json!("1");
        v["errorMessage"] = json!(t.error.clone().unwrap_or_default());
    }
    if t.kind == Kind::Torrent {
        v["infoHash"] = json!(t.info_hash.clone().unwrap_or_default());
        v["bittorrent"] = json!({ "info": { "name": t.file_name } });
    }
    v
}

/// Only the asked keys, like aria2.
fn pick(v: Value, keys: Option<&Value>) -> Value {
    let Some(keys) = keys.and_then(Value::as_array).filter(|k| !k.is_empty()) else { return v };
    let mut out = serde_json::Map::new();
    for k in keys.iter().filter_map(Value::as_str) {
        if let Some(x) = v.get(k) {
            out.insert(k.to_string(), x.clone());
        }
    }
    Value::Object(out)
}

fn list(engine: &Shared, which: impl Fn(Status) -> bool, offset: usize, num: usize, keys: Option<&Value>) -> Value {
    Value::Array(visible(engine).iter().filter(|t| which(t.status)).skip(offset).take(num).map(|t| pick(status_of(t), keys)).collect())
}

/// aria2.addUri([uris], {out, header[], referer, user-agent}): the first link this WinDM can download.
async fn add_uri(engine: &Shared, params: &[Value]) -> RpcResult {
    let uris: Vec<String> = params.first().and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect()).unwrap_or_default();
    let url = uris
        .into_iter()
        .find(|u| u.starts_with("magnet:") || crate::remote::is_remote(u) || u.starts_with("http://") || u.starts_with("https://"))
        .ok_or_else(|| err("No link WinDM can download"))?;
    let opts = params.get(1).cloned().unwrap_or(json!({}));
    let text = |k: &str| opts.get(k).and_then(Value::as_str).map(str::to_string).filter(|s| !s.trim().is_empty());
    let name = text("out").map(|n| windm_core::ipc::clean_file_name(&n));
    if url.starts_with("magnet:") {
        let t = engine.add_torrent(url, name, None, None, true).await.map_err(|e| err(&e))?;
        return Ok(json!(gid(&t)));
    }
    // The caller's request headers (an aria2 add-on sends the browser's cookie, referrer and browser name).
    let mut session = windm_core::ipc::BrowserSession { cookie: None, referrer: text("referer"), user_agent: text("user-agent"), size: None, mime: None, ..Default::default() };
    let headers: Vec<String> = match opts.get("header") {
        Some(Value::Array(a)) => a.iter().filter_map(Value::as_str).map(str::to_string).collect(),
        Some(Value::String(s)) => vec![s.clone()],
        _ => vec![],
    };
    for h in headers {
        if let Some((k, v)) = h.split_once(':') {
            let v = v.trim().to_string();
            if v.chars().any(char::is_control) {
                continue;
            }
            match k.trim().to_ascii_lowercase().as_str() {
                "cookie" => session.cookie = Some(v),
                "referer" => session.referrer = Some(v),
                "user-agent" => session.user_agent = Some(v),
                _ => {}
            }
        }
    }
    let url = crate::links::resolve(&url).await.map(|r| r.url).unwrap_or(url);
    let session = (session.cookie.is_some() || session.referrer.is_some() || session.user_agent.is_some()).then_some(session);
    let t = engine.add_with_session(url, name, None, true, None, session);
    Ok(json!(gid(&t)))
}

/// aria2.addTorrent(base64 torrent): saved in WinDM's cache and added like an opened .torrent file.
async fn add_torrent(engine: &Shared, params: &[Value]) -> RpcResult {
    use base64::Engine as _;
    let data = params.first().and_then(Value::as_str).ok_or_else(|| err("No torrent given"))?;
    let bytes = base64::engine::general_purpose::STANDARD.decode(data.trim()).map_err(|_| err("The torrent isn't valid base64"))?;
    let dir = crate::engine::data_dir().join("cache");
    std::fs::create_dir_all(&dir).map_err(|e| err(&e.to_string()))?;
    let file = dir.join(format!("rpc-{}.torrent", uuid::Uuid::new_v4().simple()));
    std::fs::write(&file, bytes).map_err(|e| err(&e.to_string()))?;
    let t = engine.add_torrent(file.display().to_string(), None, None, None, true).await;
    let _ = std::fs::remove_file(&file); // WinDM keeps its own copy of an added torrent
    Ok(json!(gid(&t.map_err(|e| err(&e))?)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_comes_off_and_a_wrong_one_is_refused() {
        let mut p = vec![json!("token:abc"), json!(["https://x.test/a.zip"])];
        assert!(check_token("abc", &mut p).is_ok());
        assert_eq!(p.len(), 1);
        let mut q = vec![json!("token:nope"), json!([])];
        assert!(check_token("abc", &mut q).is_err());
        let mut r = vec![json!(["https://x.test/a.zip"])];
        assert!(check_token("abc", &mut r).is_err());
    }

    #[test]
    fn pick_keeps_only_asked_keys() {
        let v = json!({ "gid": "1", "status": "active", "totalLength": "5" });
        assert_eq!(pick(v.clone(), Some(&json!(["gid", "status"]))), json!({ "gid": "1", "status": "active" }));
        assert_eq!(pick(v.clone(), None), v);
    }
}
