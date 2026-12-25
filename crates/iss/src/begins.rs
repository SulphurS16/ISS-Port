//! When each of the game's frames begins (the end of `display::shown` for the one before). The game reads the controls near a frame's beginning, so the later that
//! is, the sooner a movement is seen:
//!
//! - with V-Sync, once no more pictures stand in line for the display than have to (`screen::begin`),
//! - and where the graphics card is what holds the game up, so much later that its work comes to the card just in time (`latency`).
//!
//! Both only wait where the frame would have waited later on. (The setting: `display.low_latency`; how long it takes stands in the log's lines about frames.)
//! (From the owner's First Light port, `crates/ifl/src/begins.rs`.)

use crate::graphics::{between, core, screen};
use crate::settings;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::*};
use std::time::{Duration, Instant};

pub static ON: AtomicBool = AtomicBool::new(false);

struct State {
    learned: latency::Begins,
    /// When the last frames began, by number.
    begun: [(u64, Option<Instant>); 64],
    /// From there until they were on the screen, with V-Sync: how many, milliseconds, the longest.
    screen: (u32, f64, f64),
    /// The card's time and the system's ticks at the same moment, and when that was asked.
    clocks: Option<(u64, u64, u64)>,
}
static STATE: Mutex<Option<State>> = Mutex::new(None);
/// Microseconds the frames waited to begin.
static WAITED: AtomicU64 = AtomicU64::new(0);

/// A time of the card's on the system's steady clock, where the driver relates the two (asked again each second).
fn ticks_of(card: u64, clocks: &mut Option<(u64, u64, u64)>) -> Option<u64> {
    let (now, second) = (sys::time::ticks(), sys::time::per_second());
    if clocks.is_none_or(|c| now.saturating_sub(c.2) > second) {
        let clock = match sys::time::clock() {
            sys::time::Clock::PerformanceCounter => gnm::gpu::HostClock::PerformanceCounter,
            sys::time::Clock::MonotonicRaw => gnm::gpu::HostClock::MonotonicRaw,
        };
        let (g, h) = core().g.calibrated(clock)?;
        *clocks = Some((g, h, now));
    }
    let c = (*clocks)?;
    let ns = (card as i128 - c.0 as i128) as f64 * core().g.caps.timestamps_ns;
    Some((c.1 as f64 + ns * second as f64 / 1e9) as u64)
}
/// The card is done with a frame that was handed to it then: when it began and ended it, by its own time.
pub fn passed(frame: u64, submitted: u64, [begun, ended]: [u64; 2]) {
    let mut s = STATE.lock().unwrap();
    let Some(s) = s.as_mut() else { return };
    {
        // (By the card's own clock: how long it had nothing of the game's between two frames.)
        let mut r = RESTED.lock().unwrap();
        let ms = begun.saturating_sub(r.2) as f64 * core().g.caps.timestamps_ns / 1e6;
        if r.2 != 0 && ms < 100.0 {
            (r.0, r.1) = (r.0 + 1, r.1 + ms);
        }
        r.2 = r.2.max(ended);
    }
    if let (Some(begun), Some(ended)) = (ticks_of(begun, &mut s.clocks), ticks_of(ended, &mut s.clocks)) {
        s.learned.passed(latency::Passed { frame, between: false, submitted, begun, ended });
    }
}
/// Frames, the card's rest in front of them (milliseconds), when the last ended.
static RESTED: Mutex<(u32, f64, u64)> = Mutex::new((0, 0.0, 0));
/// How long the card had nothing to do between two frames since this was last asked, on average (where frames are timed).
pub fn rested() -> Option<f64> {
    let mut r = RESTED.lock().unwrap();
    let (n, ms) = (std::mem::take(&mut r.0), std::mem::take(&mut r.1));
    (n > 0).then(|| ms / n as f64)
}
/// The game is about to begin a frame, any limit's wait behind it.
pub fn begin(frame: u64) {
    let mut s = STATE.lock().unwrap();
    let s = s.get_or_insert_with(|| State { learned: latency::Begins::new(sys::time::per_second()), begun: [(u64::MAX, None); 64], screen: (0, 0.0, 0.0), clocks: None });
    for (n, at) in screen::came() {
        if let (f, Some(from)) = s.begun[n as usize % 64]
            && f == n
        {
            let ms = at.saturating_duration_since(from).as_secs_f64() * 1e3;
            s.screen = (s.screen.0 + 1, s.screen.1 + ms, s.screen.2.max(ms));
        }
    }
    let mut later = 0.0;
    // (While a place is loaded nobody plays, and nothing waits.)
    if ON.load(Relaxed) && !crate::packages::hurries() {
        let from = Instant::now();
        let rate = settings::screen_rate();
        if rate > 0 {
            screen::begin(frame, between::pictures(), rate as f64 / 1e3);
        }
        // (Pictures between two frames need the next frame's camera early: it can't begin later.)
        later = if between::on() { 0.0 } else { s.learned.later() };
        if later > 0.0 {
            sys::time::sleep_until(Instant::now() + Duration::from_secs_f64(later / 1e3));
        }
        WAITED.fetch_add(from.elapsed().as_micros() as u64, Relaxed);
    }
    s.begun[frame as usize % 64] = (frame, Some(Instant::now()));
    s.learned.begins(frame, sys::time::ticks(), later);
}

/// For the log: how long frames take since this was last asked.
pub fn told() -> String {
    let mut s = STATE.lock().unwrap();
    let Some(s) = s.as_mut() else { return String::new() };
    let c = s.learned.counted();
    let n = c.frames.max(1) as f64;
    let (shown, all, longest) = std::mem::take(&mut s.screen);
    let waited = WAITED.swap(0, Relaxed) as f64 / 1e3;
    if c.frames == 0 && shown == 0 {
        return String::new();
    }
    let screen = if shown > 0 { format!(", {:.1} to the screen (at most {longest:.0})", all / shown as f64) } else { String::new() };
    format!(
        "; from its beginning {:.1} ms to the card's end (at most {:.0}){screen}: {:.2} waited to begin ({:.2} for the card), {:.2} in line, {} too late",
        c.through / n,
        c.longest,
        waited / n.max(shown as f64),
        c.later / n,
        c.in_line / n,
        c.missed
    )
}
