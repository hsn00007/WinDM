//! FTP, FTPS and SFTP downloads (phase 7, Round G; owner's answers 2026-11-30: FTP + FTPS + SFTP, single files).
//! - `ftp://`: tries encryption first (AUTH TLS, "explicit FTPS"); a server without it is used as plain FTP.
//! - `ftpes://`: explicit FTPS, encryption required. `ftps://`: implicit FTPS (TLS from the first byte, port 990).
//! - `sftp://`: file transfer over SSH (port 22). The server's identity key is trusted the first time and refused
//!   when it changes (`sftp-hosts.json`, like SSH's known_hosts).
//! One connection per file, resumable: the half file in `.windm\` is continued from its size (FTP `REST`, SFTP seek).
//! Logins come from the link (`ftp://user:pass@host/…`), from the sign-in window (in memory until WinDM closes,
//! owner), or FTP's anonymous login. Nothing here writes a password anywhere.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncReadExt, AsyncSeekExt, AsyncWriteExt};
use tokio_util::sync::CancellationToken;

/// A link WinDM downloads with this module.
pub fn is_remote(url: &str) -> bool {
    url::Url::parse(url).is_ok_and(|u| matches!(u.scheme(), "ftp" | "ftps" | "ftpes" | "sftp"))
}

/// A link with a login in it (`ftp://user:pass@host/…`, also http): the link without it, and the login. WinDM keeps
/// the login in memory only, like the Sign in window's (Round K: it was saved with the link in the download list).
pub fn split_login(link: &str) -> (String, Option<(String, String)>) {
    let Ok(mut u) = url::Url::parse(link) else { return (link.to_string(), None) };
    if u.username().is_empty() && u.password().is_none() {
        return (link.to_string(), None);
    }
    let dec = |s: &str| percent_encoding::percent_decode_str(s).decode_utf8_lossy().to_string();
    let login = (dec(u.username()), dec(u.password().unwrap_or("")));
    let _ = u.set_username("");
    let _ = u.set_password(None);
    (u.to_string(), Some(login))
}

#[derive(Debug)]
pub enum RemoteError {
    /// The server wants a user name and password (none was given).
    NeedsLogin,
    /// The given user name or password was refused.
    WrongLogin,
    /// SFTP: the server's identity key isn't the one seen before.
    HostKeyChanged,
    /// No bytes for a while, or the connection dropped (Resume continues).
    Dropped(String),
    Other(String),
}

impl RemoteError {
    pub fn text(&self, url: &str) -> String {
        let host = url::Url::parse(url).ok().and_then(|u| u.host_str().map(str::to_string)).unwrap_or_default();
        match self {
            Self::NeedsLogin => format!("{host} asks for a user name and password. Use Retry to sign in."),
            Self::WrongLogin => format!("{host} didn't accept the user name or password. Use Retry to try again."),
            Self::HostKeyChanged => format!(
                "{host}'s identity (SSH key) is different from last time, so WinDM stopped for safety. If the server \
                 really changed, remove its line from sftp-hosts.json in WinDM's data folder and try again."
            ),
            Self::Dropped(e) => format!("The connection to {host} dropped ({e}). What's downloaded is kept: use Retry to continue."),
            Self::Other(e) => e.clone(),
        }
    }
}

pub struct Job<'a> {
    pub url: &'a str,
    pub output: &'a Path,
    /// From the sign-in window (in memory).
    pub login: Option<(String, String)>,
    pub cancel: CancellationToken,
    pub limiters: Vec<Arc<windm_core::RateLimiter>>,
    pub idle: Duration,
}

/// Downloads the file; `progress(done, total)`. Ok(true) = finished, Ok(false) = paused.
pub async fn download(job: Job<'_>, progress: impl Fn(u64, Option<u64>)) -> Result<bool, RemoteError> {
    let u = url::Url::parse(job.url).map_err(|e| RemoteError::Other(e.to_string()))?;
    let host = u.host_str().ok_or_else(|| RemoteError::Other("This link has no server name".into()))?.to_string();
    let path = percent_encoding::percent_decode_str(u.path()).decode_utf8_lossy().to_string();
    if path.is_empty() || path.ends_with('/') {
        return Err(RemoteError::Other("This is a folder. WinDM downloads single files from FTP / SFTP: copy a file's link.".into()));
    }
    // The sign-in window's login wins (it answers a refused one), then a login written in the link.
    let in_link = (!u.username().is_empty()).then(|| {
        let dec = |s: &str| percent_encoding::percent_decode_str(s).decode_utf8_lossy().to_string();
        (dec(u.username()), dec(u.password().unwrap_or("")))
    });
    let login = job.login.clone().or(in_link);

    windm_core::state::make_work_dir(job.output).map_err(|e| RemoteError::Other(e.to_string()))?;
    let part = windm_core::state::part_path_for(job.output);
    let mut offset = std::fs::metadata(&part).map(|m| m.len()).unwrap_or(0);

    let (mut reader, total, finish): (Box<dyn AsyncRead + Unpin + Send>, Option<u64>, Finish) = match u.scheme() {
        "sftp" => sftp_open(&host, u.port().unwrap_or(22), &path, login, &mut offset).await?,
        scheme => ftp_open(scheme, &host, u.port(), &path, login, &mut offset).await?,
    };
    if offset == 0 {
        // a fresh start (or the half file was longer than the file): begin with an empty file
        // (in_work_dir: another download may have removed the empty hidden folder meanwhile, I-10)
        windm_core::state::in_work_dir(job.output, || std::fs::File::create(&part)).map_err(|e| RemoteError::Other(e.to_string()))?;
    }
    let mut file = tokio::fs::OpenOptions::new().write(true).open(&part).await.map_err(|e| RemoteError::Other(e.to_string()))?;
    file.seek(std::io::SeekFrom::Start(offset)).await.map_err(|e| RemoteError::Other(e.to_string()))?;
    let mut done = offset;
    progress(done, total);
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = tokio::select! {
            _ = job.cancel.cancelled() => {
                let _ = file.flush().await;
                return Ok(false);
            }
            r = tokio::time::timeout(job.idle, reader.read(&mut buf)) => match r {
                Err(_) => return Err(RemoteError::Dropped(format!("no data for {} s", job.idle.as_secs()))),
                Ok(Err(e)) => return Err(RemoteError::Dropped(e.to_string())),
                Ok(Ok(n)) => n,
            },
        };
        if n == 0 {
            break;
        }
        for l in &job.limiters {
            tokio::select! {
                _ = job.cancel.cancelled() => { let _ = file.flush().await; return Ok(false); }
                _ = l.take(n) => {}
            }
        }
        file.write_all(&buf[..n]).await.map_err(|e| RemoteError::Other(e.to_string()))?;
        done += n as u64;
        progress(done, total);
    }
    file.flush().await.map_err(|e| RemoteError::Other(e.to_string()))?;
    drop(file);
    drop(reader);
    finish.run().await;
    if total.is_some_and(|t| done < t) {
        return Err(RemoteError::Dropped("the server ended the transfer early".into()));
    }
    windm_core::state::finish_part(job.output).map_err(|e| RemoteError::Other(e.to_string()))?;
    Ok(true)
}

/// What to do after the last byte (FTP: read the server's "transfer complete" and log out).
enum Finish {
    None,
    Ftp(Box<dyn FnOnce() -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>> + Send>),
}

impl Finish {
    async fn run(self) {
        if let Finish::Ftp(f) = self {
            let _ = tokio::time::timeout(Duration::from_secs(10), f()).await;
        }
    }
}

// ---------------------------------------------------------------- FTP / FTPS

use suppaftp::tokio::{AsyncRustlsConnector, AsyncRustlsFtpStream};
use suppaftp::types::FileType;
use suppaftp::{FtpError, Status};

fn tls() -> AsyncRustlsConnector {
    use suppaftp::tokio_rustls::rustls;
    let roots = rustls::RootCertStore { roots: webpki_roots::TLS_SERVER_ROOTS.to_vec() };
    let config = rustls::ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
        .with_safe_default_protocol_versions()
        .expect("TLS versions")
        .with_root_certificates(roots)
        .with_no_client_auth();
    AsyncRustlsConnector::from(suppaftp::tokio_rustls::TlsConnector::from(Arc::new(config)))
}

fn ftp_error(e: FtpError) -> RemoteError {
    match e {
        FtpError::ConnectionError(e) => RemoteError::Dropped(e.to_string()),
        FtpError::UnexpectedResponse(r) => {
            let text = String::from_utf8_lossy(&r.body).trim().to_string();
            RemoteError::Other(format!("The FTP server said: {text}"))
        }
        e => RemoteError::Other(e.to_string()),
    }
}

async fn ftp_open(scheme: &str, host: &str, port: Option<u16>, path: &str, login: Option<(String, String)>, offset: &mut u64) -> Result<(Box<dyn AsyncRead + Unpin + Send>, Option<u64>, Finish), RemoteError> {
    let addr = format!("{host}:{}", port.unwrap_or(if scheme == "ftps" { 990 } else { 21 }));
    let connect = || async { AsyncRustlsFtpStream::connect(&addr).await.map_err(ftp_error) };
    let mut ftp = match scheme {
        "ftps" => AsyncRustlsFtpStream::connect_secure_implicit(&addr, tls(), host).await.map_err(ftp_error)?,
        "ftpes" => connect().await?.into_secure(tls(), host).await.map_err(|e| RemoteError::Other(format!("The server doesn't offer encryption (FTPS): {e}")))?,
        // ftp://: encrypted when the server can, else plain (it was asked for as plain FTP anyway)
        _ => match connect().await?.into_secure(tls(), host).await {
            Ok(s) => s,
            Err(_) => connect().await?,
        },
    };
    let given = login.is_some();
    let (user, pass) = login.unwrap_or_else(|| ("anonymous".into(), "anonymous@".into()));
    if let Err(e) = ftp.login(&user, &pass).await {
        return Err(match e {
            FtpError::UnexpectedResponse(r) if r.status == Status::NotLoggedIn => {
                if given { RemoteError::WrongLogin } else { RemoteError::NeedsLogin }
            }
            e => ftp_error(e),
        });
    }
    if scheme == "ftps" {
        // Implicit FTPS: the library doesn't ask for an encrypted data channel itself, but reads it as encrypted
        // (RFC 4217: PBSZ 0, then PROT P = private).
        ftp.custom_command("PBSZ 0", &[Status::CommandOk]).await.map_err(ftp_error)?;
        ftp.custom_command("PROT P", &[Status::CommandOk]).await.map_err(ftp_error)?;
    }
    ftp.transfer_type(FileType::Binary).await.map_err(ftp_error)?;
    // Relative to the login folder, like other FTP programs ("ftp://host/pub/a.zip" = pub/a.zip there).
    let file = path.strip_prefix('/').unwrap_or(path).to_string();
    let total = ftp.size(&file).await.ok().map(|s| s as u64);
    if total.is_some_and(|t| *offset > t) {
        *offset = 0;
    }
    if *offset > 0 && ftp.resume_transfer(*offset as usize).await.is_err() {
        *offset = 0; // the server can't continue a file: start it over
    }
    let stream = ftp.retr_as_stream(&file).await.map_err(ftp_error)?;
    let reader = Box::new(stream);
    Ok((reader, total, Finish::Ftp(Box::new(move || Box::pin(async move { let _ = ftp.quit().await; })))))
}

// ---------------------------------------------------------------- SFTP

/// The SSH key each SFTP server showed first ("host:port" → SHA-256 fingerprint).
fn hosts_file() -> PathBuf {
    crate::engine::data_dir().join("sftp-hosts.json")
}

struct Ssh {
    at: String,
    changed: Arc<std::sync::atomic::AtomicBool>,
}

impl russh::client::Handler for Ssh {
    type Error = russh::Error;

    async fn check_server_key(&mut self, key: &russh::keys::PublicKeyOrCertificate) -> Result<bool, Self::Error> {
        let seen = key.public_key().fingerprint(russh::keys::HashAlg::Sha256).to_string();
        let file = hosts_file();
        let mut known: std::collections::BTreeMap<String, String> = std::fs::read(&file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        match known.get(&self.at) {
            Some(k) if *k == seen => Ok(true),
            Some(_) => {
                self.changed.store(true, std::sync::atomic::Ordering::SeqCst);
                Ok(false)
            }
            None => {
                known.insert(self.at.clone(), seen);
                if let Ok(b) = serde_json::to_vec_pretty(&known) {
                    let _ = std::fs::write(&file, b);
                }
                Ok(true)
            }
        }
    }
}

async fn sftp_open(host: &str, port: u16, path: &str, login: Option<(String, String)>, offset: &mut u64) -> Result<(Box<dyn AsyncRead + Unpin + Send>, Option<u64>, Finish), RemoteError> {
    let Some((user, pass)) = login else { return Err(RemoteError::NeedsLogin) };
    let changed = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let handler = Ssh { at: format!("{host}:{port}"), changed: changed.clone() };
    let config = Arc::new(russh::client::Config { inactivity_timeout: Some(Duration::from_secs(60)), ..Default::default() });
    let mut ssh = match russh::client::connect(config, (host, port), handler).await {
        Ok(s) => s,
        Err(_) if changed.load(std::sync::atomic::Ordering::SeqCst) => return Err(RemoteError::HostKeyChanged),
        Err(e) => return Err(RemoteError::Dropped(e.to_string())),
    };
    let ok = ssh.authenticate_password(user, pass).await.map_err(|e| RemoteError::Dropped(e.to_string()))?;
    if !ok.success() {
        return Err(RemoteError::WrongLogin);
    }
    let channel = ssh.channel_open_session().await.map_err(|e| RemoteError::Dropped(e.to_string()))?;
    channel.request_subsystem(true, "sftp").await.map_err(|e| RemoteError::Other(format!("The server has no SFTP: {e}")))?;
    let sftp = russh_sftp::client::SftpSession::new(channel.into_stream()).await.map_err(|e| RemoteError::Other(e.to_string()))?;
    // "sftp://host/~/a.zip" = a.zip in the home folder; otherwise the path from the root.
    let file = path.strip_prefix("/~/").map(str::to_string).unwrap_or_else(|| path.to_string());
    let total = sftp.metadata(file.clone()).await.ok().and_then(|m| m.size);
    if total.is_some_and(|t| *offset > t) {
        *offset = 0;
    }
    let mut f = sftp.open(file).await.map_err(|e| RemoteError::Other(format!("Couldn't open the file: {e}")))?;
    if *offset > 0 {
        f.seek(std::io::SeekFrom::Start(*offset)).await.map_err(|e| RemoteError::Other(e.to_string()))?;
    }
    // The session and the SSH connection live as long as the reader.
    Ok((Box::new(SftpReader { f, _sftp: sftp, _ssh: ssh }), total, Finish::None))
}

struct SftpReader {
    f: russh_sftp::client::fs::File,
    _sftp: russh_sftp::client::SftpSession,
    _ssh: russh::client::Handle<Ssh>,
}

impl AsyncRead for SftpReader {
    fn poll_read(mut self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>, buf: &mut tokio::io::ReadBuf<'_>) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.f).poll_read(cx, buf)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn which_links_are_remote() {
        assert!(is_remote("ftp://example.test/pub/a.zip"));
        assert!(is_remote("sftp://user@example.test/~/a.zip"));
        assert!(is_remote("ftps://example.test/a.zip"));
        assert!(!is_remote("https://example.test/a.zip"));
        assert!(!is_remote("not a link"));
    }

    #[test]
    fn a_login_in_a_link_comes_off() {
        let (link, login) = split_login("ftp://al%40ice:p%3Ass@files.example.test/pub/a.zip");
        assert_eq!(link, "ftp://files.example.test/pub/a.zip");
        assert_eq!(login, Some(("al@ice".to_string(), "p:ss".to_string())));
        assert_eq!(split_login("https://example.test/a.zip"), ("https://example.test/a.zip".to_string(), None));
        assert_eq!(split_login("magnet:?xt=urn:btih:abc").1, None);
    }
}
