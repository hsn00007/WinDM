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
    let name = path.file_name().map(|n| n.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    [".zip", ".7z", ".rar", ".tar", ".tar.gz", ".tgz", ".tar.xz", ".tar.bz2"].iter().any(|e| name.ends_with(e))
}

/// Extract an archive into a folder named after it, next to it. Windows 11's
/// built-in tar.exe (libarchive) reads zip, 7z, rar and tar archives.
pub async fn extract(path: &Path) -> String {
    let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let stem = [".tar.gz", ".tar.xz", ".tar.bz2", ".tgz", ".zip", ".7z", ".rar", ".tar"]
        .iter()
        .find_map(|e| name.to_ascii_lowercase().ends_with(e).then(|| name[..name.len() - e.len()].to_string()))
        .unwrap_or(name.clone());
    let dest = path.with_file_name(&stem);
    let made = !dest.exists();
    if std::fs::create_dir_all(&dest).is_err() {
        return "Couldn't extract".into();
    }
    let mut cmd = crate::tools::command(Path::new(if cfg!(windows) { "tar.exe" } else { "tar" }));
    cmd.arg("-xf").arg(path).arg("-C").arg(&dest);
    match cmd.output().await {
        Ok(out) if out.status.success() => format!("Extracted to {stem}"),
        _ => {
            // A broken archive left the new folder empty: take it away again (owner, 2026-11-29). A folder that was
            // there before, or one with something extracted in it, stays (remove_dir only removes an empty folder).
            if made {
                let _ = std::fs::remove_dir(&dest);
            }
            "Couldn't extract this archive".into()
        }
    }
}
