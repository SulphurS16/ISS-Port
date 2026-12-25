//! The engine's packages: how the main thread's share of loading them goes at any frame rate, and a gap in how the engine gives up loading one, closed.
//!
//! **The share** (0x3052b0, from the owner's First Light port, `crates/ifl/src/packages.rs`, c9f1581): each frame the main thread takes the packages under way a step
//! further, for a tenth of a thirtieth of a second, and for nine tenths while a load holds the game, which it waits out in any case. That is made for frames of a
//! thirtieth of a second. Here one can be 3 ms long. So in play it gets a fifth of the time that goes by, as on the PS4 at its 60, and while a load holds the game it
//! works and waits as long as something is under way, but lets a frame come through in between; and no frame waits for the limit or the display then (`HOLDS`).
//!
//! **The gap.**
//! A package is read in step 9, its file closed in step 10, its contents made known in step 11 (docs/ENGINE.md). A load given up in step 9
//! hands back every place its segments were read to (0x30f8b0). Given up in step 10 it went straight on to the end, and those places stayed
//! taken for good. Before other clothes come, the engine waits until the last ones' places are back (0x3d5bb0): it stood still for ever, now
//! and then, when one mission followed another quickly.

use crate::say;
use std::cell::Cell;
use std::sync::LazyLock;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::{Duration, Instant};

/// A load holds the game: its picture is covered, and nothing is played.
pub static HOLDS: AtomicBool = AtomicBool::new(false);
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
/// Whether frames go on without waiting for a limit or the display now.
pub fn hurries() -> bool {
    HOLDS.load(Relaxed) && !as_it_was()
}
/// How long the main thread works on a load that holds the game before a frame comes through.
const SLICE: Duration = Duration::from_millis(4);

/// The world, which says whether a load holds it.
const WORLD: u32 = 0x7f111e0;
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
}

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

// SAFETY: the engine's own lists, as its function (0x3052b0) goes through them, on its thread.
host::for_game! {
    /// The main thread's share of the loading, once a frame.
    fn stream(l: usize) {
        let get = |at: usize| -> usize { unsafe { (at as *const usize).read() } };
        let put = |at: usize, v: usize| unsafe { (at as *mut usize).write(v) };
        let waits = (l + under_way::WAITS) as *mut u8;
        let held = theirs::held()(host::at(WORLD)) != 0;
        HOLDS.store(held, Relaxed);
        let now = Instant::now();
        let gone = LAST.replace(Some(now)).map_or(Duration::ZERO, |t| now - t);
        let was = as_it_was();
        let slice = match (was, held) {
            (true, true) => Duration::from_millis(30),
            (true, false) => Duration::from_micros(3_333),
            (false, true) => SLICE,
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
            if sys::counter() >= until || !(was && held) && !(left && (held || unsafe { waits.read() } != 0)) {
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
}
host::theirs! {
    // Whether a load holds the game: the world comes in and the picture is covered.
    held: 0x506620, fn(usize) -> u8;
    // Takes in what the reading threads have done.
    news: 0x308e60, fn(usize);
    // One step for a package that is under way.
    step: 0x3047e0, fn(usize);
    give_back: 0x3082f0, fn(usize, usize, usize);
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
