//! The display as the engine asks for it: opened once, two pictures registered, shown in turn. No window yet: a picture counts as
//! shown when it is handed over, at the pace of a limit.

use crate::say;
use host::for_game;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::*};
use std::time::{Duration, Instant};

/// Frames a second at most; 0: no limit.
pub static LIMIT: AtomicU32 = AtomicU32::new(60);
/// Frames shown since the start.
pub static SHOWN: AtomicU64 = AtomicU64::new(0);
/// For a test: how many of the next frames come late, and by how many milliseconds.
pub static LATE: [AtomicU32; 2] = [const { AtomicU32::new(0) }; 2];
/// Holds a frame up that is to come late, before the first thing is drawn in it.
pub fn hold_up() {
    static LAST: AtomicU64 = AtomicU64::new(0);
    let now = SHOWN.load(Relaxed);
    if LATE[0].load(Relaxed) > 0 && LAST.swap(now, Relaxed) != now {
        LATE[0].fetch_sub(1, Relaxed);
        std::thread::sleep(Duration::from_millis(LATE[1].load(Relaxed) as u64));
    }
}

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
    crate::steps::frame();
    crate::settings::wait_in_front();
    let now = Instant::now();
    let mut p = PACE.lock().unwrap();
    let p = p.get_or_insert(Pace { next: now, since: now, frames: 0, last: now, longest: Duration::ZERO });
    p.frames += 1;
    p.longest = p.longest.max(now - p.last);
    p.last = now;
    if now - p.since >= Duration::from_secs(5) {
        let window = crate::graphics::screen::shown().map_or(String::new(), |(a, b, late, uneven)| format!("; to the window {a} and {b} between them ({late} late), uneven by {uneven} us"));
        say!("{:.1} frames a second, longest {:.1} ms{window}{}", p.frames as f64 / (now - p.since).as_secs_f64(), p.longest.as_secs_f64() * 1e3, crate::begins::told());
        (p.since, p.frames, p.longest) = (now, 0, Duration::ZERO);
    }
    // (The game's own option for 30 frames a second counts too, where it is stricter: the engine's flag for it. On the PS4 it is told the display, which then
    // shows every second picture; the engine also asks that for some moments of its own, which is not the player's wish.)
    // SAFETY: a byte of the engine's renderer.
    let locked = unsafe { *(host::at(0xf1bcd0 + 0xdf0ef8) as *const u8) } != 0;
    let limit = match LIMIT.load(Relaxed) {
        n if locked && (n == 0 || n > 30) => 30,
        n => n,
    };
    if limit > 0 {
        // (Behind by more than a frame: from here on again, no catching up. Pictures between frames share the limit with them.)
        let step = Duration::from_secs(1) * crate::graphics::between::share() / limit;
        p.next = if p.next + step < now { now } else { p.next + step };
        sys::time::sleep_until(p.next);
    }
    crate::graphics::particles::settle();
    // (From here on the game is at its next frame.)
    crate::begins::begin(crate::graphics::screen::frame() + 1);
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
    /// How the display bends colours: the player's "Brightness" (`graphics::bend`). The library keeps it in a block of the game's, then puts that in force.
    fn gamma(settings: *mut f32, _size: u64, gamma: f32) -> i32 {
        unsafe { *settings = gamma };
        0
    }
    fn adjust(_handle: i32, settings: *const f32, _size: u64) -> i32 {
        crate::graphics::bend::set(unsafe { *settings });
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
    sceVideoOutColorSettingsSetGamma_ = gamma as *const () as usize,
    sceVideoOutAdjustColor_ = adjust as *const () as usize,
    sceVideoOutSetFlipRate = fine as *const () as usize,
    sceVideoOutIsFlipPending = fine as *const () as usize,
    sceVideoOutGetFlipStatus = status as *const () as usize,
}
