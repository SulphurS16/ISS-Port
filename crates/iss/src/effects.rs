//! How strong the picture's effects are, and how far off things keep their detail.
//!
//! Once a frame the engine works out, from the time of day and from what scenes and places put over it, how much motion blur, focus, glow, darkening at the
//! edges and grain the picture gets (0x1ba7c0), and its steps read that record. The player's share is taken right there; a step whose share is nought the engine
//! leaves out itself where it does so for scenes without it.
//!
//! (After the owner's First Light port, `crates/ifl/src/effects.rs`; this game's record is the shorter one.)

use host::{for_game, ours};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

/// In hundredths of the game's own.
static SHARES: [AtomicU32; 7] = [const { AtomicU32::new(100) }; 7];
/// The settings' names for them, and which numbers of the record each stands for.
const EFFECTS: [(&str, &[usize]); 7] = [
    // (0x580e80: all things go over to simpler forms so much further off, and are left out so much further off.)
    ("graphics.detail_distance", &[0xc]),
    ("graphics.motion_blur", &[0xe8]),
    // (The focus' width, and how much what lies far off is blurred.)
    ("graphics.depth_of_field", &[0xc4, 0xe4]),
    // (Of the scene, of the sky.)
    ("graphics.bloom", &[0xec, 0xf0]),
    ("graphics.lens_flares", &[0x104]),
    // (Across and down: how far in it begins.)
    ("graphics.vignette", &[0x110, 0x114]),
    ("graphics.film_grain", &[0x158]),
];
/// Whether a setting is one of these; then it is in force.
pub fn set(key: &str, hundredths: u32) -> bool {
    let i = EFFECTS.iter().position(|e| e.0 == key);
    i.into_iter().for_each(|i| SHARES[i].store(hundredths, Relaxed));
    i.is_some()
}

/// Of the engine's object: where the record begins.
const RECORD: usize = 0x90;
for_game! {
    /// The frame's effects are worked out.
    fn worked_out(o: usize) {
        own::worked_out()(o);
        for ((_, numbers), share) in EFFECTS.iter().zip(&SHARES) {
            let share = share.load(Relaxed);
            if share != 100 {
                for n in *numbers {
                    // SAFETY: a number of the record the engine has just written, on the one thread that does.
                    unsafe { *((o + RECORD + n) as *mut f32) *= share as f32 / 100.0 };
                }
            }
        }
    }
}
ours! {
    worked_out(also): 0x1ba7c0, fn(usize), worked_out;
}
