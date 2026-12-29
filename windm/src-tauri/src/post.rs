//! After a download finishes (PRD 6.8): checksum check and extracting archives.

use std::io::Read;
use std::path::Path;

/// Check a file against "sha256:…", "sha1:…", "md5:…" or a bare hex digest
/// (the algorithm is picked from its length). Returns the algorithm name.
pub fn verify_checksum(path: &Path, expected: &str) -> Result<&'static str, String> {
    use sha2::Digest;
    let (algo, hex) = match expected.split_once(':') {
        Some((a, h)) => (a.trim().to_ascii_lowercase(), h.trim().to_ascii_lowercase()),
        None => {
            let h = expected.trim().to_ascii_lowercase();
            let a = match h.len() {
                32 => "md5",
                40 => "sha1",
                _ => "sha256",
            };
            (a.to_string(), h)
        }
    };
    let mut file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut buf = vec![0u8; 1 << 20];
    let mut feed = |f: &mut dyn FnMut(&[u8])| -> Result<(), String> {
        loop {
            let n = file.read(&mut buf).map_err(|e| e.to_string())?;
            if n == 0 {
                return Ok(());
            }
            f(&buf[..n]);
        }
    };
    let (name, got) = match algo.as_str() {
        "md5" => {
            let mut h = md5::Md5::new();
            feed(&mut |b| h.update(b))?;
            ("MD5", hex_of(&h.finalize()))
        }
        "sha1" => {
            let mut h = sha1::Sha1::new();
            feed(&mut |b| h.update(b))?;
            ("SHA-1", hex_of(&h.finalize()))
        }
        "sha256" => {
            let mut h = sha2::Sha256::new();
            feed(&mut |b| h.update(b))?;
            ("SHA-256", hex_of(&h.finalize()))
        }
        other => return Err(format!("Unknown checksum type: {other}")),
    };
    if got == hex {
        Ok(name)
    } else {
        Err(format!("{name} checksum doesn't match (the file may be damaged or different)"))
    }
}

fn hex_of(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn is_archive(path: &Path) -> bool {
    archive_on(path, cfg!(target_os = "linux"))
}

/// Linux extras (owner, 2026-12-27): on Linux, what needs an extra install is left out: 7z and rar (bsdtar) aren't
/// unpacked there, they download as plain files; zip and tar unpack without anything extra. Windows unchanged.
fn archive_on(path: &Path, linux: bool) -> bool {
    let name = path.file_name().map(|n| n.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    let needs_install = name.ends_with(".7z") || name.ends_with(".rar");
    [".zip", ".7z", ".rar", ".tar", ".tar.gz", ".tgz", ".tar.xz", ".tar.bz2"].iter().any(|e| name.ends_with(e)) && !(linux && needs_install)
}

/// Extract an archive into a folder named after it, next to it. Windows 11's
/// built-in tar.exe (libarchive) reads zip, 7z, rar and tar archives.
pub async fn extract(path: &Path) -> Result<String, String> {
    #[cfg(target_os = "linux")]
    if let Some(why) = crate::sys::linux::extract_missing(path) {
        return Err(why);
    }
    let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let stem = [".tar.gz", ".tar.xz", ".tar.bz2", ".tgz", ".zip", ".7z", ".rar", ".tar"]
        .iter()
        .find_map(|e| name.to_ascii_lowercase().ends_with(e).then(|| name[..name.len() - e.len()].to_string()))
        .unwrap_or(name.clone());
    // Fix I-7: never into a folder (or file) that is already there: "name (1)", "name (2)"… (owner's decision). Made
    // here, so two archives with one name that finish at once never share a folder.
    let mut dest = path.with_file_name(&stem);
    let mut n = 1;
    loop {
        match std::fs::create_dir(&dest) {
            Ok(()) => break,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                dest = path.with_file_name(format!("{stem} ({n})"));
                n += 1;
            }
            Err(_) => return Err("Couldn't extract".into()),
        }
    }
    let stem = dest.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or(stem);
    #[cfg(target_os = "linux")]
    let ok = crate::sys::linux::extract(path, &dest).await;
    #[cfg(not(target_os = "linux"))]
    let ok = {
        let mut cmd = crate::tools::command(Path::new(if cfg!(windows) { "tar.exe" } else { "tar" }));
        cmd.arg("-xf").arg(path).arg("-C").arg(&dest);
        matches!(cmd.output().await, Ok(out) if out.status.success())
    };
    match ok {
        true => Ok(format!("Extracted to {stem}")),
        _ => {
            // A broken archive left the new folder empty: take it away again (owner, 2026-11-29). One with something
            // extracted in it stays (remove_dir only removes an empty folder).
            let _ = std::fs::remove_dir(&dest);
            Err("Couldn't extract this archive".into())
        }
    }
}

#[cfg(test)]
mod extract_tests {
    use std::io::Write;

    fn zip_with(path: &std::path::Path, name: &str, data: &str) {
        let mut z = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
        z.start_file(name, zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored)).unwrap();
        z.write_all(data.as_bytes()).unwrap();
        z.finish().unwrap();
    }

    /// Fix I-7: unzipping next to a folder of the same name makes "name (1)" and leaves the old folder as it was.
    #[tokio::test]
    async fn fix_i7_unzip_never_writes_into_an_existing_folder() {
        let d = crate::test_dir::TempDir::new("WinDM-unzip-test");
        std::fs::create_dir_all(d.join("pack")).unwrap();
        std::fs::write(d.join("pack").join("a.txt"), "old").unwrap();
        zip_with(&d.join("pack.zip"), "a.txt", "new");
        let said = super::extract(&d.join("pack.zip")).await.unwrap();
        assert_eq!(std::fs::read_to_string(d.join("pack").join("a.txt")).unwrap(), "old", "the old folder's file was overwritten");
        assert_eq!(std::fs::read_to_string(d.join("pack (1)").join("a.txt")).ok().as_deref(), Some("new"));
        assert_eq!(said, "Extracted to pack (1)");
    }

    /// S-15: a broken archive is a failure the engine can tell from a good one (it goes to the Error log), and leaves
    /// no empty folder.
    #[tokio::test]
    async fn s15_a_broken_archive_says_it_failed() {
        let d = crate::test_dir::TempDir::new("WinDM-broken-zip-test");
        std::fs::write(d.join("broken.zip"), b"PK\x03\x04 this is not a whole zip file").unwrap();
        assert_eq!(super::extract(&d.join("broken.zip")).await, Err("Couldn't extract this archive".to_string()));
        assert!(!d.join("broken").exists(), "an empty folder was left");
        zip_with(&d.join("good.zip"), "a.txt", "fine");
        assert_eq!(super::extract(&d.join("good.zip")).await, Ok("Extracted to good".to_string()));
    }

    /// Linux extras: 7z and rar are unpacked on Windows only; zip (and tar) on both.
    #[test]
    fn linux_leaves_7z_and_rar_packed() {
        use std::path::Path;
        for name in ["a.zip", "B.ZIP", "c.tar.gz", "d.tar"] {
            assert!(super::archive_on(Path::new(name), true) && super::archive_on(Path::new(name), false), "{name}");
        }
        for name in ["a.7z", "B.RAR"] {
            assert!(super::archive_on(Path::new(name), false), "{name} on Windows");
            assert!(!super::archive_on(Path::new(name), true), "{name} on Linux");
        }
        assert!(!super::archive_on(Path::new("film.mkv"), false));
    }

    /// CRC-32 (the zip / rar one), for the small rar archive below.
    #[cfg(target_os = "linux")]
    fn crc32(bytes: &[u8]) -> u32 {
        let mut c = !0u32;
        for b in bytes {
            c ^= *b as u32;
            for _ in 0..8 {
                c = if c & 1 == 1 { (c >> 1) ^ 0xEDB8_8320 } else { c >> 1 };
            }
        }
        !c
    }

    /// A real RAR (version 4) archive holding one stored file: no rar program is needed to make it.
    #[cfg(target_os = "linux")]
    fn rar_with(path: &std::path::Path, name: &str, data: &str) {
        let block = |body: Vec<u8>| -> Vec<u8> {
            let mut out = ((crc32(&body) & 0xFFFF) as u16).to_le_bytes().to_vec();
            out.extend(body);
            out
        };
        let mut out = b"Rar!\x1a\x07\x00".to_vec();
        out.extend(block([&[0x73u8, 0, 0][..], &13u16.to_le_bytes(), &[0; 6]].concat()));
        let size = (data.len() as u32).to_le_bytes();
        let mut file = vec![0x74u8];
        file.extend(0x8000u16.to_le_bytes());
        file.extend((32 + name.len() as u16).to_le_bytes());
        file.extend(size);
        file.extend(size);
        file.push(3); // made on Unix
        file.extend(crc32(data.as_bytes()).to_le_bytes());
        file.extend(0x5A21_0000u32.to_le_bytes()); // a DOS date (2025-01-01)
        file.extend([20, 0x30]); // version 2.0, stored
        file.extend((name.len() as u16).to_le_bytes());
        file.extend(0o100644u32.to_le_bytes());
        file.extend(name.as_bytes());
        out.extend(block(file));
        out.extend(data.as_bytes());
        out.extend(block(vec![0x7B, 0, 0x40, 7, 0]));
        std::fs::write(path, out).unwrap();
    }

    /// Fix 30 (Linux): Unzip archives on a 7z and a rar. With `bsdtar` (libarchive) they unpack; without it (Ubuntu
    /// doesn't install it) the note says what is missing instead of "Couldn't extract this archive", and no empty
    /// folder is left. Real archives, made in a temp folder.
    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn fix_30_7z_and_rar_unpack_or_say_what_is_missing() {
        let d = crate::test_dir::TempDir::new("WinDM-7z-test");
        std::fs::create_dir_all(d.join("src")).unwrap();
        std::fs::write(d.join("src").join("a.txt"), "seven").unwrap();
        let bsdtar = std::process::Command::new("bsdtar").arg("--version").output().is_ok();
        if bsdtar {
            let made = std::process::Command::new("bsdtar").arg("--format").arg("7zip").arg("-cf").arg(d.join("pack.7z")).arg("-C").arg(d.join("src")).arg("a.txt").status().unwrap();
            assert!(made.success());
        } else {
            std::fs::write(d.join("pack.7z"), b"7z\xbc\xaf\x27\x1c\x00\x04").unwrap(); // a 7z's first bytes
        }
        rar_with(&d.join("box.rar"), "b.txt", "rar inside");
        let (seven, rar) = (super::extract(&d.join("pack.7z")).await, super::extract(&d.join("box.rar")).await);
        assert_eq!(seven.is_ok(), bsdtar, "{seven:?}");
        assert_eq!(rar.is_ok(), bsdtar, "{rar:?}");
        let (seven, rar) = (seven.unwrap_or_else(|e| e), rar.unwrap_or_else(|e| e));
        if bsdtar {
            assert_eq!(seven, "Extracted to pack");
            assert_eq!(std::fs::read_to_string(d.join("pack").join("a.txt")).ok().as_deref(), Some("seven"));
            assert_eq!(rar, "Extracted to box");
            assert_eq!(std::fs::read_to_string(d.join("box").join("b.txt")).ok().as_deref(), Some("rar inside"));
        } else {
            for said in [&seven, &rar] {
                assert!(said.contains("libarchive-tools"), "the note doesn't say what is missing: {said}");
            }
            assert!(!d.join("pack").exists() && !d.join("box").exists(), "an empty folder was left");
        }
    }
}
