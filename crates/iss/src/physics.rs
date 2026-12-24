//! How finely the physics goes through a frame.
//!
//! The engine steps its physics once a frame (0x3a9770) and has the solver go through that in small steps: as many as make each at most 1/90 s, but at least four,
//! with the contacts' stiffness worked out for their length. At the console's 30 to 60 frames a second that is 120 to 240 small steps a second. At 450 it would be
//! 1,800: four times the work, and every small step rounds a body's place, so that people drifted off their own.
//!
//! So a frame shorter than the console's shortest gets as many as make 240 a second, one at least; the stiffness for that length as the engine works it out. What
//! counts is how long the frame really takes: in slow motion the console has 240 a second, too.
//! (After the owner's First Light port, `crates/ifl/src/physics.rs`, 143a4ae: the same engine one game later.)

use crate::graphics::calls::rd;
use std::sync::LazyLock;

/// The engine's own number instead, to compare.
static THEIRS: LazyLock<bool> = LazyLock::new(|| std::env::var("ISS_PHYSICS").is_ok_and(|v| v == "0"));

/// Of the physics' world: what it is at (1: a step begins), the solver's numbers, how many small steps.
const AT: usize = 0x390;
const SOLVER: usize = 0x1f0;
const STEPS: usize = 0x2b4;
/// How long the frame really is, of the engine's clock.
const FRAME: u32 = 0xe16290;
/// The engine's: the length its stiffness is meant for, how much of a contact's error one such step takes away, and what of the speed.
const MEANT: f32 = 1.0 / 90.0;
const STIFF: f32 = 0.9;
const SLOWED: f32 = 1.1;
/// Small steps a second at the console's 60 frames.
const A_SECOND: f32 = 240.0;

/// How many small steps a frame of so many seconds gets. None: as many as the engine says.
fn steps(frame: f32) -> Option<i32> {
    let n = (frame * A_SECOND - 0.01).ceil();
    (frame > 0.0 && n < 4.0).then_some(n.max(1.0) as i32)
}
/// The solver's stiffness when so much of the game's time goes by in them, as the engine reckons it.
fn stiffness(time: f32, steps: i32) -> f32 {
    let r = MEANT / time * steps as f32;
    STIFF / (r * r)
}

host::for_game! {
    fn collide(world: usize, step: *const f32, tasks: usize, at: usize) {
        // SAFETY: the engine's own world and step, as it is about to read them itself; its clock.
        unsafe {
            let time = step.read();
            if rd::<i32>(world + AT) == 1 && !*THEIRS && time > 0.0 && let Some(n) = steps(rd(host::at(FRAME))) {
                theirs::solver()(world + SOLVER, stiffness(time, n), SLOWED);
                ((world + STEPS) as *mut i32).write(n);
            }
        }
        own::collide()(world, step, tasks, at)
    }
}
host::theirs! {
    solver: 0x767f10, fn(usize, f32, f32);
}
host::ours! {
    collide(also): 0x759ba0, fn(usize, *const f32, usize, usize), collide;
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn as_many_as_on_the_console() {
        assert_eq!([30.0, 50.0, 60.0, 62.0].map(|r: f32| steps(1.0 / r)), [None, None, None, None]);
        assert_eq!([75.0, 90.0, 120.0, 144.0, 165.0, 240.0, 450.0].map(|r: f32| steps(1.0 / r)), [4, 3, 2, 2, 2, 1, 1].map(|n| (n < 4).then_some(n)));
        // (The console's at 60: a small step of 1/240 s.)
        assert!((stiffness(1.0 / 240.0, 1) - 0.9 / (8.0f32 / 3.0).powi(2)).abs() < 1e-6);
        assert_eq!(steps(0.0), None);
    }
}
