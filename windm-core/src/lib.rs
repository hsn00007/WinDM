pub mod dash;
pub mod download;
pub mod error;
pub mod hls;
pub mod ipc;
pub mod limit;
pub mod probe;
pub mod servers;
pub mod sparse;
pub mod state;

pub use download::{download, ready_to_play, DownloadOptions, DownloadOutcome, OnBusy, OnWait, ProgressTx};
pub use servers::ServerLimits;
pub use limit::RateLimiter;
pub use error::{WindmError, Result};
pub use probe::{probe, TargetInfo};
pub use state::{DownloadState, Segment};

/// A best-effort filename guessed from a URL's last path segment, for callers
/// (CLI, native messaging host) that weren't given one explicitly.
pub fn guess_filename(url: &str) -> String {
    let name = url.rsplit('/').find(|s| !s.is_empty()).unwrap_or("download.bin");
    let name = name.split(['?', '#']).next().unwrap_or(name);
    if name.is_empty() { "download.bin".to_string() } else { name.to_string() }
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
}
