//! Measures how well the shared speed limit holds (owner: "set 50 KB/s, it shows 60–200").
//! Usage: cargo run --release -p windm-core --example measure_limit -- <url> <KB/s> [connections] [seconds]
//! Prints the speed the app would show (bytes over each 500 ms progress tick, like engine.rs).
use std::sync::Arc;
use std::time::{Duration, Instant};

#[tokio::main]
async fn main() {
    let a: Vec<String> = std::env::args().collect();
    let url = a[1].clone();
    let kb: u64 = a[2].parse().unwrap();
    let conns: usize = a.get(3).map(|s| s.parse().unwrap()).unwrap_or(8);
    let secs: u64 = a.get(4).map(|s| s.parse().unwrap()).unwrap_or(20);
    let out = std::env::temp_dir().join("windm-measure.bin");
    let _ = std::fs::remove_file(&out);
    let _ = std::fs::remove_file(out.with_extension("bin.windm.json"));
    let mut opts = windm_core::DownloadOptions::default();
    opts.max_connections = conns;
    opts.rate_limiter = Some(Arc::new(windm_core::RateLimiter::new(kb * 1024)));
    let cancel = tokio_util::sync::CancellationToken::new();
    let (tx, mut rx) = tokio::sync::watch::channel((0u64, None::<u64>));
    let c2 = cancel.clone();
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let dl = tokio::spawn(async move { windm_core::download(&client, &url, &out, &opts, c2, Some(tx)).await });
    let start = Instant::now();
    let mut last: Option<(Instant, u64)> = None;
    let mut shown = vec![];
    let mut first: Option<f64> = None;
    while start.elapsed() < Duration::from_secs(secs) {
        if tokio::time::timeout(Duration::from_secs(2), rx.changed()).await.is_err() { continue; }
        let (done, _) = *rx.borrow();
        if done > 0 && first.is_none() { first = Some(start.elapsed().as_secs_f64()); }
        let now = Instant::now();
        match last {
            Some((t0, d0)) if now.duration_since(t0) >= Duration::from_millis(500) => {
                let s = done.saturating_sub(d0) as f64 / now.duration_since(t0).as_secs_f64() / 1024.0;
                shown.push(s);
                last = Some((now, done));
            }
            None => last = Some((now, done)),
            _ => {}
        }
    }
    let (done_at_stop, _) = *rx.borrow();
    let active = start.elapsed().as_secs_f64();
    cancel.cancel();
    let t = Instant::now();
    let _ = dl.await;
    println!("stop took {:.2} s; average while running {:.1} KB/s", t.elapsed().as_secs_f64(), done_at_stop as f64 / 1024.0 / active);
    let (done, _) = *rx.borrow();
    let max = shown.iter().cloned().fold(0.0, f64::max);
    let min = shown.iter().cloned().fold(f64::MAX, f64::min);
    println!("limit {kb} KB/s, {conns} conns: average {:.1} KB/s, shown min {:.1} max {:.1}", done as f64 / 1024.0 / start.elapsed().as_secs_f64(), min, max);
    println!("first bytes after {:.1} s", first.unwrap_or(-1.0));
    println!("shown: {}", shown.iter().map(|s| format!("{s:.0}")).collect::<Vec<_>>().join(" "));
}
