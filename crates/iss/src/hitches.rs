//! Frames of play that took much longer than those around them, each with what was waited for in it: for the log, so that one says what held the picture up, a player's as well as a test's.
//!
//! Not while a load holds the game: nobody sees anything of that.

use crate::graphics::{core, pictures};
use crate::{display, packages, say};
use std::collections::VecDeque;
use std::sync::Mutex;
use std::sync::atomic::Ordering::Relaxed;
use std::time::Duration;

/// Longer than this (milliseconds), and so many times as long as the middle of the last ones.
const LONG: f32 = 18.0;
const TIMES: f32 = 2.2;
/// So many are told one by one.
const MOST: u32 = 200;

/// What was waited for by now, in microseconds since the start: finished programs, how many of these, textures, the display, a limit and the card, loading what is around the player.
type Waited = [u64; 5];
fn waited() -> Waited {
    let p = &core().programs.waited_all;
    [p.1.load(Relaxed), p.0.load(Relaxed) as u64, pictures::UNPACK_WAITED.load(Relaxed), display::held_so_far(), packages::WORKED.load(Relaxed)]
}
struct Seen {
    before: Waited,
    lengths: VecDeque<f32>,
    told: u32,
    /// Since the log's last line: how many, the milliseconds they took more than the others.
    since: (u32, f32),
}
static SEEN: Mutex<Seen> = Mutex::new(Seen { before: [0; 5], lengths: VecDeque::new(), told: 0, since: (0, 0.0) });

/// The middle of the last frames' lengths.
fn middle(l: &VecDeque<f32>) -> f32 {
    let mut l: Vec<f32> = l.iter().copied().collect();
    l.sort_by(f32::total_cmp);
    l.get(l.len() / 2).copied().unwrap_or(0.0)
}
/// A frame of the game's is over, on its main thread.
pub fn frame(length: Duration) {
    let now = waited();
    let mut s = SEEN.lock().unwrap();
    let s = &mut *s;
    let before = std::mem::replace(&mut s.before, now);
    if packages::HOLDS.load(Relaxed) {
        s.lengths.clear();
        return;
    }
    let ms = length.as_secs_f32() * 1e3;
    let usual = middle(&s.lengths);
    let long = s.lengths.len() >= 12 && ms > LONG && ms > TIMES * usual;
    s.lengths.push_back(ms);
    if s.lengths.len() > 24 {
        s.lengths.pop_front();
    }
    if !long {
        return;
    }
    (s.since.0, s.since.1) = (s.since.0 + 1, s.since.1 + ms - usual);
    s.told += 1;
    if s.told <= MOST {
        let [programs, many, textures, held, loads] = std::array::from_fn(|i| now[i].saturating_sub(before[i]));
        let of = |us: u64| us as f64 / 1e3;
        say!("a frame of {ms:.0} ms among frames of {usual:.1}: waited {:.1} ms for {many} finished programs (all threads together), {:.1} for textures, {:.1} for the display, a limit or the card; {:.1} of loading", of(programs), of(textures), of(held), of(loads));
    }
}
/// For the log, since this was last asked.
pub fn told() -> String {
    let (n, ms) = std::mem::take(&mut SEEN.lock().unwrap().since);
    if n == 0 { String::new() } else { format!("; {n} frames much longer than the others, {ms:.0} ms in all") }
}
