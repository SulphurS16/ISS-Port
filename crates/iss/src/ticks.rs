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
//!
//! **What moves by the time since something began** (2026-12-25). The camera's curves and shakes, the springs of Delsin's body, the smoke dash's course, a jump's take-off and the time wind and
//! water go by read the clock's whole ticks only. A frame of 165 a second is 8.7 of them, so what a frame got was 8 or 9; at 450 three times 3 and once 4: the camera went a tenth to a third
//! further every few frames, by up to a centimetre against Delsin in a dash, three in a flight through a vent, and he himself took off in steps of 684, 684 and 608 cm/s. There the time as it was
//! comes out now (`host::Since`): with what the clock has left over in this frame, less what it had left over in the frame the start is from. The game's own tests stay in ticks, on both sides,
//! so nothing goes past its end. Which places these are, and why not all: `docs/ENGINE.md`, "Time".
//!
//! `ISS_TICKS=0`: the game's own way everywhere, `eases off` in a test's script: at these places.

use host::{Frames, Since, Swap, Watched, ours};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, Ordering::Relaxed};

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

/// When the game's own clock's frames really were, and those of the one slow motion doesn't slow (its time at +0x14, what it kept over at +0x1c) and of the one behind it.
static GAME: Frames = Frames::new();
static PLAIN: Frames = Frames::new();
static THIRD: Frames = Frames::new();
const OVER: usize = 0xc;
const PLAIN_NOW: usize = 0x14;
const THIRD_NOW: usize = 0x24;
/// Whether the camera's easing goes by the whole time (`eases off`: by whole ticks, as the game has it).
static WHOLE: AtomicBool = AtomicBool::new(true);
pub fn set_whole(on: bool) {
    WHOLE.store(on, Relaxed);
}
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
        let share = if WHOLE.load(Relaxed) { 1.0 } else { 0.0 };
        for (frames, at) in [(&GAME, NOW), (&PLAIN, PLAIN_NOW), (&THIRD, THIRD_NOW)] {
            // SAFETY: as above.
            let (tick, over) = unsafe { ((clock.add(at) as *const i32).read(), (clock.add(at + OVER - NOW) as *const f32).read()) };
            frames.now(tick, over as f64 * 1440.0 * share);
        }
        FRAME_TIME.store(frame, Relaxed);
        crate::waits::new_frame();
        crate::dice::frame();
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

/// Where the program turns the ticks since something began, or since it was last there, into seconds, and something seen moves by that (each by the clock its code goes by).
const WHOLE_TIME: [(&[&Frames], &[u32]); 3] = [
    (
        &[&GAME, &PLAIN],
        // The camera's way from one place, angle or distance to another (0x12e680 to 0x134ab0; each says by which clock).
        &[0x12f497, 0x1302ef, 0x13042a, 0x131045, 0x131251, 0x13141d, 0x132089, 0x132195, 0x1322a8, 0x132510, 0x13275e, 0x132896, 0x133225, 0x1343a9, 0x134dee],
    ),
    (
        &[&GAME],
        &[
            // The camera's shakes: how strong by their age (0x246400, 0x246710), how far out (0x246800).
            0x246472, 0x24675c, 0x2469e3,
            // Springs (0x619b60) of Delsin's body and of the camera behind him: the time since their last step.
            0x20b4d0, 0x20b62e, 0x20b7a0, 0x20b8ec, 0x20b9e3, 0x20badc, 0x210070, 0x2100f1, 0x2193c8, 0x2194c4, 0x2196dd, 0x219867, 0x219982, 0x219a8c,
            // The smoke dash: how much of its time has gone (the camera's push and angle go by that: 0x227360, 0x227900) and is left (0x226e20).
            0x22741f, 0x2279bd, 0x226ed9,
            // His way through the air by the time since he left the ground: the take-off's path (0x253100: his place itself), then curves of how strongly he is drawn and turned.
            0x25323d, 0x250858, 0x250af8, 0x250bc8, 0x2538ee, 0x2548fb, 0x254fb0, 0x255250, 0x25556b, 0x256b8f, 0x2584b3, 0x258e5c, 0x258fc1, 0x2593d9, 0x25bd38, 0x25c9b4,
            // Others' leaps along a path (0x3274b0, 0x329550, 0x324640).
            0x3275b7, 0x329657, 0x32489b,
            // What goes softly after something else, a step at a time (0x23fe40), or fades out as a spring does (0x328030).
            0x240538, 0x240724, 0x328209,
            // The time programs on the card are given: wind, water, what moves on surfaces.
            0x197182, 0x197c22, 0x19ab63,
        ],
    ),
    (&[&THIRD], &[0x1971d2, 0x197c6c]),
];
/// (`ISS_SINCE=<file>`, a test's: other places, one a line: the address, then the clocks (game, plain, third). Each is counted and can be switched: `since`.)
static TRIED: OnceLock<Vec<(u32, &'static Watched)>> = OnceLock::new();
pub fn sinces() -> Vec<Since> {
    if std::env::var("ISS_TICKS").is_ok_and(|v| v == "0") {
        return vec![];
    }
    let Ok(file) = std::env::var("ISS_SINCE") else { return WHOLE_TIME.iter().flat_map(|(clocks, l)| l.iter().map(|&at| Since { at, clocks, watched: None })).collect() };
    let text = std::fs::read_to_string(&file).unwrap_or_default();
    let mut tried = vec![];
    let all = text
        .lines()
        .filter_map(|l| {
            let mut w = l.split_whitespace();
            let at = u32::from_str_radix(w.next()?.trim_start_matches("0x"), 16).ok()?;
            let clocks: Vec<&'static Frames> = w.filter_map(|n| [("game", &GAME), ("plain", &PLAIN), ("third", &THIRD)].into_iter().find(|c| c.0 == n).map(|c| c.1)).collect();
            let watched: &'static Watched = Box::leak(Box::new(Watched::new(false)));
            tried.push((at, watched));
            Some(Since { at, clocks: Box::leak(clocks.into_boxed_slice()), watched: Some(watched) })
        })
        .collect();
    _ = TRIED.set(tried);
    all
}
/// For a test's script: `since tell` which of those places were come by since the last time, and how often; `since on|off [<from> <to>]` for all, or those in between;
/// `since port`: those the port has.
pub fn since(words: &[&str]) {
    let Some(l) = TRIED.get() else { return crate::say!("since: no places (ISS_SINCE)") };
    let hex = |i: usize| words.get(i).and_then(|w| u32::from_str_radix(w.trim_start_matches("0x"), 16).ok());
    let within = hex(1).unwrap_or(0)..=hex(2).unwrap_or(u32::MAX);
    match words.first() {
        Some(&"tell") => {
            let seen: Vec<String> = l.iter().filter_map(|(at, w)| Some((at, w.seen.swap(0, Relaxed))).filter(|x| x.1 > 0).map(|x| format!("{:x}:{}", x.0, x.1))).collect();
            crate::say!("since: {} places: {}", seen.len(), seen.join(" "));
        }
        Some(&"port") => {
            let own = |at: &u32| WHOLE_TIME.iter().any(|(_, l)| l.contains(at));
            l.iter().for_each(|(at, w)| w.on.store(own(at) as u32, Relaxed));
            crate::say!("since: {} places on", l.iter().filter(|x| own(&x.0)).count());
        }
        Some(w) => {
            let some: Vec<_> = l.iter().filter(|x| within.contains(&x.0)).collect();
            some.iter().for_each(|x| x.1.on.store((*w == "on") as u32, Relaxed));
            crate::say!("since: {} places {w}", some.len());
        }
        None => {}
    }
}

/// What the game's clock has left over in this frame, in parts of a tick.
pub fn over() -> f64 {
    GAME.over()
}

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
