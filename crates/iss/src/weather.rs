//! Rain at a cut.
//!
//! The engine draws rain and sparks as streaks: from where a drop is to where it was in the picture a moment ago. Where the camera is put somewhere else (the
//! engine's mark for that, +0x694 of the view) everything else that looks back is told that the frame before was seen from the same place; what makes the streaks
//! isn't, so they reach from the one camera to the other, across the whole picture, for a frame. Two things hold that way then:
//!
//! * Rain takes the camera's speed, which 0x3ecb20 makes of the way the view's origin went (+0x410, by 0x581240: the one thing there that a cut doesn't put back).
//! * An emitter's block for the card has where it was the frame before in its second half (0x3f5e30); one that goes along with the camera jumps with it.
//!
//! A slip of the game's own, there on a PS4 too. Found by the owner's First Light port (`crates/ifl/src/weather.rs` there, 3fe7a53), whose snow keeps such a way longer;
//! no program of this game does (`crates/shaders/examples/find.rs`, all 900 with a thirtieth of a second in them). `ISS_CUTS=0`: as the game has it, to compare.

use crate::display::SHOWN;
use host::{for_game, ours};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

fn mended() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("ISS_CUTS").map_or(true, |v| v != "0"))
}
/// Of a view: whether it was put somewhere else this frame, the way its origin went.
const PUT_ELSEWHERE: usize = 0x694;
const WAY: usize = 0x410;
/// The main view and the one particles are made for.
const VIEWS: [u32; 2] = [0x7f2d2b8, 0x7f2d2c8];
/// The frame in which one of them was last put somewhere else. (An emitter that goes along with the camera gets its place at the end of its turn, 0x3ef690, for the
/// next frame's block.)
static CUT: AtomicU64 = AtomicU64::new(u64::MAX);
/// Whoever goes further in the frame of a cut (centimetres) went along with the camera.
const FAR: f32 = 100.0;

for_game! {
    /// A view gets its place for the frame, and what it needs of the frame before.
    fn view_placed(view: usize) {
        // SAFETY: the engine's pointer to its main view, on the thread that works on it.
        unsafe {
            if *(host::at(VIEWS[0]) as *const usize) == view {
                crate::graphics::resolve::looks_ahead(view);
            }
        }
        own::view_placed()(view);
        // SAFETY: the engine's own view, on the thread that has just written it.
        unsafe {
            if mended() && *((view + PUT_ELSEWHERE) as *const i32) != 0 {
                *((view + WAY) as *mut [f32; 4]) = [0.0; 4];
                if VIEWS.iter().any(|v| *(host::at(*v) as *const usize) == view) {
                    CUT.store(SHOWN.load(Relaxed), Relaxed);
                }
            }
        }
    }
    /// An emitter's block for the card: where it is, then the same of the frame before (0x100 bytes each, its place at 0x30).
    fn emitter_placed(emitter: usize) {
        own::emitter_placed()(emitter);
        // SAFETY: the engine's own emitter, whose block it has just written.
        unsafe {
            let block = *((emitter + 0x70) as *const *mut [f32; 64]);
            let far = |a: &[f32; 64], b: &[f32; 64]| (12..15).map(|i| (a[i] - b[i]).powi(2)).sum::<f32>();
            if mended() && SHOWN.load(Relaxed).wrapping_sub(CUT.load(Relaxed)) <= 2 && far(&*block, &*block.add(1)) > FAR * FAR {
                block.copy_to(block.add(1), 1);
            }
        }
    }
}
ours! {
    view_placed(also): 0x581240, fn(usize), view_placed;
    emitter_placed(also): 0x3f5e30, fn(usize), emitter_placed;
}
