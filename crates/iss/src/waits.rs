//! A script's wait for the next frame ends at the next frame.
//!
//! The scripts' wait (0xe32b0, behind the scripts' command at 0x29f410) with 0 seconds, "until the next frame", puts the thread to sleep
//! (state 3 at +0xc0, 0x1ae8f0) until the game's clock has one tick more (+0xd8: its time then plus one). The scheduler (0x1ae980, once a
//! frame, in the frames where the clock's step is above 0) wakes a sleeping thread once the clock's time, in whole ticks of 1/1440 s
//! (0xe16294), has reached that. At 30 frames a second a frame is 48 ticks of it: the next frame. Where a frame is shorter than a tick
//! for the game's clock, its whole ticks stand still in some frames and such threads sleep through them: in slow motion at high rates
//! (at 450 frames a second and 0.3, a frame is 0.96 ticks), and above 1,440 frames a second always. Neon's slow motion while aiming,
//! which a script ends, lasted 4 % longer at 450 than at 30 (`docs/STATUS.md`); at 1,000 frames a second such scripts would run in fewer
//! than half the frames of a slow motion.
//!
//! So each thread put to sleep that way is noted with the frame. Once a later frame has come (counted where the game's clock is updated,
//! each frame before the scripts run), its wake time becomes the clock's time then, and the scheduler wakes it in that frame's pass, as
//! at 30 frames a second. Only threads still in the scheduler's list, still asleep with the wake time they were given. While the clock
//! stands (a pause) the scheduler doesn't run, and they sleep on, as before. `ISS_WAITS=0`: the game's own way.

use host::ours;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};

/// The game's clock's time in ticks and its step for the frame (seconds); the first script thread (the next at +0xf8 of each); a
/// thread's state and wake time.
const NOW: u32 = 0xe16294;
const STEP: u32 = 0xe16298;
const FIRST: u32 = 0xe87690;
const STATE: u64 = 0xc0;
const WAKE: u64 = 0xd8;
const NEXT: u64 = 0xf8;
const ASLEEP: u32 = 3;

/// Frames so far, counted where the game's clock is updated.
static FRAME: AtomicU64 = AtomicU64::new(0);
/// Threads asleep until the next frame: the frame they went to sleep in and the wake time the game gave them.
static NOTED: Mutex<Option<HashMap<u64, (u64, i32)>>> = Mutex::new(None);
/// How often a thread was woken a frame on, though the clock's whole ticks hadn't reached its wake time (for the log's lines).
pub static WOKEN: AtomicU64 = AtomicU64::new(0);

fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| !std::env::var("ISS_WAITS").is_ok_and(|v| v == "0"))
}

ours! {
    sleep_a_frame(also): 0x1ae8f0, fn(u64), sleep_a_frame_;
}
fn sleep_a_frame(thread: u64) {
    own::sleep_a_frame()(thread);
    if thread != 0 {
        // SAFETY: the thread the game just put to sleep, whose wake time it just wrote.
        let wake = unsafe { ((thread + WAKE) as *const i32).read() };
        NOTED.lock().unwrap().get_or_insert_with(HashMap::new).insert(thread, (FRAME.load(Relaxed), wake));
    }
}
host::for_game! {
    fn sleep_a_frame_(thread: u64) {
        sleep_a_frame(thread)
    }
}

/// Once a frame, after the game's clock is updated and before the scripts run: threads asleep until the next frame since an earlier
/// frame are due in this one.
pub fn new_frame() {
    let frame = FRAME.fetch_add(1, Relaxed) + 1;
    // (When the clock's step is 0 the scheduler doesn't run this frame: they stay as they are until a frame where it does.)
    // SAFETY: the game's clock, just updated on this thread.
    if !(unsafe { (host::at(STEP) as *const f32).read() } > 0.0) {
        return;
    }
    let mut l = NOTED.lock().unwrap();
    let Some(noted) = l.as_mut().filter(|n| !n.is_empty()) else {
        return;
    };
    // SAFETY: the game's list of script threads and its clock, read and written on its main thread between two frames' scripts; a
    // thread is touched only while it is in the list.
    unsafe {
        let now = (host::at(NOW) as *const i32).read();
        let mut alive = HashSet::new();
        let mut t = (host::at(FIRST) as *const u64).read();
        let mut left = 1_000_000;
        while t != 0 && left > 0 {
            if noted.contains_key(&t) {
                alive.insert(t);
            }
            t = ((t + NEXT) as *const u64).read();
            left -= 1;
        }
        noted.retain(|&t, &mut (f, wake)| {
            if !alive.contains(&t) || ((t + STATE) as *const u32).read() != ASLEEP || ((t + WAKE) as *const i32).read() != wake {
                return false;
            }
            if f < frame {
                if wake > now {
                    ((t + WAKE) as *mut i32).write(now);
                    WOKEN.fetch_add(1, Relaxed);
                }
                return false;
            }
            true
        });
    }
}

/// The function of the game's this replaces, unless `ISS_WAITS=0`.
pub fn hooks() -> Vec<host::Replace> {
    if on() { table() } else { vec![] }
}
