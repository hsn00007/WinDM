//! WinDM Setup (v1.5, owner: "a modern installer window"). A small window with WinDM's logo, "Installing WinDM…",
//! the steps as status lines, a progress bar in the Windows accent color, dark or light like Windows. Underneath it
//! runs the real WinDM installer (Tauri's NSIS installer, embedded at build time) silently: `/S` installs without
//! its pages and closes a running WinDM, `/R` starts WinDM when it's done. Its pre-install hook also stops the
//! browser helper (windm-nmhost.exe), so updating works with the browser open.
//! Plain Win32 (windows crate): no web view needed for a 5-second job.
//! Automatic updates (owner, 2026-11-30: "like our current installation view"): WinDM downloads this setup, checks its
//! signature and runs it with `--update` ("Updating WinDM…"); with `--no-start` too when the update installs as WinDM
//! quits, so WinDM isn't started again.
#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(not(windows))]
fn main() {
    eprintln!("WinDM Setup runs on Windows only.");
}

#[cfg(windows)]
fn main() {
    win::run();
}

#[cfg(windows)]
mod win {
    use std::os::windows::process::CommandExt;

    fn has_arg(a: &str) -> bool {
        std::env::args().skip(1).any(|x| x.eq_ignore_ascii_case(a))
    }
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

    use windows::core::{w, PCWSTR};
    use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
    use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND};
    use windows::Win32::Graphics::Gdi::*;
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RRF_RT_REG_SZ};
    use windows::Win32::UI::HiDpi::{GetDpiForWindow, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
    use windows::Win32::UI::WindowsAndMessaging::*;

    static INSTALLER: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/installer.bin"));
    const VERSION: &str = env!("CARGO_PKG_VERSION");
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const WM_STEP: u32 = WM_APP + 1;

    #[derive(Clone, Copy, PartialEq)]
    enum Phase {
        Working,
        Done,
        Failed,
    }

    struct Ui {
        phase: Phase,
        /// (text, finished)
        steps: Vec<(String, bool)>,
        error: String,
        started: Instant,
        /// how far the bar has to go for the current step (0..1)
        target: f32,
        shown: f32,
    }

    static UI: Mutex<Option<Ui>> = Mutex::new(None);

    fn ui<R>(f: impl FnOnce(&mut Ui) -> R) -> R {
        f(UI.lock().unwrap().as_mut().unwrap())
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn reg_dword(path: PCWSTR, name: PCWSTR) -> Option<u32> {
        let mut v = 0u32;
        let mut size = 4u32;
        unsafe { RegGetValueW(HKEY_CURRENT_USER, path, name, RRF_RT_REG_DWORD, None, Some(&mut v as *mut u32 as *mut _), Some(&mut size)) }.ok().ok()?;
        Some(v)
    }

    fn reg_string(path: PCWSTR, name: PCWSTR) -> Option<String> {
        let mut buf = vec![0u16; 1024];
        let mut size = (buf.len() * 2) as u32;
        unsafe { RegGetValueW(HKEY_CURRENT_USER, path, name, RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr() as *mut _), Some(&mut size)) }.ok().ok()?;
        let n = buf.iter().position(|&c| c == 0).unwrap_or(0);
        Some(String::from_utf16_lossy(&buf[..n]))
    }

    /// Windows "Choose your mode": apps light or dark.
    fn light_mode() -> bool {
        reg_dword(w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"), w!("AppsUseLightTheme")) == Some(1)
    }

    /// The Windows accent color (Settings > Personalization > Colors), as a GDI color.
    fn accent(light: bool) -> COLORREF {
        // AccentColorMenu is stored as 0xAABBGGRR, which is GDI's COLORREF order.
        match reg_dword(w!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Accent"), w!("AccentColorMenu")) {
            Some(v) => COLORREF(v & 0x00FF_FFFF),
            None => {
                if light {
                    COLORREF(0x00B4_5F00) // #005FB8 (WinUI default accent, light)
                } else {
                    COLORREF(0x00FF_CD60) // #60CDFF (WinUI default accent, dark)
                }
            }
        }
    }

    fn rgb(r: u8, g: u8, b: u8) -> COLORREF {
        COLORREF(r as u32 | (g as u32) << 8 | (b as u32) << 16)
    }

    fn set_step(text: &str, target: f32) {
        ui(|u| {
            if let Some(last) = u.steps.last_mut() {
                last.1 = true;
            }
            u.steps.push((text.to_string(), false));
            u.target = target;
        });
    }

    /// Runs the real installer; tells the window what's happening.
    fn work(hwnd: isize) {
        let post = || unsafe {
            let _ = PostMessageW(Some(HWND(hwnd as *mut _)), WM_STEP, WPARAM(0), LPARAM(0));
        };
        let fail = |e: String| {
            ui(|u| {
                u.phase = Phase::Failed;
                u.error = e;
            });
            post();
        };
        if INSTALLER.is_empty() {
            return fail("This setup was built without the WinDM installer inside.".into());
        }
        set_step("Closing WinDM and its browser helper", 0.15);
        post();
        // An update is started by WinDM itself, which is quitting: wait for it (up to 15 s), and never close "WinDM and
        // everything it started" (`/T`), which would close this window too (found testing v1.9.28).
        let update = has_arg("--update");
        if update {
            let running = || {
                std::process::Command::new("tasklist")
                    .args(["/NH", "/FI", "IMAGENAME eq windm.exe"])
                    .creation_flags(CREATE_NO_WINDOW)
                    .output()
                    .is_ok_and(|o| String::from_utf8_lossy(&o.stdout).to_ascii_lowercase().contains("windm.exe"))
            };
            let since = Instant::now();
            while running() && since.elapsed() < Duration::from_secs(15) {
                std::thread::sleep(Duration::from_millis(300));
            }
        }
        for exe in ["windm-nmhost.exe", "windm.exe"] {
            let args: &[&str] = if update { &["/F", "/IM", exe] } else { &["/F", "/T", "/IM", exe] };
            let _ = std::process::Command::new("taskkill").args(args).creation_flags(CREATE_NO_WINDOW).output();
        }
        std::thread::sleep(Duration::from_millis(600));

        set_step("Copying WinDM's files", 0.85);
        post();
        let path = std::env::temp_dir().join(format!("WinDM_{VERSION}_setup_{}.exe", std::process::id()));
        if let Err(e) = std::fs::write(&path, INSTALLER) {
            return fail(format!("Couldn't unpack the installer: {e}"));
        }
        // `/R` starts WinDM when the install is done; not when the update installs as WinDM quits.
        let args: &[&str] = if has_arg("--no-start") { &["/S"] } else { &["/S", "/R"] };
        let status = std::process::Command::new(&path).args(args).creation_flags(CREATE_NO_WINDOW).status();
        let _ = std::fs::remove_file(&path);
        match status {
            Ok(s) if s.success() => {}
            Ok(s) => return fail(format!("The installer stopped (exit code {}).", s.code().unwrap_or(-1))),
            Err(e) => return fail(format!("The installer couldn't start: {e}")),
        }

        set_step("Connecting the browser extension", 0.95);
        post();
        // The installer registered the helper for Edge and Chrome (its post-install hook); check it's there.
        let ok = reg_string(w!("Software\\Microsoft\\Edge\\NativeMessagingHosts\\com.windm.host"), PCWSTR::null()).is_some()
            || reg_string(w!("Software\\Google\\Chrome\\NativeMessagingHosts\\com.windm.host"), PCWSTR::null()).is_some();
        std::thread::sleep(Duration::from_millis(400));
        let last = match (has_arg("--no-start"), ok) {
            (true, _) => "Done",
            (false, true) => "Starting WinDM",
            (false, false) => "Starting WinDM (connect the extension in WinDM's Settings > Browser)",
        };
        set_step(last, 1.0);
        ui(|u| {
            if let Some(last) = u.steps.last_mut() {
                last.1 = true;
            }
            u.phase = Phase::Done;
        });
        post();
    }

    fn font(hdc: HDC, px: i32, weight: i32) -> HFONT {
        let _ = hdc;
        unsafe {
            CreateFontW(
                -px,
                0,
                0,
                0,
                weight,
                0,
                0,
                0,
                DEFAULT_CHARSET,
                OUT_DEFAULT_PRECIS,
                CLIP_DEFAULT_PRECIS,
                CLEARTYPE_QUALITY,
                (DEFAULT_PITCH.0 | FF_SWISS.0) as u32,
                w!("Segoe UI Variable Text"),
            )
        }
    }

    fn text(hdc: HDC, s: &str, r: &mut RECT, color: COLORREF, flags: DRAW_TEXT_FORMAT) {
        let mut buf: Vec<u16> = s.encode_utf16().collect();
        unsafe {
            SetTextColor(hdc, color);
            DrawTextW(hdc, &mut buf, r, flags | DT_NOPREFIX);
        }
    }

    fn paint(hwnd: HWND) {
        unsafe {
            let mut ps = PAINTSTRUCT::default();
            let screen = BeginPaint(hwnd, &mut ps);
            let mut rc = RECT::default();
            let _ = GetClientRect(hwnd, &mut rc);
            let (w, h) = (rc.right - rc.left, rc.bottom - rc.top);
            // draw off screen, then copy (no flicker)
            let hdc = CreateCompatibleDC(Some(screen));
            let bmp = CreateCompatibleBitmap(screen, w, h);
            let old_bmp = SelectObject(hdc, bmp.into());
            let dpi = GetDpiForWindow(hwnd).max(96) as i32;
            let s = |v: i32| v * dpi / 96;
            let light = light_mode();
            // WinUI SolidBackgroundFillColorBase (#202020 / #F3F3F3), TextFillColorPrimary / Secondary.
            let (bg, fg, fg2, track) = if light {
                (rgb(0xF3, 0xF3, 0xF3), rgb(0x1A, 0x1A, 0x1A), rgb(0x5F, 0x5F, 0x5F), rgb(0xD6, 0xD6, 0xD6))
            } else {
                (rgb(0x20, 0x20, 0x20), rgb(0xFF, 0xFF, 0xFF), rgb(0xC5, 0xC5, 0xC5), rgb(0x45, 0x45, 0x45))
            };
            let brush = CreateSolidBrush(bg);
            FillRect(hdc, &rc, brush);
            let _ = DeleteObject(brush.into());
            SetBkMode(hdc, TRANSPARENT);

            let (phase, steps, error, shown) = ui(|u| (u.phase, u.steps.clone(), u.error.clone(), u.shown));
            // logo
            if let Ok(icon) = LoadImageW(Some(GetModuleHandleW(None).unwrap_or_default().into()), PCWSTR(1 as *const u16), IMAGE_ICON, s(48), s(48), LR_DEFAULTCOLOR) {
                let _ = DrawIconEx(hdc, s(28), s(28), HICON(icon.0), s(48), s(48), 0, None, DI_NORMAL);
                let _ = DestroyIcon(HICON(icon.0));
            }
            // title
            let title_font = font(hdc, s(20), 600);
            let old_font = SelectObject(hdc, title_font.into());
            let title = match phase {
                Phase::Working if has_arg("--update") => "Updating WinDM…".to_string(),
                Phase::Working => "Installing WinDM…".to_string(),
                Phase::Done if has_arg("--update") => "WinDM is up to date".to_string(),
                Phase::Done => "WinDM is installed".to_string(),
                Phase::Failed => "Setup didn't finish".to_string(),
            };
            let mut r = RECT { left: s(92), top: s(30), right: w - s(28), bottom: s(58) };
            text(hdc, &title, &mut r, fg, DT_SINGLELINE | DT_LEFT | DT_TOP);
            let small = font(hdc, s(13), 400);
            SelectObject(hdc, small.into());
            let mut r = RECT { left: s(92), top: s(58), right: w - s(28), bottom: s(78) };
            text(hdc, &format!("Version {VERSION} · files, videos and torrents"), &mut r, fg2, DT_SINGLELINE | DT_LEFT | DT_TOP);

            // status lines
            let body = font(hdc, s(14), 400);
            SelectObject(hdc, body.into());
            let mut y = s(100);
            for (line, done) in steps.iter().rev().take(4).collect::<Vec<_>>().into_iter().rev() {
                let mark = if *done { "✓" } else { "•" };
                let mut r = RECT { left: s(28), top: y, right: s(48), bottom: y + s(22) };
                text(hdc, mark, &mut r, if *done { accent(light) } else { fg2 }, DT_SINGLELINE | DT_LEFT | DT_TOP);
                let mut r = RECT { left: s(50), top: y, right: w - s(28), bottom: y + s(22) };
                text(hdc, line, &mut r, if *done { fg2 } else { fg }, DT_SINGLELINE | DT_LEFT | DT_TOP | DT_END_ELLIPSIS);
                y += s(24);
            }
            if phase == Phase::Failed {
                let mut r = RECT { left: s(28), top: y + s(4), right: w - s(28), bottom: h - s(40) };
                text(hdc, &format!("{error}\nYou can run the WinDM_{VERSION}_x64-setup.exe from the same zip instead. Press Esc to close."), &mut r, fg, DT_LEFT | DT_TOP | DT_WORDBREAK);
            }

            // progress bar (WinUI ProgressBar: 4 px rounded track; the accent fill)
            let bar_top = h - s(34);
            let track_brush = CreateSolidBrush(track);
            let pen = GetStockObject(NULL_PEN);
            let old_pen = SelectObject(hdc, pen);
            let old_brush = SelectObject(hdc, track_brush.into());
            let _ = RoundRect(hdc, s(28), bar_top, w - s(28), bar_top + s(4), s(4), s(4));
            let fill_w = ((w - s(56)) as f32 * shown.clamp(0.0, 1.0)) as i32;
            if fill_w > 0 {
                let fill = CreateSolidBrush(if phase == Phase::Failed { rgb(0xC4, 0x2B, 0x1C) } else { accent(light) });
                SelectObject(hdc, fill.into());
                let _ = RoundRect(hdc, s(28), bar_top, s(28) + fill_w, bar_top + s(4), s(4), s(4));
                SelectObject(hdc, track_brush.into());
                let _ = DeleteObject(fill.into());
            }
            SelectObject(hdc, old_brush);
            SelectObject(hdc, old_pen);
            let _ = DeleteObject(track_brush.into());

            SelectObject(hdc, old_font);
            let _ = DeleteObject(title_font.into());
            let _ = DeleteObject(small.into());
            let _ = DeleteObject(body.into());
            let _ = BitBlt(screen, 0, 0, w, h, Some(hdc), 0, 0, SRCCOPY);
            SelectObject(hdc, old_bmp);
            let _ = DeleteObject(bmp.into());
            let _ = DeleteDC(hdc);
            let _ = EndPaint(hwnd, &ps);
        }
    }

    unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        match msg {
            WM_PAINT => {
                paint(hwnd);
                LRESULT(0)
            }
            WM_ERASEBKGND => LRESULT(1),
            WM_TIMER => {
                // The bar moves smoothly towards the current step's mark (eases out, never jumps back).
                let (phase, done_for) = ui(|u| {
                    let speed = if u.phase == Phase::Working { 0.04 } else { 0.25 };
                    u.shown += (u.target - u.shown) * speed;
                    if u.phase == Phase::Done && u.shown > 0.995 {
                        u.shown = 1.0;
                    }
                    (u.phase, u.started.elapsed())
                });
                let _ = InvalidateRect(Some(hwnd), None, false);
                // Done: WinDM is starting (the installer's /R); close after a moment.
                if phase == Phase::Done {
                    static mut DONE_AT: Option<Instant> = None;
                    let at = *(&raw mut DONE_AT).as_mut().unwrap().get_or_insert(Instant::now());
                    if at.elapsed() > Duration::from_millis(2200) && done_for > Duration::from_millis(1500) {
                        let _ = DestroyWindow(hwnd);
                    }
                }
                LRESULT(0)
            }
            WM_STEP => {
                let _ = InvalidateRect(Some(hwnd), None, false);
                LRESULT(0)
            }
            WM_KEYDOWN if wp.0 as u32 == 0x1B => {
                // Esc closes only when nothing is running
                if ui(|u| u.phase != Phase::Working) {
                    let _ = DestroyWindow(hwnd);
                }
                LRESULT(0)
            }
            WM_CLOSE => {
                if ui(|u| u.phase != Phase::Working) {
                    let _ = DestroyWindow(hwnd);
                }
                LRESULT(0)
            }
            WM_DPICHANGED => {
                let r = &*(lp.0 as *const RECT);
                let _ = SetWindowPos(hwnd, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
                LRESULT(0)
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }

    pub fn run() {
        *UI.lock().unwrap() = Some(Ui { phase: Phase::Working, steps: Vec::new(), error: String::new(), started: Instant::now(), target: 0.05, shown: 0.0 });
        unsafe {
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let instance = GetModuleHandleW(None).unwrap_or_default();
            let class = w!("WinDMSetup");
            let icon = LoadImageW(Some(instance.into()), PCWSTR(1 as *const u16), IMAGE_ICON, 0, 0, LR_DEFAULTSIZE).ok().map(|h| HICON(h.0)).unwrap_or_default();
            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(wndproc),
                hInstance: instance.into(),
                hIcon: icon,
                hIconSm: icon,
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                lpszClassName: class,
                ..Default::default()
            };
            RegisterClassExW(&wc);
            // 480 × 280 at 100 %, centered on the main screen.
            let (cw, ch) = (480, 280);
            let mut r = RECT { left: 0, top: 0, right: cw, bottom: ch };
            let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX;
            let _ = AdjustWindowRectEx(&mut r, style, false, WINDOW_EX_STYLE(0));
            let (ww, wh) = (r.right - r.left, r.bottom - r.top);
            let (sw, sh) = (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
            let title = wide("WinDM Setup");
            let Ok(hwnd) = CreateWindowExW(WINDOW_EX_STYLE(0), class, PCWSTR(title.as_ptr()), style, (sw - ww) / 2, (sh - wh) / 2, ww, wh, None, None, Some(instance.into()), None) else {
                return;
            };
            // Scale to the screen's DPI (per-monitor aware).
            let dpi = GetDpiForWindow(hwnd).max(96) as i32;
            if dpi != 96 {
                let (ww, wh) = (ww * dpi / 96, wh * dpi / 96);
                let _ = SetWindowPos(hwnd, None, (sw - ww) / 2, (sh - wh) / 2, ww, wh, SWP_NOZORDER);
            }
            // Dark title bar in dark mode; Windows 11 rounded corners.
            let dark: i32 = if light_mode() { 0 } else { 1 };
            let _ = DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, &dark as *const i32 as *const _, 4);
            let round = DWMWCP_ROUND;
            let _ = DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, &round as *const _ as *const _, std::mem::size_of_val(&round) as u32);
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetTimer(Some(hwnd), 1, 30, None);
            let h = hwnd.0 as isize;
            std::thread::spawn(move || work(h));
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }
}
