//! The light of the scene on pictures larger than a PS4 Pro's.
//!
//! One program on the card lights everything solid, in tiles of 16 points (0x16ac40, `LIGHT`). In its constants stand the planes between the tiles' columns, then
//! those between their rows (0x16a4e0 works them out), with room for 200 columns and 128 rows: 3200 by 2048 points. Beyond that the lamps' light at the right and
//! at the lower edge is wrong. Here both have room for the widest picture any card can have: the numbers that say so are others, in the engine's code
//! (`numbers`) and in the program (`PROGRAMS`).
//!
//! The same program writes down which lamps reach each tile, for what is lit as it is drawn (particles, glass, hair): 128 numbers a tile, with room for 200 by
//! 128 tiles again. Those beyond had none. That list has addresses for the largest scene there can be, and its description says how much of it there is: as much
//! as this one has tiles (`room_for`), and only so much memory stands behind it (`behind`).
//!
//! (After the owner's First Light port, `crates/ifl/src/tiles.rs`.)

use super::size;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

/// So many planes: one more than tiles across 16384 points.
const MOST: usize = 1025;
/// Where the tables begin in the program's constants (slot 0), and how long those are.
const COLUMNS: usize = 0x120;
const ROWS: usize = COLUMNS + MOST * 16;
pub const SIZE: usize = ROWS + MOST * 16;
/// The program, by its code.
const LIGHT: u64 = 0x5af3_cf10_d1d6_c3e6;

/// In 0x16ac40: how long the block is, for how many columns there is room, where the rows begin, for how many of those.
pub fn numbers() -> Vec<host::Number> {
    let n = |at, was, is: usize| host::Number { at, was, is: is as u32 };
    vec![n(0x16acac, 0x15c0, SIZE), n(0x16acdc, 0xc9, MOST), n(0x16aced, 0xdb0, ROWS), n(0x16ad37, 0x81, MOST)]
}
/// In the program: where the rows begin.
pub static PROGRAMS: [gnm::shaders::program::Number; 1] = [gnm::shaders::program::Number { program: LIGHT, word: 0x15c / 4, was: 0xdb0, is: ROWS as u32 }];

/// The tiles' lists: how many numbers of two bytes each has, and for how many the engine takes memory.
const EACH: usize = 128;
const ITS_BYTES: usize = 200 * 128 * EACH * 2;
/// Their description in the engine's object of lamps.
const LISTS: usize = 0x15c;
/// Where that object lies. (Nought: it isn't there yet.)
static LAMPS: AtomicUsize = AtomicUsize::new(0);
fn tiles((w, h): (u32, u32)) -> usize {
    w.div_ceil(16) as usize * h.div_ceil(16) as usize
}
/// How many bytes to take for a piece the engine takes for its lamps: as many addresses as the largest scene has tiles for, where it is that list.
pub fn piece(size: u64) -> Option<u64> {
    (size == ITS_BYTES as u64).then(|| (tiles(size::MOST) * EACH * 2) as u64)
}
/// The lamps are there.
pub fn started(lamps: usize) {
    LAMPS.store(lamps, Relaxed);
    room_for(size::wished().1);
}
/// Between two frames, the card at rest: the lists are as many as a scene of this size has tiles.
pub fn room_for(scene: (u32, u32)) {
    let lamps = LAMPS.load(Relaxed);
    if lamps != 0 {
        // SAFETY: the engine's own description of its list (its third word: how many numbers), which nobody reads now.
        unsafe { ((lamps + LISTS + 8) as *mut u32).write_unaligned((tiles(scene) * EACH) as u32) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_ps4_pro_fills_the_engines_own_room() {
        assert_eq!((tiles((3200, 2048)) * EACH * 2, tiles((1920, 1080))), (ITS_BYTES, 120 * 68));
        assert_eq!(piece(ITS_BYTES as u64), Some(960 * 540 * 256));
        assert_eq!(piece(4096), None);
        assert!(size::MOST.0.div_ceil(16) < MOST as u32 && size::MOST.1.div_ceil(16) < MOST as u32);
    }
}
