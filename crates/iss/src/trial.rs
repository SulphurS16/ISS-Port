//! Two ways of doing something, by turns from one frame to the next, for tests: `trial <one line of a script> | <another>`, `trial blocks on | blocks off` say, and `trial off` at the end.
//!
//! Beside other programs whole runs differ by a tenth and more, and so do stretches of one run. Neighbouring frames don't. So each goes the other way, and the log tells what both took: the main
//! thread's own time and from one frame to the next, in the middle and on the mean. (Only for what may change from frame to frame.)
use crate::say;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::Instant;

struct Trial {
    ways: [String; 2],
    at: usize,
    last: Option<(f64, Instant)>,
    /// Milliseconds: the main thread's, the frame's.
    took: [Vec<[f32; 2]>; 2],
}
static TRIAL: Mutex<Option<Trial>> = Mutex::new(None);
static ON: AtomicBool = AtomicBool::new(false);

/// `one | another` begins one, anything else ends it: what came out goes to the log.
pub fn set(line: &str) {
    let next = line.split_once('|').map(|(a, b)| Trial { ways: [a, b].map(|w| w.trim().into()), at: 0, last: None, took: Default::default() });
    ON.store(next.is_some(), Relaxed);
    let Some(mut t) = std::mem::replace(&mut *TRIAL.lock().unwrap(), next) else { return };
    let mut said = [[0.0f32; 4]; 2];
    for (said, took) in said.iter_mut().zip(&mut t.took) {
        for k in 0..2 {
            took.sort_by(|a, b| a[k].total_cmp(&b[k]));
            said[2 * k] = took.get(took.len() / 2).map_or(0.0, |x| x[k]);
            said[2 * k + 1] = took.iter().map(|x| x[k]).sum::<f32>() / took.len().max(1) as f32;
        }
    }
    let [a, b] = said;
    let than = |k: usize| if a[k] > 0.0 { (b[k] / a[k] - 1.0) * 100.0 } else { 0.0 };
    say!("trial of {} frames each: {} | {}", t.took[0].len().min(t.took[1].len()), t.ways[0], t.ways[1]);
    for (k, what) in ["the main thread's own, the middle one", "on the mean", "the frame, the middle one", "on the mean"].into_iter().enumerate() {
        say!("  {what}: {:.3} ms | {:.3} ms, {:+.1} %", a[k], b[k], than(k));
    }
}
/// A frame is over (on the main thread).
pub fn frame() {
    if !ON.load(Relaxed) {
        return;
    }
    let way = {
        let mut t = TRIAL.lock().unwrap();
        let Some(t) = t.as_mut() else { return };
        let (own, now) = (sys::time::of_this_thread().unwrap_or(0.0), Instant::now());
        if let Some((o, n)) = t.last.replace((own, now)) {
            let took = [(own - o) as f32 * 1e3, (now - n).as_secs_f32() * 1e3];
            t.took[t.at].push(took);
        }
        t.at ^= 1;
        t.ways[t.at].clone()
    };
    if let Err(e) = crate::drive::once(&way) {
        say!("trial: {way}: {e}");
        ON.store(false, Relaxed);
    }
}
