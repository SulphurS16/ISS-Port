//! Memory by the piece, over the system's own allocator. In front of each piece stands what is needed to give it back.

use crate::names;
use host::for_game;
use std::alloc::{Layout, alloc_zeroed, dealloc};
use std::sync::atomic::{AtomicUsize, Ordering::*};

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

/// A piece of zeroes; null when there is no memory.
pub fn take(size: usize, align: usize) -> *mut u8 {
    let align = align.max(16);
    if !align.is_power_of_two() || align > 1 << 20 || size > 1 << 40 {
        return std::ptr::null_mut();
    }
    // (The first place behind `Before` that is aligned: a whole step of the alignment.)
    let Ok(l) = Layout::from_size_align(size + align, align) else { return std::ptr::null_mut() };
    // SAFETY: never of size zero; `Before` lies within the first step.
    unsafe {
        let p = alloc_zeroed(l);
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
        let (size, back, align) = ((*b).size as usize, (*b).back as usize, (*b).align as usize);
        assert!(back == align && align.is_power_of_two(), "memory given back that wasn't given out, or written over in front ({piece:p})");
        (*b).back = 0;
        OUT.fetch_sub(size, Relaxed);
        dealloc(piece.sub(back), Layout::from_size_align_unchecked(size + align, align));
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
}
