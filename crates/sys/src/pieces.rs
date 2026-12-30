//! Small pieces of memory, without asking the system for each. Its heap takes a tenth of a microsecond for one, more where several threads want some at once: a frame of a busy street took 1,500 of
//! them on the game's main thread, 0.15 ms.
//!
//! Every thread has pieces of its own ready, by size, in two stacks a size at most: what it gives back it hands out again first. When both are full, one goes to all threads as a whole; when both
//! are empty, it takes one from there, or has a new stretch of memory cut up. No piece knows its size: whoever gives one back says it, as Rust's own way of asking has it.
//!
//! What was cut up stays: so this is for pieces that are wanted again and again, up to 32 KB each. Larger ones, and those that have to lie at multiples of more than 16, are the system's.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::UnsafeCell;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicUsize, Ordering::*};

const LARGEST: usize = 32 << 10;
/// Sizes: up to 128 by 16, from there on four between one power of two and the next.
const SIZES: usize = 40;

#[inline]
fn kind(size: usize) -> usize {
    if size <= 128 {
        return size.saturating_sub(1) / 16;
    }
    let k = ((size - 1) >> 7).ilog2() as usize;
    8 + 4 * k + (size - 1 - (128 << k)) / (32 << k)
}
const fn bytes(kind: usize) -> usize {
    if kind < 8 {
        return (kind + 1) * 16;
    }
    let k = (kind - 8) / 4;
    (128 << k) + ((kind - 8) % 4 + 1) * (32 << k)
}
/// How many of a size are in a stack: some 32 KB of them.
const fn many(kind: usize) -> u32 {
    let n = (32 << 10) / bytes(kind);
    if n < 2 { 2 } else if n > 128 { 128 } else { n as u32 }
}

/// A piece nobody has: the next one of its stack, and in the first of a stack that all threads share the next such stack.
struct Free {
    next: *mut Free,
    stack: *mut Free,
}
#[derive(Clone, Copy)]
struct Stacks {
    /// The one it takes from and gives to, how many are in it; the other: full, or none.
    top: *mut Free,
    n: u32,
    full: *mut Free,
}
thread_local! {
    static OWN: UnsafeCell<[Stacks; SIZES]> = const { UnsafeCell::new([Stacks { top: null_mut(), n: 0, full: null_mut() }; SIZES]) };
    /// When a thread ends, what it had ready is everybody's.
    static ENDS: Ends = const { Ends };
}
struct Ends;
impl Drop for Ends {
    fn drop(&mut self) {
        OWN.with(|o| {
            // SAFETY: this thread's own, and nothing in here asks for memory.
            for (k, s) in unsafe { &mut *o.get() }.iter_mut().enumerate() {
                for stack in [std::mem::replace(&mut s.top, null_mut()), std::mem::replace(&mut s.full, null_mut())] {
                    if !stack.is_null() {
                        SHARED[k].put(stack);
                    }
                }
                s.n = 0;
            }
        })
    }
}

/// Stacks for all threads, one size's. (Its lock is held for a few instructions, and nobody who holds it can wait for anything.)
#[repr(align(64))]
struct Shared {
    held: AtomicBool,
    first: AtomicPtr<Free>,
}
static SHARED: [Shared; SIZES] = [const { Shared { held: AtomicBool::new(false), first: AtomicPtr::new(null_mut()) } }; SIZES];
impl Shared {
    fn with<T>(&self, f: impl FnOnce() -> T) -> T {
        let mut looks = 0u32;
        while self.held.compare_exchange_weak(false, true, Acquire, Relaxed).is_err() {
            looks += 1;
            if looks.is_multiple_of(256) { std::thread::yield_now() } else { std::hint::spin_loop() }
        }
        let r = f();
        self.held.store(false, Release);
        r
    }
    fn put(&self, stack: *mut Free) {
        self.with(|| {
            // SAFETY: a stack nobody else has.
            unsafe { (*stack).stack = self.first.load(Relaxed) };
            self.first.store(stack, Relaxed);
        })
    }
    fn get(&self) -> *mut Free {
        if self.first.load(Relaxed).is_null() {
            return null_mut();
        }
        self.with(|| {
            let s = self.first.load(Relaxed);
            if !s.is_null() {
                // SAFETY: under the lock it is in the list.
                self.first.store(unsafe { (*s).stack }, Relaxed);
            }
            s
        })
    }
}

/// Bytes the system was asked for to be cut up.
static CUT: AtomicUsize = AtomicUsize::new(0);
pub fn cut_up() -> usize {
    CUT.load(Relaxed)
}
/// A new stack of a size: from those of all threads, or from memory never used. Null: the system has none.
#[cold]
fn stack(k: usize) -> *mut Free {
    // (From here on the end of this thread is known.)
    let _ = ENDS.try_with(|_| {});
    let s = SHARED[k].get();
    if !s.is_null() {
        return s;
    }
    let (size, n) = (bytes(k), many(k) as usize);
    // SAFETY: not of size zero; each piece lies in it, and none was handed out.
    unsafe {
        let p = System.alloc(Layout::from_size_align_unchecked(size * n, 16));
        if p.is_null() {
            return null_mut();
        }
        CUT.fetch_add(size * n, Relaxed);
        for i in 0..n {
            let next = if i + 1 < n { p.add((i + 1) * size) as *mut Free } else { null_mut() };
            (p.add(i * size) as *mut Free).write(Free { next, stack: null_mut() });
        }
        p as *mut Free
    }
}
#[inline]
fn take(k: usize) -> *mut u8 {
    let p = OWN.with(|o| {
        // SAFETY: this thread's own, and nothing in here comes back to it.
        let s = &mut unsafe { &mut *o.get() }[k];
        if s.top.is_null() {
            s.top = std::mem::replace(&mut s.full, null_mut());
            if s.top.is_null() {
                return null_mut();
            }
            // (One from a thread that has ended may be shorter: then this is only more than there is.)
            s.n = many(k);
        }
        let p = s.top;
        // SAFETY: a piece nobody has.
        s.top = unsafe { (*p).next };
        s.n = s.n.saturating_sub(1);
        if s.top.is_null() {
            s.n = 0;
        }
        p as *mut u8
    });
    if p.is_null() { take_new(k) } else { p }
}
/// This thread has none of a size left: a stack more. (Nothing of the thread's own is held while one is asked for: what Rust does as a thread first says that it wants to hear of its end may ask for memory itself.)
#[cold]
fn take_new(k: usize) -> *mut u8 {
    let new = stack(k);
    if new.is_null() {
        return null_mut();
    }
    let over = OWN.with(|o| {
        // SAFETY: as above.
        let s = &mut unsafe { &mut *o.get() }[k];
        if s.top.is_null() {
            (s.top, s.n) = (new, many(k));
            null_mut()
        } else {
            std::mem::replace(&mut s.full, new)
        }
    });
    if !over.is_null() {
        SHARED[k].put(over);
    }
    take(k)
}
#[inline]
fn give(p: *mut u8, k: usize) {
    OWN.with(|o| {
        // SAFETY: as above.
        let s = &mut unsafe { &mut *o.get() }[k];
        if s.n >= many(k) {
            let full = std::mem::replace(&mut s.full, s.top);
            (s.top, s.n) = (null_mut(), 0);
            if !full.is_null() {
                SHARED[k].put(full);
            }
        }
        let p = p as *mut Free;
        // SAFETY: a piece of this size that its owner is done with.
        unsafe { p.write(Free { next: s.top, stack: null_mut() }) };
        s.top = p;
        s.n += 1;
    })
}
#[inline]
fn ours(l: &Layout) -> bool {
    l.size() <= LARGEST && l.align() <= 16
}

/// Rust's own way of asking for memory, small pieces from here.
pub struct Pieces;
// SAFETY: each piece has room for what was asked, at a multiple of 16, and is nobody else's until it is given back.
unsafe impl GlobalAlloc for Pieces {
    #[inline]
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        // SAFETY: the caller's word.
        if ours(&l) { take(kind(l.size())) } else { unsafe { System.alloc(l) } }
    }
    #[inline]
    unsafe fn alloc_zeroed(&self, l: Layout) -> *mut u8 {
        // SAFETY: the caller's word.
        unsafe {
            if !ours(&l) {
                return System.alloc_zeroed(l);
            }
            let p = take(kind(l.size()));
            if !p.is_null() {
                p.write_bytes(0, l.size());
            }
            p
        }
    }
    #[inline]
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        // SAFETY: the caller's word.
        if ours(&l) { give(p, kind(l.size())) } else { unsafe { System.dealloc(p, l) } }
    }
    #[inline]
    unsafe fn realloc(&self, p: *mut u8, l: Layout, new: usize) -> *mut u8 {
        // SAFETY: the caller's word: `new` isn't zero, and makes a layout with the same alignment.
        unsafe {
            let to = Layout::from_size_align_unchecked(new, l.align());
            match (ours(&l), ours(&to)) {
                (true, true) if kind(l.size()) == kind(new) => p,
                (false, false) => System.realloc(p, l, new),
                _ => {
                    let q = self.alloc(to);
                    if !q.is_null() {
                        q.copy_from_nonoverlapping(p, l.size().min(new));
                        self.dealloc(p, l);
                    }
                    q
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_size_has_its_kind() {
        for size in 0..=LARGEST {
            let k = kind(size);
            assert!(k < SIZES && bytes(k) >= size && (k == 0 || bytes(k - 1) < size), "{size}: {k}");
        }
        assert_eq!(bytes(SIZES - 1), LARGEST);
        assert!((0..SIZES).all(|k| bytes(k).is_multiple_of(16)));
    }

    /// A number for each piece written all over it, and looked for before it goes: no two share a byte.
    fn at_work(seed: u64, others: &std::sync::Mutex<Vec<(usize, usize, u8)>>) {
        let mut x = seed;
        let mut chance = |n: usize| {
            x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (x >> 33) as usize % n
        };
        let l = |n: usize| Layout::from_size_align(n, 16).unwrap();
        let mut mine: Vec<(usize, usize, u8)> = Vec::new();
        // SAFETY: pieces of ours, given back once each with their size.
        unsafe {
            let whole = |p: &(usize, usize, u8)| (0..p.1).all(|i| *((p.0 + i) as *const u8) == p.2);
            for round in 0..60_000usize {
                match chance(8) {
                    0..=3 => {
                        let n = 1 + if chance(4) == 0 { chance(40_000) } else { chance(600) };
                        let zeroes = chance(4) == 0;
                        let p = if zeroes { Pieces.alloc_zeroed(l(n)) } else { Pieces.alloc(l(n)) };
                        assert!(!p.is_null() && (p as usize).is_multiple_of(16));
                        assert!(!zeroes || (0..n).all(|i| *p.add(i) == 0));
                        p.write_bytes(round as u8, n);
                        mine.push((p as usize, n, round as u8));
                    }
                    4 if !mine.is_empty() => {
                        let i = chance(mine.len());
                        let (p, n, w) = mine[i];
                        let new = 1 + chance(3 * n);
                        let q = Pieces.realloc(p as *mut u8, l(n), new);
                        assert!((0..n.min(new)).all(|i| *q.add(i) == w));
                        q.write_bytes(w, new);
                        mine[i] = (q as usize, new, w);
                    }
                    // (Some are given back by another thread.)
                    5 if !mine.is_empty() => others.lock().unwrap().push(mine.swap_remove(chance(mine.len()))),
                    6 => {
                        let p = others.lock().unwrap().pop();
                        if let Some(p) = p {
                            assert!(whole(&p));
                            Pieces.dealloc(p.0 as *mut u8, l(p.1));
                        }
                    }
                    _ if !mine.is_empty() => {
                        let p = mine.swap_remove(chance(mine.len()));
                        assert!(whole(&p));
                        Pieces.dealloc(p.0 as *mut u8, l(p.1));
                    }
                    _ => {}
                }
            }
            for p in mine {
                assert!(whole(&p));
                Pieces.dealloc(p.0 as *mut u8, l(p.1));
            }
        }
    }
    #[test]
    fn pieces_are_nobody_elses_on_any_thread() {
        let others = std::sync::Mutex::new(Vec::new());
        // (Threads come and go: what the first ones had ready is used by the next.)
        for turn in 0..3u64 {
            std::thread::scope(|s| (0..6u64).for_each(|k| drop(s.spawn({ let others = &others; move || at_work(turn * 10 + k + 1, others) }))));
        }
        let most = cut_up();
        for turn in 0..3u64 {
            std::thread::scope(|s| (0..6u64).for_each(|k| drop(s.spawn({ let others = &others; move || at_work(turn * 10 + k + 1, others) }))));
        }
        assert!(cut_up() < most * 2, "it grows: {most}, then {}", cut_up());
    }

    /// `cargo test -p sys --release -- --ignored how_long --nocapture`
    #[test]
    #[ignore = "measures"]
    fn how_long() {
        for size in [24usize, 200, 1000, 9000] {
            let l = Layout::from_size_align(size, 8).unwrap();
            let time = |a: &dyn GlobalAlloc| {
                let t = std::time::Instant::now();
                let mut p = [null_mut(); 32];
                for _ in 0..30_000 {
                    // SAFETY: taken and given back.
                    unsafe {
                        p.iter_mut().for_each(|p| *p = a.alloc(l));
                        p.iter().for_each(|p| a.dealloc(*p, l));
                    }
                }
                t.elapsed().as_nanos() as f64 / (30_000 * 32) as f64
            };
            println!("{size} bytes, taken and given back: {:.1} ns the system's, {:.1} ours", time(&System), time(&Pieces));
        }
    }
}
