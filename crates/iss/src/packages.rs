//! The engine's packages: how the main thread's share of loading them goes at any frame rate, and a gap in how the engine gives up loading one, closed.
//!
//! **The share** (0x3052b0, from the owner's First Light port, `crates/ifl/src/packages.rs`, c9f1581): each frame the main thread takes the packages under way a step
//! further, for a tenth of a thirtieth of a second, and for nine tenths while a load holds the game, which it waits out in any case. That is made for frames of a
//! thirtieth of a second. Here one can be 3 ms long. So in play it gets a fifth of the time that goes by, as on the PS4 at its 60, and while a load holds the game it
//! works and waits as long as something is under way, but lets a frame come through in between; and no frame waits for the limit or the display then (`HOLDS`).
//!
//! **What holds the game.** The engine asks the world (0x506620): on its way in or out, or a change of the second or third kind under way. A mission's start, a save, a jump
//! to a checkpoint are changes of the first kind (0x50b660), which it leaves out, so on the console their loads get a tenth of each frame, too, though nothing can be seen or
//! played: such a change waits until a cover in front of the picture has closed (its step 2) and opens it in the last but one (0x50c160). So here a load holds the game as well
//! while the cover is closed and a change is under way. (Found 2026-12-25: not one of the mission starts had been taken for a load that holds the game before.)
//!
//! **The loading screen** (0x4001a0, once a frame) comes when a load has lasted a second. On the console it holds the place back: a load that is ready sooner waits until that
//! second is over, and once the screen stands it stands for two, to be read. So no load took less than 1.1 s, and those of 1.2 to 3.2 s all took 3.3 (measured 2026-12-25).
//! Here the place opens as soon as it is there: without the screen where it hasn't come yet, else once the screen has gone, as the engine has it for one that is just appearing.
//!
//! **What leaves, leaves in parts** (step 0x14, 0x30f460). When a part of the city goes, the engine takes all that stood in it out of the world within one frame, 2 to 5 ms of the main thread. On the
//! console that is a tenth of a frame, here it was a whole one. So it goes on for as long as this frame's share lasts and comes back in the next, as the engine itself does when things are made (step 0x12);
//! all of it is gone after three to five frames of 4 ms, less than one of the console's. What was taken out is given back at that frame's end; the step goes on a frame after the last (2026-12-26).
//!
//! **The gap.**
//! A package is read in step 9, its file closed in step 10, its contents made known in step 11 (docs/ENGINE.md). A load given up in step 9
//! hands back every place its segments were read to (0x30f8b0). Given up in step 10 it went straight on to the end, and those places stayed
//! taken for good. Before other clothes come, the engine waits until the last ones' places are back (0x3d5bb0): it stood still for ever, now
//! and then, when one mission followed another quickly.

use crate::graphics::pictures;
use crate::say;
use std::cell::{Cell, RefCell};
use std::sync::LazyLock;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

/// A load holds the game: its picture is covered, and nothing is played.
pub static HOLDS: AtomicBool = AtomicBool::new(false);
/// Since when nothing has been under way in a load that holds the game (milliseconds of the program's time; 0: something is).
static RESTS: AtomicU64 = AtomicU64::new(0);
fn milliseconds() -> u64 {
    clib::time::running().as_millis() as u64 + 1
}
/// `ISS_LOADS=0`, or `loads off` in a script: as the game has it, to compare.
static THEIRS: LazyLock<AtomicBool> = LazyLock::new(|| AtomicBool::new(std::env::var("ISS_LOADS").is_ok_and(|v| v == "0")));
fn as_it_was() -> bool {
    THEIRS.load(Relaxed)
}
pub fn set(what: &str) -> Result<(), String> {
    match what {
        "on" => THEIRS.store(false, Relaxed),
        "off" => THEIRS.store(true, Relaxed),
        _ => return Err("on or off".into()),
    }
    say!("loads: {}", if what == "on" { "nothing waits for the limit or the display" } else { "as the game has them" });
    Ok(())
}
/// Microseconds the main thread spent on packages since the start.
pub static WORKED: AtomicU64 = AtomicU64::new(0);
/// Whether frames go on without waiting for a limit or the display now: a load holds the game and goes on. (Under the logos everything is there after a tenth of a second and nothing is under way
/// until their film ends. Until 2026-12-26 frames hurried on all that time, 800 a second, and the display got whichever were ready when it had room: two close together, then none. The owner saw
/// it, and that their First Light port, which has this rule since 2026-12-25, is smooth there.)
pub fn hurries() -> bool {
    HOLDS.load(Relaxed) && !as_it_was() && matches!(RESTS.load(Relaxed), t if t == 0 || milliseconds() < t + 500)
}
/// How long the main thread works on a load that holds the game before a frame comes through: as long as the rest of the last frame took, so that at least half the
/// time goes to the load, within these. (A card that is slow, or busy with others, holds each frame up. With 4 ms always, a load took 27 s beside four other programs,
/// for one second's work: 169 frames of 160 ms. 2026-12-25.)
const SLICE: [Duration; 2] = [Duration::from_millis(4), Duration::from_millis(30)];

/// The world, which says whether a load holds it, and where the change that is under way stands in it.
const WORLD: u32 = 0x7f111e0;
const CHANGE: u32 = WORLD + 0x98;
/// The cover in front of the picture: 0 none, 1 it closes, 2 closed, 3 it opens.
const COVER: u32 = 0x7d44ce0;
fn covered() -> bool {
    // SAFETY: the game's own memory.
    unsafe { *(host::at(COVER) as *const i32) == 2 && *(host::at(CHANGE) as *const usize) != 0 }
}
/// Whoever goes through the packages under way stands in a list of its own, so that a package taken out moves them on.
const WALKERS: u32 = 0x1d2d078;
/// Of the packages under way: the first of them; until when the work goes on this frame, on the processor's counter (each step reads it); when it began; whether
/// some of them wait for something. And in a package, where the next one stands.
mod under_way {
    pub const FIRST: usize = 0x48;
    pub const UNTIL: usize = 0x58;
    pub const BEGAN: usize = 0x68;
    pub const WAITS: usize = 0x70;
    pub const NEXT: usize = 0x28;
    /// Of a package.
    pub const STEP: usize = 0xc4;
}
/// A load that holds the game: since when, how long the main thread worked on it and waited in it, how many frames, until when anything was under way.
#[derive(Clone, Copy)]
struct Load {
    began: Instant,
    worked: Duration,
    waited: Duration,
    frames: u32,
    busy_until: Instant,
}
thread_local! {
    static LOAD: Cell<Option<Load>> = const { Cell::new(None) };
    static LAST: Cell<Option<Instant>> = const { Cell::new(None) };
    /// How long the last frame's share took.
    static SPENT: Cell<Duration> = const { Cell::new(Duration::ZERO) };
    static STEPS: RefCell<Vec<(i32, Instant)>> = const { RefCell::new(Vec::new()) };
}

/// The loading screen: what it does, since when on the clock of what is shown, whether the place is ready, whether the screen is to be dropped.
mod screen {
    pub const SINCE: usize = 4;
    pub const READY: usize = 9;
    pub const DROPPED: usize = 10;
    /// Its package loads; it stands; its package goes.
    pub const COMES: i32 = 1;
    pub const STANDS: i32 = 3;
    pub const OVER: i32 = 5;
    /// How long it stands at least on the console, in the clock's ticks.
    pub const AT_LEAST: i32 = 2 * 1440;
    pub const CLOCK: u32 = 0xe162b4;
    /// The name of its package, and the packages by their names: how many rows, where they stand.
    pub const NAME: u32 = 0x7d3fb30;
    pub const ROWS: u32 = 0x1d2cfd8;
    pub const TABLE: u32 = 0x1d2cfe0;
}
/// Whether the loading screen's package is there, or nobody knows of one.
/// # Safety
/// On the main thread, which alone changes the list of packages.
unsafe fn screens_package_is_there() -> bool {
    unsafe {
        let rows = *(host::at(screen::ROWS) as *const u32);
        if rows == 0 {
            return true;
        }
        let name = host::at(screen::NAME);
        let number = theirs::number_of()(name);
        let mut e = *(*(host::at(screen::TABLE) as *const usize) as *const usize).add((number % rows) as usize);
        while e != 0 {
            if *(e as *const u32) == number && theirs::differ()(name, e + 8) == 0 {
                let package = *((e + 0x10) as *const usize);
                return package == 0 || *((package + 0x88) as *const i32) == 4;
            }
            e = *((e + 0x18) as *const usize);
        }
        true
    }
}

/// Of the packages under way: the engine's list of them. And the number of the frame.
const UNDER_WAY: u32 = 0x1d2cfd0;
const FRAME: u32 = 0x1d20384;
/// Of a package: the first of its things in the world (their list: the next one, then the thing itself), and the frame its step began in.
const THINGS: usize = 0x110;
const SINCE: usize = 0xc8;

/// The engine's object that hands out places for segments.
const PLACES: u32 = 0x1d2d0f0;
/// A segment's bytes in a package's list of them.
const SEGMENT: usize = 0x28;

/// The places a package's segments still have: the segments themselves.
/// # Safety
/// `package` is one of the engine's, and nobody else is at work on it.
unsafe fn placed(package: usize) -> Vec<usize> {
    unsafe {
        let read = |at: usize| *(at as *const usize);
        let head = read(package + 0x80);
        let lists = if head == 0 { 0 } else { read(head + 0xb8) };
        if lists == 0 {
            return Vec::new();
        }
        let (first, n) = (read(lists + 0x30), *((lists + 0x38) as *const i32));
        (0..n.max(0) as usize).map(|i| first + i * SEGMENT).filter(|s| read(s + 0x10) != 0).collect()
    }
}

/// Step 11: what a package holds is made known, its textures among it, a thousand of them for a part of the city. The engine does so for as long as this frame's share lasts; the pixels are unpacked by
/// helpers meanwhile, and the frame's lists wait until all of them are through. So where they have enough to do for now the rest comes in the next frame. (Until 2026-12-28 a part that came in while
/// one ran held a frame up by 20 to 40 ms.)
///
/// # Safety
/// `package` is one of the engine's, on the thread that takes them through their steps; `own` is the engine's own function for this step.
pub unsafe fn registers(package: usize, own: impl Fn(usize)) {
    /// So many bytes of pixels are unpacked in a frame without anybody waiting for them.
    const MOST: u64 = 16 << 20;
    if as_it_was() || HOLDS.load(Relaxed) {
        return own(package);
    }
    // SAFETY: the engine's package and its list of those under way, on the thread that takes them through their steps. It goes on until the time that is set there, looked at once as it begins: with none
    // it makes one thing known and comes back, and goes on behind that the next time.
    unsafe {
        let (step, until) = (|| *((package + under_way::STEP) as *const i32), host::at(UNDER_WAY + under_way::UNTIL as u32) as *mut u64);
        let (at, end) = (step(), *until);
        *until = 0;
        loop {
            own(package);
            if step() != at || sys::counter() >= end || pictures::backlog() > MOST {
                break;
            }
        }
        *until = end;
    }
}

// SAFETY: the engine's own lists, as its function (0x3052b0) goes through them, on its thread.
host::for_game! {
    /// The main thread's share of the loading, once a frame.
    fn stream(l: usize) {
        let get = |at: usize| -> usize { unsafe { (at as *const usize).read() } };
        let put = |at: usize, v: usize| unsafe { (at as *mut usize).write(v) };
        let waits = (l + under_way::WAITS) as *mut u8;
        let theirs = theirs::held()(host::at(WORLD)) != 0;
        let held = theirs || covered();
        HOLDS.store(held, Relaxed);
        let now = Instant::now();
        let gone = LAST.replace(Some(now)).map_or(Duration::ZERO, |t| now - t);
        let was = as_it_was();
        let slice = match (was, held) {
            (true, _) if theirs => Duration::from_millis(30),
            (true, _) => Duration::from_micros(3_333),
            (false, true) => gone.saturating_sub(SPENT.get()).clamp(SLICE[0], SLICE[1]),
            (false, false) => (gone / 5).clamp(Duration::from_micros(500), Duration::from_micros(3_333)),
        };
        let until = sys::counter() + (slice.as_secs_f64() * sys::counter_frequency() as f64) as u64;
        put(l + under_way::UNTIL, until as usize);
        theirs::news()(host::at(PLACES));
        put(l + under_way::BEGAN, clib::time::running().as_nanos() as usize);
        let (mut worked, mut waited, mut any, mut told) = (Duration::ZERO, Duration::ZERO, false, Instant::now());
        loop {
            unsafe { waits.write(0) };
            let t = Instant::now();
            if get(l + under_way::FIRST) != 0 {
                any = true;
                // (Where we are, for whoever takes packages out of the list: where the next one stands, then who walks behind us.)
                let mut me = std::mem::MaybeUninit::<[usize; 2]>::uninit();
                let (mine, walkers) = (me.as_mut_ptr() as usize, host::at(WALKERS));
                let mut package = get(l + under_way::FIRST);
                put(mine, package + under_way::NEXT);
                put(mine + 8, get(walkers));
                put(walkers, mine);
                while package != 0 {
                    // SAFETY: the engine's package; which step it is at.
                    let _s = sys::spans::span("a package's step", unsafe { *((package + under_way::STEP) as *const u32) } as u64);
                    theirs::step()(package);
                    if sys::counter() >= until {
                        break;
                    }
                    package = get(get(mine));
                    put(mine, package + under_way::NEXT);
                }
                // (Out of theirs again, wherever we stand in it by now.)
                let mut link = walkers;
                while get(link) != 0 && get(link) != mine {
                    link = get(link) + 8;
                }
                if get(link) != 0 {
                    put(link, get(mine + 8));
                }
            }
            worked += t.elapsed();
            let left = get(l + under_way::FIRST) != 0;
            if sys::counter() >= until || !(was && theirs) && !(left && (held && !was || unsafe { waits.read() } != 0)) {
                break;
            }
            // (For what the reading threads do meanwhile. It is soon there: too soon for the system's timers.)
            let t = Instant::now();
            while t.elapsed() < Duration::from_micros(20) {
                std::hint::spin_loop();
            }
            std::thread::yield_now();
            waited += t.elapsed();
            if held && !was && told.elapsed() > Duration::from_micros(300) {
                theirs::news()(host::at(PLACES));
                told = Instant::now();
            }
        }
        put(l + under_way::UNTIL, 0);
        SPENT.set(now.elapsed());
        WORKED.fetch_add(now.elapsed().as_micros() as u64, Relaxed);
        if any || !held {
            RESTS.store(0, Relaxed);
        } else if RESTS.load(Relaxed) == 0 {
            RESTS.store(milliseconds(), Relaxed);
        }
        match (held, LOAD.get()) {
            (true, x) => {
                let mut x = x.unwrap_or(Load { began: now, worked: Duration::ZERO, waited: Duration::ZERO, frames: 0, busy_until: now });
                (x.worked, x.waited, x.frames) = (x.worked + worked, x.waited + waited, x.frames + 1);
                if any {
                    x.busy_until = Instant::now();
                }
                LOAD.set(Some(x));
            }
            (false, Some(x)) => {
                LOAD.set(None);
                let s = |d: Duration| d.as_secs_f64();
                say!("a load held the game for {:.2} s ({} frames), something under way until {:.2} s; the main thread worked {:.2} s of it and waited {:.2} s", s(x.began.elapsed()), x.frames, s(x.busy_until - x.began), s(x.worked), s(x.waited));
            }
            (false, None) => {}
        }
    }
    /// The loading screen, once a frame.
    fn loading_screen(s: usize) {
        if !as_it_was() {
            // SAFETY: the engine's own object, on its thread.
            unsafe {
                let (does, since) = (s as *mut i32, (s + screen::SINCE) as *mut i32);
                let now = *(host::at(screen::CLOCK) as *const i32);
                let (ready, dropped) = (*((s + screen::READY) as *const u8) != 0, *((s + screen::DROPPED) as *const u8) != 0);
                match *does {
                    screen::COMES if (ready || dropped) && screens_package_is_there() => {
                        (*does, *since) = (screen::OVER, now);
                        theirs::let_go()();
                    }
                    screen::STANDS if ready => *since = (*since).min(now - screen::AT_LEAST),
                    _ => {}
                }
            }
        }
        own::loading_screen()(s)
    }
    /// A change of place goes on to its next step (1 to 27): for the log, where its time goes.
    fn goes_on(change: usize, step: i32) {
        STEPS.with_borrow_mut(|l| {
            if step <= 1 {
                l.clear();
            }
            l.push((step, Instant::now()));
        });
        own::goes_on()(change, step);
        if step == 27 {
            STEPS.with_borrow_mut(|l| {
                let from = l.first().map_or_else(Instant::now, |x| x.1);
                say!("a change of place took {:.2} s; its steps from {}", from.elapsed().as_secs_f64(), l.iter().map(|(n, t)| format!("{:.2} {n}", (*t - from).as_secs_f64())).collect::<Vec<_>>().join(", "));
                l.clear();
            });
        }
    }
    /// Step 0x14: what a package brought leaves the world.
    fn leaves(package: usize) {
        // SAFETY: the engine's package, which this thread takes through its steps; the list is as its own loop reads it.
        unsafe {
            let first = || *((package + THINGS) as *const usize);
            let until = *(host::at(UNDER_WAY + under_way::UNTIL as u32) as *const u64);
            if first() != 0 && !as_it_was() {
                let _s = sys::spans::span("things leave", 0);
                loop {
                    theirs::remove()(*((first() + 8) as *const usize));
                    if first() == 0 || sys::counter() >= until {
                        break;
                    }
                }
                // (The engine goes on in a later frame than the step began in: what has just gone is given back at the end of this one.)
                *((package + SINCE) as *mut i32) = *(host::at(FRAME) as *const i32);
                if first() != 0 {
                    return;
                }
            }
        }
        own::leaves()(package)
    }
    /// Step 10: the package's file is closed.
    fn close(package: usize) {
        // SAFETY: the engine's package, which this thread takes through its steps; what the engine itself does for one given up in step 9.
        unsafe {
            let request = *((package + 0xe0) as *const usize);
            if request != 0 && *((request + 0x6c) as *const i32) == 0 {
                let all = placed(package);
                crate::say!("a load given up as its file was closed: {} places go back", all.len());
                // (A pointer into one of them.)
                *((package + 0x90) as *mut usize) = 0;
                for s in all {
                    theirs::give_back()(host::at(PLACES), package, s);
                }
            }
        }
        own::close()(package)
    }
}
host::ours! {
    stream: 0x3052b0, fn(usize), stream;
    close(also): 0x30ecc0, fn(usize), close;
    leaves(also): 0x30f460, fn(usize), leaves;
    goes_on(also): 0x50c160, fn(usize, i32), goes_on;
    loading_screen(also): 0x4001a0, fn(usize), loading_screen;
}
host::theirs! {
    // Whether a load holds the game: the world comes in and the picture is covered.
    held: 0x506620, fn(usize) -> u8;
    // Takes in what the reading threads have done.
    news: 0x308e60, fn(usize);
    // One step for a package that is under way.
    step: 0x3047e0, fn(usize);
    give_back: 0x3082f0, fn(usize, usize, usize);
    // Takes a thing out of the world, with what hangs on it.
    remove: 0x276d10, fn(usize);
    // The loading screen's package goes.
    let_go: 0x400080, fn();
    // A name's number, and whether two names differ.
    number_of: 0x5e5c00, fn(usize) -> u32;
    differ: 0x5e5c50, fn(usize, usize) -> i32;
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Only what has a place is given back; a package without a head has nothing to give.
    #[test]
    fn segments_with_a_place() {
        let mut segments = [0u64; 3 * SEGMENT / 8];
        segments[2] = 0x1000;
        segments[2 * SEGMENT / 8 + 2] = 0x2000;
        let mut lists = [0u64; 8];
        lists[6] = segments.as_ptr() as u64;
        lists[7] = 3;
        let mut head = [0u64; 24];
        head[0xb8 / 8] = lists.as_ptr() as u64;
        let mut package = [0u64; 32];
        // SAFETY: made above, as the engine lays them out.
        unsafe {
            assert!(placed(package.as_ptr() as usize).is_empty());
            package[0x80 / 8] = head.as_ptr() as u64;
            let first = segments.as_ptr() as usize;
            assert_eq!(placed(package.as_ptr() as usize), [first, first + 2 * SEGMENT]);
        }
    }
}
