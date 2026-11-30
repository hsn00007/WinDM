//! Keeps a download window looking active while its own flyout (Speed, When done) is open (owner, FEEDBACK #101: with
//! the see-through theme the download window turned solid when the Speed flyout opened). Windows draws an inactive
//! window without its Mica / Acrylic; the flyout is a window of its own and takes the focus, so the download window
//! went inactive. The standard fix for owned pop-ups: the owner answers WM_NCACTIVATE(FALSE) as if it were still
//! active while its pop-up is up, and goes back to normal when the pop-up closes.
//! https://learn.microsoft.com/windows/win32/winmsg/wm-ncactivate ·
//! https://learn.microsoft.com/windows/win32/api/commctrl/nf-commctrl-setwindowsubclass

#[cfg(windows)]
mod imp {
    use crate::lock::Lock;
    use std::collections::HashSet;
    use std::sync::Mutex;
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
    use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, SendMessageW, WM_NCACTIVATE};

    /// Owners whose flyout is open right now.
    static HOLDING: Mutex<Option<HashSet<isize>>> = Mutex::new(None);
    /// Owners already subclassed (once per window).
    static HOOKED: Mutex<Option<HashSet<isize>>> = Mutex::new(None);
    const ID: usize = 0x5744_4D31; // "WDM1"

    fn holding(h: HWND) -> bool {
        HOLDING.locked().as_ref().is_some_and(|s| s.contains(&(h.0 as isize)))
    }

    unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM, _id: usize, _data: usize) -> LRESULT {
        if msg == WM_NCACTIVATE && wparam.0 == 0 && holding(hwnd) {
            // Stay drawn as active (and keep the backdrop) while our flyout has the focus.
            return unsafe { DefSubclassProc(hwnd, msg, WPARAM(1), lparam) };
        }
        unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) }
    }

    pub fn hold(owner: isize) {
        let h = HWND(owner as *mut core::ffi::c_void);
        let mut hooked = HOOKED.locked();
        let hooked = hooked.get_or_insert_with(HashSet::new);
        if hooked.insert(owner) {
            unsafe {
                let _ = SetWindowSubclass(h, Some(proc), ID, 0);
            }
        }
        HOLDING.locked().get_or_insert_with(HashSet::new).insert(owner);
    }

    pub fn release(owner: isize) {
        if let Some(s) = HOLDING.locked().as_mut() {
            s.remove(&owner);
        }
        let h = HWND(owner as *mut core::ffi::c_void);
        unsafe {
            // If the user went to another app, draw the window as inactive now.
            if GetForegroundWindow() != h {
                SendMessageW(h, WM_NCACTIVATE, Some(WPARAM(0)), Some(LPARAM(0)));
            }
        }
    }
}

/// `owner` keeps looking active from now until its flyout loses the focus (it hides) or closes.
pub fn hold(owner: &tauri::WebviewWindow) {
    #[cfg(windows)]
    if let Ok(h) = owner.hwnd() {
        imp::hold(h.0 as isize);
    }
    #[cfg(not(windows))]
    let _ = owner;
}

/// Lets `owner` go back to normal when `flyout` loses the focus or closes. Flyouts are kept and hidden, not closed
/// (2026-11-28), so losing the focus is the usual end. Does nothing outside Windows.
pub fn track(owner: &tauri::WebviewWindow, flyout: &tauri::WebviewWindow) {
    #[cfg(windows)]
    {
        let Ok(h) = owner.hwnd() else { return };
        let key = h.0 as isize;
        flyout.on_window_event(move |e| {
            if matches!(e, tauri::WindowEvent::Focused(false) | tauri::WindowEvent::Destroyed) {
                imp::release(key);
            }
        });
    }
    #[cfg(not(windows))]
    let _ = (owner, flyout);
}
