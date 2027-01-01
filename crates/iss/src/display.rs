//! The display as the engine asks for it: opened once, two pictures registered, shown in turn. No window yet: a picture counts as
//! shown when it is handed over, at the pace of a limit.

use crate::say;
use host::for_game;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::*};
use std::time::{Duration, Instant};

/// Frames a second at most, in thousandths; 0: no limit.
static LIMIT: AtomicU32 = AtomicU32::new(60_000);
/// So many a second from now on (0: as many as there can be). To the thousandth, for a display's own rate is no whole number as a rule.
pub fn limit_to(a_second: f64) {
    LIMIT.store((a_second * 1e3).round().clamp(0.0, 1e7) as u32, Relaxed);
}
/// The limit there is, all pictures shown together: the player's, or a lower one from outside the game (`graphics::outside`); without one: the most there is.
pub fn limit() -> f64 {
    let own = match LIMIT.load(Relaxed) {
        0 => f64::MAX,
        n => n as f64 / 1e3,
    };
    crate::graphics::outside::rate().map_or(own, |o| own.min(o))
}
/// So long at least from one picture shown to the next, by the limit and by the game's own option for 30 frames a second.
pub fn least_step() -> Duration {
    let l = if locked() { limit().min(30.0) } else { limit() };
    if l < 1e4 { Duration::from_secs_f64(1.0 / l) } else { Duration::ZERO }
}
/// The game's own option for 30 frames a second is on: the engine's flag for it.
pub fn locked() -> bool {
    // SAFETY: a byte of the engine's renderer.
    unsafe { *(host::at(0xf1bcd0 + 0xdf0ef8) as *const u8) != 0 }
}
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

/// For a test (`burden <ms>` in a script): so many microseconds more the game's own thread is at each frame, as on a slower processor: three fifths in its own work, two in its lists.
pub static BURDEN: AtomicU32 = AtomicU32::new(0);
pub fn burden(fifths: u32) {
    if let n @ 1.. = BURDEN.load(Relaxed) {
        let (from, long) = (Instant::now(), Duration::from_micros((n * fifths / 5) as u64));
        while from.elapsed() < long {
            std::hint::spin_loop();
        }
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

/// How often the window's thread looks in vain, about once a second, before the driver counts as silent for good. (Looks, not time: a PC that slept is no silent driver.)
const SILENT: u32 = 30;
/// For a test: as if the driver never answered again.
pub static DEAF: AtomicBool = AtomicBool::new(false);
pub fn deaf() {
    while DEAF.load(Relaxed) {
        std::thread::sleep(Duration::from_secs(1));
    }
}
/// The game waits for the card by looking at a number in memory, for ever if need be. So whenever no frame has come for two seconds somebody asks the card whether it is
/// still there (`Gpu::still_there`), about once a second: a lost one is told then, instead of a picture that stands still. (For the window's thread.)
///
/// The question has a thread of its own, because it may never come back: a picture handed over (`vkQueuePresentKHR`) once hung inside Windows and with it every other call of
/// the driver's (NVIDIA 621.40, 2026-12-26, a window behind others; the owner's Demon's Souls port has met the same). The window stays alive then, and the player is told.
pub fn watched() {
    /// How often it was looked for an answer to the question that is open; 0: none is.
    static OPEN: AtomicU32 = AtomicU32::new(0);
    static SEEN: Mutex<Option<(u64, Instant)>> = Mutex::new(None);
    let mut seen = SEEN.lock().unwrap();
    let n = SHOWN.load(Relaxed);
    match *seen {
        Some((m, since)) if m == n => {
            if n == 0 || since.elapsed() <= Duration::from_secs(2) {
                return;
            }
            let looked = OPEN.fetch_add(1, Relaxed);
            if looked == 0 {
                let ask = || {
                    deaf();
                    crate::graphics::core().g.still_there();
                    OPEN.store(0, Relaxed);
                };
                if std::thread::Builder::new().name("asks the card".into()).spawn(ask).is_err() {
                    OPEN.store(0, Relaxed);
                }
            } else if looked >= SILENT {
                crate::stop(config::exit::CARD_LOST, Err("the graphics driver doesn't answer any more"));
            }
        }
        _ => *seen = Some((n, Instant::now())),
    }
}
/// For tests that compare two ways within one run: how long each frame took since the last lap, and what the main thread itself needed of a processor at its beginning
/// and now. (That one says what a way costs even while other programs take most of the PC.)
static LAP: Mutex<Option<(Instant, Vec<f32>)>> = Mutex::new(None);
static USED: Mutex<Option<(f64, f64)>> = Mutex::new(None);
/// What all of the port's threads had worked when the lap began, and when that was.
static TOOK: Mutex<Option<(Duration, Instant)>> = Mutex::new(None);
/// Says how the frames were since the last one of these (`lap <what they were>` in a script).
pub fn lap(name: &str) {
    let was = LAP.lock().unwrap().replace((Instant::now(), Vec::with_capacity(4096)));
    let used = USED.lock().unwrap().take();
    let even = crate::even::told();
    let rested = crate::begins::rested();
    // (What other programs had of the processor: whether the numbers count at all.)
    static ALL: Mutex<Option<(Duration, Duration, Instant)>> = Mutex::new(None);
    let now = sys::worked().zip(sys::worked_by_all()).map(|(own, all)| (own, all, Instant::now()));
    let others = std::mem::replace(&mut *ALL.lock().unwrap(), now).zip(now).map_or(0.0, |(a, b)| {
        let more = |x: Duration, y: Duration| y.saturating_sub(x).as_secs_f64();
        (more(a.1, b.1) - more(a.0, b.0)).max(0.0) / (b.2 - a.2).as_secs_f64().max(1e-3)
    });
    let took = sys::worked().and_then(|w| TOOK.lock().unwrap().replace((w, Instant::now())).map(|(before, at)| (w.saturating_sub(before).as_secs_f64(), at.elapsed().as_secs_f64())));
    let Some((_, mut l)) = was.filter(|w| w.1.len() > 2) else { return };
    let n = l.len();
    let mean = l.iter().sum::<f32>() / n as f32;
    // (When the long ones came, for those who look for what they were.)
    let mut at = 0.0;
    let long: Vec<String> = l.iter().filter_map(|t| { at += t; (*t > 10.0).then(|| format!("{:.1} at {:.2} s", t, (at - t) * 1e-3)) }).take(24).collect();
    l.sort_by(f32::total_cmp);
    let own = used.map_or(String::new(), |(a, b)| format!("; the main thread at work {:.2} ms a frame", (b - a) * 1e3 / (n - 1) as f64));
    say!("lap {name}: {n} frames, {mean:.2} ms each, the middle one {:.2}, a tenth under {:.2}, a hundredth over {:.2}{own}; others had {others:.1} threads{}", l[n / 2], l[n / 10], l[n - 1 - n / 100], even.map_or(String::new(), |e| format!("; {e}")) + &rested.map_or(String::new(), |(r, w)| format!("; the card worked {w:.2} ms and rested {r:.2} before each")));
    // (What it takes of the PC, for `tools/everywhere.py`.)
    let late = |ms: f32| l.iter().filter(|t| **t > ms).count();
    let (promised, there) = sys::memory::of_this_program().unwrap_or_default();
    let card = crate::graphics::core().g.memory_budget().map_or(0, |b| b.1);
    say!(
        "lap's cost: the longest {:.1} ms, {} over 10, {} over 16.7; {:.2} threads of the processor; {} MB there, {} promised, {} of the card's; {} draws",
        l[n - 1],
        late(10.0),
        late(16.7),
        took.map_or(0.0, |(work, time)| work / time.max(1e-3)),
        there >> 20,
        promised >> 20,
        card >> 20,
        crate::graphics::frame::draws()
    );
    if !long.is_empty() {
        say!("  frames over 10 ms: {}", long.join(", "));
    }
}
/// Microseconds the game's frames were held, since the start: by a limit, by the display, by the card. (What it needs itself is what is left: `graphics::between`.)
static HELD: AtomicU64 = AtomicU64::new(0);
pub fn held(since: Instant) {
    HELD.fetch_add(since.elapsed().as_micros() as u64, Relaxed);
}
pub fn held_so_far() -> u64 {
    HELD.load(Relaxed)
}
/// Whether laps are being taken: then every frame is timed on the card, too.
pub fn lapped() -> bool {
    LAP.lock().unwrap().is_some()
}
/// A frame is done and handed over.
pub fn shown() {
    deaf();
    SHOWN.fetch_add(1, Relaxed);
    if let Some((last, l)) = LAP.lock().unwrap().as_mut() {
        let now = Instant::now();
        l.push((now - *last).as_secs_f32() * 1e3);
        *last = now;
        if let Some(t) = sys::time::of_this_thread() {
            USED.lock().unwrap().get_or_insert((t, t)).1 = t;
        }
    }
    crate::steps::frame();
    crate::fighter::frame();
    crate::cloth::frame();
    crate::bodies::frame();
    crate::scenes::frame();
    crate::trial::frame();
    crate::settings::wait_in_front();
    let now = Instant::now();
    let mut p = PACE.lock().unwrap();
    let p = p.get_or_insert(Pace { next: now, since: now, frames: 0, last: now, longest: Duration::ZERO });
    p.frames += 1;
    crate::hitches::frame(now - p.last);
    let length = now - p.last;
    p.longest = p.longest.max(length);
    p.last = now;
    if now - p.since >= Duration::from_secs(5) {
        let window = crate::graphics::screen::shown().map_or(String::new(), |s| format!("; to the window {s}"));
        say!("{:.1} frames a second, longest {:.1} ms{window}{}", p.frames as f64 / (now - p.since).as_secs_f64(), p.longest.as_secs_f64() * 1e3, crate::hitches::told() + &crate::begins::told() + &crate::cloth::told() + &crate::scenes::told() + &crate::scenes::subtitles() + &crate::graphics::shutter::given().unwrap_or_default());
        (p.since, p.frames, p.longest) = (now, 0, Duration::ZERO);
    }
    // (The game's own option for 30 frames a second counts too, where it is stricter: the engine's flag for it. On the PS4 it is told the display, which then
    // shows every second picture; the engine also asks that for some moments of its own, which is not the player's wish.)
    let (locked, limit) = (locked(), limit());
    // (With V-Sync the display itself holds the frames, where the limit isn't lower than its rate: `screen::paces`. A film with a load under it needs none either, but not thousands.)
    let paced = crate::graphics::screen::paces() && !locked && limit >= crate::settings::screen_rate() as f64 / 1e3 - 0.5;
    // (That option is for the game's own frames, the player's limit for all pictures shown.)
    let all = (limit < f64::MAX && !paced).then(|| crate::graphics::between::share() as f64 / limit);
    let step = all.into_iter().chain(locked.then_some(1.0 / 30.0)).reduce(f64::max).map(Duration::from_secs_f64);
    crate::slowed::frame(length, step.map_or(0.0, |s| s.as_secs_f32() * 1e3));
    if crate::packages::hurries() {
        // (Nobody plays, and a load goes on by one small step after another, many of them one a frame. But no frame is shorter than a millisecond, which no part of the
        // game is made for.)
        sys::time::sleep_until(now + Duration::from_millis(1));
        p.next = Instant::now();
    } else if let Some(step) = step.or((crate::packages::HOLDS.load(Relaxed) && !paced).then_some(Duration::from_micros(4_167))) {
        // (One that came late may have the next a little earlier, by a step at most. Pictures between frames share the limit with them. Behind a limit from outside each comes a moment before it is let go.)
        let next = p.next + step;
        let next = match crate::graphics::outside::shift(crate::graphics::between::share()) {
            by @ 0.. => next + Duration::from_nanos(by as u64),
            by => next.checked_sub(Duration::from_nanos(by.unsigned_abs())).unwrap_or(next),
        };
        p.next = next.max(now.checked_sub(step).unwrap_or(now));
        sys::time::sleep_until(p.next);
        crate::graphics::outside::flipped();
        held(now);
        crate::slowed::waited(crate::slowed::At::Limit, now);
    }
    if !crate::begins::goes_through() {
        crate::graphics::particles::settle(false);
    }
    // (From here on the game is at its next frame.)
    let from = Instant::now();
    crate::begins::begin(crate::graphics::frame::handed_over() + 1);
    held(from);
    burden(3);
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
