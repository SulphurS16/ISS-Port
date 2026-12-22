//! A character's move and the steps of its place.
//!
//! The game moves its characters (Delsin, people, enemies) itself: each frame 0x4f1ac0 adds the move it wants to the place where the
//! character stands, sweeps the character's shape from there to that place (0x35a590), works the move out again from where the sweep
//! ended, and at the end hands 0x5b42e0 the place to go to and the speed that took it there: the place gone to minus the place stood
//! at, over the frame's time. That speed is kept for the next frame, which slows down or speeds up from it (`ENGINE.md`, "How a
//! character moves").
//!
//! Places are floats in centimetres. Far from the world's middle they go in steps (1/128 cm 655 to 1,311 m out, twice as coarse past
//! that), and the move of every frame came out a whole number of them, so did the speed kept. At 30 frames a second a frame's move is
//! thousands of steps and that is nothing; at 450 it is a few hundred and a frame's braking about 1.6 steps, rounded to 2 every frame:
//! a stop a fifth quicker than at 120.
//!
//! So here, where the sweep's place to go to is made, the move is added to the place in one go, and what the place couldn't hold is
//! kept for the character's next frame, where it goes into the move again: the character's way follows the moves wanted to within
//! half a step, at every rate. Where the speed is kept, it is the move wanted over the frame's time. Both only where the sweep ended
//! at the place asked for; when something stopped it, the game's own speed stands and nothing is carried over. And both only when
//! the function's own values stand where they were read to be, the place asked for checked to the bit against them; otherwise the
//! game's own way goes on. `ISS_MOVES=0` leaves the game's way, to compare.

use std::cell::Cell;
use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use host::{Call, for_game, theirs};

/// Four floats in a vector register.
#[cfg(target_arch = "x86_64")]
type Four = core::arch::x86_64::__m128;
#[cfg(not(target_arch = "x86_64"))]
#[derive(Clone, Copy)]
#[repr(C, align(16))]
pub struct Four([f32; 4]);

fn floats(v: Four) -> [f32; 4] {
    // SAFETY: sixteen bytes either way.
    unsafe { std::mem::transmute::<Four, [f32; 4]>(v) }
}
fn four(v: [f32; 4]) -> Four {
    // SAFETY: as above.
    unsafe { std::mem::transmute::<[f32; 4], Four>(v) }
}
/// Four floats on the game's stack.
///
/// # Safety
/// `at` is in a frame of 0x4f1ac0 that is running.
unsafe fn read(at: u64) -> [f32; 4] {
    // SAFETY: as the caller says.
    unsafe { std::ptr::read_unaligned(at as *const [f32; 4]) }
}

// (Four floats go in a vector register, as the game's code passes them: x86-64 always has them, whatever the lint says of vectors.)
theirs! {
    /// The sweep: the world, the query (the character's shape), where it first met something and where it ended, from and to.
    #[allow(improper_ctypes_definitions)]
    sweep: 0x35a590, fn(u64, u64, u64, u64, Four, Four) -> u64;
    /// The object, the place to go to, the speed kept.
    #[allow(improper_ctypes_definitions)]
    keep: 0x5b42e0, fn(u64, Four, Four);
}

/// What each character's place couldn't hold of its last move (x and y), by object.
static LEFT: Mutex<Option<HashMap<u64, [f32; 2]>>> = Mutex::new(None);

/// What the sweep's frame hands on to where the speed is kept, a few instructions later in the same call.
#[derive(Clone, Copy)]
struct Asked {
    object: u64,
    /// The move wanted (x and y), the place stood at, the place gone to, the frame's time.
    wanted: [f32; 2],
    at: [f32; 2],
    to: [f32; 2],
    step: f32,
}
thread_local! {
    static ASKED: Cell<Option<Asked>> = const { Cell::new(None) };
}

/// How often the function's values weren't where they were read to be (each time the game's own way went on), how often the sweep
/// was stopped, and how often a move was kept whole.
pub static ODD: AtomicU64 = AtomicU64::new(0);
pub static STOPPED: AtomicU64 = AtomicU64::new(0);
pub static WHOLE: AtomicU64 = AtomicU64::new(0);
/// How often a speed was kept without a sweep before it (moves not mended), and how often of them the hero's (known in test runs).
pub static UNSWEPT: AtomicU64 = AtomicU64::new(0);
pub static UNSWEPT_HERO: AtomicU64 = AtomicU64::new(0);

// Where 0x4f1ac0 keeps what is read, from its rbp (the 1.07 program, which is checked whole before it is loaded).
const MOVE: u64 = 0x180;
const TURN: [u64; 3] = [0x230, 0x220, 0x210];
const PLACE: u64 = 0x260;
const STEP: u64 = 0x200;
const BLOCK: u64 = 0x240;
const ASKED_TO: u64 = 0x2d0;
const MET: u64 = 0x1e0;
const ENDED: u64 = 0x1f0;

for_game! {
    /// The sweep of 0x4f1ac0's, from where the character stands to where its move takes it.
    #[allow(improper_ctypes_definitions)]
    fn sweep_whole(world: u64, query: u64, met: u64, ended: u64, from: Four, to: Four) -> u64 {
        let frame = met + MET;
        if ended != frame - ENDED {
            ODD.fetch_add(1, Relaxed);
            return theirs::sweep()(world, query, met, ended, from, to);
        }
        // SAFETY: 0x4f1ac0's frame, which called (the place of its second result says so); what is read is checked below.
        let (m, turn, p, step, object) = unsafe {
            (read(frame - MOVE), TURN.map(|t| read(frame - t)), read(frame - PLACE), read(frame - STEP)[0], *(*((frame - BLOCK) as *const *const u64)))
        };
        // The place asked for, made as the game makes it: the place plus the move turned, a part at a time.
        let asked = floats(to);
        let made: [f32; 4] = std::array::from_fn(|i| ((m[0] * turn[0][i] + p[i]) + m[1] * turn[1][i]) + m[2] * turn[2][i]);
        if made.map(f32::to_bits) != asked.map(f32::to_bits) || !(step > 0.0) || object == 0 {
            ODD.fetch_add(1, Relaxed);
            return theirs::sweep()(world, query, met, ended, from, to);
        }
        let wanted: [f32; 2] = std::array::from_fn(|i| (m[0] * turn[0][i] + m[1] * turn[1][i]) + m[2] * turn[2][i]);
        let before = LEFT.lock().unwrap().as_ref().and_then(|l| l.get(&object).copied()).unwrap_or([0.0; 2]);
        let mut whole = asked;
        let mut left = [0.0f32; 2];
        for i in 0..2 {
            let aim = wanted[i] + before[i];
            whole[i] = p[i] + aim;
            left[i] = aim - (whole[i] - p[i]);
        }
        // SAFETY: the game's own copy of the place asked for, which it measures the sweep's end against.
        unsafe { std::ptr::write_unaligned((frame - ASKED_TO) as *mut [f32; 4], whole) };
        let r = theirs::sweep()(world, query, met, ended, from, four(whole));
        // SAFETY: the sweep's end, just written.
        let end = unsafe { read(ended) };
        let mut l = LEFT.lock().unwrap();
        let l = l.get_or_insert_with(HashMap::new);
        if end[0].to_bits() == whole[0].to_bits() && end[1].to_bits() == whole[1].to_bits() {
            if l.len() > 4096 {
                l.clear();
            }
            // (What is carried over is never more than one step of the place: half of one, give or take the last bit.)
            let step_of = |x: f32| f32::from_bits(x.abs().to_bits() + 1) - x.abs();
            if (0..2).all(|i| left[i].abs() <= step_of(p[i])) {
                l.insert(object, left);
            } else {
                l.remove(&object);
            }
            ASKED.set(Some(Asked { object, wanted, at: [p[0], p[1]], to: [whole[0], whole[1]], step }));
        } else {
            STOPPED.fetch_add(1, Relaxed);
            l.remove(&object);
            ASKED.set(None);
        }
        r
    }
    /// 0x4f1ac0 hands over the place to go to and the speed kept.
    #[allow(improper_ctypes_definitions)]
    fn keep_whole(object: u64, to: Four, speed: Four) {
        let mut speed = speed;
        let asked = ASKED.take();
        if asked.is_none() {
            UNSWEPT.fetch_add(1, Relaxed);
            if object == crate::scripts::hero() {
                UNSWEPT_HERO.fetch_add(1, Relaxed);
            }
        }
        if let Some(a) = asked && a.object == object {
            let t = floats(to);
            if t[0].to_bits() == a.to[0].to_bits() && t[1].to_bits() == a.to[1].to_bits() {
                let mut v = floats(speed);
                for i in 0..2 {
                    v[i] += (a.wanted[i] - (t[i] - a.at[i])) / a.step;
                }
                speed = four(v);
                WHOLE.fetch_add(1, Relaxed);
            } else if let Some(l) = LEFT.lock().unwrap().as_mut() {
                // (Something else moved it after the sweep: nothing is carried over.)
                l.remove(&object);
            }
        }
        theirs::keep()(object, to, speed)
    }
}

/// For the log's lines every five seconds: the characters' moves since the last.
pub fn report() -> Option<String> {
    let (whole, stopped, odd) = (WHOLE.swap(0, Relaxed), STOPPED.swap(0, Relaxed), ODD.swap(0, Relaxed));
    let (unswept, hero) = (UNSWEPT.swap(0, Relaxed), UNSWEPT_HERO.swap(0, Relaxed));
    (whole + stopped + odd + unswept > 0).then(|| {
        format!(
            "  characters' moves: {whole} kept whole, {stopped} stopped by something, {unswept} without a sweep ({hero} of them the hero's), {odd} with 0x4f1ac0's values not where they were read to be (the game's own way)"
        )
    })
}

/// The two calls in 0x4f1ac0 that go to ours, unless `ISS_MOVES=0`.
pub fn calls() -> Vec<Call> {
    if std::env::var("ISS_MOVES").is_ok_and(|v| v == "0") {
        return vec![];
    }
    vec![
        Call { at: 0x4f20f9, from: 0x35a590, ours: sweep_whole as *const () as usize },
        Call { at: 0x4f2d75, from: 0x5b42e0, ours: keep_whole as *const () as usize },
    ]
}
