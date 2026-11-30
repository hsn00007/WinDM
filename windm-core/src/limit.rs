//! A shared token-bucket speed limit. One `RateLimiter` can be handed to
//! many downloads so the limit applies to all of them together.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use tokio::sync::Mutex;

#[derive(Debug)]
pub struct RateLimiter {
    bytes_per_sec: AtomicU64,
    bucket: Mutex<(Instant, f64)>,
}

impl RateLimiter {
    /// `0` means unlimited.
    pub fn new(bytes_per_sec: u64) -> Self {
        Self { bytes_per_sec: AtomicU64::new(bytes_per_sec), bucket: Mutex::new((Instant::now(), 0.0)) }
    }

    pub fn set(&self, bytes_per_sec: u64) {
        self.bytes_per_sec.store(bytes_per_sec, Ordering::Relaxed);
    }

    pub fn get(&self) -> u64 {
        self.bytes_per_sec.load(Ordering::Relaxed)
    }

    /// Waits until `n` bytes may be consumed under the current limit.
    pub async fn take(&self, n: usize) {
        let rate = self.get();
        if rate == 0 {
            return;
        }
        let wait = {
            let mut b = self.bucket.lock().await;
            let now = Instant::now();
            let rate = rate as f64;
            // Refill, capped at a quarter second's worth so idle time can't build a burst.
            b.1 = (b.1 + now.duration_since(b.0).as_secs_f64() * rate).min(rate / 4.0);
            b.0 = now;
            b.1 -= n as f64;
            if b.1 < 0.0 { Duration::from_secs_f64(-b.1 / rate) } else { Duration::ZERO }
        };
        if !wait.is_zero() {
            tokio::time::sleep(wait).await;
        }
    }
}

/// How many bytes to release at a time under the given limits: about a
/// twentieth of a second's worth (at least 512 bytes), or the whole chunk
/// when nothing limits it.
pub fn slice_size(limiters: &[Option<&RateLimiter>], chunk: usize) -> usize {
    let rate = limiters.iter().flatten().map(|l| l.get()).filter(|&r| r > 0).min();
    match rate {
        None => chunk.max(1),
        Some(r) => ((r / 20) as usize).clamp(512, 64 * 1024),
    }
}
