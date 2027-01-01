//! More drawing contexts than the engine has.
//!
//! Every piece of a pass that a job writes down has a context of its own (`docs/ENGINE.md`, "How a pass's draws become jobs"). The engine has 254, in its renderer's object, and never looks
//! whether one is left. Where many lamps throw shadows the passes' first pieces alone are 170: the passes that came last stayed whole then, one job of 1,800 draws and 1.3 ms, and everybody
//! waited for it at the end of a frame of 5 (2026-12-25, `spans`). So the port has three times as many more. (As many again until 2027-01-01: a player had 463 of 512 in use with shadows and detail at 300 %.) One is made when it is first wanted; the engine never sees them: its own count is held to its
//! own when it hands the frame over, and ours are put among them there in the order it gives them, by pass and piece (`parts_of`).
//!
//! Before each frame the engine makes all of its contexts ready, one cache miss after the other. Here only those the last frame used, the others are as they were.
//!
//! (The pool after the owner's First Light port, `crates/ifl/src/display.rs`, 1b0bcb1, whose port hands frames over itself.)

use super::calls::{self, rd};
use host::{for_game, ours, theirs};
use std::collections::VecDeque;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicUsize, Ordering::*};

/// Of the renderer's object: its contexts, how many it made, how many this frame has taken, the one for the frame's end.
const FIRST: usize = 0x1dcc0;
const MADE: usize = 0xdf0ee0;
const TAKEN: usize = 0xdf0ef0;
const LAST: usize = 0xfe10;
/// How many it has, bytes of each; ours beyond.
const ENGINES: usize = 254;
const BYTES: usize = 0xdef0;
const BEYOND: usize = 770;
/// How many there are in all.
pub const ALL: usize = ENGINES + BEYOND;
/// Of a context: the pass and the piece of it (what it stands in order by), what its job calls, whether it has one, how things stand at its beginning.
const ORDER: usize = 0xde90;
const HAS_JOB: usize = 0xdea8;
const STATE: usize = 0xdeb0;

/// The engine's job for a context, and its queue.
const DRAWS: u32 = 0x1ef5c0;
const JOBS: u32 = 0x1d1bfe0;

static AT: AtomicUsize = AtomicUsize::new(0);
static READY: [AtomicBool; BEYOND] = [const { AtomicBool::new(false) }; BEYOND];
/// How many the last frame took, the engine's and ours.
static LAST_TOOK: AtomicUsize = AtomicUsize::new(usize::MAX);
/// Ours of the frame that is being handed over, those with something in them, in order: pass, piece, where.
static WAITING: Mutex<VecDeque<(i32, u32, usize)>> = Mutex::new(VecDeque::new());

fn taken(r: usize) -> &'static AtomicI32 {
    // SAFETY: the renderer's own count, which its jobs count up together.
    unsafe { &*((r + TAKEN) as *const AtomicI32) }
}
/// How many this frame has taken so far.
pub fn used() -> i32 {
    taken(host::at(0xf1bcd0)).load(Relaxed)
}
/// How many the frame handed over last (or being handed over) took.
pub fn took() -> i32 {
    LAST_TOOK.load(Relaxed).min(ALL) as i32
}
/// Room for ours, all noughts that take no memory before they are written to.
fn room() -> usize {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let layout = std::alloc::Layout::from_size_align(BEYOND * BYTES, 64).unwrap();
        // SAFETY: a size that isn't nothing; it stays for good.
        let at = unsafe { std::alloc::alloc_zeroed(layout) } as usize;
        assert!(at != 0, "no memory for more drawing contexts");
        AT.store(at, Release);
    });
    AT.load(Acquire)
}
/// Whether one of ours begins, or something of one of them lies, at a place.
#[inline]
pub fn ours_at(at: usize) -> Option<usize> {
    let from = AT.load(Relaxed);
    let o = at.wrapping_sub(from);
    (from != 0 && o < BEYOND * BYTES).then(|| o % BYTES)
}
fn place(r: usize, i: usize) -> usize {
    match i.checked_sub(ENGINES) {
        None => r + FIRST + i * BYTES,
        Some(i) => room() + i * BYTES,
    }
}
/// Whether one of the renderer's contexts for passes begins at a place, the engine's or ours.
pub fn is_one(r: usize, at: usize) -> bool {
    let n = at.wrapping_sub(r.wrapping_add(FIRST));
    n < BYTES * ENGINES && n.is_multiple_of(BYTES) || ours_at(at) == Some(0)
}
/// As the engine has a context that nobody uses.
/// # Safety
/// `c` is a context nobody works on.
unsafe fn cleared(c: usize) {
    unsafe {
        *((c + ORDER) as *mut i32) = -1;
        *((c + ORDER + 4) as *mut [u64; 2]) = [0; 2];
        ((c + ORDER + 0x11) as *mut u64).write_unaligned(0);
        theirs::state_new()(c + STATE);
    }
}
/// The next one nobody has yet in this frame.
fn next(r: usize) -> usize {
    let i = taken(r).fetch_add(1, AcqRel) as usize;
    assert!(i < ALL, "more drawing contexts than there are");
    let c = place(r, i);
    // (Made when first wanted, as the engine makes its own at 0x1ef980. Nobody else has this number now.)
    if i >= ENGINES && !READY[i - ENGINES].swap(true, AcqRel) {
        // SAFETY: room for one, all noughts.
        unsafe {
            theirs::make()(c);
            cleared(c);
            theirs::open()(c, 0);
        }
    }
    c
}
/// A new one that comes in the order where `from` stands, and begins with how things stand by the engine's note `state`.
pub fn goes_on(r: usize, from: usize, state: usize) -> usize {
    let c = next(r);
    // SAFETY: the engine's contexts and its note (56 bytes).
    unsafe {
        *((c + ORDER) as *mut u64) = rd(from + ORDER);
        *((c + STATE) as *mut [u64; 7]) = rd(state);
    }
    theirs::take_state()(c, state);
    c
}
/// The engine asks a context what it consists of, one after the other, in the order they go to the card: those of ours that come before it go first.
pub fn parts_of(r: usize, c: usize) {
    let mut w = WAITING.lock().unwrap();
    if w.is_empty() {
        return;
    }
    // SAFETY: one of the engine's contexts.
    let key = if c == r + LAST { (i32::MAX, u32::MAX) } else if is_one(r, c) { unsafe { rd::<(i32, u32)>(c + ORDER) } } else { return };
    while let Some((_, _, x)) = w.pop_front_if(|x| (x.0, x.1) < key || key.0 == i32::MAX) {
        calls::goes_over(x);
    }
}

/// The frame's contexts are made ready (0x1f0be0, by `hdr`): those of them that need it.
pub fn made_ready(r: usize, engine: impl FnOnce()) {
    // SAFETY: how many the engine made, which only its loop over them asks here.
    unsafe {
        let made = (r + MADE) as *mut i32;
        let all = *made;
        *made = (LAST_TOOK.load(Relaxed).min(all.max(0) as usize)) as i32;
        engine();
        *made = all;
    }
}

/// The passes' first jobs: one for each context so far that has something to draw, to begin once the draws are sorted. (In the place of the engine's 0x1f2d70, by `size`.)
pub fn passes_begin(r: usize, behind: usize) {
    let n = taken(r).load(Acquire) as usize;
    if n == 0 {
        return;
    }
    // SAFETY: the engine's contexts, and a list of jobs as the engine makes it: its state, how many, its neighbours, then each job's state, what it calls, with what.
    unsafe {
        let l: Vec<usize> = (0..n).map(|i| place(r, i)).filter(|c| rd::<u8>(c + HAS_JOB) != 0).collect();
        let list = theirs::job_list()(host::at(JOBS), l.len() as u32 * 0x18 + 0x18, 0x10);
        *(list as *mut [u32; 6]) = [0, l.len() as u32, 0, 0, 0, 0];
        for (i, c) in l.iter().enumerate() {
            *((list + 0x18 + i * 0x18) as *mut [usize; 3]) = [0, host::at(DRAWS), *c];
        }
        theirs::jobs_behind()(behind, list);
    }
}

for_game! {
    fn next_one(r: usize) -> usize {
        next(r)
    }
    /// One behind another, which goes on with how things stood when that one began.
    fn after(r: usize, from: usize) -> usize {
        goes_on(r, from, from + STATE)
    }
    /// The frame's memory ran out: nothing of it is drawn.
    fn ran_out(r: usize) -> u8 {
        let out = own::ran_out()(r);
        if out != 0 {
            WAITING.lock().unwrap().clear();
        }
        out
    }
    fn hand_over(r: usize, flags: u32) {
        let all = taken(r).load(Acquire).max(0) as usize;
        LAST_TOOK.store(all, Relaxed);
        if all > ENGINES {
            // SAFETY: ours, whose jobs are through. (One without commands is left out, as the engine does with its own.)
            let mut l: Vec<(i32, u32, usize)> = unsafe {
                (ENGINES..all).map(|i| place(r, i)).filter(|c| rd::<u64>(c + 0x18).wrapping_sub(rd(c + 8)) & 0xFFFF_FFFC != 0).map(|c| (rd(c + ORDER), rd(c + ORDER + 4), c)).collect()
            };
            // (Of two alike the one that was taken first.)
            l.sort_by_key(|x| (x.0, x.1));
            *WAITING.lock().unwrap() = l.into();
            taken(r).store(ENGINES as i32, Release);
        }
        own::hand_over()(r, flags);
        for i in ENGINES..all.max(ENGINES) {
            let c = place(r, i);
            // SAFETY: handed over; nobody works on it before the next frame takes it.
            unsafe {
                theirs::empty()(c);
                cleared(c);
            }
        }
        WAITING.lock().unwrap().clear();
    }
}
theirs! {
    make: 0x11eba0, fn(usize);
    open: 0x11efc0, fn(usize, usize);
    empty: 0x11f050, fn(usize);
    state_new: 0x11eb20, fn(usize);
    take_state: 0x11ffe0, fn(usize, usize);
    job_list: 0x2439f0, fn(usize, u32, u32) -> usize;
    jobs_behind: 0x244840, fn(usize, usize);
}
ours! {
    next_one: 0x1f2c60, fn(usize) -> usize, next_one;
    after: 0x1f2c80, fn(usize, usize) -> usize, after;
    ran_out(also): 0x1f14e0, fn(usize) -> u8, ran_out;
    hand_over(also): 0x1f1e30, fn(usize, u32), hand_over;
}
