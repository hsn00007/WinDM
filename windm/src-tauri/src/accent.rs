//! The Windows accent color palette, read with the documented WinRT API
//! UISettings.GetColorValue (https://learn.microsoft.com/uwp/api/windows.ui.viewmanagement.uisettings.getcolorvalue).
//! Order: dark3, dark2, dark1, accent, light1, light2, light3.

#[cfg(windows)]
pub fn palette() -> Option<Vec<String>> {
    use windows::UI::ViewManagement::{UIColorType, UISettings};
    let s = UISettings::new().ok()?;
    let kinds = [
        UIColorType::AccentDark3,
        UIColorType::AccentDark2,
        UIColorType::AccentDark1,
        UIColorType::Accent,
        UIColorType::AccentLight1,
        UIColorType::AccentLight2,
        UIColorType::AccentLight3,
    ];
    kinds
        .iter()
        .map(|k| s.GetColorValue(*k).ok().map(|c| format!("#{:02x}{:02x}{:02x}", c.R, c.G, c.B)))
        .collect()
}

#[cfg(not(windows))]
pub fn palette() -> Option<Vec<String>> {
    None
}
