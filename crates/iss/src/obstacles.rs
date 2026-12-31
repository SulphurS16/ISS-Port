//! Whether a thing in people's way stands or moves.
//!
//! What stands or lies about on the ground people walk on (cars, crates, wreckage; the paths' manager, 0x1d2e6c0, knows each by the number at its +0x2d8) is one of two things to them. Standing: the ground is cut
//! out around it, and the ways and the cover beside it are worked out anew each time it has moved by a centimetre. Moving: people only go round it. The engine tells them apart by how far a thing went from one
//! frame to the next (0x3933b0 keeps that at +0x340, 0x393240 asks a frame later): more than a centimetre is moving. At the 35 to 45 frames a second the console makes that is 40 cm a second. At 240 it was
//! 2.4 m a second. So what rolled, was pushed or hung in the air more slowly than that counted as standing, and the ground, the ways and the cover around it were worked out anew in nearly every frame:
//! in neon's Karmic Attack for half a dozen things at once (2026-12-31).
//!
//! So here the way it went is that of one of the console's frames. In longer frames it stays as it is.
//!
//! `obstacles on|off` in a list of steps, `ISS_OBSTACLES=0`: as the engine has it, to compare.

use crate::graphics::calls::rd;
use std::sync::LazyLock;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

static OURS: LazyLock<AtomicBool> = LazyLock::new(|| AtomicBool::new(!std::env::var("ISS_OBSTACLES").is_ok_and(|v| v == "0")));
pub fn set(on: bool) {
    OURS.store(on, Relaxed);
}

/// The game's clock in ticks of 1/1440 s, and as many of them as a frame of the console's lasts (as `often.rs` has it: 40 a second).
const NOW: u32 = 0xe16294;
const FRAME: i32 = 1440 / 40;
/// Of such a thing: its number with the paths' manager; which of the two it is by the game's own word (-1: by how it moves); how far it went, and when it was looked at the time before.
const NUMBER: usize = 0x2d8;
const SAID: usize = 0x2dc;
const WENT: usize = 0x340;
const BEFORE: usize = 0x324;

/// How far something goes in a frame of the console's that went so far in so many ticks.
fn in_a_frame(went: f32, ticks: i32) -> f32 {
    if (1..FRAME).contains(&ticks) { went * FRAME as f32 / ticks as f32 } else { went }
}

host::for_game! {
    /// The place of such a thing has changed.
    fn moved(thing: usize) {
        // SAFETY: the engine's own thing, whose fields its function reads and writes right here; its clock.
        unsafe {
            let asked = OURS.load(Relaxed) && rd::<i32>(thing + NUMBER) != -1 && rd::<i32>(thing + SAID) == -1;
            own::moved()(thing);
            if asked {
                let ticks = rd::<i32>(host::at(NOW)).wrapping_sub(rd(thing + BEFORE));
                let went = (thing + WENT) as *mut f32;
                went.write(in_a_frame(went.read(), ticks));
            }
        }
    }
}
host::ours! {
    moved(also): 0x3933b0, fn(usize), moved;
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Half a metre a second is moving at every rate, 30 cm a second standing, as at the console's 40.
    #[test]
    fn moving_is_moving_at_every_rate() {
        for ticks in [2, 4, 6, 7, 9, 12, 16, 24, 30, 36] {
            let way = |speed: f32| in_a_frame(speed * ticks as f32 / 1440.0, ticks);
            assert!(way(50.0) > 1.0 && way(30.0) < 1.0, "{ticks}");
        }
        assert_eq!([in_a_frame(1.5, 48), in_a_frame(1.5, 0), in_a_frame(0.0, 5)], [1.5, 1.5, 0.0]);
    }
}
