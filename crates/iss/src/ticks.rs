//! Waits the game holds still stay still: they go by its clock's ticks, not by the frame's time rounded alone.
//!
//! The game's clock (0x12a160, its object at 0xe16290) counts whole ticks of 1/1440 s. Each frame it adds the frame's time and what
//! didn't make a whole tick the frame before, rounded, and keeps what is left over, so it keeps real time at every rate. Where the game
//! holds a wait still, it moves the wait's time on with the clock each frame, but by the frame's time rounded alone, nothing carried:
//! the hero's recovery after a hit (its deadline, 0x1ee94 of the hero, in some of his states; 0x20ab30), two times of 0x51cf0's object
//! (0xe8 and 0xec, while its 0xf0 is set) and a deadline of 0x266d90's (0x38, while the hero is in some states). Where a frame lasts a
//! whole number of ticks (30, 60, 90, 120, 144, 240 and 360 frames a second) that is exact; at other rates the wait went on or back
//! while it should stand still: at 450 on at 6 % of real time, at 165 and 300 back by 3 to 4 %, at 1,000 on by 30 % (`docs/ENGINE.md`,
//! "Hit points and filling up").
//!
//! At those four places the instructions that round the frame's time become a call of ours (`host::Swap`), which leaves the registers
//! as they did but hands over what the clock added this frame: a held wait stays still to the tick, as at the PS4's 30 frames a second.
//! `ISS_TICKS=0`: the game's own way.

use host::{Swap, ours};
use std::sync::atomic::{AtomicI32, AtomicU32, Ordering::Relaxed};

/// The game's clock: its object; its time in ticks and the frame's time (a float, in seconds) in that.
const CLOCK: u32 = 0xe16290;
const NOW: usize = 4;
const FRAME: usize = 8;

/// What the game's clock added this frame, in ticks.
static ADDED: AtomicI32 = AtomicI32::new(0);
/// The frame's time the clock went by, as the bits of a float in seconds.
static FRAME_TIME: AtomicU32 = AtomicU32::new(0);
/// What the game's instructions multiplied the frame's time by and added to it before cutting off the fraction.
#[cfg(target_arch = "x86_64")]
static TIMES: f32 = 1440.0;
#[cfg(target_arch = "x86_64")]
static HALF: f32 = 0.5;

ours! {
    clock_update(also): 0x12a160, fn(*mut u8), clock_update_;
}
fn clock_update(clock: *mut u8) {
    if !crate::steps::pretending(clock) && clock as usize == host::at(CLOCK) {
        crate::even::begun(clock);
    }
    // SAFETY: the clock's object, which this function is handed each frame on the game's main thread.
    let before = unsafe { (clock.add(NOW) as *const i32).read() };
    own::clock_update()(clock);
    if clock as usize == host::at(CLOCK) {
        // SAFETY: as above.
        let (now, frame) = unsafe { ((clock.add(NOW) as *const i32).read(), (clock.add(FRAME) as *const u32).read()) };
        ADDED.store(now.wrapping_sub(before), Relaxed);
        FRAME_TIME.store(frame, Relaxed);
        crate::waits::new_frame();
    }
}
host::for_game! {
    fn clock_update_(clock: *mut u8) {
        clock_update(clock)
    }
}

/// The ticks the clock added this frame into a register, and into xmm0 what the game's instructions left there (the frame's time
/// times 1440 plus a half); nothing else changes, the flags neither.
#[cfg(target_arch = "x86_64")]
macro_rules! ticks_into {
    ($name:ident, $register:literal) => {
        #[unsafe(naked)]
        extern "sysv64" fn $name() {
            core::arch::naked_asm!(
                "vmovss xmm0, dword ptr [rip + {frame}]",
                "vmulss xmm0, xmm0, dword ptr [rip + {times}]",
                "vaddss xmm0, xmm0, dword ptr [rip + {half}]",
                concat!("mov ", $register, ", dword ptr [rip + {added}]"),
                "ret",
                frame = sym FRAME_TIME,
                times = sym TIMES,
                half = sym HALF,
                added = sym ADDED,
            );
        }
    };
}
#[cfg(target_arch = "x86_64")]
ticks_into!(ticks_into_eax, "eax");
#[cfg(target_arch = "x86_64")]
ticks_into!(ticks_into_ecx, "ecx");
#[cfg(target_arch = "x86_64")]
ticks_into!(ticks_into_edx, "edx");

/// What the clock added this frame, in ticks.
pub fn added() -> i32 {
    ADDED.load(Relaxed)
}
/// The same for a translator of the game's code on other processors, which puts it where the instructions put theirs.
#[cfg(not(target_arch = "x86_64"))]
extern "C" fn added_for_game() -> i32 {
    added()
}

/// The four places where the game moves a held wait on; none with `ISS_TICKS=0`.
pub fn swaps() -> Vec<Swap> {
    if std::env::var("ISS_TICKS").is_ok_and(|v| v == "0") {
        return vec![];
    }
    #[cfg(target_arch = "x86_64")]
    let (eax, ecx, edx) = (ticks_into_eax as *const () as usize, ticks_into_ecx as *const () as usize, ticks_into_edx as *const () as usize);
    #[cfg(not(target_arch = "x86_64"))]
    let (eax, ecx, edx) = (added_for_game as *const () as usize, added_for_game as *const () as usize, added_for_game as *const () as usize);
    vec![
        // The hero's recovery (0x20ab30): the frame's time already in xmm0, the ticks into edx.
        Swap { at: 0x20abf6, len: 20, sha256: "bcd4ec38923d3a21fffe43e93949bb6fca44b902a8cf05986f1ff64151a65b59", ours: edx },
        // 0x51cf0's two times: the clock's address into rcx, the frame's time from it into xmm0, the ticks into ecx.
        Swap { at: 0x51d36, len: 32, sha256: "67f4043550b0140cd428f2d4a6d09699990a36eb15a8ef70096053d5fb98ab9a", ours: ecx },
        Swap { at: 0x51d6b, len: 32, sha256: "7f9db5f99373d073ac4f34f8a34e3bf56b26c8010424226b010932f0ce74ac8e", ours: ecx },
        // 0x266d90's deadline: the frame's time into xmm0, the ticks into eax.
        Swap { at: 0x266e79, len: 26, sha256: "1ba87edbb8b69a577c65a58aaf2b5e2df9bc9e155e40e1e890ba8722d198b3f7", ours: eax },
    ]
}
