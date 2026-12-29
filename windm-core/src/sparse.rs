//! Sparse files (owner, FEEDBACK #14): a download reserves its full size so the connections can write at their own
//! offsets, but on Windows the file is marked sparse first, so only the parts really downloaded use disk space.
//! `free` gives reserved-but-unwritten ranges of an older download back to the disk.
//! https://learn.microsoft.com/windows/win32/fileio/sparse-file-operations

/// Marks `file` sparse and frees each `[start, end)` range. Best effort: a file system without sparse support
/// (FAT32, some network drives) just keeps the old behavior.
#[cfg(windows)]
pub fn make_sparse(file: &std::fs::File, free: &[(u64, u64)]) {
    use std::os::windows::io::AsRawHandle;
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::System::Ioctl::{FILE_ZERO_DATA_INFORMATION, FSCTL_SET_SPARSE, FSCTL_SET_ZERO_DATA};
    use windows_sys::Win32::System::IO::DeviceIoControl;
    let h = file.as_raw_handle();
    let mut n = 0u32;
    // SAFETY: `h` is a valid open file handle for the duration of the calls; buffers match the control codes.
    unsafe {
        if DeviceIoControl(h, FSCTL_SET_SPARSE, null(), 0, null_mut(), 0, &mut n, null_mut()) == 0 {
            return;
        }
        for &(start, end) in free.iter().filter(|(a, b)| b > a) {
            let z = FILE_ZERO_DATA_INFORMATION { FileOffset: start as i64, BeyondFinalZero: end as i64 };
            let size = std::mem::size_of::<FILE_ZERO_DATA_INFORMATION>() as u32;
            DeviceIoControl(h, FSCTL_SET_ZERO_DATA, &z as *const _ as *const _, size, null_mut(), 0, &mut n, null_mut());
        }
    }
}

#[cfg(not(windows))]
pub fn make_sparse(_file: &std::fs::File, _free: &[(u64, u64)]) {}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    /// Bytes the file really takes on disk.
    fn on_disk(path: &std::path::Path) -> u64 {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Storage::FileSystem::GetCompressedFileSizeW;
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
        let mut high = 0u32;
        let low = unsafe { GetCompressedFileSizeW(wide.as_ptr(), &mut high) };
        ((high as u64) << 32) | low as u64
    }

    /// A folder of the test's own (removed when the test ends, also on failure) and the file in it.
    fn temp(name: &str) -> (crate::test_dir::TempDir, std::path::PathBuf) {
        let dir = crate::test_dir::TempDir::new(&format!("windm-sparse-{name}"));
        let p = dir.join("file.bin");
        (dir, p)
    }

    #[test]
    fn reserved_size_uses_no_disk_space() {
        let (_dir, p) = temp("new");
        let f = std::fs::File::create(&p).unwrap();
        make_sparse(&f, &[]);
        f.set_len(256 << 20).unwrap();
        drop(f);
        assert_eq!(std::fs::metadata(&p).unwrap().len(), 256 << 20);
        assert!(on_disk(&p) < 1 << 20, "uses {} bytes", on_disk(&p));
        std::fs::remove_file(&p).unwrap();
    }

    #[test]
    fn old_reserved_ranges_are_given_back() {
        let (_dir, p) = temp("old");
        let f = std::fs::File::create(&p).unwrap();
        f.set_len(64 << 20).unwrap(); // a pre-v1.6.1 download: fully reserved
        std::io::Write::write_all(&mut &f, &[1u8; 4096]).unwrap();
        f.sync_all().unwrap();
        make_sparse(&f, &[(1 << 20, 64 << 20)]);
        drop(f);
        assert!(on_disk(&p) < 2 << 20, "uses {} bytes", on_disk(&p));
        assert_eq!(std::fs::read(&p).unwrap()[..4096], [1u8; 4096], "written data stays");
        std::fs::remove_file(&p).unwrap();
    }
}
