//! The display as the engine asks for it: opened once, two pictures registered, shown in turn. No window yet: a picture counts as
//! shown when it is handed over, at the pace of a limit.

use crate::graphics::NOTED;
use crate::say;
use host::for_game;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::*};
use std::time::{Duration, Instant};

/// Frames a second at most; 0: no limit.
pub static LIMIT: AtomicU32 = AtomicU32::new(60);
/// Frames shown since the start.
pub static SHOWN: AtomicU64 = AtomicU64::new(0);

struct Pace {
    next: Instant,
    /// For the log: since when, how many, the longest.
    since: Instant,
    frames: u32,
    last: Instant,
    longest: Duration,
}
static PACE: Mutex<Option<Pace>> = Mutex::new(None);

/// A frame is done and handed over.
pub fn shown() {
    SHOWN.fetch_add(1, Relaxed);
    let now = Instant::now();
    let mut p = PACE.lock().unwrap();
    let p = p.get_or_insert(Pace { next: now, since: now, frames: 0, last: now, longest: Duration::ZERO });
    p.frames += 1;
    p.longest = p.longest.max(now - p.last);
    p.last = now;
    if now - p.since >= Duration::from_secs(5) {
        let (d, c, l) = (NOTED.draws.swap(0, Relaxed), NOTED.dispatches.swap(0, Relaxed), NOTED.lists.swap(0, Relaxed));
        let n = p.frames;
        say!(
            "{:.1} frames a second, longest {:.1} ms; a frame: {} draws, {} dispatches, {:.1} lists",
            n as f64 / (now - p.since).as_secs_f64(),
            p.longest.as_secs_f64() * 1e3,
            d / n,
            c / n,
            l as f64 / n as f64
        );
        (p.since, p.frames, p.longest) = (now, 0, Duration::ZERO);
    }
    let limit = LIMIT.load(Relaxed);
    if limit == 0 {
        return;
    }
    // (Behind by more than a frame: from here on again, no catching up.)
    let step = Duration::from_secs(1) / limit;
    p.next = if p.next + step < now { now } else { p.next + step };
    let until = p.next;
    let left = until.saturating_duration_since(Instant::now());
    if left > Duration::from_millis(2) {
        std::thread::sleep(left - Duration::from_millis(2));
    }
    while Instant::now() < until {
        std::thread::yield_now();
    }
}

// SAFETY, for all of these: the game's own places.
for_game! {
    fn fine() -> i32 {
        0
    }
    fn open() -> i32 {
        1
    }
    /// What the screen can do: HDR would be a bit in it.
    fn capabilities(_handle: i32, to: *mut u64, _size: u64) -> i32 {
        unsafe { *to = 0 };
        0
    }
    /// The number of a set of pictures is that of its first one.
    fn register(_handle: i32, first: i32) -> i32 {
        first
    }
    /// Nothing waits to be shown.
    fn status(_handle: i32, to: *mut [u64; 8]) -> i32 {
        unsafe { *to = [SHOWN.load(Relaxed), 0, 0, 0, 0, 0, 0, 0] };
        0
    }
}
crate::system! {
    sceVideoOutOpen = open as *const () as usize,
    sceVideoOutClose = fine as *const () as usize,
    sceVideoOutGetDeviceCapabilityInfo_ = capabilities as *const () as usize,
    sceVideoOutSetBufferAttribute = fine as *const () as usize,
    sceVideoOutRegisterBuffers = register as *const () as usize,
    sceVideoOutUnregisterBuffers = fine as *const () as usize,
    sceVideoOutModeSetAny_ = fine as *const () as usize,
    sceVideoOutConfigureOutputMode_ = fine as *const () as usize,
    sceVideoOutColorSettingsSetGamma_ = fine as *const () as usize,
    sceVideoOutAdjustColor_ = fine as *const () as usize,
    sceVideoOutSetFlipRate = fine as *const () as usize,
    sceVideoOutIsFlipPending = fine as *const () as usize,
    sceVideoOutGetFlipStatus = status as *const () as usize,
}
