//! Settings › Appearance › Font (owner, 2026-11-29): the font families installed on this PC, read from Windows'
//! DirectWrite system font collection only when the Font page opens. Nothing is kept: the list goes back to the page
//! and is dropped here. On Linux: fontconfig (`sys::linux::font_families`). https://learn.microsoft.com/windows/win32/api/dwrite/nf-dwrite-idwritefactory-getsystemfontcollection

/// Family names (English name where the font has one), sorted, no doubles.
#[tauri::command]
pub async fn list_fonts() -> Vec<String> {
    tauri::async_runtime::spawn_blocking(read).await.unwrap_or_default()
}

#[cfg(windows)]
fn read() -> Vec<String> {
    use windows::core::w;
    use windows::Win32::Graphics::DirectWrite::{DWriteCreateFactory, IDWriteFactory, IDWriteFontCollection, DWRITE_FACTORY_TYPE_SHARED};
    let mut names = Vec::new();
    unsafe {
        let Ok(factory) = DWriteCreateFactory::<IDWriteFactory>(DWRITE_FACTORY_TYPE_SHARED) else { return names };
        let mut collection: Option<IDWriteFontCollection> = None;
        if factory.GetSystemFontCollection(&mut collection, false).is_err() {
            return names;
        }
        let Some(collection) = collection else { return names };
        for i in 0..collection.GetFontFamilyCount() {
            let Ok(strings) = collection.GetFontFamily(i).and_then(|f| f.GetFamilyNames()) else { continue };
            let (mut index, mut exists) = (0u32, windows::core::BOOL(0));
            if strings.FindLocaleName(w!("en-us"), &mut index, &mut exists).is_err() || !exists.as_bool() {
                index = 0;
            }
            let Ok(len) = strings.GetStringLength(index) else { continue };
            let mut buf = vec![0u16; len as usize + 1];
            if strings.GetString(index, &mut buf).is_ok() {
                names.push(String::from_utf16_lossy(&buf[..len as usize]));
            }
        }
    }
    tidy(names)
}

#[cfg(target_os = "linux")]
fn read() -> Vec<String> {
    tidy(crate::sys::linux::font_families())
}

#[cfg(not(any(windows, target_os = "linux")))]
fn read() -> Vec<String> {
    Vec::new()
}

/// Sorted A–Z ignoring case, empty names and doubles out; vertical CJK families ("@…") are not for reading.
fn tidy(mut names: Vec<String>) -> Vec<String> {
    names.retain(|n| !n.trim().is_empty() && !n.starts_with('@'));
    names.sort_by_key(|n| n.to_lowercase());
    names.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
    names
}

#[cfg(test)]
mod tests {
    #[test]
    fn tidy_sorts_and_drops_doubles_and_vertical_fonts() {
        let got = super::tidy(vec!["consolas".into(), "Arial".into(), "@MS Gothic".into(), "Consolas".into(), " ".into()]);
        assert_eq!(got, vec!["Arial".to_string(), "consolas".to_string()]);
    }
}
