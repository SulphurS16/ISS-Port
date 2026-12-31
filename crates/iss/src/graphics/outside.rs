//! A frame rate limit from outside. RivaTuner, the graphics driver's own (the NVIDIA app's) and their like hold each picture back while it is handed to the window, until the one before has had its time.
//!
//! Held there, everything in front of it goes wrong: the window is busy for most of a frame's time, so the next frames find no image of its, are worked out and never shown, and what is put between two comes
//! at other moments than it was drawn for (a player with 60 in RivaTuner and no limit in the game, 2026-12-29: it stutters). The game's own limit has none of that, as the engine begins its frames by it.
//!
//! So a limit from outside is learned from how long the window takes for each picture, and then kept as if the player had set it in the game (`display::limit`, for the engine's frames and for how many come between
//! them), with the pictures handed over a moment before they are let go (`shift`). As long as they are held for that moment it is still there. Once some come too early for it and aren't held, it is gone, or it is
//! another one, which is learned anew.
//!
//! `limiter <pictures a second>` in a script is such a limit, for tests, `outside off` leaves it to itself, as until 0.1.0.
//!
//! (From the owner's Demon's Souls port, `crates/runtime/src/render/outside.rs`, acb2d49e. When the pictures come is this port's own, `Outside::picture`. There it went by how long the window took for the last one, and where
//! that takes 2 ms by itself, on a busy PC or under an overlay, the game stepped back from the limit for good, 58.3 a second behind one of 60, and on a very busy one it was let go of and learned anew every few seconds. Here
//! it goes by the limit's own rule, which is always the same. 2026-12-31, `local/run/lim2` to `lim8`.)

use std::collections::VecDeque;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

/// Pictures looked back over.
const PAST: usize = 16;
/// Handing a picture over takes a quarter of a millisecond as a rule, and more on some PCs (`Outside::own`). One that took so much longer than that was held by somebody (ms).
const OWN: f64 = 0.25;
const HELD: f64 = 1.25;
/// So much before it is let go each picture is to come at least (ms).
const AHEAD: f64 = 1.0;
/// By so much a picture comes sooner after the last one than the limit allows, at the most, while they come too late (ms).
const SOONER: f64 = 0.4;
/// To see whether there is a limit at all, for the first so many of so many pictures each comes earlier by so much (ms). (Where the window takes 4 ms by itself, "held for one and let go in three" and "not held at all" look
/// alike until then.)
const LOOKS: (u32, u32, f64) = (40, 480, 5.0);
/// So many pictures that went sooner than it lets them, by more than so much (ms): it isn't. (Three that didn't take one back: those that took the window long say nothing.)
const FREE: (f64, f64) = (8.0, 0.5);
/// What the last pictures tell.
struct Outside {
    /// When the window had each of them, and how long that took (ms).
    past: VecDeque<(Instant, f64)>,
    /// From one picture to the next by the limit (ms; 0: there is none), and as it was learned.
    each: f64,
    first: f64,
    /// When it let the last one go, by its own rule: at once, or `each` after the one before.
    went: Option<Instant>,
    /// So long the window takes for one that nobody holds (ms).
    own: f64,
    /// So much before the moment it can go at the earliest each picture is to be handed over, and by how much the last ones came later than that moment on average (ms).
    ahead: f64,
    late: f64,
    /// Pictures since the limit was learned, and how many of the last went sooner than it lets them.
    seen: u32,
    soon: f64,
    /// How early each of the last ones came, as many as there are from one of the game's frames to the next (ms): of those between two frames and the later one the first is the one that comes too late, if any does.
    came: VecDeque<f64>,
    /// So much later than the last ones the next ones may come (ms, below 0: sooner), and the longest step the last ones were told.
    room: f64,
    asked: f64,
}
impl Default for Outside {
    fn default() -> Outside {
        Outside { past: VecDeque::new(), each: 0.0, first: 0.0, went: None, own: OWN, ahead: AHEAD, late: 0.0, seen: 0, soon: 0.0, came: VecDeque::new(), room: 0.0, asked: 0.0 }
    }
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1e3
}
/// From `a` to `b` (ms, below 0 where `b` comes first), and `a` later by so much.
fn apart(a: Instant, b: Instant) -> f64 {
    ms(b.saturating_duration_since(a)) - ms(a.saturating_duration_since(b))
}
fn after(a: Instant, by: f64) -> Instant {
    let d = Duration::from_secs_f64(by.abs() / 1e3);
    if by < 0.0 { a.checked_sub(d).unwrap_or(a) } else { a + d }
}

impl Outside {
    /// A picture was handed over, from `began` to `ended`, one of `pictures` for each of the game's frames. Whether the limit is another one now.
    fn picture(&mut self, began: Instant, ended: Instant, pictures: u32) -> bool {
        let took = ms(ended.saturating_duration_since(began));
        let last = self.past.back().map(|p| p.0);
        // (It stood still: what was before says nothing of the pictures' step.)
        if last.is_some_and(|l| ended.saturating_duration_since(l) > Duration::from_millis(250)) {
            self.past.clear();
        }
        self.past.push_back((ended, took));
        while self.past.len() > PAST + 1 {
            self.past.pop_front();
        }
        let Some(last) = last.filter(|_| self.past.len() > 1) else { return false };
        if took < self.own {
            self.own += (took - self.own) * 0.2;
        }
        // (While one is kept, a new one is a lower one: pictures that come as late as they were told to say nothing. Without this a window that takes 4 ms for each looks like a limit, the game steps back from it, the next
        // pictures come later, which looks like a lower one, and so on: 74 pictures a second instead of 200.)
        if let Some(each) = self.learned().filter(|e| *e > self.asked * 1.03) {
            *self = Outside { past: std::mem::take(&mut self.past), each, first: each, own: self.own, went: Some(after(ended, -self.own)), asked: each, ..Default::default() };
            return true;
        }
        if self.each == 0.0 {
            return false;
        }
        // **When it can go at the earliest** follows from the limit's own rule, whatever the window takes for each: on a busy PC several in a row take long. What is seen puts that right, by very little where one took
        // longer, which says next to nothing, and by a good part where one went sooner than it could have. The limit's step the same way.
        let due = after(self.went.unwrap_or(last), self.each);
        let early = apart(began, due);
        let went = due.max(began);
        let off = apart(went, ended) - self.own;
        let (moment, step) = if off < 0.0 { (off * 0.3, off.max(-1.0) * 0.05) } else { (off.min(2.0) * 0.02, off.min(2.0) * 0.002) };
        self.went = Some(after(went, moment));
        self.each = (self.each + step).min(self.first * 1.01);
        self.seen += 1;
        self.soon = (self.soon + if off < -FREE.1 { 1.0 } else { -1.0 / 3.0 }).max(0.0);
        if self.soon >= FREE.0 {
            // (What it took for the quickest of these it takes by itself. Others may be held by a higher limit that is there now.)
            *self = Outside { own: self.past.iter().rev().take(FREE.0 as usize).map(|p| p.1).fold(f64::MAX, f64::min), ..Default::default() };
            return true;
        }
        // **How much earlier** follows from what is lost: a limit counts from the picture before, so what one comes too late every later one is late. As long as they are, the next ones come earlier, and slowly less so
        // once none is. (Where the game itself is slower than the limit nothing would help.)
        let late = (-early).max(0.0);
        if late < self.each * 0.2 {
            self.late += (late - self.late) * 0.25;
            if self.late > 0.02 {
                self.ahead += 0.15 * self.late;
            }
        }
        self.ahead = (self.ahead * 0.998).min(self.each * 0.4).max(AHEAD);
        let ahead = self.ahead + if self.seen % LOOKS.1 < LOOKS.0 { LOOKS.2 } else { 0.0 };
        self.came.push_back(early);
        while self.came.len() > pictures.max(1) as usize {
            self.came.pop_front();
        }
        self.room = self.came.iter().fold(f64::MAX, |a, c| a.min(*c)) - ahead;
        self.asked = (self.asked * 0.99).max(self.each);
        false
    }
    /// By how much the engine's next frame comes later than the limit's step (ms, below 0: sooner), with so many pictures for each. `told`: by how much later those that weren't seen yet come than the last that was, by
    /// what they were told. (Without that every picture on its way is told the same once more: with pictures between the frames they came 0.2 ms before their moment, then 8.3, then one was missing. `local/run/lim11`.)
    fn by(&mut self, told: f64, pictures: u32) -> f64 {
        let n = pictures.max(1) as f64;
        let by = ((self.room - told) * 0.5).max(-SOONER * n).min(self.each * n * 0.25);
        self.asked = self.asked.max(self.each + by / n);
        by
    }
    /// The step in which the last pictures were let go, where three in four were held, and let go evenly. (Everything else that takes the window long comes at random. The game's frames pile up behind a limit it doesn't
    /// know of, so each is held for most of the step.)
    fn learned(&self) -> Option<f64> {
        if self.past.len() <= PAST {
            return None;
        }
        let mut gaps: Vec<f64> = self.past.iter().zip(self.past.iter().skip(1)).map(|(a, b)| ms(b.0.saturating_duration_since(a.0))).collect();
        gaps.sort_by(f64::total_cmp);
        let middle = gaps[gaps.len() / 2];
        gaps.retain(|g| (g - middle).abs() <= 0.04 * middle + 0.1);
        let held = self.past.iter().skip(1).filter(|p| p.1 >= (self.own + HELD).max(middle * 0.5)).count();
        // (The middle half of them: one that took the window long shifts two.)
        let l = &gaps[gaps.len() / 4..gaps.len() - gaps.len() / 4];
        (held * 4 >= PAST * 3 && gaps.len() * 4 >= PAST * 3 && (1.8..=110.0).contains(&middle)).then(|| l.iter().sum::<f64>() / l.len() as f64)
    }
}

static STATE: Mutex<Option<Outside>> = Mutex::new(None);
/// The limit's step as it is kept (ns; 0: none), by how much more the next frame waits once (ns); limits learned, and given up.
static EACH: AtomicU64 = AtomicU64::new(0);
static ONCE: AtomicI64 = AtomicI64::new(0);
static COUNTS: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
/// By how much later all frames so far came than the limit's steps (ns): what the next one is told, and the sum up to the last one, and up to the last whose picture the window has taken.
static NEXT: AtomicI64 = AtomicI64::new(0);
static TOLD: AtomicI64 = AtomicI64::new(0);
static SEEN: AtomicI64 = AtomicI64::new(0);
/// To compare: whether one is learned at all.
pub static LEARNS: AtomicBool = AtomicBool::new(true);

/// The time from one picture to the next by a limit from outside.
pub fn each() -> Option<Duration> {
    Some(Duration::from_nanos(EACH.load(Relaxed))).filter(|e| !e.is_zero())
}
/// The same as pictures a second. (To a tenth: `between` begins to count anew with another limit.)
pub fn rate() -> Option<f64> {
    each().map(|e| (10.0 / e.as_secs_f64()).round() / 10.0)
}

/// What the frames were told so far, kept with each picture as it is drawn. (`handed`)
pub fn told() -> i64 {
    TOLD.load(Relaxed)
}

/// The window has taken a picture, from `began` to `ended`. `waits`: it keeps each for a refresh of the display (V-Sync). `told`: as its frame was told.
pub fn handed(began: Instant, ended: Instant, waits: bool, told: i64) {
    SEEN.store(told, Relaxed);
    if !LEARNS.load(Relaxed) || crate::packages::hurries() {
        if EACH.swap(0, Relaxed) != 0 {
            *STATE.lock().unwrap() = None;
        }
        return;
    }
    let mut g = STATE.lock().unwrap();
    let s = g.get_or_insert_default();
    let other = s.picture(began, ended, super::between::pictures());
    let kept = EACH.load(Relaxed) as f64 / 1e6;
    if other || (s.each - kept).abs() > 0.002 * kept {
        EACH.store((s.each * 1e6) as u64, Relaxed);
    }
    if !other {
        return;
    }
    let learned = s.each > 0.0;
    // (With V-Sync it may be the window's own line of pictures that is full. It runs empty while the next one waits, and then nothing is held any more.)
    ONCE.store(if learned && waits { (s.each * 2e6) as i64 } else { 0 }, Relaxed);
    if COUNTS[!learned as usize].fetch_add(1, Relaxed) < 40 {
        match rate() {
            Some(r) => crate::say!("something outside the game holds its pictures to {r} a second (RivaTuner, the graphics driver's limit or the like): kept as if it were the game's own limit"),
            None => crate::say!("nothing outside holds the pictures any more"),
        }
    }
}

/// By how much the engine's next frame comes sooner or later than the limit's step after the last (ns), with `share` pictures for each of its frames.
pub fn shift(share: u32) -> i64 {
    let by = match STATE.lock().unwrap().as_mut() {
        Some(s) if s.each > 0.0 => (s.by((TOLD.load(Relaxed) - SEEN.load(Relaxed)) as f64 / 1e6, share) * 1e6) as i64,
        _ => 0,
    };
    NEXT.store(by, Relaxed);
    by + ONCE.load(Relaxed)
}
/// The engine's frame that waited for it is shown, and the next one begins.
pub fn flipped() {
    ONCE.store(0, Relaxed);
    TOLD.fetch_add(NEXT.swap(0, Relaxed), Relaxed);
}

// --- For tests -----------------------------------------------------------------------------------------------------------------

static TEST: AtomicU64 = AtomicU64::new(0);
/// `limiter <pictures a second>` (0: none).
pub fn test(rate: f64) {
    TEST.store(if rate > 0.0 { (1e9 / rate) as u64 } else { 0 }, Relaxed);
}
/// Holds the picture that is being handed over as such programs do: until so long after the last one. (Asked where the window's own call is.)
pub fn hold() {
    let each = Duration::from_nanos(TEST.load(Relaxed));
    if each.is_zero() {
        return;
    }
    static LAST: Mutex<Option<Instant>> = Mutex::new(None);
    let mut l = LAST.lock().unwrap();
    let due = l.map(|l| l + each).filter(|d| *d > Instant::now());
    if let Some(d) = due {
        sys::time::sleep_until(d);
    }
    *l = Some(due.unwrap_or_else(Instant::now));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A game that keeps to what is learned here, behind a limit that counts from the last picture it let go.
    struct Play {
        s: Outside,
        /// The window has taken the last picture, and the limit had let it go then.
        now: Instant,
        gone: Instant,
        /// The last frame, by the game's line.
        line: Instant,
        /// What handing one over takes by itself, how much the drawing and that are off, at random (ms), and how often five in a row take up to 8 ms more, as on a PC with too much to do.
        call: f64,
        off: (f64, f64, f64),
        busy: u32,
        /// Pictures from one frame to the next.
        pictures: u32,
        /// How often another limit was learned, or none, in the last half.
        turns: u32,
        /// Whether anything is learned at all. (What a busy PC costs the game by itself.)
        learns: bool,
        /// Frames whose pictures the window hasn't yet: when, and what all up to them were told; the same for the last one it has.
        on_the_way: VecDeque<(Instant, f64)>,
        told: f64,
        seen: f64,
        dice: u32,
    }
    fn step(x: f64) -> Duration {
        Duration::from_secs_f64(x.max(0.0) / 1e3)
    }
    impl Play {
        fn new(call: f64, off: (f64, f64, f64), pictures: u32) -> Play {
            let now = Instant::now() + Duration::from_secs(1);
            Play { s: Outside::default(), now, gone: now, line: now, call, off, busy: 0, pictures, turns: 0, learns: true, on_the_way: VecDeque::new(), told: 0.0, seen: 0.0, dice: 1 }
        }
        fn roll(&mut self) -> f64 {
            self.dice = self.dice.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (self.dice >> 8) as f64 / (1 << 24) as f64
        }
        /// One frame, `own` ms after the last at the soonest, and the pictures of the one two before it, behind a limit of so many ms: how long that held them.
        fn frame(&mut self, own: f64, limit: f64) -> f64 {
            let n = self.pictures;
            let by = if self.s.each > 0.0 { self.s.by(self.told - self.seen, n) } else { 0.0 };
            self.line += step(own.max(if self.s.each > 0.0 { self.s.each * n as f64 + by } else { 0.0 }));
            // (There is room for so many pictures only.)
            self.line = self.line.max(self.now.checked_sub(step(8.0)).unwrap());
            self.told += by;
            self.on_the_way.push_back((self.line, self.told));
            let mut held = 0.0;
            if self.on_the_way.len() > 2 {
                let (line, told) = self.on_the_way.pop_front().unwrap();
                let ready = line + step(8.0 + self.roll() * self.off.0);
                for k in 0..n {
                    self.busy = if self.roll() < self.off.2 { 5 } else { self.busy.saturating_sub(1) };
                    let more = self.roll() * self.off.1 + if self.busy > 0 { self.roll() * 8.0 } else { 0.0 };
                    let began = (ready + step(0.3 * k as f64)).max(self.now);
                    self.gone = if limit > 0.0 { began.max(self.gone + step(limit)) } else { began };
                    if k == 0 {
                        held = ms(self.gone - began);
                    }
                    self.now = self.gone + step(self.call + more);
                    if self.learns && self.s.picture(began, self.now, n) {
                        self.turns += 1;
                    }
                    self.seen = told;
                }
            }
            held
        }
        /// So many pictures: how long the limit held each frame's first in the last half, and the pictures a second.
        fn go(&mut self, n: usize, own: f64, limit: f64) -> (f64, f64) {
            let half = n / self.pictures as usize / 2;
            (0..half).for_each(|_| _ = self.frame(own, limit));
            let from = self.now;
            self.turns = 0;
            let held: f64 = (0..half).map(|_| self.frame(own, limit)).sum();
            (held / half as f64, half as f64 * self.pictures as f64 * 1e3 / ms(self.now - from))
        }
    }

    #[test]
    fn a_limit_from_outside_is_kept_as_ones_own() {
        // Handing a picture over takes a moment, or as long as on a PC with much else to do, or now and then very long; the frames come evenly, or not quite; with pictures between them and without.
        let kinds = [(0.25, (0.0, 0.0, 0.0)), (0.25, (0.5, 0.05, 0.0)), (0.25, (1.0, 0.3, 0.05)), (2.0, (0.0, 0.0, 0.0)), (2.0, (0.5, 0.8, 0.0)), (4.0, (0.5, 0.8, 0.0))];
        for ((call, off), pictures) in kinds.into_iter().flat_map(|k| [1, 2, 4].map(|n| (k, n))) {
            let mut p = Play::new(call, off, pictures);
            let n = pictures as f64;
            // (What the window takes very long for costs the game something by itself. One that takes a good part of every frame looks so much like a limit that finding out costs a little too.)
            let lost = 0.012 + off.2 * 0.3 + if call > 3.0 { 0.04 } else if call > 1.0 { 0.015 } else { 0.0 };
            let alone = |own: f64| Play { learns: false, ..Play::new(call, off, pictures) }.go(4000, own, 0.0).1;
            let near = |rate: f64, own: f64| (rate / alone(own) - 1.0).abs() < lost + off.2 * 0.4;
            // Nobody holds anything: nothing is learned, or nothing is lost by it. (Where the window takes long by itself it may look like it at first. It is given up as soon as the game could be faster.)
            p.go(600, 7.0 * n, 0.0);
            let (_, rate) = p.go(600, 7.0 * n, 0.0);
            assert!(near(rate, 7.0 * n) && (p.s.each == 0.0 || call > 1.0), "{call} {off:?} {pictures}: {} {rate}", p.s.each);
            p.go(100, 5.0 * n, 0.0);
            let (_, rate) = p.go(600, 5.0 * n, 0.0);
            assert!(near(rate, 5.0 * n), "{call} {off:?} {pictures}: {} {rate}", p.s.each);
            // Limits, one after the other: soon every picture comes a moment before it is let go, and next to none is lost. A place where the game is slower than that changes nothing, and it holds again after.
            for (limit, own) in [(60.0, 7.0), (144.0, 5.0), (30.0, 5.0), (90.0, 5.0)] {
                for slower in [false, true] {
                    if slower {
                        p.go(100, 1.3e3 * n / limit, 1e3 / limit);
                    } else {
                        // (A higher one than before may show only at the next look, where the window takes long by itself.)
                        p.go(LOOKS.1 as usize + 100, own * n, 1e3 / limit);
                    }
                    let (held, rate) = p.go(1200, own * n, 1e3 / limit);
                    let what = format!("{call} {off:?} {pictures}, {limit} {slower}: held {held}, {rate} a second, {} times another, {}", p.turns, p.s.each);
                    assert!(held < 4.0 && (rate / limit - 1.0).abs() < lost, "{what}");
                    assert!(p.turns <= if call > 1.0 { 2 } else { 0 }, "{what}");
                    assert!((p.s.each * limit / 1e3 - 1.0).abs() < if call > 1.0 { 0.025 } else { 0.01 }, "{what}");
                }
            }
            p.go(LOOKS.1 as usize + 100, 7.0 * n, 0.0);
            let (_, rate) = p.go(800, 7.0 * n, 0.0);
            assert!(near(rate, 7.0 * n), "{call} {off:?} {pictures}: {} {rate} of {}", p.s.each, alone(7.0 * n));
        }
    }

    #[test]
    fn what_takes_long_at_random_is_no_limit() {
        // Every other picture held, and pictures that take long at other times each.
        let mut s = Outside::default();
        let mut t = Instant::now();
        for k in 0..400u32 {
            let took = if k % 2 == 0 { 9.0 } else { 0.2 };
            let ended = t + Duration::from_secs_f64((took + (k * 7 % 5) as f64) / 1e3);
            assert!(!s.picture(t + Duration::from_secs_f64((k * 7 % 5) as f64 / 1e3), ended, 1));
            t = ended;
        }
        assert_eq!(s.each, 0.0);
    }
}
