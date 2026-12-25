//! For test runs: who throws the game's dice (0x612110), and how often. What is left to chance once a frame happens more often the more frames there are. `dice on` in a list of steps
//! begins to count, `dice <name>` writes what came together since into `<name>.txt`, `dice off` ends it: how often, by whom (the game's offsets, the innermost first). Two such files, from
//! two pretended rates, side by side: `tools/chance.py`. (From the owner's First Light port, `crates/ifl/src/dice.rs`, c48a7e5.)

use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};

static ON: AtomicBool = AtomicBool::new(false);
static FRAMES: AtomicU64 = AtomicU64::new(0);
#[derive(Default)]
struct Seen {
    by: HashMap<[u32; 3], u64>,
    /// The game's clock and the frame when it began.
    since: (i32, u64),
}
static SEEN: Mutex<Option<Seen>> = Mutex::new(None);

host::ours! {
    throw(also): 0x612110, fn(usize) -> u32, throw;
}
host::for_game! {
    fn throw(o: usize) -> u32 {
        if ON.load(Relaxed) {
            note();
        }
        own::throw()(o)
    }
}
#[inline(never)]
fn note() {
    let here = 0u64;
    let mut by = [0; 3];
    by.iter_mut().zip(crate::report::callers(&raw const here as u64, 3)).for_each(|(b, a)| *b = a as u32);
    if let Some(s) = SEEN.lock().unwrap().as_mut() {
        *s.by.entry(by).or_default() += 1;
    }
}
/// A frame has begun.
pub fn frame() {
    FRAMES.fetch_add(1, Relaxed);
}
fn now() -> (i32, u64) {
    // SAFETY: the game's clock.
    (unsafe { *(host::at(0xe16294) as *const i32) }, FRAMES.load(Relaxed))
}
/// `dice on|off|<name>`.
pub fn step(word: &str) -> Result<(), String> {
    match word {
        "on" => {
            *SEEN.lock().unwrap() = Some(Seen { since: now(), ..Default::default() });
            ON.store(true, Relaxed);
        }
        "off" => ON.store(false, Relaxed),
        name => {
            let now = now();
            let s = SEEN.lock().unwrap().replace(Seen { since: now, ..Default::default() }).ok_or("dice on first")?;
            let mut l: Vec<_> = s.by.into_iter().collect();
            l.sort_by_key(|x| std::cmp::Reverse(x.1));
            let mut out = format!("{:.3} s, {} frames\n", now.0.wrapping_sub(s.since.0) as f32 / 1440.0, now.1 - s.since.1);
            for (by, n) in l {
                out += &format!("{n} {:x} {:x} {:x}\n", by[0], by[1], by[2]);
            }
            std::fs::write(crate::places::get().own.join(format!("{name}.txt")), out).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}
