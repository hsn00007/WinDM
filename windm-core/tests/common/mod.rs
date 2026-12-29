//! Shared by the test files (also by the unit tests of windm-core and windm, through `#[path]`): a folder of a test's
//! own under the temp folder, removed again when the test ends, also when it fails or panics, so test runs leave
//! nothing behind in `%TEMP%`. It works as a `Path` (`dir.join(..)`, `&dir`).

use std::path::{Path, PathBuf};

pub struct TempDir(PathBuf);

impl TempDir {
    /// `<temp>/<name>-<process id>`, empty. `name` must differ between tests of one binary (they run at once).
    pub fn new(name: &str) -> Self {
        let d = std::env::temp_dir().join(format!("{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        TempDir(d)
    }
}

impl std::ops::Deref for TempDir {
    type Target = Path;
    fn deref(&self) -> &Path {
        &self.0
    }
}

impl AsRef<Path> for TempDir {
    fn as_ref(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
