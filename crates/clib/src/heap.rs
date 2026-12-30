//! Memory by the piece, over the system's own allocator. In front of each piece stands what is needed to give it back.

use crate::names;
use host::for_game;
use std::alloc::{GlobalAlloc, Layout, System, alloc_zeroed, dealloc};
use std::sync::atomic::{AtomicUsize, Ordering::*};
use sys::{Access, memory};

/// In front of each piece.
#[repr(C)]
struct Before {
    size: u64,
    /// From the start of what the system gave to the piece.
    back: u32,
    align: u32,
}
const BEFORE: usize = size_of::<Before>();

/// Bytes given out now.
static OUT: AtomicUsize = AtomicUsize::new(0);
pub fn given_out() -> usize {
    OUT.load(Relaxed)
}
/// Of them those in pieces with pages of their own (`ALONE`).
static ALONE_OUT: AtomicUsize = AtomicUsize::new(0);
pub fn given_out_alone() -> usize {
    ALONE_OUT.load(Relaxed)
}
/// Pieces up to this size come from where the port's own do (`sys::pieces`): the engine asks for a thousand a frame, and for tens of thousands as people come in. What was a small piece once stays
/// one, so larger ones are the system's heap's: those of a part of the city that is gone make room for others.
const SMALL: usize = 1 << 10;
/// Bytes of them given out now, with what stands in front of each.
static SMALL_OUT: AtomicUsize = AtomicUsize::new(0);
pub fn given_out_small() -> usize {
    SMALL_OUT.load(Relaxed)
}
/// Memory for one that has no pages of its own, all zeroes.
fn ask(l: Layout) -> *mut u8 {
    // SAFETY, for all of these: never of size zero.
    if l.size() <= SMALL {
        SMALL_OUT.fetch_add(l.size(), Relaxed);
        return unsafe { alloc_zeroed(l) };
    }
    let own = || unsafe { System.alloc_zeroed(l) };
    // (As below: the system may just be making its page file larger.)
    let p = own();
    if !p.is_null() {
        return p;
    }
    for _ in 0..20 {
        std::thread::sleep(std::time::Duration::from_millis(100));
        let p = own();
        if !p.is_null() {
            return p;
        }
    }
    if let Some(end) = NONE_LEFT.get() { end() } else { p }
}
/// Pieces from this size on have pages of their own from the system: what of them nobody has written to costs nothing, and what is given back is gone at once. (The
/// system's heap writes zeroes over pieces of up to a megabyte. The engine takes hundreds of that size at the start, places for the parts of packages, and most of
/// them stand empty. After the owner's First Light port, `crates/clib/src/heap.rs`, c9f1581.)
const ALONE: usize = 256 << 10;
/// Noted in `Before::align`, of whose bits a power of two of 16 and more leaves the lowest.
const ITS_OWN: u32 = 1;

/// For finding code that takes the lower 32 bits of an address, or of a distance, for the whole (development): every piece of a few KB up to a MB has the same lower
/// half of its address, each 4 GB behind the one before. (From the owner's First Light port, `crates/clib/src/heap.rs`.)
pub mod far {
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
    use sys::{Access, memory};

    static ON: AtomicBool = AtomicBool::new(false);
    /// Where they lie: far from everything the system gives by itself.
    const FROM: usize = 0x2000_0000_0000;
    const APART: usize = 4 << 30;
    const MOST: usize = 0x5000_0000_0000 / APART;
    /// Places that are free again, and the first one never used.
    static FREE: Mutex<(Vec<usize>, usize)> = Mutex::new((Vec::new(), 0));
    pub fn on() {
        ON.store(true, Relaxed);
    }
    pub(super) fn takes(size: usize) -> bool {
        ON.load(Relaxed) && (4096..=1 << 20).contains(&size)
    }
    pub(super) fn is(at: usize) -> bool {
        (FROM..FROM + MOST * APART).contains(&at)
    }
    /// So many bytes of zeroes, at a multiple of 64 KB.
    pub(super) fn take(size: usize) -> Option<*mut u8> {
        let mut l = FREE.lock().unwrap();
        for _ in 0..64 {
            let n = l.0.pop().or_else(|| (l.1 < MOST).then(|| { l.1 += 1; l.1 - 1 }))?;
            let (at, size) = (FROM + n * APART + (1 << 20), memory::pages(size));
            if memory::take(at, size).is_some() {
                if memory::fill(at, size, Access::Write) {
                    return Some(at as *mut u8);
                }
                memory::give_back(at, size);
            }
        }
        None
    }
    pub(super) fn give(at: *mut u8, size: usize) {
        let at = at as usize;
        memory::give_back(at, memory::pages(size));
        FREE.lock().unwrap().0.push((at - FROM) / APART);
    }
}

/// The PC has no memory left for what the game asks for: whoever started it says so, and it ends.
pub static NONE_LEFT: std::sync::OnceLock<fn() -> !> = std::sync::OnceLock::new();

/// A piece of zeroes; null when there is no memory.
pub fn take(size: usize, align: usize) -> *mut u8 {
    let align = align.max(16);
    if !align.is_power_of_two() || align > 1 << 20 || size > 1 << 40 {
        return std::ptr::null_mut();
    }
    if size >= ALONE && align <= memory::PAGE && !far::takes(size) {
        let all = memory::pages(size + align);
        let own = || {
            let p = memory::take(0, all)?;
            if memory::fill(p, all, Access::Write) {
                return Some(p);
            }
            memory::give_back(p, all);
            None
        };
        // (The system may just be making its page file larger.)
        let asked = |_| {
            std::thread::sleep(std::time::Duration::from_millis(100));
            own()
        };
        let Some(p) = own().or_else(|| (0..20).find_map(asked)) else {
            // (A size no PC has is a wrong number, which the game has to answer for.)
            if size < 1 << 32 && let Some(end) = NONE_LEFT.get() {
                end()
            }
            return std::ptr::null_mut();
        };
        let piece = (p + align) as *mut u8;
        // SAFETY: in front of it lies a step of the alignment, 16 bytes at least.
        unsafe { piece.sub(BEFORE).cast::<Before>().write(Before { size: size as u64, back: align as u32, align: align as u32 | ITS_OWN }) };
        OUT.fetch_add(size, Relaxed);
        ALONE_OUT.fetch_add(size, Relaxed);
        return piece;
    }
    // (The first place behind `Before` that is aligned: a whole step of the alignment.)
    let Ok(l) = Layout::from_size_align(size + align, align) else { return std::ptr::null_mut() };
    // SAFETY: never of size zero; `Before` lies within the first step.
    unsafe {
        let p = if far::takes(size) { far::take(size + align) } else { None }.unwrap_or_else(|| ask(l));
        if p.is_null() {
            return p;
        }
        let piece = p.add(align);
        piece.sub(BEFORE).cast::<Before>().write(Before { size: size as u64, back: align as u32, align: align as u32 });
        OUT.fetch_add(size, Relaxed);
        piece
    }
}
/// Gives a piece back (nothing for null).
///
/// # Safety
/// A piece from `take` that nobody uses any more.
pub unsafe fn give(piece: *mut u8) {
    if piece.is_null() {
        return;
    }
    // SAFETY: the caller's word.
    unsafe {
        let b = piece.sub(BEFORE).cast::<Before>();
        let (size, back, align) = ((*b).size as usize, (*b).back as usize, ((*b).align & !ITS_OWN) as usize);
        let its_own = (*b).align & ITS_OWN != 0;
        assert!(back == align && align.is_power_of_two(), "memory given back that wasn't given out, or written over in front ({piece:p}: {size:x} {back:x} {align:x})");
        (*b).back = 0;
        OUT.fetch_sub(size, Relaxed);
        if its_own {
            ALONE_OUT.fetch_sub(size, Relaxed);
            memory::give_back(piece as usize - back, memory::pages(size + align));
            return;
        }
        if far::is(piece as usize) {
            return far::give(piece.sub(back), size + align);
        }
        let l = Layout::from_size_align_unchecked(size + align, align);
        if l.size() <= SMALL {
            SMALL_OUT.fetch_sub(l.size(), Relaxed);
            dealloc(piece.sub(back), l);
        } else {
            System.dealloc(piece.sub(back), l);
        }
    }
}
/// # Safety
/// A piece from `take`.
pub unsafe fn size(piece: *const u8) -> usize {
    if piece.is_null() {
        return 0;
    }
    // SAFETY: the caller's word.
    unsafe { (*piece.sub(BEFORE).cast::<Before>()).size as usize }
}
/// Another size for a piece, with what was in it.
///
/// # Safety
/// As `give`.
pub unsafe fn resize(piece: *mut u8, new: usize, align: usize) -> *mut u8 {
    if piece.is_null() {
        return take(new, align);
    }
    // SAFETY: the caller's word.
    unsafe {
        if new == 0 {
            give(piece);
            return std::ptr::null_mut();
        }
        let p = take(new, align);
        if !p.is_null() {
            std::ptr::copy_nonoverlapping(piece, p, size(piece).min(new));
            give(piece);
        }
        p
    }
}

for_game! {
    fn memalign(align: usize, size: usize) -> *mut u8 {
        take(size, align)
    }
    fn free(piece: *mut u8) {
        // SAFETY: the program's own piece.
        unsafe { give(piece) }
    }
}
names! { memalign, free }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pieces_are_aligned_empty_and_given_back() {
        let l: Vec<_> = (0..400usize).map(|i| (take(i * 37, 16 << (i % 9)), i * 37, 16 << (i % 9))).collect();
        for (p, n, a) in &l {
            assert!(!p.is_null() && (*p as usize).is_multiple_of(*a));
            unsafe {
                assert_eq!(size(*p), *n);
                assert!((0..*n).all(|i| *p.add(i) == 0));
                std::ptr::write_bytes(*p, 0xAB, *n);
            }
        }
        for (p, n, a) in l {
            unsafe {
                let q = resize(p, n * 2 + 1, a);
                assert!((0..n).all(|i| *q.add(i) == 0xAB) && *q.add(n) == 0 && (q as usize).is_multiple_of(a));
                give(q);
            }
        }
        assert!(take(1, 3).is_null() || unsafe { give(take(1, 3)) } == ());
    }

    #[test]
    fn large_ones_have_pages_of_their_own() {
        for (n, a) in [(ALONE, 16), (1 << 20, 0x100), ((3 << 20) + 5, 0x4000), (ALONE - 1, 64)] {
            let p = take(n, a);
            assert!((p as usize).is_multiple_of(a));
            unsafe {
                assert_eq!((size(p), *p, *p.add(n - 1)), (n, 0, 0));
                std::ptr::write_bytes(p, 0xCD, n);
                let q = resize(p, 2 * n, a);
                assert_eq!((size(q), *q, *q.add(n - 1), *q.add(n)), (2 * n, 0xCD, 0xCD, 0));
                // (What isn't needed any more can be let go of, and be written again.)
                let from = (q as usize).next_multiple_of(memory::PAGE);
                memory::forget(from, memory::PAGE);
                std::ptr::write_bytes(from as *mut u8, 0xEF, memory::PAGE);
                assert_eq!(*(from as *const u8).add(7), 0xEF);
                give(q);
            }
        }
        assert_eq!(given_out_alone(), 0);
    }
}
