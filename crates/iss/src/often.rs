//! What the engine does once a frame without asking how long the frame was, held to as often as the console usually does it: 40 times a second. (Without its limit of 30 the game
//! made 35 to 45 frames a second on the PS4 as a rule, measured by Digital Foundry in 2014.) Below that rate it stays once a frame.
//!
//! **New cars** (0x545fc0 on the object at 0x7f78ed8, once a frame while the game's time goes on): for each of nine kinds it knows how many are wanted (+0xf0, 0x20 apart) and counts
//! how many are about (+0xf4). While there are fewer, it tries to put one somewhere: some street, some lane, some place on it, all by chance, and most tries come to nothing (too near, in
//! sight, another car in the way). So streets filled up as many times faster as there were more frames. In the frames between, the engine's own hold on new cars (+0x364: above nothing,
//! none is wanted) is one higher; all else it does there goes on.
//!
//! `ISS_OFTEN=0`: once a frame, as the engine has it (to compare). (After the owner's First Light port, `crates/ifl/src/often.rs`, c48a7e5, which found it by counting who throws the
//! game's dice: `dice.rs`.)

use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, Ordering::Relaxed};

const EVERY: f32 = 1.0 / 40.0;
/// (`often on|off` in a list of steps.)
static OURS: AtomicBool = AtomicBool::new(true);
pub fn set(on: bool) {
    OURS.store(on, Relaxed);
}
pub fn start() {
    set(!std::env::var("ISS_OFTEN").is_ok_and(|v| v == "0"));
}

/// Something done so often: how long ago the last time was (the bits of a float in seconds).
pub struct Often(AtomicU32);
impl Often {
    pub const fn new() -> Often {
        Often(AtomicU32::new(0))
    }
    /// Whether it is time for it in a frame of so many seconds.
    pub fn now(&self, frame: f32) -> bool {
        let (now, since) = due(frame, f32::from_bits(self.0.load(Relaxed)));
        self.0.store(since.to_bits(), Relaxed);
        now || !OURS.load(Relaxed)
    }
}
fn due(frame: f32, since: f32) -> (bool, f32) {
    let since = since + frame;
    // (No other frame is nearer to the time.)
    if since >= EVERY - frame / 2.0 { (true, (since - EVERY).clamp(-EVERY, EVERY / 2.0)) } else { (false, since) }
}

/// How long the last frame was, whatever slow motion makes of it; the game's time in ticks.
const FRAME: u32 = 0xe162a8;
const NOW: u32 = 0xe16294;
const HOLD: usize = 0x364;
const WANTED: usize = 0xf0;
const ABOUT: usize = 0xf4;
/// For tests: each second how many cars are about (`about on|off` in a list of steps).
pub static TOLD: AtomicBool = AtomicBool::new(false);

host::for_game! {
    fn cars(o: usize) {
        static PACE: Often = Often::new();
        // SAFETY: the game's clock; the engine's own object, on its main thread, which alone counts that hold up and down.
        unsafe {
            let hold = (o + HOLD) as *mut i32;
            let wait = !PACE.now(*(host::at(FRAME) as *const f32)) as i32;
            *hold += wait;
            own::cars()(o);
            *hold -= wait;
            if TOLD.load(Relaxed) {
                static LAST: AtomicI32 = AtomicI32::new(0);
                let second = *(host::at(NOW) as *const i32) / 1440;
                if LAST.swap(second, Relaxed) != second {
                    let sum = |at: usize| (0..9).map(|i| *((o + at + i * 0x20) as *const i32)).sum::<i32>();
                    crate::say!("about: {} of {} cars at {second} s", sum(ABOUT), sum(WANTED));
                }
            }
        }
    }
}
host::ours! {
    cars(also): 0x545fc0, fn(usize), cars;
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn as_often_as_on_the_console() {
        for (rate, want) in [(20.0f32, 20.0), (30.0, 30.0), (40.0, 40.0), (45.0, 40.0), (60.0, 40.0), (90.0, 40.0), (165.0, 40.0), (240.0, 40.0), (450.0, 40.0), (1000.0, 40.0)] {
            let (mut since, mut n) = (0.0, 0);
            for _ in 0..(10.0 * rate) as u32 {
                let (now, s) = due(1.0 / rate, since);
                (since, n) = (s, n + now as u32);
            }
            assert!((n as f32 / 10.0 - want).abs() <= 1.0, "{rate}: {n} in 10 s");
        }
        // (A rate that jumps about: a long frame counts once, as one of the console's.)
        let (mut since, mut n, mut t) = (0.0, 0, 0.0);
        while t < 10.0 {
            for f in [1.0 / 500.0, 1.0 / 500.0, 1.0 / 500.0, 1.0 / 20.0] {
                let (now, s) = due(f, since);
                (since, n, t) = (s, n + now as u32, t + f);
            }
        }
        assert!((150..=400).contains(&n), "{n}");
    }
}
