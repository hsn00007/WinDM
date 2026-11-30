//! File-type icons, as Windows shows them: the icon of the app that opens the
//! file type (e.g. VLC for .mp4 when VLC is the default), or a program's own
//! icon for .exe / .lnk / .ico files that exist.
//! Windows API: SHGetFileInfoW (shell32) — https://learn.microsoft.com/windows/win32/api/shellapi/nf-shellapi-shgetfileinfow
//! The icon is turned into a PNG data URL for the WebView.

/// PNG data URL for `path` (a full path or just a file name). `None` on other
/// systems or when Windows has no icon.
pub fn data_url(path: &str) -> Option<String> {
    use base64::Engine as _;
    let png = png_for(path)?;
    Some(format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(png)))
}

#[cfg(not(windows))]
fn png_for(_path: &str) -> Option<Vec<u8>> {
    None
}

#[cfg(windows)]
fn png_for(path: &str) -> Option<Vec<u8>> {
    use std::path::Path;
    use windows::core::PCWSTR;
    use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_NORMAL;
    use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
    use windows::Win32::UI::Shell::{SHGetFileInfoW, SHFILEINFOW, SHGFI_ICON, SHGFI_LARGEICON, SHGFI_USEFILEATTRIBUTES};
    use windows::Win32::UI::WindowsAndMessaging::DestroyIcon;

    let p = Path::new(path);
    let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    // Programs and shortcuts have their own icon; everything else uses the file type's icon.
    let own = matches!(ext.as_str(), "exe" | "lnk" | "ico") && p.is_file();
    let query = if own {
        path.to_string()
    } else if ext.is_empty() {
        "file".to_string()
    } else {
        format!("file.{ext}")
    };
    let wide: Vec<u16> = query.encode_utf16().chain(Some(0)).collect();
    let mut flags = SHGFI_ICON | SHGFI_LARGEICON;
    if !own {
        flags |= SHGFI_USEFILEATTRIBUTES;
    }
    let mut info = SHFILEINFOW::default();
    unsafe {
        // SHGetFileInfoW needs COM on the calling thread when it returns icons.
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let ok = SHGetFileInfoW(PCWSTR(wide.as_ptr()), FILE_ATTRIBUTE_NORMAL, Some(&mut info), std::mem::size_of::<SHFILEINFOW>() as u32, flags);
        if ok == 0 || info.hIcon.is_invalid() {
            return None;
        }
        let out = hicon_png(info.hIcon);
        let _ = DestroyIcon(info.hIcon);
        out
    }
}

#[cfg(windows)]
unsafe fn hicon_png(icon: windows::Win32::UI::WindowsAndMessaging::HICON) -> Option<Vec<u8>> {
    use windows::Win32::Graphics::Gdi::{
        DeleteObject, GetDC, GetDIBits, GetObjectW, ReleaseDC, BITMAP, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HBITMAP,
    };
    use windows::Win32::UI::WindowsAndMessaging::{GetIconInfo, ICONINFO};

    let mut ii = ICONINFO::default();
    unsafe { GetIconInfo(icon, &mut ii) }.ok()?;
    let (color, mask) = (ii.hbmColor, ii.hbmMask);

    let read = |bm: HBITMAP, w: i32, h: i32| -> Option<Vec<u8>> {
        let mut bmi = BITMAPINFO::default();
        bmi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
        bmi.bmiHeader.biWidth = w;
        bmi.bmiHeader.biHeight = -h; // top-down rows
        bmi.bmiHeader.biPlanes = 1;
        bmi.bmiHeader.biBitCount = 32;
        bmi.bmiHeader.biCompression = BI_RGB.0;
        let mut px = vec![0u8; (w * h * 4) as usize];
        unsafe {
            let dc = GetDC(None);
            let lines = GetDIBits(dc, bm, 0, h as u32, Some(px.as_mut_ptr() as *mut _), &mut bmi, DIB_RGB_COLORS);
            ReleaseDC(None, dc);
            (lines > 0).then_some(px)
        }
    };

    let result = (|| {
        if color.is_invalid() {
            return None;
        }
        let mut bm = BITMAP::default();
        let got = unsafe { GetObjectW(color.into(), std::mem::size_of::<BITMAP>() as i32, Some(&mut bm as *mut BITMAP as *mut _)) };
        if got == 0 || bm.bmWidth <= 0 || bm.bmHeight <= 0 {
            return None;
        }
        let (w, h) = (bm.bmWidth, bm.bmHeight);
        let mut px = read(color, w, h)?;
        // Old-style icons have no alpha: take transparency from the mask.
        if px.chunks(4).all(|c| c[3] == 0) {
            if let Some(m) = (!mask.is_invalid()).then(|| read(mask, w, h)).flatten() {
                for (c, k) in px.chunks_mut(4).zip(m.chunks(4)) {
                    c[3] = if k[0] == 0 { 255 } else { 0 };
                }
            } else {
                px.chunks_mut(4).for_each(|c| c[3] = 255);
            }
        }
        px.chunks_mut(4).for_each(|c| c.swap(0, 2)); // BGRA → RGBA
        let mut out = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut out, w as u32, h as u32);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            let mut wr = enc.write_header().ok()?;
            wr.write_image_data(&px).ok()?;
        }
        Some(out)
    })();

    unsafe {
        if !color.is_invalid() {
            let _ = DeleteObject(color.into());
        }
        if !mask.is_invalid() {
            let _ = DeleteObject(mask.into());
        }
    }
    result
}
