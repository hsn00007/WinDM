//! Linux versions of the pieces that act on the system itself (Linux version, owner 2026-12-20). The Windows code
//! stays where it was; each place that has a `cfg(target_os = "linux")` branch calls in here.
//! - Start at login: an autostart file, `~/.config/autostart/windm.desktop` (freedesktop.org "Desktop Application
//!   Autostart Specification", https://specifications.freedesktop.org/autostart-spec/latest/).
//! - Keep the PC awake: `systemd-inhibit --what=sleep` while something downloads
//!   (https://www.freedesktop.org/software/systemd/man/latest/systemd-inhibit.html); sleep / shut down when done:
//!   `systemctl suspend` / `systemctl poweroff`.
//! - Secrets (saved cookies, proxy login): the desktop's Secret Service (GNOME Keyring, KWallet) through the `keyring`
//!   crate (https://crates.io/crates/keyring).
//! - Font list: fontconfig's `fc-list` (https://www.freedesktop.org/wiki/Software/fontconfig/).
//! - Magnet links and .torrent files: a `.desktop` file in `~/.local/share/applications` (freedesktop.org "Desktop
//!   Entry Specification"), picked as the default with `xdg-mime`.
//! - Browser helper: the AppImage's files live in a folder that changes at every start, so the helper and the add-on
//!   folder are copied into `~/.local/share/WinDM` and the browsers' helper files point there.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;

const DESKTOP_ID: &str = "windm.desktop";

fn home() -> PathBuf {
    dirs::home_dir().unwrap_or_else(std::env::temp_dir)
}

/// What starts WinDM: the AppImage file itself (`$APPIMAGE`, set by the AppImage runtime), or this program when it
/// isn't run from an AppImage.
pub fn launch_path() -> Option<PathBuf> {
    std::env::var_os("APPIMAGE").map(PathBuf::from).filter(|p| p.is_file()).or_else(|| std::env::current_exe().ok())
}

/// A path for an `Exec=` line: as it is when it has only plain characters, else inside double quotes with `"`,
/// `` ` ``, `$` and `\` escaped (Desktop Entry spec). Plain when it can be: xdg-open's own fallback (desktops other
/// than GNOME / KDE) can't read a quoted path, so magnet links from the browser didn't reach WinDM there.
fn exec_quote(p: &Path) -> String {
    let text = p.display().to_string();
    if !text.is_empty() && text.chars().all(|c| c.is_ascii_alphanumeric() || "/._-+,@".contains(c)) {
        return text;
    }
    let mut s = String::from('"');
    for c in p.display().to_string().chars() {
        if matches!(c, '"' | '`' | '$' | '\\') {
            s.push('\\');
        }
        s.push(c);
    }
    s.push('"');
    s
}

/// Writes `text` to `path` only when it changed (no needless writes at every start).
fn write_if_changed(path: &Path, text: &[u8]) -> std::io::Result<()> {
    if std::fs::read(path).is_ok_and(|old| old == text) {
        return Ok(());
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, path)
}

fn has_command(name: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(name).is_file()))
}

// ------------------------------------------------------------------ start at login

fn autostart_file() -> PathBuf {
    dirs::config_dir().unwrap_or_else(|| home().join(".config")).join("autostart").join(DESKTOP_ID)
}

fn autostart_text(exe: &Path) -> String {
    format!(
        "[Desktop Entry]\nType=Application\nName=WinDM\nComment=Download manager\nExec={} {}\nIcon=windm\nTerminal=false\nX-GNOME-Autostart-enabled=true\n",
        exec_quote(exe),
        crate::pcside::TRAY_ARG
    )
}

/// Whether the desktop starts WinDM at login: the autostart file is there and not turned off in it
/// (`Hidden=true` or `X-GNOME-Autostart-enabled=false`, which desktops' own startup lists write).
pub fn starts_at_login() -> bool {
    let Ok(text) = std::fs::read_to_string(autostart_file()) else { return false };
    !text.lines().map(str::trim).any(|l| l.eq_ignore_ascii_case("Hidden=true") || l.eq_ignore_ascii_case("X-GNOME-Autostart-enabled=false"))
}

pub fn set_start_at_login(on: bool) {
    let path = autostart_file();
    if !on {
        let _ = std::fs::remove_file(&path);
        return;
    }
    if let Some(exe) = launch_path() {
        if let Err(e) = write_if_changed(&path, autostart_text(&exe).as_bytes()) {
            tracing::warn!("couldn't write {}: {e}", path.display());
        }
    }
}

/// At every start: an autostart file that's on points at this WinDM (the AppImage may have been moved).
pub fn refresh_autostart() {
    if starts_at_login() {
        set_start_at_login(true);
    }
}

// ------------------------------------------------------------------ keep awake, sleep, shut down

static INHIBIT: Mutex<Option<std::process::Child>> = Mutex::new(None);

/// While `on`, a `systemd-inhibit` process blocks sleep (the screen may still turn off, as on Windows).
pub fn keep_awake(on: bool) {
    let mut g = INHIBIT.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(mut c) = g.take() {
        let _ = c.kill();
        let _ = c.wait();
    }
    if !on {
        return;
    }
    let child = Command::new("systemd-inhibit")
        .args(["--what=sleep", "--who=WinDM", "--why=Downloading", "--mode=block", "sleep", "infinity"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    match child {
        Ok(c) => *g = Some(c),
        Err(e) => tracing::warn!("keep awake: couldn't start systemd-inhibit: {e}"),
    }
}

/// When done › Sleep / Shut down.
pub fn power(action: &str) {
    let verb = match action {
        "sleep" => "suspend",
        "shutdown" => "poweroff",
        _ => return,
    };
    let _ = Command::new("systemctl").arg(verb).stdin(Stdio::null()).spawn();
}

// ------------------------------------------------------------------ unzip archives

/// Downloads › Unzip archives. Windows' tar.exe is libarchive and reads zip, 7z and rar; GNU tar (Linux) reads only tar
/// archives. A zip is unpacked with the zip library WinDM already uses; other kinds through `bsdtar` (libarchive) when
/// it's installed, else GNU tar.
pub async fn extract(path: &Path, dest: &Path) -> bool {
    if path.to_string_lossy().to_ascii_lowercase().ends_with(".zip") {
        let (p, d) = (path.to_path_buf(), dest.to_path_buf());
        let unzip = move || std::fs::File::open(&p).ok().and_then(|f| zip::ZipArchive::new(f).ok()).is_some_and(|mut a| a.extract(&d).is_ok());
        return tokio::task::spawn_blocking(unzip).await.unwrap_or(false);
    }
    let tar = if which("bsdtar") { "bsdtar" } else { "tar" };
    let mut cmd = crate::tools::command(Path::new(tar));
    cmd.arg("-xf").arg(path).arg("-C").arg(dest);
    matches!(cmd.output().await, Ok(out) if out.status.success())
}

/// Fix 30: a 7z or rar needs `bsdtar` (Ubuntu doesn't install it; GNU tar can't read them). Without it, the note in
/// the download's row says what to install instead of only "Couldn't extract this archive".
pub fn extract_missing(path: &Path) -> Option<String> {
    unpacker_missing(path, which("bsdtar"))
}

fn unpacker_missing(path: &Path, bsdtar: bool) -> Option<String> {
    let name = path.to_string_lossy().to_ascii_lowercase();
    (!bsdtar && (name.ends_with(".7z") || name.ends_with(".rar")))
        .then(|| "Couldn't extract: 7z and rar need the libarchive-tools package (sudo apt install libarchive-tools)".into())
}

/// Fix 6.12: Firefox on the PATH (`firefox`; the snap's is `/snap/bin/firefox`). None: not installed, and Add to
/// Firefox says so (as on Windows) instead of "No such file or directory (os error 2)".
pub fn firefox() -> Option<PathBuf> {
    firefox_in(std::env::var_os("PATH"))
}

fn firefox_in(path: Option<std::ffi::OsString>) -> Option<PathBuf> {
    std::env::split_paths(&path?).map(|d| d.join("firefox")).find(|p| p.is_file())
}

fn which(name: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(name).is_file()))
}

// ------------------------------------------------------------------ fonts, system name

/// Family names fontconfig knows (`fc-list : family`); the page sorts and tidies them.
pub fn font_families() -> Vec<String> {
    let Ok(out) = Command::new("fc-list").args([":", "family"]).output() else { return Vec::new() };
    // A line can hold a family's names in several languages, comma-separated: the first is the default one.
    String::from_utf8_lossy(&out.stdout).lines().filter_map(|l| l.split(',').next()).map(|s| s.trim().replace("\\-", "-")).collect()
}

/// "Ubuntu 24.04.3 LTS", from /etc/os-release (https://www.freedesktop.org/software/systemd/man/latest/os-release.html).
pub fn os_name() -> Option<String> {
    let text = std::fs::read_to_string("/etc/os-release").or_else(|_| std::fs::read_to_string("/usr/lib/os-release")).ok()?;
    let line = text.lines().find_map(|l| l.strip_prefix("PRETTY_NAME="))?;
    Some(line.trim().trim_matches('"').to_string()).filter(|s| !s.is_empty())
}

/// Wayland desktops (Ubuntu's default): WinDM runs through XWayland, which every GNOME / KDE Wayland session has. Under
/// Wayland itself, Tauri's window layer counts GTK's window shadows in a window's size, so the small windows (Add
/// download, Sign in…) got a narrower page than they asked for and were cut off at the bottom. Called first thing in
/// `main`, before any thread starts. `GDK_BACKEND` set by the user wins.
pub fn prefer_x11() {
    if std::env::var_os("GDK_BACKEND").is_none() && std::env::var_os("WAYLAND_DISPLAY").is_some() && std::env::var_os("DISPLAY").is_some() {
        std::env::set_var("GDK_BACKEND", "x11");
    }
}

/// Brings a window that is already open over the other windows. Asked from the background (the browser add-on's Open
/// WinDM / Grab page, a second start), the desktop's focus-stealing prevention (Mutter) ignores `set_focus` and the
/// window stays behind the browser; keeping it above the others for a moment raises it (EWMH `_NET_WM_STATE_ABOVE`).
/// Call it before `set_focus` (fix 1.12): Openbox puts a window whose "above" ends just under the focused window, and
/// right after `set_focus` that is still the other window, so done after it this put WinDM back behind.
pub fn raise(w: &tauri::WebviewWindow) {
    let _ = w.set_always_on_top(true);
    let _ = w.set_always_on_top(false);
}

/// Whether this PC can use IPv6 at all. Linux started with `ipv6.disable=1` (or a container without it) refuses an
/// IPv6 socket; the torrent engine then listens on IPv4 only.
pub fn ipv6_off() -> bool {
    std::net::UdpSocket::bind("[::]:0").is_err()
}

/// True when WinDM runs as root (Chromium-family browsers then need `--no-sandbox`).
pub fn is_root() -> bool {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata("/proc/self").is_ok_and(|m| m.uid() == 0)
}

// ------------------------------------------------------------------ secrets (Secret Service)

/// Runs a keyring call on a thread of its own: the Secret Service client blocks on its own runtime, which can't
/// run inside one of WinDM's async tasks.
fn keyring_call<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    std::thread::spawn(f).join().ok()
}

pub fn secret_get(name: &str) -> Option<String> {
    let name = name.to_string();
    keyring_call(move || keyring::Entry::new("WinDM", &name).ok()?.get_password().ok()).flatten()
}

pub fn secret_set(name: &str, value: &str) -> Result<(), String> {
    let (name, value) = (name.to_string(), value.to_string());
    keyring_call(move || keyring::Entry::new("WinDM", &name).and_then(|e| e.set_password(&value)).map_err(keyring_words))
        .unwrap_or_else(|| Err("The keyring didn't answer".into()))
}

/// Fix 6.14: plain words when the keyring can't save. With no keyring running (a desktop without GNOME Keyring or
/// KWallet) the error was a long D-Bus text ("zbus error …"); that stays in the log only.
fn keyring_words(e: keyring::Error) -> String {
    tracing::warn!("keyring: {e}");
    match e {
        keyring::Error::PlatformFailure(_) => "No system keyring answered (such as GNOME Keyring or KWallet), so the password wasn't saved".into(),
        keyring::Error::NoStorageAccess(_) => "The system keyring is locked or refused access, so the password wasn't saved".into(),
        e => format!("The system keyring couldn't save it ({e})"),
    }
}

pub fn secret_delete(name: &str) {
    let name = name.to_string();
    let _ = keyring_call(move || keyring::Entry::new("WinDM", &name).and_then(|e| e.delete_credential()));
}

// ------------------------------------------------------------------ files on the clipboard

/// Puts files on the clipboard as files (`text/uri-list`, what file managers and browsers paste, and GNOME Files'
/// `x-special/gnome-copied-files`). WinDM offers them itself through GTK's clipboard (no extra program needed); when
/// that fails, `wl-copy` on Wayland or `xclip` on X11.
pub async fn copy_files(paths: &[String]) -> Result<(), String> {
    let uris: Vec<String> = paths.iter().filter_map(|p| url::Url::from_file_path(p).ok()).map(|u| u.to_string()).collect();
    if gtk_copy_files(uris.clone()).await {
        return Ok(());
    }
    let list: String = uris.iter().map(|u| format!("{u}\r\n")).collect();
    let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some();
    let (prog, args): (&str, &[&str]) = if wayland && has_command("wl-copy") {
        ("wl-copy", &["--type", "text/uri-list"])
    } else if has_command("xclip") {
        ("xclip", &["-selection", "clipboard", "-t", "text/uri-list"])
    } else {
        return Err("Copying files needs xclip (X11) or wl-clipboard (Wayland) installed".into());
    };
    use tokio::io::AsyncWriteExt;
    let mut child = tokio::process::Command::new(prog).args(args).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().map_err(|e| e.to_string())?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(list.as_bytes()).await.map_err(|e| e.to_string())?;
    }
    // xclip stays running to serve the clipboard; it forks into the background by itself once stdin closes.
    let _ = tokio::time::timeout(std::time::Duration::from_secs(5), child.wait()).await;
    Ok(())
}

/// GTK's clipboard belongs to the main thread: the files are handed over there, and WinDM then answers every paste
/// itself while it runs. `false` when GTK couldn't take the clipboard.
async fn gtk_copy_files(uris: Vec<String>) -> bool {
    let (tx, rx) = tokio::sync::oneshot::channel();
    gtk::glib::MainContext::default().invoke(move || {
        use gtk::{Clipboard, TargetEntry, TargetFlags};
        let list: String = uris.iter().map(|u| format!("{u}\r\n")).collect();
        let gnome = format!("copy\n{}", uris.join("\n"));
        let targets = [
            TargetEntry::new("text/uri-list", TargetFlags::empty(), 0),
            TargetEntry::new("x-special/gnome-copied-files", TargetFlags::empty(), 1),
        ];
        let clipboard = Clipboard::get(&gtk::gdk::Atom::intern("CLIPBOARD"));
        let ok = clipboard.set_with_data(&targets, move |_, data, info| {
            let text = if info == 0 { &list } else { &gnome };
            data.set(&data.target(), 8, text.as_bytes());
        });
        let _ = tx.send(ok);
    });
    tokio::time::timeout(std::time::Duration::from_secs(5), rx).await.is_ok_and(|r| r.unwrap_or(false))
}

// ------------------------------------------------------------------ desktop integration at start

/// WinDM's own folder for files that must outlive the AppImage's temporary folder.
fn own_dir() -> PathBuf {
    crate::engine::data_dir()
}

/// The browser helper's copy WinDM keeps (the browsers' helper files point here).
pub fn helper_path() -> PathBuf {
    own_dir().join("bin").join("windm-nmhost")
}

/// The add-on's folder WinDM keeps, for "Load unpacked" (Settings › Browser).
pub fn extension_dir() -> PathBuf {
    own_dir().join("browser-extension")
}

/// Copies a folder's files (one level of subfolders deep is enough for the add-on), only those that changed.
fn copy_tree(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for e in std::fs::read_dir(from)?.flatten() {
        let (src, dst) = (e.path(), to.join(e.file_name()));
        if src.is_dir() {
            copy_tree(&src, &dst)?;
        } else {
            write_if_changed(&dst, &std::fs::read(&src)?)?;
        }
    }
    Ok(())
}

/// The Chromium add-on's id (fixed by the key in its manifest) and the Firefox add-on's id, as in the Windows
/// installer (`windows/hooks.nsh`).
const CHROMIUM_ADDON: &str = "gnpbidgogelnpdkjggbjmeghpfmmkadf";
const FIREFOX_ADDON: &str = "hussain@windm";

/// The browsers WinDM's helper is registered for (owner, 2026-12-20: Chrome / Chromium, Firefox, Edge, Brave), and
/// each one's helper-file folder for this user (Chrome's and MDN's native messaging docs; Brave and Edge use their
/// own config folders). Snap and Flatpak browsers read other folders: Firefox's snap one is added when it exists.
fn helper_dirs() -> Vec<(PathBuf, bool)> {
    let h = home();
    let cfg = dirs::config_dir().unwrap_or_else(|| h.join(".config"));
    let mut v = vec![
        (cfg.join("google-chrome/NativeMessagingHosts"), false),
        (cfg.join("chromium/NativeMessagingHosts"), false),
        (cfg.join("microsoft-edge/NativeMessagingHosts"), false),
        (cfg.join("BraveSoftware/Brave-Browser/NativeMessagingHosts"), false),
        (h.join(".mozilla/native-messaging-hosts"), true),
    ];
    let snap_ff = h.join("snap/firefox/common/.mozilla");
    if snap_ff.is_dir() {
        v.push((snap_ff.join("native-messaging-hosts"), true));
    }
    v
}

fn helper_manifest(helper: &Path, firefox: bool) -> Vec<u8> {
    let mut m = serde_json::json!({
        "name": "com.windm.host",
        "description": "WinDM native messaging host",
        "path": helper.display().to_string(),
        "type": "stdio",
    });
    if firefox {
        m["allowed_extensions"] = serde_json::json!([FIREFOX_ADDON]);
    } else {
        m["allowed_origins"] = serde_json::json!([format!("chrome-extension://{CHROMIUM_ADDON}/")]);
    }
    serde_json::to_vec_pretty(&m).unwrap_or_default()
}

fn desktop_entry(exe: &Path) -> String {
    format!(
        "[Desktop Entry]\nType=Application\nName=WinDM\nGenericName=Download manager\nComment=Download files, videos and torrents\n\
         Exec={} %u\nIcon=windm\nTerminal=false\nCategories=Network;FileTransfer;P2P;\n\
         MimeType=x-scheme-handler/magnet;application/x-bittorrent;\nStartupWMClass=windm\n",
        exec_quote(exe)
    )
}

/// At every start (Linux has no installer for an AppImage): WinDM's menu entry and icon, the browser helper and its
/// files for each browser, the add-on folder, and the file the helper reads to start WinDM. Quiet: a step that fails
/// is logged and the rest goes on.
pub fn integrate(resources: Option<PathBuf>) {
    let Some(exe) = launch_path() else { return };
    let data = dirs::data_dir().unwrap_or_else(|| home().join(".local/share"));
    let step = |what: &str, r: std::io::Result<()>| {
        if let Err(e) = r {
            tracing::warn!("Linux setup: {what}: {e}");
        }
    };
    // Menu entry (also what "Open with" lists for magnet links and .torrent files) and its icon.
    step("menu entry", write_if_changed(&data.join("applications").join(DESKTOP_ID), desktop_entry(&exe).as_bytes()));
    step("icon", write_if_changed(&data.join("icons/hicolor/128x128/apps/windm.png"), include_bytes!("../../icons/128x128.png")));
    // The helper reads this to start WinDM when it isn't running.
    step("app path", write_if_changed(&own_dir().join("app-path"), exe.display().to_string().as_bytes()));
    let Some(res) = resources else { return };
    let helper_src = res.join("windm-nmhost");
    if helper_src.is_file() {
        let helper = helper_path();
        step("browser helper", std::fs::read(&helper_src).and_then(|b| write_if_changed(&helper, &b)));
        use std::os::unix::fs::PermissionsExt;
        step("helper permissions", std::fs::set_permissions(&helper, std::fs::Permissions::from_mode(0o755)));
        for (dir, firefox) in helper_dirs() {
            step("helper file", write_if_changed(&dir.join("com.windm.host.json"), &helper_manifest(&helper, firefox)));
        }
    }
    let ext = res.join("browser-extension");
    if ext.is_dir() {
        step("add-on folder", copy_tree(&ext, &extension_dir()));
    }
}

/// Settings › Torrents › Open magnet links with WinDM: makes WinDM the default app for magnet links and .torrent
/// files (`xdg-mime default`), the Linux counterpart of picking it in Windows' Default apps.
pub fn set_default_torrent_app() -> Result<(), String> {
    if !has_command("xdg-mime") {
        return Err("xdg-mime isn't installed (package xdg-utils)".into());
    }
    for mime in ["x-scheme-handler/magnet", "application/x-bittorrent"] {
        let ok = Command::new("xdg-mime").args(["default", DESKTOP_ID, mime]).status().is_ok_and(|s| s.success());
        if !ok {
            return Err(format!("xdg-mime couldn't set WinDM for {mime}"));
        }
    }
    Ok(())
}

// ------------------------------------------------------------------ stopping a tool

/// Ends a tool started by `tools::command` and everything it started (its process group): stopping yt-dlp's starter
/// alone left the real yt-dlp and its FFmpeg running (a stopped live recording kept growing; a paused download's
/// FFmpeg kept writing while the resumed one wrote the same file).
pub fn kill_group(pid: u32) {
    let _ = Command::new("kill").args(["-KILL", "--", &format!("-{pid}")]).status();
}

// ------------------------------------------------------------------ Site grabber's browser

/// The Chromium-family browser the Site grabber runs (the same order as `site::browser`), by its usual name.
fn chrome_name() -> &'static str {
    let names: [(&str, &'static str); 7] = [
        ("microsoft-edge", "Edge"),
        ("microsoft-edge-stable", "Edge"),
        ("chromium", "Chromium"),
        ("chromium-browser", "Chromium"),
        ("google-chrome", "Chrome"),
        ("google-chrome-stable", "Chrome"),
        ("brave-browser", "Brave"),
    ];
    if let Some(p) = std::env::var_os("WINDM_BROWSER").map(PathBuf::from).filter(|p| p.is_file()) {
        let file = p.file_name().and_then(|f| f.to_str()).unwrap_or_default().to_ascii_lowercase();
        return names.iter().find(|(n, _)| file.starts_with(n)).map(|(_, name)| *name).unwrap_or("The browser");
    }
    names.iter().find(|(n, _)| which(n)).map(|(_, name)| *name).unwrap_or("The browser")
}

/// The Site grabber's messages were written for Windows, where it always uses Edge. On Linux they say that a
/// Chrome-type browser is needed, or name the one that was used.
pub fn browser_words(e: String) -> String {
    with_browser_name(e, chrome_name())
}

fn with_browser_name(e: String, name: &str) -> String {
    let e = e.replace(
        "Microsoft Edge wasn't found on this PC",
        "No Chrome-type browser was found: the Site grabber needs Chrome, Chromium, Edge or Brave installed",
    );
    if e.starts_with("No Chrome-type browser") {
        return e;
    }
    // "Edge" as a whole word only (not inside other words, e.g. in the browser's own output).
    let mut out = String::with_capacity(e.len());
    let mut rest = e.as_str();
    while let Some(i) = rest.find("Edge") {
        let before = rest[..i].chars().last();
        let after = rest[i + 4..].chars().next();
        out.push_str(&rest[..i]);
        let word = !before.is_some_and(char::is_alphanumeric) && !after.is_some_and(char::is_alphanumeric);
        out.push_str(if word { name } else { "Edge" });
        rest = &rest[i + 4..];
    }
    out.push_str(rest);
    out
}

// ------------------------------------------------------------------ online?

/// Whether NetworkManager says the PC reaches the internet (`nmcli networking connectivity`: none / portal / limited
/// = not online). No NetworkManager, or it can't tell ("unknown"): online, so the update check is never held back.
pub fn pc_online() -> bool {
    match Command::new("nmcli").args(["-t", "networking", "connectivity"]).stderr(Stdio::null()).output() {
        Ok(out) if out.status.success() => online_from(&String::from_utf8_lossy(&out.stdout)),
        _ => true,
    }
}

fn online_from(answer: &str) -> bool {
    !matches!(answer.trim(), "none" | "portal" | "limited")
}

// ------------------------------------------------------------------ logout / shutdown

/// Logout and shutdown send SIGTERM (a closed terminal SIGHUP, Ctrl+C SIGINT); without a handler WinDM ended at once
/// and running downloads lost what they had done since their last save. Now it does what the tray's Quit does.
pub fn on_quit_signal(app: tauri::AppHandle, save: impl Fn() + Send + 'static) {
    tauri::async_runtime::spawn(async move {
        use tokio::signal::unix::{signal, SignalKind};
        let (Ok(mut term), Ok(mut hup), Ok(mut int)) =
            (signal(SignalKind::terminate()), signal(SignalKind::hangup()), signal(SignalKind::interrupt()))
        else {
            return;
        };
        tokio::select! {
            _ = term.recv() => {}
            _ = hup.recv() => {}
            _ = int.recv() => {}
        }
        save();
        tokio::time::sleep(std::time::Duration::from_millis(600)).await;
        app.exit(0);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Fix 6.14: a keyring that isn't there (D-Bus has no Secret Service) or is locked is said in plain words, without
    /// the D-Bus text. Only the message decision: no real keyring is touched.
    #[test]
    fn fix_6_14_no_keyring_is_said_in_plain_words() {
        let dbus = "zbus error: org.freedesktop.DBus.Error.ServiceUnknown: The name org.freedesktop.secrets was not provided by any .service files";
        for e in [keyring::Error::PlatformFailure(dbus.into()), keyring::Error::NoStorageAccess(dbus.into())] {
            let said = keyring_words(e);
            assert!(!said.contains("zbus") && !said.contains("DBus"), "technical text shown: {said}");
            assert!(said.contains("keyring") && said.contains("wasn't saved"), "{said}");
        }
    }

    /// Fix 6.14, the real call: run by hand (`--ignored`) where no keyring runs (WSL, a bare desktop). It saves a test
    /// entry when a keyring does run, so it isn't part of the normal tests.
    #[test]
    #[ignore]
    fn fix_6_14_saving_without_a_keyring_says_so() {
        match secret_set("windm-test-entry", "x") {
            Err(said) => assert!(!said.contains("zbus") && said.contains("wasn't saved"), "{said}"),
            Ok(()) => secret_delete("windm-test-entry"),
        }
    }

    /// Fix 6.12: no `firefox` on the PATH means no Firefox; one in any PATH folder is found.
    #[test]
    fn fix_6_12_firefox_is_looked_for_on_the_path() {
        let d = crate::test_dir::TempDir::new("windm-ff");
        let (empty, bin) = (d.join("empty"), d.join("bin"));
        std::fs::create_dir_all(&empty).unwrap();
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::write(bin.join("firefox"), "#!/bin/sh\n").unwrap();
        assert_eq!(firefox_in(Some(empty.clone().into_os_string())), None, "no Firefox there");
        assert_eq!(firefox_in(None), None);
        let both = std::env::join_paths([&empty, &bin]).unwrap();
        assert_eq!(firefox_in(Some(both)), Some(bin.join("firefox")));
    }

    /// Fix 30: only a 7z or rar without bsdtar is refused up front; zip and tar archives don't need it.
    #[test]
    fn fix_30_only_7z_and_rar_need_bsdtar() {
        assert!(unpacker_missing(Path::new("/d/Pack.7Z"), false).is_some_and(|t| t.contains("libarchive-tools")));
        assert!(unpacker_missing(Path::new("/d/a.rar"), false).is_some());
        assert_eq!(unpacker_missing(Path::new("/d/a.rar"), true), None);
        assert_eq!(unpacker_missing(Path::new("/d/a.tar.gz"), false), None);
        assert_eq!(unpacker_missing(Path::new("/d/a.zip"), false), None);
    }

    #[test]
    fn exec_paths_are_quoted() {
        assert_eq!(exec_quote(Path::new("/home/a b/WinDM.AppImage")), "\"/home/a b/WinDM.AppImage\"");
        assert_eq!(exec_quote(Path::new("/x/$y\"z")), "\"/x/\\$y\\\"z\"");
    }

    #[test]
    fn helper_files_match_each_browser() {
        let c: serde_json::Value = serde_json::from_slice(&helper_manifest(Path::new("/h/windm-nmhost"), false)).unwrap();
        assert_eq!(c["allowed_origins"][0], "chrome-extension://gnpbidgogelnpdkjggbjmeghpfmmkadf/");
        assert_eq!(c["path"], "/h/windm-nmhost");
        let f: serde_json::Value = serde_json::from_slice(&helper_manifest(Path::new("/h/windm-nmhost"), true)).unwrap();
        assert_eq!(f["allowed_extensions"][0], "hussain@windm");
        assert!(f.get("allowed_origins").is_none());
        // Chrome, Chromium, Edge, Brave and Firefox.
        assert!(helper_dirs().len() >= 5);
    }

    #[test]
    fn grabber_messages_name_the_linux_browser() {
        assert_eq!(
            with_browser_name("Microsoft Edge wasn't found on this PC".into(), "Chromium"),
            "No Chrome-type browser was found: the Site grabber needs Chrome, Chromium, Edge or Brave installed"
        );
        assert_eq!(
            with_browser_name("Couldn't save the page as PNG: Edge couldn't save the page. Details are in the Error log.\nEdge didn't finish within 90 seconds. Command: /usr/bin/chromium --EdgeX".into(), "Chromium"),
            "Couldn't save the page as PNG: Chromium couldn't save the page. Details are in the Error log.\nChromium didn't finish within 90 seconds. Command: /usr/bin/chromium --EdgeX"
        );
        assert_eq!(with_browser_name("Couldn't reach Edge: refused. Edge's last lines".into(), "Chrome"), "Couldn't reach Chrome: refused. Chrome's last lines");
    }

    #[test]
    fn online_follows_network_manager() {
        assert!(online_from("full\n"));
        assert!(online_from("unknown\n"));
        assert!(!online_from("none\n"));
        assert!(!online_from("limited"));
        assert!(!online_from("portal"));
    }

    #[test]
    fn autostart_file_starts_hidden_in_the_tray() {
        let t = autostart_text(Path::new("/opt/WinDM.AppImage"));
        assert!(t.contains("Exec=/opt/WinDM.AppImage --tray"));
        assert_eq!(exec_quote(Path::new("/home/a b/WinDM.AppImage")), "\"/home/a b/WinDM.AppImage\"");
    }
}

