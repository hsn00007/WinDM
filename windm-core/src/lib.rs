pub mod cover;
pub mod dash;
pub mod disk;
pub mod download;
pub mod error;
pub mod hls;
pub mod ipc;
pub mod limit;
pub mod probe;
pub mod servers;
pub mod sparse;
pub mod state;

/// A test's own folder under the temp folder, removed when the test ends (shared with the tests in `tests/`).
#[cfg(test)]
#[path = "../tests/common/mod.rs"]
mod test_dir;

pub use download::{download, DownloadOptions, DownloadOutcome, OnBusy, OnWait, ProgressTx};
pub use servers::ServerLimits;
pub use limit::RateLimiter;
pub use error::{WindmError, Result};
pub use probe::{probe, probe_for, TargetInfo};
pub use state::{DownloadState, Segment};

/// A best-effort filename guessed from a URL's last path segment, for callers
/// (CLI, native messaging host) that weren't given one explicitly.
pub fn guess_filename(url: &str) -> String {
    // The query and the fragment can hold a `/` (I-2): cut them off before taking the path's last part.
    let path = url.split(['?', '#']).next().unwrap_or(url);
    let Some(name) = path.rsplit('/').find(|s| !s.is_empty()) else { return "download.bin".to_string() };
    // Names in links are %-encoded (`my%20song.zip`, 12 / I-1); a decoded `/` or `\` stays part of the name, and
    // the name stays one Windows accepts.
    ipc::clean_file_name(&probe::percent_decode(name).replace(['/', '\\'], "_"))
}

#[cfg(test)]
mod lib_tests {
    use super::guess_filename;

    #[test]
    fn guesses_last_path_segment() {
        assert_eq!(guess_filename("https://example.com/a/b/file.iso"), "file.iso");
    }

    #[test]
    fn strips_query_and_fragment() {
        assert_eq!(guess_filename("https://example.com/file.iso?x=1#y"), "file.iso");
    }

    #[test]
    fn falls_back_on_trailing_slash() {
        assert_eq!(guess_filename("https://example.com/dir/"), "dir");
    }

    #[test]
    fn falls_back_to_host_when_path_is_empty() {
        assert_eq!(guess_filename("https://example.com/"), "example.com");
    }

    #[test]
    fn falls_back_to_placeholder_when_nothing_usable() {
        assert_eq!(guess_filename("///"), "download.bin");
    }

    // Fix 12 (Windows: I-1): names in links are %-encoded; the saved name is the real one.
    #[test]
    fn decodes_spaces_and_accents() {
        assert_eq!(guess_filename("https://example.com/files/my%20song%20%C3%A9.zip"), "my song é.zip");
        assert_eq!(guess_filename("https://example.com/Caf%C3%A9%20Men%C3%BC%20(2024).pdf?dl=1"), "Café Menü (2024).pdf");
        // a decoded `/`, `\` or a character Windows refuses stays inside the name
        assert_eq!(guess_filename("https://example.com/a%2Fb%5Cc%3F.txt"), "a_b_c_.txt");
    }

    // Fix I-2: a `/` after the `?` (or the `#`) is not part of the path.
    #[test]
    fn slash_in_query_or_fragment_is_not_the_name() {
        assert_eq!(guess_filename("https://example.com/dl/pack.zip?u=a/html"), "pack.zip");
        assert_eq!(guess_filename("https://example.com/dl/pack.zip?next=/home/&x=1"), "pack.zip");
        assert_eq!(guess_filename("https://example.com/dl/pack.zip#part/2"), "pack.zip");
        assert_eq!(guess_filename("https://example.com/?go=/a/b.zip"), "example.com");
    }
}
