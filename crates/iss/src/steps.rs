//! Finds what in the game goes on by the frame instead of by time (test command `steps`).
//!
//! The game's clock goes by real time, but wherever its code adds a fixed amount each frame, that thing runs faster the more frames
//! there are. This finds it by measuring: standing at one place, every number in the game's memory that goes on steadily is followed
//! at a low and then at a high frame rate, and sorted by whether it keeps its pace by the second or by the frame. `writes <place>` then
//! names the code that writes one.
//!
//! The rates are pretended: each frame lasts exactly so long for the game's clock however long it really took (`pretend`), so the
//! search doesn't depend on what the card manages while other programs use it.
//!
//! What it can't see: things that ease towards something (they stand still once there), and what isn't a number that grows.
//!
//! After the owner's Bloodborne port (`crates/runtime/src/steps.rs` there, the owner's own work), made to fit this game.

use crate::say;
use host::ours;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering::*};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

/// Work for the end of each frame, until it says it is done.
type Job = Box<dyn FnMut() -> bool + Send>;
static JOB: Mutex<Option<Job>> = Mutex::new(None);
static DONE: Condvar = Condvar::new();
static WAITING: AtomicBool = AtomicBool::new(false);
/// Frames that ended while a job was there.
static COUNT: AtomicUsize = AtomicUsize::new(0);

/// How long each frame lasts for the game's clock, as the bits of a float in seconds; 0: as long as it really took.
static PRETEND: AtomicU32 = AtomicU32::new(0);

/// The end of a frame, on the game's main thread.
pub fn frame() {
    if !WAITING.load(Acquire) {
        return;
    }
    COUNT.fetch_add(1, Relaxed);
    let mut g = JOB.lock().unwrap();
    if g.as_mut().is_some_and(|j| j()) {
        *g = None;
        WAITING.store(false, Release);
        DONE.notify_all();
    }
}

fn at_frames(job: Job) -> Result<(), String> {
    let mut g = JOB.lock().unwrap();
    *g = Some(job);
    WAITING.store(true, Release);
    let mut seen = COUNT.load(Relaxed);
    while g.is_some() {
        let (next, t) = DONE.wait_timeout(g, Duration::from_secs(60)).unwrap();
        g = next;
        if t.timed_out() && std::mem::replace(&mut seen, COUNT.load(Relaxed)) == COUNT.load(Relaxed) {
            *g = None;
            WAITING.store(false, Release);
            return Err("the game makes no frames".into());
        }
    }
    Ok(())
}

fn frames_pass(n: u32) -> Result<(), String> {
    let mut left = n;
    at_frames(Box::new(move || {
        left = left.saturating_sub(1);
        left == 0
    }))
}

/// The rate pretended now, if any.
pub fn pretended() -> Option<f32> {
    let p = PRETEND.load(Acquire);
    (p != 0).then(|| 1.0 / f32::from_bits(p))
}
/// Frames that jump about, in milliseconds: a fast PC that others hold up. One after another, again and again.
const JUMPING: [f32; 30] = [2.2, 2.4, 2.2, 4.0, 12.0, 3.0, 3.0, 33.0, 2.2, 6.0, 6.0, 5.0, 17.0, 2.2, 9.0, 2.5, 2.5, 25.0, 4.0, 4.0, 4.0, 4.0, 14.0, 2.2, 3.0, 8.0, 40.0, 2.2, 2.2, 2.2];
static UNEVEN: AtomicBool = AtomicBool::new(false);
/// Each frame lasts as long as the next of those for the game from now on. (`pretended`: their mean rate, 131 a second.)
pub fn uneven() {
    UNEVEN.store(true, Release);
    PRETEND.store((JUMPING.iter().sum::<f32>() / JUMPING.len() as f32 / 1e3).to_bits(), Release);
}
/// Each frame lasts `1/rate` s for the game from now on; 0: as long as it takes.
pub fn pretend(rate: u32) {
    UNEVEN.store(false, Release);
    PRETEND.store(if rate == 0 { 0 } else { (1.0 / rate.clamp(15, 2000) as f32).to_bits() }, Release);
}

ours! {
    spend(also): 0x3dd680, fn(f32, usize) -> f32, spend_;
    juice_of(also): 0x2e5860, fn(usize) -> f32, juice_of_;
}
/// A power source is asked how much it holds (test runs): the first ones go into the log with where they stand, and the last
/// one is `source` for places (`docs/ENGINE.md`, power sources and reserves).
fn juice_of(source: usize) -> f32 {
    let j = own::juice_of()(source);
    SOURCE.store(source, std::sync::atomic::Ordering::Relaxed);
    static SAID: std::sync::Mutex<Vec<usize>> = std::sync::Mutex::new(Vec::new());
    let mut l = SAID.lock().unwrap();
    if !l.contains(&source) && l.len() < 40 {
        l.push(source);
        // SAFETY: the game's own power source, handed over just now; its place at +0x120, full at +0x4ec.
        let (p, full) = unsafe { (((source + 0x120) as *const [f32; 3]).read_unaligned(), ((source + 0x4ec) as *const f32).read()) };
        crate::say!("a power source at {source:#x}: {j} of {full}, standing at {} {} {}", p[0], p[1], p[2]);
    }
    j
}
/// The power source last asked about, for test scripts (`source` in a place).
pub static SOURCE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
/// The reserve last spent from, for test scripts (`reserve` in a place).
pub static RESERVE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
/// A power's reserve is spent from (test runs): which one, how much, what is left of how much (`docs/ENGINE.md`, power sources
/// and reserves). The first ones of each reserve go into the log.
fn spend(amount: f32, entry: usize) -> f32 {
    // SAFETY: the reserve's entry the game hands over; its definition stands at +0x28.
    let (before, full) = unsafe { (((entry + 0x40) as *const f32).read(), (*((entry + 0x28) as *const *const u8)).is_null().then_some(0.0).unwrap_or_else(|| ((*((entry + 0x28) as *const usize) + 0x2c) as *const f32).read())) };
    let r = own::spend()(amount, entry);
    RESERVE.store(entry, std::sync::atomic::Ordering::Relaxed);
    static SAID: std::sync::Mutex<Vec<(usize, u32)>> = std::sync::Mutex::new(Vec::new());
    let mut l = SAID.lock().unwrap();
    let n = match l.iter_mut().find(|x| x.0 == entry) {
        Some(x) => {
            x.1 += 1;
            x.1
        }
        None => {
            l.push((entry, 1));
            1
        }
    };
    if n <= 12 || n % 50 == 0 {
        // SAFETY: as above.
        let after = unsafe { ((entry + 0x40) as *const f32).read() };
        crate::say!("spent {amount} of the reserve at {entry:#x} ({n}): {before} to {after}, full {full}");
    }
    r
}
host::for_game! {
    fn spend_(amount: f32, entry: usize) -> f32 {
        spend(amount, entry)
    }
    fn juice_of_(source: usize) -> f32 {
        juice_of(source)
    }
}
/// Before the game's clock is updated (0x12a160, `ticks.rs`): its step is the counter's distance from its last reading (+0x1b0);
/// pretending puts that reading so far back. Whether it does.
pub fn pretending(clock: *mut u8) -> bool {
    let p = PRETEND.load(Acquire);
    if p != 0 {
        static AT: AtomicUsize = AtomicUsize::new(0);
        let long = if UNEVEN.load(Acquire) { JUMPING[AT.fetch_add(1, Relaxed) % JUMPING.len()] / 1e3 } else { f32::from_bits(p) };
        let back = (long as f64 * sys::counter_frequency() as f64) as u64;
        // SAFETY: the clock's own object, which the game's update is handed each frame.
        unsafe { (clock.add(0x1b0) as *mut u64).write(sys::counter().wrapping_sub(back)) };
    }
    p != 0
}

/// The ways to read eight bytes as numbers.
const KINDS: [&str; 6] = ["f32", "f32", "f64", "i32", "i32", "i64"];
const KIND_AT: [u64; 6] = [0, 4, 0, 0, 4, 0];

fn value(kind: usize, v: u64) -> f64 {
    let half = (v >> (KIND_AT[kind] * 8)) as u32;
    match kind {
        0 | 1 => f32::from_bits(half) as f64,
        2 => f64::from_bits(v),
        3 | 4 => half as i32 as f64,
        _ => v as i64 as f64,
    }
}

/// From `a` to `b` in one reading; none when these don't look like such numbers, or it stood still.
fn step(kind: usize, a: u64, b: u64) -> Option<f64> {
    let (x, y) = (value(kind, a), value(kind, b));
    let d = y - x;
    let fits = |v: f64, lo: f64, hi: f64| v == 0.0 || (lo..hi).contains(&v.abs());
    let ok = match kind {
        0 | 1 => fits(x, 1e-7, 1e9) && fits(y, 1e-7, 1e9),
        2 => fits(x, 1e-9, 1e13) && fits(y, 1e-9, 1e13),
        _ => d.abs() <= 1e9,
    };
    (ok && d != 0.0).then_some(d)
}

/// The memory to look through: all that may be written, but the blocks the game fills for the card, in pieces.
fn spans() -> Vec<(u64, usize)> {
    let mut blocks = crate::memory::BLOCKS.lock().unwrap().clone();
    blocks.push(crate::graphics::placement::frames_block());
    let mut out = Vec::new();
    for (a, n) in sys::memory::writable() {
        if blocks.iter().any(|&(b, m)| a < b + m && b < a + n) {
            continue;
        }
        let (mut p, to) = (a, a + n);
        while p < to {
            let k = (to - p).min(4 << 20);
            out.push((p as u64, k));
            p += k;
        }
    }
    out
}

/// `f` for each of `n` pieces of work on several threads; what each gives, in no order.
fn spread<R: Send>(n: usize, f: impl Fn(usize) -> Vec<R> + Sync) -> Vec<R> {
    let next = AtomicUsize::new(0);
    let threads = std::thread::available_parallelism().map_or(4, |x| x.get()).min(16);
    std::thread::scope(|s| {
        let l: Vec<_> = (0..threads)
            .map(|_| {
                s.spawn(|| {
                    let mut out = Vec::new();
                    loop {
                        let i = next.fetch_add(1, Relaxed);
                        if i >= n {
                            return out;
                        }
                        out.extend(f(i));
                    }
                })
            })
            .collect();
        l.into_iter().flat_map(|h| h.join().unwrap()).collect()
    })
}

/// A piece of memory as eight-byte words, as it is now; none if it was given back meanwhile (other threads, ours and the driver's,
/// take and give back memory while the game's main thread stands here; others writing only blurs a number).
fn words(at: u64, bytes: usize) -> Option<Vec<u64>> {
    let mut b = vec![0u8; bytes & !7];
    sys::memory::peek(at as usize, &mut b).then(|| b.chunks_exact(8).map(|w| u64::from_le_bytes(w.try_into().unwrap())).collect())
}
/// Eight bytes at each place (in rising order), read a page at a time; none where the page is gone.
fn now_all(at: &[u64]) -> Vec<Option<u64>> {
    let mut out = Vec::with_capacity(at.len());
    let mut page: Option<(u64, Option<Vec<u64>>)> = None;
    for &a in at {
        let p = a & !0xfff;
        if page.as_ref().is_none_or(|x| x.0 != p) {
            page = Some((p, words(p, 0x1000)));
        }
        out.push(page.as_ref().and_then(|x| x.1.as_ref()).map(|w| w[((a - p) / 8) as usize]));
    }
    out
}

/// Eight bytes that change, and the readings in which they go on steadily so far.
#[derive(Clone, Copy)]
struct Unit {
    at: u64,
    last: u64,
    step: [f32; 6],
    alive: u8,
}

/// Everything that goes on in one direction by about the same amount, frame after frame.
fn going_on() -> Result<Vec<Unit>, String> {
    enum Stage {
        Copy,
        Compare(Vec<(u64, Vec<u64>)>),
        Narrow(Vec<Unit>, u32),
    }
    let found = Arc::new(Mutex::new(Vec::new()));
    let out = found.clone();
    let mut stage = Stage::Copy;
    at_frames(Box::new(move || {
        let t = std::time::Instant::now();
        match &mut stage {
            Stage::Copy => {
                let l = spans();
                let bytes: usize = l.iter().map(|s| s.1).sum();
                let c = spread(l.len(), |i| words(l[i].0, l[i].1).map(|w| (l[i].0, w)).into_iter().collect());
                say!("steps: {} MB looked through in {:.0} ms", bytes >> 20, t.elapsed().as_secs_f64() * 1e3);
                stage = Stage::Compare(c);
            }
            Stage::Compare(c) => {
                let c = std::mem::take(c);
                let mut l = spread(c.len(), |i| {
                    let (at, old) = &c[i];
                    let mut l = Vec::new();
                    let Some(new) = words(*at, old.len() * 8) else { return l };
                    for (k, (&a, &b)) in old.iter().zip(&new).enumerate() {
                        let at = at + k as u64 * 8;
                        if a != b {
                            let mut u = Unit { at, last: b, step: [0.0; 6], alive: 0 };
                            for k in 0..6 {
                                if let Some(d) = step(k, a, b) {
                                    u.step[k] = d as f32;
                                    u.alive |= 1 << k;
                                }
                            }
                            if u.alive != 0 {
                                l.push(u);
                            }
                        }
                    }
                    l
                });
                l.sort_unstable_by_key(|u| u.at);
                say!("steps: {} numbers changed in a frame", l.len());
                stage = Stage::Narrow(l, 0);
            }
            Stage::Narrow(l, n) => {
                let parts = l.len().div_ceil(1 << 16);
                let kept = spread(parts, |p| {
                    let mut kept = Vec::new();
                    let part = &l[p << 16..((p + 1) << 16).min(l.len())];
                    let values = now_all(&part.iter().map(|u| u.at).collect::<Vec<_>>());
                    for (u, b) in part.iter().zip(values) {
                        let mut u = *u;
                        let Some(b) = b else { continue };
                        for k in 0..6 {
                            if u.alive >> k & 1 != 0 {
                                match step(k, u.last, b) {
                                    Some(d) if (0.3..3.4).contains(&(d as f32 / u.step[k])) => u.step[k] = d as f32,
                                    _ => u.alive &= !(1 << k),
                                }
                            }
                        }
                        u.last = b;
                        if u.alive != 0 {
                            kept.push(u);
                        }
                    }
                    kept
                });
                *l = kept;
                l.sort_unstable_by_key(|u| u.at);
                *n += 1;
                if *n == 8 {
                    say!("steps: {} of them go on steadily", l.len());
                    *out.lock().unwrap() = std::mem::take(l);
                    return true;
                }
            }
        }
        false
    }))?;
    Ok(std::mem::take(&mut *found.lock().unwrap()))
}

/// The numbers' values at the end of each of `frames` frames.
fn follow(at: &[u64], frames: usize) -> Result<Vec<u64>, String> {
    let found = Arc::new(Mutex::new(Vec::with_capacity(at.len() * (frames + 1))));
    let (out, at, n) = (found.clone(), at.to_vec(), at.len());
    at_frames(Box::new(move || {
        let mut g = out.lock().unwrap();
        // (What is gone reads as zero: it stands still from there on, and has no usual step.)
        g.extend(now_all(&at).into_iter().map(|v| v.unwrap_or(0)));
        g.len() >= n * (frames + 1)
    }))?;
    Ok(std::mem::take(&mut *found.lock().unwrap()))
}

/// The usual step of one number in one reading; none when it has no usual one.
fn usual(values: &[u64], n: usize, i: usize, kind: usize) -> Option<f64> {
    let rows = values.len() / n;
    let mut d: Vec<f64> = (1..rows).map(|r| value(kind, values[r * n + i]) - value(kind, values[(r - 1) * n + i])).collect();
    d.sort_by(f64::total_cmp);
    let m = d[d.len() / 2];
    if m == 0.0 || !m.is_finite() {
        return None;
    }
    // (Not every float can be met exactly.)
    let last = value(kind, values[(rows - 1) * n + i]);
    let grain = if kind < 2 { last.abs() * 1.2e-7 } else { 0.0 };
    let near = d.iter().filter(|x| (**x - m).abs() <= m.abs() * 0.12 + grain).count();
    (near * 10 >= d.len() * 6).then_some(m)
}

/// How far a number went a frame on average, from its first reading to its last.
fn mean(values: &[u64], n: usize, i: usize, kind: usize) -> f64 {
    let rows = values.len() / n;
    (value(kind, values[(rows - 1) * n + i]) - value(kind, values[i])) / (rows - 1) as f64
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
enum Pace {
    Frame,
    /// Moves only on some frames, as far each frame on average at both rates.
    FrameInSteps,
    /// Moves at the low rate and not at all at the high one: what it adds may be lost to rounding there.
    Still,
    Neither,
    /// Moves only on some frames, but keeps pace with time on average (as what is looked after less often far away).
    TimeInSteps,
    Time,
}

/// A number followed at both rates: its steps a frame there.
struct Found {
    at: u64,
    kind: usize,
    value: f64,
    low: f64,
    high: f64,
}

/// Numbers found by how they change (`find start`, then `find fell|rose|same|changed`): first a copy of the memory as it was, then
/// the places left with their last value.
enum Seen {
    Copy(Vec<(u64, Vec<u64>)>),
    /// Place (bit 0: read as a whole number), last value's bits.
    Left(Vec<(u64, u32)>),
}
static FIND: Mutex<Option<Seen>> = Mutex::new(None);

/// Finds a number by how it changes, between two of the game's frames. `start`: a copy of the game's memory (but the card's blocks);
/// then each step keeps the floats that fell, rose, stayed or changed since the last (none that are zero). Tells how many are left,
/// and the first few with their values.
pub fn find(how: &str) -> Result<(), String> {
    // (`near <number>...`: floats within 2 % of one of them, either sign; `near %5 <number>...` within 5 %.)
    let (within, near): (f64, Vec<f64>) = match how.strip_prefix("near") {
        Some(l) => {
            let w: Vec<&str> = l.split_whitespace().collect();
            let within = w.first().and_then(|x| x.strip_prefix('%')).and_then(|x| x.parse::<f64>().ok()).map_or(0.02, |p| p / 100.0);
            (within, w.iter().filter_map(|x| x.parse::<f64>().ok()).map(f64::abs).collect())
        }
        None => (0.02, Vec::new()),
    };
    let how = if near.is_empty() { how.to_string() } else { "near".to_string() };
    let told = Arc::new(Mutex::new(String::new()));
    let out = told.clone();
    at_frames(Box::new(move || {
        // (As floats of a plausible size, and as whole numbers from 1 to a million.)
        let value = |bits: u32, whole: bool| if whole { Some(bits as i32 as f64).filter(|v| (1.0..1e6).contains(v)) } else { Some(f32::from_bits(bits)).filter(|v| v.is_finite() && (1e-3..1e6).contains(&v.abs())).map(|v| v as f64) };
        let kept = |old: u32, new: u32, whole: bool| {
            let (Some(a), Some(b)) = (value(old, whole), value(new, whole)) else { return false };
            match how.as_str() {
                "fell" => b < a,
                "rose" => b > a,
                "same" => b == a,
                "near" => !whole && near.iter().any(|n| (b.abs() - n).abs() <= n * within),
                _ => b != a,
            }
        };
        let mut g = FIND.lock().unwrap();
        if how == "start" {
            let l = spans();
            let c = spread(l.len(), |i| words(l[i].0, l[i].1).map(|w| (l[i].0, w)).into_iter().collect());
            *out.lock().unwrap() = format!("{} MB kept to compare with", c.iter().map(|x| x.1.len() * 8).sum::<usize>() >> 20);
            *g = Some(Seen::Copy(c));
            return true;
        }
        let left: Vec<(u64, u32)> = match g.take() {
            None => {
                *out.lock().unwrap() = "find start first".into();
                return true;
            }
            Some(Seen::Copy(c)) => spread(c.len(), |i| {
                let (at, old) = &c[i];
                let Some(new) = words(*at, old.len() * 8) else { return vec![] };
                let mut l = Vec::new();
                for (k, (o, n)) in old.iter().zip(&new).enumerate() {
                    for half in 0..2 {
                        let (a, b) = ((o >> (32 * half)) as u32, (n >> (32 * half)) as u32);
                        for whole in [false, true] {
                            if kept(a, b, whole) {
                                l.push((at + k as u64 * 8 + half * 4 + whole as u64, b));
                            }
                        }
                    }
                }
                l
            }),
            Some(Seen::Left(mut before)) => {
                before.sort_unstable_by_key(|x| x.0);
                let now = now_all(&before.iter().map(|x| x.0 & !7).collect::<Vec<_>>());
                before
                    .into_iter()
                    .zip(now)
                    .filter_map(|((a, old), w)| {
                        let v = (w? >> (8 * (a & 4))) as u32;
                        kept(old, v, a & 1 != 0).then_some((a, v))
                    })
                    .collect()
            }
        };
        let base = host::base() as u64;
        let shown = |a: u64, v: u32| if a & 1 != 0 { format!("{}", v as i32) } else { format!("{}", f32::from_bits(v)) };
        let some: Vec<String> = left.iter().take(24).map(|&(a, v)| { let p = a & !1; if (base..base + 0x900_0000).contains(&p) { format!("+{:x}={}", p - base, shown(a, v)) } else { format!("{p:x}={}", shown(a, v)) } }).collect();
        *out.lock().unwrap() = format!("{} numbers left: {}", left.len(), some.join(" "));
        // (When few are left, all of them into `<own folder>/find.txt`.)
        if left.len() <= 5000 {
            let all: Vec<String> = left.iter().map(|&(a, v)| { let p = a & !1; if (base..base + 0x900_0000).contains(&p) { format!("+{:x}={}", p - base, shown(a, v)) } else { format!("{p:x}={}", shown(a, v)) } }).collect();
            let _ = std::fs::write(crate::places::get().own.join("find.txt"), all.join("\n"));
        }
        *g = Some(Seen::Left(left));
        true
    }))?;
    say!("find: {}", told.lock().unwrap());
    Ok(())
}

/// The objects the last `objects` found, the nearest to the hero first.
pub static FOUND: Mutex<Vec<u64>> = Mutex::new(Vec::new());

/// Where a number of eight bytes stands in the game's memory, and what lies around it (`around <number> <bytes to each side>`): in a script's code the names
/// of what it calls there. Into `<own folder>/around-<number>.txt`.
pub fn around(number: u64, side: usize) -> Result<(), String> {
    let told = Arc::new(Mutex::new(String::new()));
    let out = told.clone();
    at_frames(Box::new(move || {
        let l = spans();
        let found: Vec<u64> = spread(l.len(), |i| {
            let (at, n) = l[i];
            words(at, n).map_or(vec![], |w| w.iter().enumerate().filter(|x| *x.1 == number).map(|(k, _)| at + k as u64 * 8).collect())
        });
        let mut t = String::new();
        for a in found.iter().take(40) {
            t += &format!("== {number:016x} at {a:x}\n");
            for (k, w) in words(a - side as u64, side * 2).unwrap_or_default().iter().enumerate() {
                let f = [f32::from_bits(*w as u32), f32::from_bits((*w >> 32) as u32)].map(|f| if f != 0.0 && f.abs() > 1e-4 && f.abs() < 1e6 { format!("{f}") } else { "-".into() });
                let name = crate::scripts::known(*w).map_or_else(|| what(*w, 2).unwrap_or_default(), |n| n.to_string());
                t += &format!("{:+6x} {w:016x} {} {} {name}\n", k as i64 * 8 - side as i64, f[0], f[1]);
            }
        }
        *out.lock().unwrap() = format!("{} places\n{t}", found.len());
        true
    }))?;
    let t = told.lock().unwrap();
    say!("{number:016x} stands at {}", t.lines().next().unwrap_or_default());
    std::fs::write(crate::places::get().own.join(format!("around-{number:016x}.txt")), &*t).map_err(|e| e.to_string())
}

/// What stands where an address of the game's memory points: an object's class, name and place, read without calling anything (its class
/// table's sixth function says the class's number: `mov eax, <number>`; `ret`), or what the first word there points at, so many steps far.
fn what(at: u64, steps: u32) -> Option<String> {
    if at & 7 != 0 || at >> 47 != 0 || at < 0x1_0000 {
        return None;
    }
    let first = words(at, 8)?[0];
    let base = host::base() as u64;
    let program = base..base + 0x900_0000;
    if program.contains(&at) {
        return None;
    }
    let kind = || {
        let code = words(words(first + 0x28, 8).filter(|_| program.contains(&first))?[0], 8)?[0];
        (code & 0xff == 0xb8 && code >> 40 & 0xff == 0xc3).then_some((code >> 8) as u32)
    };
    let Some(kind) = kind() else {
        return (steps > 0).then(|| what(first, steps - 1)).flatten().map(|w| format!("-> {w}")).or_else(|| Some(format!("({first:x})")));
    };
    let through = |a: u64, k: u64| words(a + k, 8).map(|w| w[0]).filter(|w| *w != 0 && *w >> 47 == 0 && w & 7 == 0);
    let named = through(at, 0x30).and_then(|a| through(a, 0x28)).and_then(|a| words(a + 0x18, 8)).map_or(String::new(), |n| format!(" named {:016x}", n[0]));
    let place = crate::probe::in_world(at as usize).map_or(String::new(), |p| format!(" at {:.1} {:.1} {:.1}", p[0], p[1], p[2]));
    Some(format!("{} {at:x}{named}{place}", crate::scripts::kind(kind)))
}

/// Objects of one class (`objects <its table> [<place in the object>...]`): every place in the game's memory that begins with the
/// class's table of functions (its offset in the program, as the class's constructor writes it at +0), with where the object is in the
/// world (centimetres) and the eight bytes at each place asked for, the nearest to the hero first; into the log and
/// `<own folder>/objects-<table>.txt`.
pub fn objects(how: &str) -> Result<(), String> {
    let w: Vec<u64> = how.split_whitespace().map(|x| u64::from_str_radix(x.trim_start_matches("0x"), 16)).collect::<Result<_, _>>().map_err(|e| e.to_string())?;
    let (&table, fields) = w.split_first().ok_or("which class's table?")?;
    let fields = fields.to_vec();
    let table = host::base() as u64 + table;
    let told = Arc::new(Mutex::new(Vec::<String>::new()));
    let out = told.clone();
    at_frames(Box::new(move || {
        let l = spans();
        let mut found: Vec<u64> = spread(l.len(), |i| {
            let (at, n) = l[i];
            words(at, n).map_or(vec![], |w| w.iter().enumerate().filter(|x| *x.1 == table).map(|(k, _)| at + k as u64 * 8).collect())
        });
        // (Where it is in the world: through the joint of its parent where it hangs on one; an object whose place says nothing (a grid of
        // power sources) where its parent is. The nearest to the hero first: `object<n>` in a place is the nth of them.)
        let at = |o: u64| {
            let p = crate::probe::in_world(o as usize).ok()?;
            if p != [0.0; 3] {
                return Some(p);
            }
            let parent = words(o + 0x38, 8)?[0];
            if parent == 0 { Some(p) } else { crate::probe::in_world(parent as usize).ok() }
        };
        let hero = crate::scripts::hero();
        let me = if hero != 0 { at(hero) } else { None };
        let far = |o: u64| match (at(o), me) {
            (Some(p), Some(m)) if p.iter().all(|x| x.is_finite() && x.abs() < 1e7) => p.iter().zip(m).map(|(a, b)| (a - b) * (a - b)).sum::<f32>().sqrt(),
            _ => f32::INFINITY,
        };
        found.sort_by(|a, b| far(*a).total_cmp(&far(*b)).then(a.cmp(b)));
        *FOUND.lock().unwrap() = found.clone();
        let mut lines = Vec::new();
        for o in found {
            let Some(p) = at(o) else { continue };
            let mut line = format!("{o:x} at {:.1} {:.1} {:.1}, {:.1} m away", p[0], p[1], p[2], far(o) / 100.0);
            // (Its name's number, where it has one.)
            if let Some((_, n)) = what(o, 0).as_deref().and_then(|w| w.split_once(" named ")) {
                line += &format!(" named {}", n.split(' ').next().unwrap_or_default());
            }
            for &k in &fields {
                if let Some(v) = words(o + k, 8) {
                    line += &format!(" +{k:x}={:x}", v[0]);
                }
            }
            lines.push(line);
        }
        *out.lock().unwrap() = lines;
        true
    }))?;
    let lines = std::mem::take(&mut *told.lock().unwrap());
    say!("objects: {} with the table {how}", lines.len());
    for l in lines.iter().take(60) {
        say!("  {l}");
    }
    let _ = std::fs::write(crate::places::get().own.join(format!("objects-{:x}.txt", w[0])), lines.join("\n"));
    Ok(())
}

/// The search at two pretended rates; the answer goes to `<own folder>/<name>.txt`.
pub fn search(name: &str, low: u32, high: u32) -> Result<(), String> {
    use std::fmt::Write;
    pretend(low);
    frames_pass(low * 2)?;
    let units = going_on()?;
    let at: Vec<u64> = units.iter().map(|u| u.at).collect();
    if at.is_empty() {
        pretend(0);
        return Err("nothing goes on".into());
    }
    let a = follow(&at, 40)?;
    pretend(high);
    frames_pass(high)?;
    let b = follow(&at, 160)?;
    // (Once more at the low rate: what stopped or started meanwhile on its own, a car at a light, isn't taken for the rate's doing.)
    pretend(low);
    frames_pass(low)?;
    let c = follow(&at, 40)?;
    pretend(0);
    let more = high as f64 / low as f64;
    let mut l: Vec<(Pace, Found)> = Vec::new();
    for (i, u) in units.iter().enumerate() {
        // (One line for a place: the first reading that holds.)
        let Some((kind, low)) = (0..6).filter(|k| u.alive >> k & 1 != 0).find_map(|k| usual(&a, at.len(), i, k).map(|m| (k, m))) else { continue };
        let high = usual(&b, at.len(), i, kind).unwrap_or(0.0);
        let (ma, mb, mc) = (mean(&a, at.len(), i, kind), mean(&b, at.len(), i, kind), mean(&c, at.len(), i, kind));
        // (The same at the low rate before and after, or nothing can be said.)
        let again = usual(&c, at.len(), i, kind).is_some_and(|x| (x / low - 1.0).abs() < 0.12) || (ma != 0.0 && (mc / ma - 1.0).abs() < 0.15);
        let pace = match high / low {
            _ if !again => Pace::Neither,
            x if (x - 1.0).abs() < 0.12 => Pace::Frame,
            x if (x * more - 1.0).abs() < 0.2 => Pace::Time,
            _ if ma != 0.0 && mb == 0.0 && b[i] == b[b.len() - at.len() + i] => Pace::Still,
            _ if ma != 0.0 && (mb / ma * more - 1.0).abs() < 0.25 => Pace::TimeInSteps,
            _ if ma != 0.0 && (mb / ma - 1.0).abs() < 0.15 => Pace::FrameInSteps,
            _ => Pace::Neither,
        };
        l.push((pace, Found { at: u.at + KIND_AT[kind], kind, value: value(kind, b[b.len() - at.len() + i]), low, high }));
    }
    let counts: BTreeMap<Pace, usize> = l.iter().fold(BTreeMap::new(), |mut m, x| {
        *m.entry(x.0).or_default() += 1;
        m
    });
    let count = |p: Pace| counts.get(&p).copied().unwrap_or(0);
    let (f, t, n) = (count(Pace::Frame) + count(Pace::FrameInSteps), count(Pace::Time) + count(Pace::TimeInSteps), count(Pace::Neither) + count(Pace::Still));
    // The same step in the same reading is most likely the same code's doing.
    let mut groups: BTreeMap<(Pace, usize, String), Vec<Found>> = BTreeMap::new();
    for (p, f) in l {
        groups.entry((p, f.kind, format!("{:.2e}", f.low))).or_default().push(f);
    }
    let mut groups: Vec<_> = groups.into_iter().collect();
    groups.sort_by_key(|((p, ..), l)| (*p, std::cmp::Reverse(l.len())));
    let base = host::base() as u64;
    let mut s = format!("At {low}, at {high} and again at {low} frames a second (pretended); only what does the same at {low} both times is sorted. Each line: reading, step a frame at both, how many, a value, where (+offset: in the program).\n");
    let mut last = None;
    for ((p, kind, _), l) in &groups {
        if last != Some(*p) {
            last = Some(*p);
            let name = match p {
                Pace::Frame => "by the frame",
                Pace::FrameInSteps => "by the frame, on some frames only",
                Pace::Still => "standing still at the high rate (lost to rounding?)",
                Pace::Neither => "neither",
                Pace::TimeInSteps => "by time, on some frames only",
                Pace::Time => "by time",
            };
            let _ = writeln!(s, "\n== {name}: {}", count(*p));
        }
        let some = if matches!(p, Pace::Frame | Pace::FrameInSteps | Pace::Still) { usize::MAX } else { 6 };
        let places: Vec<String> = l.iter().take(some).map(|f| if (base..base + 0x900_0000).contains(&f.at) { format!("+{:#x}", f.at - base) } else { format!("{:#x}", f.at) }).collect();
        let _ = writeln!(s, "{} {:+.6} {:+.6} x{} value {:.5} at {}", KINDS[*kind], l[0].low, l[0].high, l.len(), l[0].value, places.join(" "));
    }
    let file = crate::places::get().own.join(format!("{name}.txt"));
    std::fs::write(&file, s).map_err(|e| e.to_string())?;
    say!("steps: done: by the frame {f}, by time {t}, neither {n}: {name}.txt");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn readings() {
        let two = |a: f32, b: f32| (b.to_bits() as u64) << 32 | a.to_bits() as u64;
        // (The high half goes on, the low one stands still.)
        assert_eq!(step(1, two(1.0, 2.0), two(1.0, 2.5)), Some(0.5));
        assert_eq!(step(0, two(1.0, 2.0), two(1.0, 2.5)), None);
        assert_eq!(step(3, 5, 6), Some(1.0));
        // A counter isn't taken for a float.
        assert_eq!(step(0, 5, 6), None);
        assert_eq!(step(2, 1.5f64.to_bits(), 1.75f64.to_bits()), Some(0.25));
    }

    #[test]
    fn the_usual_step() {
        // One number over eleven frames, starting over once.
        let v: Vec<u64> = (0..11).map(|i| ((i % 7) as f32 * 0.25).to_bits() as u64).collect();
        assert_eq!(usual(&v, 1, 0, 0), Some(0.25));
        // No usual step: it jumps about.
        let v: Vec<u64> = [1.0f32, 3.0, 2.0, 7.0, 6.5, 9.0, 1.0].iter().map(|x| x.to_bits() as u64).collect();
        assert_eq!(usual(&v, 1, 0, 0), None);
    }
}
