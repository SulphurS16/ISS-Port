//! When each of the game's frames begins (the end of `display::shown` for the one before). Three work behind each other: the game on a frame, the thread that makes the last of its commands, the card.
//!
//! **How early it may.** On the PS4 the game waited behind each frame until the card was done with the one before: what the next frame writes over is what that one is drawn from. But a frame
//! begins with the game's own work (who moves where), and writes none of that before it comes to its lists (0x41b8d0). So here it waits there, and may begin sooner (`EARLY`). Waiting at the
//! beginning left the card without work while the next frame's were made, wherever the game and they together took longer than the card: a frame took as long as those two, now as long as the
//! longest of the three.
//!
//! **How late it should.** The game reads the controls near a frame's beginning, so the later that is, the sooner a movement is seen:
//!
//! - with V-Sync, once no more pictures stand in line for the display than have to (`screen::begin`),
//! - and just so early that its work comes to the card in time (`latency`): before the card is done with the frame before the last, or after it where the card is what holds the game up.
//!
//! Both only wait where the frame would have waited later on. (The setting: `display.low_latency`; how long it takes stands in the log's lines about frames.)
//! The makers' own ways, where the driver says when a frame begins, are a choice (`Way`): NVIDIA's Reflex and AMD's Anti-Lag 2, after the owner's Bloodborne port.
//! (The port's own from his First Light port, `crates/ifl/src/begins.rs`.)

use crate::graphics::{between, core, frame, screen};
use crate::settings;
use gnm::gpu::{LagStep, Mark};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering::*};
use std::time::{Duration, Instant};

/// How frames are begun late (`display.low_latency`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    Off,
    /// The port's own, for every card: as above.
    Own,
    /// NVIDIA's Reflex, where the driver itself says when; with the card's clock kept up.
    Reflex,
    Boost,
    /// AMD's Anti-Lag 2: the same.
    AntiLag,
}
static WAY: AtomicU8 = AtomicU8::new(Way::Off as u8);
/// The player's choice, as the setting's word has it.
pub fn choose(word: &str) {
    let w = [("on", Way::Own), ("reflex", Way::Reflex), ("boost", Way::Boost), ("antilag", Way::AntiLag)].into_iter().find(|x| x.0 == word).map_or(Way::Off, |x| x.1);
    let before = WAY.swap(w as u8, Relaxed);
    let is = |x: u8, l: [Way; 2]| l.iter().any(|w| *w as u8 == x);
    if before != w as u8 && (is(before, [Way::Reflex, Way::Boost]) || is(w as u8, [Way::Reflex, Way::Boost])) {
        screen::reflex(match w {
            Way::Reflex => Some(false),
            Way::Boost => Some(true),
            _ => None,
        });
    }
    if before == Way::AntiLag as u8 && w != Way::AntiLag {
        core().g.anti_lag(None);
    }
}
/// How they are begun now. (What this card or driver can't do is the port's own; so are pictures between two frames, which need the next frame's camera early.)
pub fn way() -> Way {
    let caps = &core().g.caps;
    match WAY.load(Relaxed) {
        x if x == Way::Off as u8 => Way::Off,
        x if x == Way::Reflex as u8 && caps.reflex && !between::on() => Way::Reflex,
        x if x == Way::Boost as u8 && caps.reflex && !between::on() => Way::Boost,
        x if x == Way::AntiLag as u8 && caps.anti_lag && !between::on() => Way::AntiLag,
        _ => Way::Own,
    }
}
/// The same in words, for the log.
pub fn named() -> &'static str {
    match way() {
        Way::Off => "low latency off",
        Way::Own => "low latency on",
        Way::Reflex => "Reflex",
        Way::Boost => "Reflex with boost",
        Way::AntiLag => "Anti-Lag 2",
    }
}
/// The last frame Anti-Lag was told the beginning of.
static TOLD: AtomicU64 = AtomicU64::new(0);
/// A picture is about to be handed to the window. (One whose beginning Anti-Lag wasn't told of, because another way was on then, isn't told either.)
pub fn presents(number: u64) {
    if way() == Way::AntiLag && number <= TOLD.load(Relaxed) {
        core().g.anti_lag(Some((LagStep::Present, number)));
    }
}
/// Tells the maker's driver where a frame is.
pub fn mark(frame: u64, at: Mark) {
    if matches!(way(), Way::Reflex | Way::Boost) {
        screen::mark(frame, at);
    }
}
/// Whether a frame may begin before the card is done with the one before the last (`early on|off` in a script; `ISS_EARLY=0`).
pub static EARLY: std::sync::LazyLock<AtomicBool> = std::sync::LazyLock::new(|| AtomicBool::new(std::env::var("ISS_EARLY").as_deref() != Ok("0")));

struct State {
    learned: latency::Begins,
    /// When the last frames began, by number.
    begun: [(u64, Option<Instant>); 64],
    /// From there until they were on the screen, with V-Sync: how many, milliseconds, the longest.
    screen: (u32, f64, f64),
    /// The card's time and the system's ticks at the same moment, and when that was asked.
    clocks: Option<(u64, u64, u64)>,
    /// When the last frames were given to the card, by number.
    given: [(u64, u64); 8],
    /// When the card was done with the last of them.
    free: u64,
}
static STATE: Mutex<Option<State>> = Mutex::new(None);
/// Microseconds the frames waited to begin, and on their way.
static WAITED: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
/// The last frame that waited at its lists: only behind such a one the next may begin early. (While the game loads, other loops of the engine's draw.)
static THROUGH: AtomicU64 = AtomicU64::new(0);
/// The next frame may.
static MAY: AtomicBool = AtomicBool::new(false);

/// The frame handed over last came by its lists (`lists_begin`): so will the next, and what waits for that place is done there.
pub fn goes_through() -> bool {
    MAY.load(Relaxed)
}
/// A frame was handed over: from here on nothing writes over what the one before the last is drawn from but what waits for it itself. True: the next frame may begin at once.
pub fn handed(frame: u64) -> bool {
    // (Pictures between two frames are drawn from the first one's lists and memory: at the next lists they are waited for, too. Until the evening of 2026-12-28 the game waited for them before it began
    // its next frame: it and the card took turns.)
    let may = EARLY.load(Relaxed) && THROUGH.load(Relaxed) == frame && !crate::packages::HOLDS.load(Relaxed);
    MAY.store(may, Relaxed);
    may
}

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
/// A frame's work goes to the card now: from that it is known, before the card is through with it, when it will be. (Until 2026-12-30 this was noted once the card was done with it. So it was never known, and
/// every frame waited for the end of the one before the last before it began, 0.6 ms of each in the city.)
pub fn given(frame: u64, at: u64) {
    if let Some(s) = STATE.lock().unwrap().as_mut() {
        s.given[frame as usize % 8] = (frame, at);
    }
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
            let at = ended.saturating_sub(begun) as f64 * core().g.caps.timestamps_ns / 1e6;
            (r.0, r.1, r.3) = (r.0 + 1, r.1 + ms, r.3 + at);
            let mut o = ON_CARD.lock().unwrap();
            (o.0, o.1, o.2, o.3) = (o.0 + 1, o.1 + at, o.2.max(at), o.3 + ms);
            crate::slowed::card(at);
            crate::hitches::card(at);
        }
        r.2 = r.2.max(ended);
    }
    if let (Some(begun), Some(ended)) = (ticks_of(begun, &mut s.clocks), ticks_of(ended, &mut s.clocks)) {
        sys::spans::was("frame", frame, begun, ended);
        // (Its commands were there and the last frame was done: what it waited for then is another of the card's queues.)
        let free = std::mem::replace(&mut s.free, ended).max(submitted);
        ON_CARD.lock().unwrap().4 += begun.saturating_sub(free) as f64 * 1e3 / sys::time::per_second() as f64;
        s.learned.passed(latency::Passed { frame, between: false, submitted, begun, ended });
    }
}
/// Frames go another way from here on (pictures between them, or none any more): what was learned of the last ones says nothing of these.
pub fn anew() {
    if let Some(s) = STATE.lock().unwrap().as_mut() {
        s.learned = latency::Begins::new(sys::time::per_second());
    }
}
/// Frames, the card's rest in front of them (milliseconds), when the last ended, how long it was at them.
static RESTED: Mutex<(u32, f64, u64, f64)> = Mutex::new((0, 0.0, 0, 0.0));
/// Frames since the log's last line about them, how long the card was at them in all, at the longest, how long it had none, and for how long of that one was there but had to wait for another of the card's queues (milliseconds).
static ON_CARD: Mutex<(u32, f64, f64, f64, f64)> = Mutex::new((0, 0.0, 0.0, 0.0, 0.0));
/// How long the card had nothing to do between two frames since this was last asked, on average, and how long it was at a frame (where frames are timed).
pub fn rested() -> Option<(f64, f64)> {
    let mut r = RESTED.lock().unwrap();
    let (n, ms, at) = (std::mem::take(&mut r.0), std::mem::take(&mut r.1), std::mem::take(&mut r.3));
    (n > 0).then(|| (ms / n as f64, at / n as f64))
}
/// The game is about to begin a frame, any limit's wait behind it.
pub fn begin(number: u64) {
    let with = |f: &mut dyn FnMut(&mut State)| {
        let mut s = STATE.lock().unwrap();
        f(s.get_or_insert_with(|| State { learned: latency::Begins::new(sys::time::per_second()), begun: [(u64::MAX, None); 64], screen: (0, 0.0, 0.0), clocks: None, given: [(u64::MAX, 0); 8], free: 0 }))
    };
    with(&mut |s| {
        for (n, at) in screen::came() {
            if let (f, Some(from)) = s.begun[n as usize % 64]
                && f == n
            {
                let ms = at.saturating_duration_since(from).as_secs_f64() * 1e3;
                s.screen = (s.screen.0 + 1, s.screen.1 + ms, s.screen.2.max(ms));
            }
        }
    });
    let mut later = 0.0;
    let way = way();
    let waits = Instant::now();
    // (While a place is loaded nobody plays, and nothing waits.)
    if matches!(way, Way::Reflex | Way::Boost) && !crate::packages::hurries() {
        let from = Instant::now();
        screen::reflex_waits(Duration::from_millis(100));
        WAITED[0].fetch_add(from.elapsed().as_micros() as u64, Relaxed);
    } else if way == Way::AntiLag && !crate::packages::hurries() {
        let from = Instant::now();
        let n = screen::number_of((number, 0));
        core().g.anti_lag(Some((LagStep::Input, n)));
        TOLD.store(n, Relaxed);
        WAITED[0].fetch_add(from.elapsed().as_micros() as u64, Relaxed);
    } else if way == Way::Own && !crate::packages::hurries() {
        let from = Instant::now();
        if settings::screen_rate() > 0 {
            screen::begin(between::pictures());
        }
        // (Pictures between two frames need the next frame's camera early: it can't begin later.)
        if !between::on() {
            let tick = 1e3 / sys::time::per_second() as f64;
            // So much later than now, in milliseconds.
            let from_now = |at: u64| (at as f64 - sys::time::ticks() as f64) * tick;
            let (before, may) = (number.saturating_sub(2), MAY.load(Relaxed));
            // When the card is done with the frame before the last, as far as that can be known, and how much earlier than that this one is to begin.
            let mut known = None;
            with(&mut |s| {
                let (early, given) = (s.learned.later(), s.given[before as usize % 8]);
                if may && early < 0.0 && given.0 == before && !frame::is_done_with(before) {
                    known = s.learned.done(given.1).map(|t| (t, early));
                }
            });
            let wait = if let Some((done, early)) = known {
                from_now(done) + early
            } else {
                if may {
                    // (Nobody else is kept from saying what the card has done meanwhile.)
                    frame::done_with(before);
                }
                // (Counted from the card's end of that frame, which the thread hears of a little later.)
                with(&mut |s| later = (s.learned.ended(before).map_or(0.0, from_now) + s.learned.later().max(0.0)).max(0.0));
                later
            };
            if wait > 0.0 {
                sys::time::sleep_until(Instant::now() + Duration::from_secs_f64(wait.min(100.0) / 1e3));
            }
        }
        WAITED[0].fetch_add(from.elapsed().as_micros() as u64, Relaxed);
    }
    crate::slowed::waited(crate::slowed::At::Begin, waits);
    with(&mut |s| {
        s.begun[number as usize % 64] = (number, Some(Instant::now()));
        s.learned.begins(number, sys::time::ticks(), later);
    });
    // (The game reads the controls right behind.)
    mark(number, Mark::Begin);
    mark(number, Mark::Input);
}

host::for_game! {
    /// The game's own work for a frame is done; what it is drawn from comes next. (In the engine's main loop, once a frame.)
    fn lists_begin(o: usize) {
        let next = frame::handed_over() + 1;
        let before = next.saturating_sub(2);
        if !frame::is_done_with(before) {
            let t = Instant::now();
            frame::done_with(before);
            crate::display::held(t);
            if let Some(s) = &mut *STATE.lock().unwrap() {
                s.learned.held(next, t.elapsed().as_secs_f64() * 1e3);
            }
            WAITED[1].fetch_add(t.elapsed().as_micros() as u64, Relaxed);
            crate::slowed::waited(crate::slowed::At::Card, t);
        }
        between::let_be(before);
        THROUGH.store(next, Relaxed);
        crate::display::burden(2);
        crate::graphics::particles::settle(true);
        crate::graphics::size::settle();
        own::lists_begin()(o);
    }
}
host::ours! {
    lists_begin (also): 0x41b8d0, fn(usize), lists_begin;
}

/// For the log: how long frames take since this was last asked.
pub fn told() -> String {
    let mut s = STATE.lock().unwrap();
    let Some(s) = s.as_mut() else { return String::new() };
    let c = s.learned.counted();
    let n = c.frames.max(1) as f64;
    let (shown, all, longest) = std::mem::take(&mut s.screen);
    let [waited, way] = WAITED.each_ref().map(|w| w.swap(0, Relaxed) as f64 / 1e3);
    if c.frames == 0 && shown == 0 {
        return String::new();
    }
    let card = std::mem::take(&mut *ON_CARD.lock().unwrap());
    let k = card.0.max(1) as f64;
    let screen = if shown > 0 { format!(", {:.1} to the screen (at most {longest:.0})", all / shown as f64) } else { String::new() };
    format!(
        "; from its beginning {:.1} ms to the card's end (at most {:.0}){screen}: {:.2} waited to begin ({:.2} for the card), {:.2} on its way, {:.2} in line, {} too late; the card at each {:.2} ms (at most {:.1}) and without one for {:.2}, the next one's work there for {:.2} of them",
        c.through / n,
        c.longest,
        waited / n.max(shown as f64),
        c.later / n,
        way / n,
        c.in_line / n,
        c.missed,
        card.1 / k,
        card.2,
        card.3 / k,
        card.4 / k
    )
}
