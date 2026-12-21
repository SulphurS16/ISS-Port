//! In test runs: when no frame has been shown for a while, where the game's main thread stands, into the log. For finding out
//! what stops the game for seconds when nothing else in the log does.

use crate::{display, say};
use std::collections::HashMap;
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};

/// How long without a frame is a stop.
const STOP: Duration = Duration::from_millis(700);

pub fn start() {
    let go = || {
        let mut seen = (display::SHOWN.load(Relaxed), Instant::now());
        let mut told = 0;
        loop {
            std::thread::sleep(Duration::from_millis(100));
            let n = display::SHOWN.load(Relaxed);
            if n != seen.0 {
                seen = (n, Instant::now());
                continue;
            }
            // (Only after the first frame, once each stop, and not without end.)
            if n == 0 || seen.1.elapsed() < STOP || told >= 40 {
                continue;
            }
            told += 1;
            tell(seen.1.elapsed());
            // (Until the next frame.)
            while display::SHOWN.load(Relaxed) == n {
                std::thread::sleep(Duration::from_millis(50));
            }
        }
    };
    if let Err(e) = std::thread::Builder::new().name("stalls".into()).spawn(go) {
        say!("stops can't be watched: {e}");
    }
}

/// Half a second of where the main thread and the job workers are, the commonest ways first.
fn tell(since: Duration) {
    let code = (host::base() as u64, host::base() as u64 + 0x900_0000);
    let (looks, found) = sys::sample::run(Duration::from_millis(500), Duration::from_millis(2), &["Main"], code);
    let mut ways: HashMap<(String, bool, String), u32> = HashMap::new();
    for f in found.iter().filter(|f| f.thread == "Main" || f.thread.starts_with("JobWorker") && f.running) {
        let l: Vec<String> = f
            .places
            .iter()
            .take(14)
            .enumerate()
            .map(|(i, &p)| {
                let p = p - (i > 0) as u64;
                if (code.0..code.1).contains(&p) { format!("g:{:x}", p - code.0) } else { sys::sample::called(p).unwrap_or(format!("?{p:x}")) }
            })
            .collect();
        *ways.entry((f.thread.clone(), f.running, l.join(" < "))).or_default() += f.times;
    }
    let mut l: Vec<_> = ways.into_iter().collect();
    l.sort_by_key(|x| std::cmp::Reverse(x.1));
    say!("no frame for {} ms; where the threads were in the next {looks} looks:", since.as_millis());
    for ((thread, running, way), n) in l.into_iter().take(6) {
        say!("  {n:4} {thread} {}: {way}", if running { "runs" } else { "waits" });
    }
}
