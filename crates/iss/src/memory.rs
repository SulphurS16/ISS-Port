//! The game's memory: two large blocks it divides itself (what the processor writes for the card, and what the card works with), and
//! its heap, which is the port's own allocator.

use clib::heap;
use host::{for_game, ours};
use sys::{Access, memory};

/// What the game is told there is. The card's block takes what is left beside the first block and the heap.
const ALL: u64 = 5056 << 20;
/// Addresses the card's descriptions can hold (40 bits), where nothing of the system's lies.
const PLACES: [usize; 4] = [0x20_0000_0000, 0x30_0000_0000, 0x40_0000_0000, 0x50_0000_0000];

/// (`ISS_TAKEN=1`, a test: as if the system had put something of its own where the port wants its blocks, as it does now and then.)
pub fn taken() {
    if std::env::var("ISS_TAKEN").is_ok_and(|v| v == "1") {
        let n = [0x20, 0x21, 0x22, 0x30].iter().filter(|w: &&usize| memory::take((**w << 32) + (40 << 20), 1 << 16).is_some()).count();
        crate::say!("{n} places are taken, for a test");
    }
}

/// The kind of the block the card works with, and what the other one gets besides.
const CARDS: u32 = 3;
const MORE: usize = 128 << 20;

/// Those taken so far: where, how long.
pub static BLOCKS: std::sync::Mutex<Vec<(usize, usize)>> = std::sync::Mutex::new(Vec::new());

/// One of the engine's blocks: size, a number of the PS4's, where it lies.
#[repr(C)]
struct Block {
    size: u64,
    number: u64,
    at: u64,
}

// SAFETY, for all of these: the engine's own objects and pieces.
for_game! {
    fn take_block(b: *mut Block, size: u64, kind: u32, _access: u32) -> bool {
        let b = unsafe { &mut *b };
        if b.at != 0 {
            return true;
        }
        // (The first block gets some more: pieces of the other come here too, `graphics::placement`.)
        let cards = kind == CARDS;
        let n = memory::pages(size as usize) + if cards { 0 } else { MORE };
        // (Filled with zeroes where it is first touched: what the game never uses costs nothing.)
        let noted = crate::files::KEEP.load(std::sync::atomic::Ordering::Relaxed);
        let Some(at) = PLACES.iter().find_map(|p| if noted { memory::take_noted(*p, n) } else { memory::take(*p, n) }) else { return false };
        BLOCKS.lock().unwrap().push((at, n));
        crate::say!("a block of {} MB at {at:#x}", n >> 20);
        // (The card's: memory only where something lies, if it lies on the card. Else the card reads all of it here.)
        let on_card = cards && crate::graphics::placement::card_block(at, n);
        if !noted && !(on_card && crate::graphics::behind::side(at as u64, n as u64)) && !memory::fill(at, n, Access::Write) {
            crate::say!("there isn't enough memory for a block of {} MB", n >> 20);
            return false;
        }
        // SAFETY: filled just now; the game gives its blocks back only at its end.
        if on_card {
            crate::say!("  it lies on the card");
        } else if let Err(e) = unsafe { crate::graphics::show_memory(at as u64, n as u64) } {
            crate::end(Err(&format!("the card can't be shown the game's memory: {e}")));
        }
        if noted {
            // (The card's driver touches all of it.)
            memory::written(at, n);
        }
        *b = Block { size: n as u64, number: 0, at: at as u64 };
        true
    }
    fn give_block_back(b: *mut Block) {
        let b = unsafe { &mut *b };
        if b.at != 0 {
            memory::give_back(b.at as usize, b.size as usize);
        }
        *b = Block { size: 0, number: 0, at: 0 };
    }
    fn the_heap() -> usize {
        host::at(0x1d20c50)
    }
    fn heap_take(_heap: usize, size: usize, align: usize) -> *mut u8 {
        heap::take(size, align)
    }
    fn heap_resize(_heap: usize, piece: *mut u8, size: usize, align: usize) -> *mut u8 {
        unsafe { heap::resize(piece, size, align) }
    }
    fn heap_give(_heap: usize, piece: *mut u8) {
        unsafe { heap::give(piece) }
    }
    fn sceKernelGetDirectMemorySize() -> u64 {
        ALL
    }
}
ours! {
    take_block: 0x2ff4b0, fn(*mut Block, u64, u32, u32) -> bool, take_block;
    give_block_back: 0x2ff540, fn(*mut Block), give_block_back;
    the_heap: 0x2ff6e0, fn() -> usize, the_heap;
    heap_take: 0x2ff690, fn(usize, usize, usize) -> *mut u8, heap_take;
    heap_resize: 0x2ff6b0, fn(usize, *mut u8, usize, usize) -> *mut u8, heap_resize;
    heap_give: 0x2ff6d0, fn(usize, *mut u8), heap_give;
}
crate::system! {
    sceKernelGetDirectMemorySize,
}
