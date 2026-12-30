//! The port's own heap, counted: what grows without end shows in the log (`memory:`), and in which part.
//!
//! On the evening of 2026-12-23 two test runs held 29 GB of the PC's memory each after a quarter of an hour, and nothing in their logs said so.

use std::alloc::{GlobalAlloc, Layout};
use std::cell::Cell;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicUsize, Ordering::Relaxed};
use std::time::Duration;

/// (Threads count apart, so that they don't wait for each other's.)
#[repr(align(64))]
struct Part(AtomicI64);
static PARTS: [Part; 256] = [const { Part(AtomicI64::new(0)) }; 256];
static NEXT: AtomicUsize = AtomicUsize::new(0);
thread_local!(static ME: Cell<usize> = const { Cell::new(usize::MAX) });

struct Counted;
#[global_allocator]
static HEAP: Counted = Counted;

/// Pieces alive by their size, in steps of a kilobyte (the last: all larger ones), counted from the program's start with `ISS_HEAP=1`: what stays shows by its size.
static SIZES: [AtomicI64; 2049] = [const { AtomicI64::new(0) }; 2049];
fn sized(size: usize, n: i64) {
    // (Asked of the system without taking memory: once.)
    static WANTED: AtomicUsize = AtomicUsize::new(0);
    let w = match WANTED.load(Relaxed) {
        0 => {
            WANTED.store(1, Relaxed);
            let w = 1 + std::env::var_os("ISS_HEAP").is_some() as usize;
            WANTED.store(w, Relaxed);
            w
        }
        w => w,
    };
    if w == 2 {
        SIZES[(size >> 10).min(2048)].fetch_add(n, Relaxed);
    }
}
/// The sizes that hold most, for the log.
pub fn sizes() -> String {
    let mut l: Vec<(i64, usize, i64)> = SIZES.iter().enumerate().map(|(k, n)| (n.load(Relaxed) * (k as i64 * 1024 + 512), k, n.load(Relaxed))).collect();
    l.sort_unstable_by_key(|x| std::cmp::Reverse(x.0));
    l.iter().take(14).map(|x| format!("{} of {} KB ({} MB)", x.2, x.1, x.0 >> 20)).collect::<Vec<_>>().join(", ")
}

fn add(n: i64) {
    // (At a thread's very end there may be nothing of its own left.)
    let i = ME.try_with(|m| {
        if m.get() == usize::MAX {
            m.set(NEXT.fetch_add(1, Relaxed).min(PARTS.len() - 1));
        }
        m.get()
    });
    match i {
        // (Nobody else writes to this one.)
        Ok(i) if i < PARTS.len() - 1 => PARTS[i].0.store(PARTS[i].0.load(Relaxed) + n, Relaxed),
        _ => _ = PARTS[PARTS.len() - 1].0.fetch_add(n, Relaxed),
    }
}
/// The last words take some, too.
static SPARE: Mutex<Option<Vec<u8>>> = Mutex::new(None);
/// At the start: whoever finds no memory left ends the game with a word to the player. (The standard library would end it without one. After the owner's First Light port, `nomemory.rs`, which has
/// it from Bloodborne.)
pub fn begin() {
    if let Ok(mut s) = SPARE.lock() {
        *s = Some(vec![1; 4 << 20]);
    }
    let _ = clib::heap::NONE_LEFT.set(none_left);
}
fn none_left() -> ! {
    let _ = SPARE.lock().map(|mut s| s.take());
    crate::stop(config::exit::NO_MEMORY, Err("the PC has no memory left"))
}
/// There was none: asked again for two seconds, as the system may just be making its page file larger.
#[cold]
fn again(size: usize, ask: impl Fn() -> *mut u8) -> *mut u8 {
    static ENDS: AtomicBool = AtomicBool::new(false);
    for _ in 0..20 {
        std::thread::sleep(Duration::from_millis(100));
        let p = ask();
        if !p.is_null() {
            return p;
        }
    }
    // (Nobody means as much as that: a wrong number, which whoever asks has to answer for.)
    if size > 1 << 32 || ENDS.swap(true, Relaxed) {
        return std::ptr::null_mut();
    }
    none_left()
}
/// Where it comes from: small pieces lie ready, the rest is the system's.
static PIECES: sys::pieces::Pieces = sys::pieces::Pieces;
// SAFETY: that one, counted, and asked more than once.
unsafe impl GlobalAlloc for Counted {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        add(l.size() as i64);
        sized(l.size(), 1);
        // SAFETY: the caller's word.
        let p = unsafe { PIECES.alloc(l) };
        if p.is_null() { again(l.size(), || unsafe { PIECES.alloc(l) }) } else { p }
    }
    unsafe fn alloc_zeroed(&self, l: Layout) -> *mut u8 {
        add(l.size() as i64);
        sized(l.size(), 1);
        // SAFETY: the caller's word.
        let p = unsafe { PIECES.alloc_zeroed(l) };
        if p.is_null() { again(l.size(), || unsafe { PIECES.alloc_zeroed(l) }) } else { p }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        add(-(l.size() as i64));
        sized(l.size(), -1);
        // SAFETY: the caller's word.
        unsafe { PIECES.dealloc(p, l) }
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, new: usize) -> *mut u8 {
        add(new as i64 - l.size() as i64);
        sized(l.size(), -1);
        sized(new, 1);
        // SAFETY: the caller's word.
        let q = unsafe { PIECES.realloc(p, l, new) };
        if q.is_null() { again(new, || unsafe { PIECES.realloc(p, l, new) }) } else { q }
    }
}

/// Bytes given out now, the C library's for the game among them.
pub fn given_out() -> i64 {
    PARTS.iter().map(|p| p.0.load(Relaxed)).sum()
}

/// A line for the log.
pub fn report() -> String {
    let c = crate::graphics::core();
    let mb = |n: u64| n >> 20;
    let (promised, used) = sys::memory::of_this_program().unwrap_or_default();
    let game = clib::heap::given_out() as u64;
    let (recordings, p) = (c.g.recordings(), c.programs);
    let [waits, goes, unsent] = c.g.resting();
    format!(
        "  memory: {} MB promised, {} in RAM; the port's heap {} MB, the game's C library {}, small pieces of both cut from {}; {recordings} recordings, {} compute pipelines, {} parts; {} MB behind the card's block{}; let go and waiting for {} recordings {}, for the card {}; the driver was asked for {} blocks and given {} back",
        mb(promised),
        mb(used),
        mb((given_out() as u64).saturating_sub(clib::heap::given_out_small() as u64)),
        mb(game),
        mb(sys::pieces::cut_up() as u64),
        p.made.load(Relaxed),
        p.parts_kept(),
        crate::graphics::behind::held(),
        crate::graphics::behind::side_holds().map_or(String::new(), |t| format!(", on the processor's side {t}")),
        unsent,
        waits,
        goes,
        gnm::gpu::ASKED[0].load(Relaxed),
        gnm::gpu::ASKED[1].load(Relaxed)
    )
}
