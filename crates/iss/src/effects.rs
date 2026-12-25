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

/// Of the engine's object: where the record begins; in it, how strongly what moves is blurred.
const RECORD: usize = 0x90;
const BLUR: usize = 0xe8;
/// The step of the clock slow motion doesn't slow, which the engine goes by there; and the time its blur spans.
const PLAIN: u32 = 0xe162a8;
const SPAN: f32 = 0.0166;
/// How much more of its own way a frame is blurred by. The engine brings the way of a frame to that of a sixtieth of a second (0x1a9600, 0x1a9c00), but only from
/// longer frames: the console had no shorter ones. At 240 frames a second a quarter of the blur was left. (After the owner's Bloodborne port, 7906d26.)
fn longer(step: f32) -> f32 {
    if step > 0.0005 { (SPAN / step).max(1.0) } else { 1.0 }
}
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
        // SAFETY: as above, and the engine's clock.
        unsafe { *((o + RECORD + BLUR) as *mut f32) *= longer(*(host::at(PLAIN) as *const f32)) };
    }
}
ours! {
    worked_out(also): 0x1ba7c0, fn(usize), worked_out;
}

#[cfg(test)]
mod tests {
    #[test]
    fn blur_spans_a_sixtieth() {
        // By the engine's own share of a frame's way, times ours: the same time at every rate.
        let spans = |rate: f32| 0.0166 / (1.0 / rate).max(0.0166) * super::longer(1.0 / rate) / rate;
        assert!([30.0, 60.0, 144.0, 240.0, 1000.0].iter().all(|r| (spans(*r) - 0.0166).abs() < 0.0002));
        assert_eq!(super::longer(0.0), 1.0);
    }
}
