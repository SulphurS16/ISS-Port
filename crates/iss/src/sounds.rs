//! The game's own sounds of its menus, for the port's pages.
//!
//! A sound that comes from nowhere in the world is started by its number (the hash of its name): 0x482f30, as the engine's menus do it; scripts go through
//! 0x483010 (such a one) and 0x483410 (one of an object's). Which one belongs to what was heard with `sounds on` in a list of steps (`TELL`).

use crate::say;
use host::{for_game, ours, theirs};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

/// What the game's own list of options sounds like (heard with `sounds on`, 2026-12-24): another row, another value, a bar's next step, the list opens, back
/// again.
pub const ROW: u64 = 0x8283_4aff_d1f7_cfb8;
pub const VALUE: u64 = 0x8283_4ad8_bcb1_49a2;
pub const STEP: u64 = 0xa1b1_d8f0_a8cc_2cae;
pub const PAGE: u64 = 0x012c_88ce_e0e6_12a8;
pub const BACK: u64 = 0xa471_7d63_0cf1_597e;

/// For tests: every sound that starts is told, with its number.
pub static TELL: AtomicBool = AtomicBool::new(false);

/// No sound starts (what the pointer does in one go is heard once).
pub static QUIET: AtomicBool = AtomicBool::new(false);
/// A sound's number, or none if it isn't to be heard.
fn heard(number: u64) -> u64 {
    if QUIET.load(Relaxed) { u64::MAX } else { number }
}
theirs! {
    start: 0x482f30, fn(usize, *const *const [u32; 2], u64);
}
/// Starts one. For the game's main thread.
pub fn play(number: u64) {
    // (A text of the engine's kind with nothing in it, held by nobody.)
    static NOTHING: [u32; 2] = [0; 2];
    let nothing: *const [u32; 2] = &NOTHING;
    if number != 0 {
        theirs::start()(0, &nothing, number);
    }
}
for_game! {
    fn plain(out: usize, a: usize, b: usize, number: u64) -> usize {
        if TELL.load(Relaxed) {
            say!("sound {number:016x}");
        }
        own::plain()(out, a, b, heard(number))
    }
    // (`loud` goes in a register of its own, whatever it is to the engine.)
    fn of_one(loud: f64, out: usize, who: usize, a: usize, number: u64, b: usize, c: u32) -> usize {
        if TELL.load(Relaxed) {
            say!("sound {number:016x} of {who:x}");
        }
        own::of_one()(loud, out, who, a, heard(number), b, c)
    }
}
ours! {
    plain(also): 0x483010, fn(usize, usize, usize, u64) -> usize, plain;
    of_one(also): 0x483410, fn(f64, usize, usize, usize, u64, usize, u32) -> usize, of_one;
}
