//! The drive a download is saved on (T-16 c): how much space is free, and whether a write failed because the drive is
//! full. Best effort: `None` when the system can't say.

use std::path::Path;

/// The nearest folder of `path` that exists (a download's folder may not be made yet).
fn existing(path: &Path) -> Option<&Path> {
    path.ancestors().find(|p| p.is_dir())
}

/// Bytes free for this user on the drive of `path`.
#[cfg(windows)]
pub fn free_space(path: &Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let dir = existing(path)?;
    let wide: Vec<u16> = dir.as_os_str().encode_wide().chain(Some(0)).collect();
    let mut free = 0u64;
    // SAFETY: `wide` is a NUL-terminated path that lives for the call; the out pointer is a valid u64.
    let ok = unsafe { GetDiskFreeSpaceExW(wide.as_ptr(), &mut free, std::ptr::null_mut(), std::ptr::null_mut()) };
    (ok != 0).then_some(free)
}

/// Bytes free for this user on the drive of `path`.
#[cfg(unix)]
pub fn free_space(path: &Path) -> Option<u64> {
    use std::os::unix::ffi::OsStrExt;
    let dir = existing(path)?;
    let c = std::ffi::CString::new(dir.as_os_str().as_bytes()).ok()?;
    let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: `c` is a NUL-terminated path and `s` a valid statvfs for the call.
    if unsafe { libc::statvfs(c.as_ptr(), &mut s) } != 0 {
        return None;
    }
    Some(s.f_bavail as u64 * s.f_frsize as u64)
}

#[cfg(not(any(windows, unix)))]
pub fn free_space(_path: &Path) -> Option<u64> {
    None
}

/// T-16 (e): the biggest file the drive of `path` can hold, with its file system's name, for drives that have such a
/// limit: FAT32 (USB sticks, SD cards) 4 GB less one byte, older FAT 2 GB. None for NTFS, exFAT, ext4 and the like.
pub fn max_file_size(path: &Path) -> Option<(u64, &'static str)> {
    limit_of(&file_system(existing(path)?)?)
}

/// The size limit of a file system by its name (Windows' names; Linux' vfat reads as "FAT32").
pub fn limit_of(fs: &str) -> Option<(u64, &'static str)> {
    match fs.to_ascii_uppercase().as_str() {
        "FAT32" => Some((u32::MAX as u64, "FAT32")),
        "FAT" | "FAT12" | "FAT16" => Some(((1u64 << 31) - 1, "FAT")),
        _ => None,
    }
}

#[cfg(windows)]
fn file_system(dir: &Path) -> Option<String> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{GetVolumeInformationW, GetVolumePathNameW};
    let wide: Vec<u16> = dir.as_os_str().encode_wide().chain(Some(0)).collect();
    let mut root = [0u16; 1024];
    let mut name = [0u16; 64];
    // SAFETY: NUL-terminated input, fixed buffers with their real lengths; unused outputs are null.
    unsafe {
        if GetVolumePathNameW(wide.as_ptr(), root.as_mut_ptr(), root.len() as u32) == 0 {
            return None;
        }
        let n = std::ptr::null_mut();
        if GetVolumeInformationW(root.as_ptr(), std::ptr::null_mut(), 0, n, n, n, name.as_mut_ptr(), name.len() as u32) == 0 {
            return None;
        }
    }
    let end = name.iter().position(|&c| c == 0).unwrap_or(name.len());
    Some(String::from_utf16_lossy(&name[..end]))
}

#[cfg(target_os = "linux")]
fn file_system(dir: &Path) -> Option<String> {
    use std::os::unix::ffi::OsStrExt;
    const MSDOS_SUPER_MAGIC: i64 = 0x4d44;
    let c = std::ffi::CString::new(dir.as_os_str().as_bytes()).ok()?;
    let mut s: libc::statfs = unsafe { std::mem::zeroed() };
    // SAFETY: `c` is a NUL-terminated path and `s` a valid statfs for the call.
    if unsafe { libc::statfs(c.as_ptr(), &mut s) } != 0 {
        return None;
    }
    Some(if s.f_type as i64 == MSDOS_SUPER_MAGIC { "FAT32" } else { "other" }.to_string())
}

#[cfg(not(any(windows, target_os = "linux")))]
fn file_system(_dir: &Path) -> Option<String> {
    None
}

/// The write failed because the file grew past what the drive's file system holds (FAT32 at 4 GB): Linux "file too
/// large" (27), Windows "file too large" (223) and "file system limitation" (665).
pub fn is_too_large(e: &std::io::Error) -> bool {
    matches!(e.kind(), std::io::ErrorKind::FileTooLarge)
        || if cfg!(windows) { matches!(e.raw_os_error(), Some(223) | Some(665)) } else { e.raw_os_error() == Some(27) }
}

/// The write failed because the drive (or the user's share of it) is full: Windows' "disk full" (112, 39), Linux'
/// "no space left" (28) and "quota exceeded" (122).
pub fn is_full(e: &std::io::Error) -> bool {
    use std::io::ErrorKind::{QuotaExceeded, StorageFull};
    matches!(e.kind(), StorageFull | QuotaExceeded)
        || if cfg!(windows) { matches!(e.raw_os_error(), Some(112) | Some(39)) } else { matches!(e.raw_os_error(), Some(28) | Some(122)) }
}

#[cfg(test)]
mod tests {
    #[test]
    fn t16c_free_space_is_known_for_the_temp_folder() {
        let free = super::free_space(&std::env::temp_dir().join("not-made-yet").join("file.bin"));
        assert!(free.is_some_and(|f| f > 0));
    }

    #[test]
    fn t16e_fat_drives_have_a_size_limit_others_none() {
        assert_eq!(super::limit_of("FAT32"), Some((4_294_967_295, "FAT32")));
        assert_eq!(super::limit_of("FAT"), Some((2_147_483_647, "FAT")));
        assert_eq!(super::limit_of("NTFS"), None);
        assert_eq!(super::limit_of("exFAT"), None);
        // The temp folder is on the system drive (NTFS / ext4): no limit, and it can be read.
        assert!(super::file_system(&std::env::temp_dir()).is_some());
        assert_eq!(super::max_file_size(&std::env::temp_dir()), None);
        let too_large = if cfg!(windows) { 665 } else { 27 };
        assert!(super::is_too_large(&std::io::Error::from_raw_os_error(too_large)));
    }

    #[test]
    fn t16c_full_drive_errors_are_recognised() {
        let full = if cfg!(windows) { 112 } else { 28 };
        assert!(super::is_full(&std::io::Error::from_raw_os_error(full)));
        assert!(!super::is_full(&std::io::Error::from_raw_os_error(2)));
        assert!(super::is_full(&std::io::Error::from(std::io::ErrorKind::StorageFull)));
    }
}
