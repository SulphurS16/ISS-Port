//! In test runs: when no frame has been shown for a while, where the game's main thread stands, into the log. For finding out
//! what stops the game for seconds when nothing else in the log does. And after ten seconds, where every thread does: then it hangs.

use crate::{display, say};
use std::collections::HashMap;
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};

/// How long without a frame is a stop.
const STOP: Duration = Duration::from_millis(700);
const HANGS: Duration = Duration::from_secs(10);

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
            tell(seen.1.elapsed(), false);
            // (Until the next frame.)
            let mut all = false;
            while display::SHOWN.load(Relaxed) == n {
                std::thread::sleep(Duration::from_millis(50));
                if !all && seen.1.elapsed() > HANGS {
                    all = true;
                    tell(seen.1.elapsed(), true);
                    say!("  {}", crate::graphics::core().g.queues());
                    loading();
                }
            }
        }
    };
    if let Err(e) = std::thread::Builder::new().name("stalls".into()).spawn(go) {
        say!("stops can't be watched: {e}");
    }
}

/// What the engine's loading waits for: its requests, and the pieces of clothing that come or go.
fn loading() {
    /// The engine's object of loading, its object of clothes.
    const LOADING: u32 = 0x1d2cfd0;
    const CLOTHES: u32 = 0x7d3b730;
    // (Nothing there: 0.)
    let long = |at: usize| {
        let mut b = [0; 8];
        sys::memory::peek(at, &mut b);
        usize::from_le_bytes(b)
    };
    let word = |at: usize| long(at) as u32 as i32;
    let request = |r: usize| format!("{r:x} (stopped {}, came to {}, its package {:x} in state {})", word(r + 0x6c), word(r + 0x74), long(r + 0x38), word(long(r + 0x38) + 0x88));
    let mut r = long(host::at(LOADING) + 0x48);
    for _ in 0..12 {
        if r == 0 {
            break;
        }
        say!("  asked for: {}", request(r));
        r = long(r + 0x28);
    }
    let o = host::at(CLOTHES);
    for i in (0..word(o + 0xa8).clamp(0, 6) as usize).map(|k| long(o + 0x78 + 8 * k)) {
        let (package, r) = (long(i + 0x10), long(i + 0x18));
        let r = if r == 0 { "none".into() } else { request(r) };
        say!("  clothing {i:x}: state {}, for {:x}, from frame {} on; places {:x} {:x}; its package {package:x} in state {}; its request {r}", word(i), long(i + 8), word(i + 0x28), long(i + 0x30), long(i + 0x40), word(package + 0x88));
    }
}

/// Half a second of where the main thread and the job workers are (or all threads, waiting ones as well), the commonest ways first.
fn tell(since: Duration, all: bool) {
    let code = (host::base() as u64, host::base() as u64 + 0x900_0000);
    let (looks, found) = sys::sample::run(Duration::from_millis(500), Duration::from_millis(if all { 25 } else { 2 }), if all { &["*"] } else { &["Main"] }, code);
    let mut ways: HashMap<(String, bool, String), u32> = HashMap::new();
    for f in found.iter().filter(|f| all || f.thread == "Main" || f.thread.starts_with("JobWorker") && f.running) {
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
    // (Many threads wait at one place: one line for all of them.)
    if all {
        let mut ways: HashMap<(bool, String), Vec<(String, u32)>> = HashMap::new();
        l.into_iter().for_each(|((thread, running, way), n)| ways.entry((running, way)).or_default().push((thread, n)));
        let mut l: Vec<_> = ways.into_iter().collect();
        l.sort_by_key(|x| (!x.0.0, std::cmp::Reverse(x.1.iter().map(|t| t.1).sum::<u32>())));
        for ((running, way), who) in l.into_iter().take(70) {
            let names: Vec<_> = who.iter().take(4).map(|t| t.0.as_str()).collect();
            say!("  {:4} {}{} {}: {way}", who.iter().map(|t| t.1).sum::<u32>(), names.join(", "), if who.len() > 4 { format!(" and {} more", who.len() - 4) } else { String::new() }, if running { "runs" } else { "waits" });
        }
        return;
    }
    for ((thread, running, way), n) in l.into_iter().take(6) {
        say!("  {n:4} {thread} {}: {way}", if running { "runs" } else { "waits" });
    }
}
