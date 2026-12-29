use thiserror::Error;

#[derive(Debug, Error)]
pub enum WindmError {
    #[error("http request failed: {0}")]
    Http(#[from] reqwest::Error),

    #[error("io error: {0}")]
    Io(#[from] std::io::Error),

    #[error("state file corrupt or unreadable: {0}")]
    State(#[from] serde_json::Error),

    #[error("server returned {0} for {1}")]
    BadStatus(reqwest::StatusCode, String),

    #[error("saved state does not match this URL/output pair; refusing to resume blindly")]
    StateMismatch,

    #[error("server content changed since the partial download started (etag/last-modified differs); restart required")]
    ContentChanged,

    #[error("the connection stayed down; paused")]
    ConnectionLost,

    /// The server answered with a web page (a sign-in, warning or "download limit" page) where the file's bytes
    /// should be. Nothing of it is written; the bytes downloaded so far are kept.
    #[error("the server sent a web page instead of the file")]
    WebPage,

    /// The site answered "429 Too Many Requests" (it limits how many connections one PC may open), and kept answering
    /// it while WinDM was down to one connection. The bytes downloaded so far are kept. Inside the engine the value
    /// is the site's Retry-After wait, if it sent one.
    #[error("the server kept answering 429 Too Many Requests")]
    TooManyRequests(Option<std::time::Duration>),

    /// A video stream WinDM's own engine doesn't download (live, DRM, not a playlist); yt-dlp may still (Round M1).
    #[error("this stream can't be downloaded by WinDM's engine: {0}")]
    Unsupported(String),

    /// The half file was gone when the download finished (its folder was deleted while it downloaded; full test N-8).
    /// Its resume state is cleared, so Retry downloads the file again.
    #[error("the file was deleted while it downloaded")]
    FileRemoved,

    /// A stream's piece links ran out during the download (the site's token is only good for a while) and no fresh
    /// piece list from the stream's own list worked (T-16 a). The pieces downloaded so far are kept.
    #[error("The video's link has run out. Play the video again in your browser and use Download video.")]
    LinkExpired,

    #[error("segment {0} exceeded its retry budget")]
    SegmentFailed(usize),

    /// Another program (a virus scanner, a backup or sync tool) kept the finished file locked while WinDM gave it its
    /// name, for longer than WinDM waits (T-16 d). The file and its resume state stay: Retry only has to finish it.
    #[error("the finished file was locked by another program")]
    FileLocked,

    /// T-16 (e): a file of `size` bytes for a drive whose file system (`fs`, "FAT32") holds at most `max` per file (USB
    /// sticks: 4 GB). Said before the download starts (nothing is made), or when a write hits that limit.
    #[error("the file is too big for this drive's file system ({fs})")]
    TooBigForDrive { size: Option<u64>, max: u64, fs: &'static str },

    /// A write failed because the drive is full (T-16 c). What was written before stays and counts; Retry continues.
    #[error("the disk is full")]
    DiskFull,

    /// Before a new download starts: its size is known and the drive has less free space (T-16 c). Nothing is made.
    #[error("not enough space: {needed} bytes needed, {free} free")]
    NoSpace { needed: u64, free: u64 },
}

impl WindmError {
    /// A write that failed on a full drive as [`WindmError::DiskFull`]; every other error as it is.
    pub fn full_or_self(self) -> Self {
        match self {
            WindmError::Io(e) if crate::disk::is_full(&e) => WindmError::DiskFull,
            e => e,
        }
    }
}

pub type Result<T> = std::result::Result<T, WindmError>;
