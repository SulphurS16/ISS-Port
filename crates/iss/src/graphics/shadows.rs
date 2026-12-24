//! How fine the shadow maps are, and how far off the sun's shadows end (`graphics.shadows`, `graphics.shadow_distance`).
//!
//! The maps have their sizes in the program's data, and all that draws or reads them goes by those numbers. The engine makes its sets of them once, when it
//! starts, in its own memory, one behind the other: there is no room for larger ones. Others get places of the port's own, addresses that nothing else lies
//! at (nobody reads a shadow map as memory, so none stands behind them), and take the old ones' places in the engine's objects between two frames.
//!
//! (After the owner's First Light port, `crates/ifl/src/effects.rs`, `targets.rs`: the numbers and which set goes by which.)

use super::{between, core, pictures};
use crate::say;
use std::cell::Cell;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

/// How fine they are to be each way, in halves of the PS4's, and how fine they are.
static FINE: AtomicU32 = AtomicU32::new(2);
static ARE: AtomicU32 = AtomicU32::new(2);
pub fn fine(halves: u32) {
    FINE.store(halves, Relaxed);
}
/// Where the sizes stand, how large the PS4's are, the largest each is to become: the sun's (three a frame, near to far; the first has a size of its own),
/// the lamps' (four in a set). (The rain's, 1024 at 0xdf9d30, only says where it is dry.)
const MAPS: [(u32, u32, u32); 3] = [(0xdf9d2c, 2048, 8192), (0xdf9d38, 2048, 8192), (0xdf9d3c, 2048, 4096)];
/// The engine's sets of them (in the object with all its targets), and which of the sizes each goes by.
const SETS: [(u32, usize); 2] = [(0x12df4, 0), (0x14c24, 2)];
const TARGETS: u32 = 0xe682b0;
/// A set: its bytes, its layers and the depth's, the wishes of its first target; what its memory is for, by the engine's number.
const SET: usize = 0x78c;
const LAYERS: usize = 0xc;
const WISHES: usize = 0xf4;
const FOR_SHADOWS: u32 = 0x2b;
/// The port's places for them: one for each set, large enough for the finest.
const PLACES: u64 = super::size::ALL_NAMES;
const PLACE: u64 = 0x1_0000_0000;

thread_local! {
    /// While one is made: where its next piece goes.
    static NEXT: Cell<u64> = const { Cell::new(0) };
}
/// A place for a piece the engine takes, if it is for one of these.
pub fn place(size: u64, align: u64) -> Option<u64> {
    let at = NEXT.get().next_multiple_of(align.max(256));
    (at != 0).then(|| {
        NEXT.set(at + size);
        at
    })
}

fn sizes(halves: u32) -> [u32; 3] {
    MAPS.map(|(_, its, most)| (its * halves / 2).min(most))
}
/// Between two frames, on the engine's main thread: other maps, if they are to be finer or coarser from now on.
pub fn look() {
    let halves = FINE.load(Relaxed);
    if ARE.swap(halves, Relaxed) == halves {
        return;
    }
    let l = sizes(halves);
    // (Nothing on its way may meet maps of another size.)
    between::alone(|| {
        let g = core().g;
        g.wait(g.next_submission() - 1);
        for ((at, ..), n) in MAPS.iter().zip(l) {
            // SAFETY: the program's own numbers, which nobody reads between two frames.
            unsafe { *(host::at(*at) as *mut u32) = n };
        }
        for (k, (o, which)) in SETS.iter().enumerate() {
            // SAFETY: the engine's own sets, which nobody uses now.
            unsafe { again(host::at(TARGETS) + *o as usize, l[*which], PLACES + k as u64 * PLACE) };
        }
    });
    say!("shadow maps: the sun's {}, the lamps' {} points each way", l[0], l[2]);
}
/// Makes a set of one depth map anew, so many points each way, at a place of the port's.
///
/// # Safety
/// One of the engine's sets, while nobody uses it.
unsafe fn again(set: usize, size: u32, place: u64) {
    pictures::forget_targets(place, PLACE);
    let mut new = [0u32; SET / 4];
    let o = new.as_mut_ptr() as usize;
    // SAFETY: the engine's own functions, for a set with room for all of one; the old one is replaced whole.
    unsafe {
        let [layers, deep] = ((set + LAYERS) as *const [u32; 2]).read_unaligned();
        let wishes = ((set + WISHES) as *const u32).read_unaligned();
        theirs::empty()(o);
        NEXT.set(place);
        theirs::make()(o, size, size, 1, &wishes, FOR_SHADOWS, 0, 0, layers, deep);
        NEXT.set(0);
        std::ptr::copy_nonoverlapping(new.as_ptr().cast::<u8>(), set as *mut u8, SET);
    }
}

/// How far off the sun's shadows end, in hundredths of the game's own.
static REACH: AtomicU32 = AtomicU32::new(100);
pub fn reach(hundredths: u32) {
    REACH.store(hundredths, Relaxed);
}
host::for_game! {
    /// How far that is: the scene's own wish, or 200 m.
    fn sun_reach(sun: usize) -> f32 {
        own::sun_reach()(sun) * REACH.load(Relaxed) as f32 / 100.0
    }
}
host::ours! {
    sun_reach(also): 0x26ea10, fn(usize) -> f32, sun_reach;
}
host::theirs! {
    empty: 0x2ffce0, fn(usize);
    make: 0x2ffeb0, fn(usize, u32, u32, i32, *const u32, u32, usize, usize, u32, u32);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sizes_go_with_the_wish() {
        assert_eq!([1, 2, 4, 8].map(sizes), [[1024; 3], [2048; 3], [4096; 3], [8192, 8192, 4096]]);
        // (Four layers of the lamps' largest fit into a place, and it all lies within the 40 bits of a description.)
        assert!(4096u64 * 4096 * 4 * 4 < PLACE && 8192u64 * 8192 * 4 < PLACE && PLACES + 2 * PLACE < 1 << 40);
        assert_eq!(place(256, 256), None);
        NEXT.set(PLACES);
        assert_eq!([place(100, 0x1_0000), place(100, 0x1_0000)], [Some(PLACES), Some(PLACES + 0x1_0000)]);
        NEXT.set(0);
    }
}
