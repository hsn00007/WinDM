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

    #[error("segment {0} exceeded its retry budget")]
    SegmentFailed(usize),
}

pub type Result<T> = std::result::Result<T, WindmError>;
