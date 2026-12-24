//! The engine's pools of equal pieces: blocks of memory that are divided into them, the free ones in a chain. Much of the engine names a piece by its number instead of
//! its address (30 bits instead of 64), the scripts' pieces for one.
//!
//! **Which piece an address is** the engine finds by going through the pool's blocks, and it looks only at the lower 32 bits of how far the address is from a
//! block's beginning (0x5fc820, and once more at 0x5fc8b0). On the PS4 a pool's blocks lay close together, so that was enough. Here the system puts them anywhere,
//! and two blocks almost a multiple of 4 GB apart look the same that way: a piece gets the number of another one, whose neighbours are then written into
//! wherever it is linked. The owner's First Light port found it (its `crates/ifl/src/pools.rs`, taken from there): seen once in that game as a broken chain of
//! free pieces after a jump to another mission, and forced by a heap that puts all blocks so (`ISS_HEAP_FAR=1` here). This game has the function word for word.

use host::{for_game, ours};

/// A pool, as far as it is read here.
#[repr(C)]
struct Pool {
    _a: u32,
    /// Pieces in the first block, where that is of another size (0: it isn't), and the block's bytes.
    first: i32,
    first_bytes: u64,
    /// Pieces and bytes of each other block.
    each: i32,
    _b: u32,
    each_bytes: u32,
    _c: [u32; 3],
    /// Of a piece.
    size: u64,
    _d: [u64; 2],
    /// The blocks, how many there are.
    blocks: *const usize,
    count: i32,
    _e: [u32; 3],
    /// The number of the first piece.
    base: i32,
}
const _: () = assert!(std::mem::offset_of!(Pool, size) == 0x28 && std::mem::offset_of!(Pool, blocks) == 0x40 && std::mem::offset_of!(Pool, base) == 0x58);

/// The number of the piece at an address; one less than the first piece's where it isn't one of the pool's.
fn number_of(p: &Pool, blocks: &[usize], piece: usize) -> i32 {
    let own = |block: usize, bytes: u64| Some(piece.wrapping_sub(block) as u64).filter(|d| *d < bytes).map(|d| (d / p.size) as i32);
    let first = (p.first_bytes != 0) as usize;
    if piece != 0 {
        if let Some(n) = blocks.first().filter(|_| first == 1).and_then(|b| own(*b, p.first_bytes)) {
            return n + p.base;
        }
        for (i, b) in blocks.iter().skip(first).enumerate() {
            if let Some(n) = own(*b, p.each_bytes as u64) {
                return i as i32 * p.each + n + p.first + p.base;
            }
        }
    }
    p.base - 1
}
for_game! {
    fn number(pool: *const Pool, piece: usize) -> i32 {
        // SAFETY: the engine's own pool, with its list of blocks.
        unsafe {
            let p = &*pool;
            let n = p.count.max(0) as usize;
            number_of(p, if n == 0 { &[] } else { std::slice::from_raw_parts(p.blocks, n) }, piece)
        }
    }
}
ours! {
    number: 0x5fc820, fn(*const Pool, usize) -> i32, number;
    number_too: 0x5fc8b0, fn(*const Pool, usize) -> i32, number;
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn blocks_a_multiple_of_4_gb_apart_are_told_apart() {
        let mut p: Pool = unsafe { std::mem::zeroed() };
        (p.first, p.first_bytes, p.each, p.each_bytes, p.size, p.base) = (100, 8800, 64, 5632, 88, 1000);
        let blocks = [0x16c_0001_0000, 0x16d_0001_0000, 0x16e_0001_0000];
        assert_eq!(number_of(&p, &blocks, blocks[0] + 88 * 3), 1003);
        assert_eq!(number_of(&p, &blocks, blocks[1] + 88 * 3), 1103);
        assert_eq!(number_of(&p, &blocks, blocks[2] + 88 * 63), 1000 + 100 + 64 + 63);
        // Before a block, behind it, nothing at all.
        assert_eq!([blocks[1] - 88, blocks[1] + 5632, 0].map(|a| number_of(&p, &blocks, a)), [999; 3]);
        // Without a first block of its own size.
        (p.first, p.first_bytes) = (0, 0);
        assert_eq!(number_of(&p, &blocks, blocks[1] + 88), 1000 + 64 + 1);
        assert_eq!(number_of(&p, &[], blocks[1]), 999);
    }
}
