//! How finely the physics goes through a frame.
//!
//! The engine steps its physics once a frame (0x3a9770) and has the solver go through that in small steps: as many as make each at most 1/90 s, but at least four,
//! with the contacts' stiffness worked out for their length. At the console's 30 to 60 frames a second that is 120 to 240 small steps a second. At 450 it would be
//! 1,800: four times the work, and every small step rounds a body's place, so that people drifted off their own.
//!
//! So a frame shorter than the console's shortest gets as many as make 240 a second, one at least; the stiffness for that length as the engine works it out. What
//! counts is how long the frame really takes: in slow motion the console has 240 a second, too.
//! (After the owner's First Light port, `crates/ifl/src/physics.rs`, 143a4ae: the same engine one game later.)
//!
//! And when something is at rest. Havok lets a thing sleep once it has hardly moved for a while, and counts that in its steps, not in time: seventeen looks at where it is, 4 to 32
//! steps apart, 244 in all, each less than 5 cm and 3 degrees from the last. On the console that is four to eight seconds. At 450 frames a second it was half a second, and whatever
//! went slower than 70 cm a second counted as at rest: what rolls, tips over or swings stopped dead on its way. So here only as many steps count as the console has.

use crate::cloth::{Clock, STEP};
use crate::graphics::calls::rd;
use crate::say;
use std::cell::UnsafeCell;
use std::sync::atomic::{AtomicU8, AtomicUsize, Ordering::Relaxed};
use std::sync::{LazyLock, Mutex};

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


/// `ISS_RESTS=0`, or `rests off` in a script: each step counts, as the engine has it, to compare.
static BY_STEP: LazyLock<AtomicU8> = LazyLock::new(|| AtomicU8::new(std::env::var("ISS_RESTS").is_ok_and(|v| v == "0") as u8));
/// Of the physics' world: what looks after sleep (at its +8 a list with 16 bytes for each motion).
const SLEEP: usize = 0x368;
/// Of a motion as the solver has it: which kind it is, how fast it turns. Of a kind (0x40 bytes): how often the looks grow rarer, four at a time.
const KIND: usize = 0x36;
const TURNS: usize = 0x60;
const PASSES: usize = 0x34;
/// Of what is kept for a motion: how many looks found it where it was (0xff: it never sleeps).
const LOOKS: usize = 0xb;

/// Whether this step counts for sleep: no; yes, with shorter ones between it and the last that did; yes, as each does.
static COUNTS: AtomicU8 = AtomicU8::new(EACH);
const NO: u8 = 0;
const YES: u8 = 1;
const EACH: u8 = 2;
static CLOCK: Mutex<Clock> = Mutex::new(Clock::NEW);
/// Where the list begins, and how each motion turned when its rest was last counted: the engine compares that from step to step, to tell what trembles from what goes steadily on.
static LIST: AtomicUsize = AtomicUsize::new(0);
#[repr(C, align(16))]
struct Turn(UnsafeCell<[f32; 4]>);
// SAFETY: a motion is one thread's in each step.
unsafe impl Sync for Turn {}
static TURNED: [Turn; 0x4000] = [const { Turn(UnsafeCell::new([0.0; 4])) }; 0x4000];

/// A step begins, in a frame that really is this long.
fn counts(frame: f32) -> u8 {
    let mut c = CLOCK.lock().unwrap();
    if !(frame > 0.0 && frame.is_finite()) || BY_STEP.load(Relaxed) != 0 {
        return EACH;
    }
    match c.on(frame) {
        _ if frame * 1.5 >= STEP => EACH,
        true => YES,
        false => NO,
    }
}
pub fn set(what: &str) -> Result<(), String> {
    match what {
        "on" => BY_STEP.store(0, Relaxed),
        "off" => BY_STEP.store(1, Relaxed),
        _ => return Err("on or off".into()),
    }
    say!("rest: {}", if what == "on" { "counted in the console's steps" } else { "counted in every step" });
    Ok(())
}

host::for_game! {
    fn collide(world: usize, step: *const f32, tasks: usize, at: usize) {
        // SAFETY: the engine's own world and step, as it is about to read them itself; its clock.
        unsafe {
            if rd::<i32>(world + AT) == 1 {
                let (time, frame) = (step.read(), rd(host::at(FRAME)));
                if !*THEIRS && time > 0.0 && let Some(n) = steps(frame) {
                    theirs::solver()(world + SOLVER, stiffness(time, n), SLOWED);
                    ((world + STEPS) as *mut i32).write(n);
                }
                COUNTS.store(counts(frame), Relaxed);
                let sleep = rd::<usize>(world + SLEEP);
                LIST.store(if sleep == 0 { 0 } else { rd(sleep + 8) }, Relaxed);
            }
        }
        own::collide()(world, step, tasks, at)
    }
    /// The end of a step for one motion: whether it has been at rest for long enough to sleep (-1) or not (0).
    fn rests(kept: usize, motion: usize, kinds: usize, before: usize) -> i32 {
        // SAFETY: the engine's own lists as its function reads them, on the one thread that is at this motion.
        unsafe {
            let which = kept.wrapping_sub(LIST.load(Relaxed)) >> 4;
            let Some(turned) = TURNED.get(which) else { return own::rests()(kept, motion, kinds, before) };
            match COUNTS.load(Relaxed) {
                // (As the last step that counted has it.)
                NO => match rd::<u8>(kept + LOOKS) {
                    0xff => 0,
                    looks => -((looks as i32 > rd::<u8>(kinds + rd::<u16>(motion + KIND) as usize * 0x40 + PASSES) as i32 * 4) as i32),
                },
                c => {
                    let last = Turn(UnsafeCell::new(turned.0.get().replace(rd(motion + TURNS))));
                    own::rests()(kept, motion, kinds, if c == EACH { before } else { last.0.get() as usize })
                }
            }
        }
    }
}
host::theirs! {
    solver: 0x767f10, fn(usize, f32, f32);
}
host::ours! {
    collide(also): 0x759ba0, fn(usize, *const f32, usize, usize), collide;
    rests(also): 0x973330, fn(usize, usize, usize, usize) -> i32, rests;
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
    /// At the console's rates each step counts, at higher ones about sixty a second.
    #[test]
    fn rest_is_counted_as_on_the_console() {
        for rate in [30.0f32, 60.0, 75.0, 120.0, 165.0, 240.0, 450.0, 1000.0] {
            let l: Vec<u8> = (0..rate as usize * 4).map(|_| counts(1.0 / rate)).collect();
            let n = l.iter().filter(|c| **c != NO).count() as f32 / 4.0;
            assert!(if rate <= 75.0 { n == rate && l.iter().all(|c| *c == EACH) } else { (50.0..66.0).contains(&n) && !l.contains(&EACH) }, "{rate}: {n}");
        }
        assert_eq!(counts(0.0), EACH);
    }
}
