//! Steps of the game's clock that come out even where nothing holds the frames to a pace.
//!
//! The game's clock (0x12a160) goes on each frame by the real time since the last one. Without a limit frames begin whenever there is room again: now one waits for
//! the card, now it doesn't, so they are begun some milliseconds apart in turns although the pictures come evenly, and whatever moves at one speed goes a quarter of
//! its way more or less from picture to picture. So a frame steps by the mean of the last ones, and what the clock and the steps have come apart by is worked off a
//! little at a time: over any second the game has gone as far as the clock. After a stop (something was loaded) and below 25 frames a second the clock's own lengths
//! count, as in the game.
//!
//! From the owner's SOTC port (`bytime::Even` there, 5836a55), which has it from their Demon's Souls port (`gamestep.rs`). `ISS_EVEN=0`, or `even off` in a script:
//! the clock's own.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::{Duration, Instant};

/// The last reading of the counter the clock's object keeps: its step is the distance from there.
const READ: usize = 0x1b0;
const FRAMES: usize = 12;

pub static ON: std::sync::LazyLock<AtomicBool> = std::sync::LazyLock::new(|| AtomicBool::new(std::env::var("ISS_EVEN").map_or(true, |v| v != "0")));

struct Even {
    /// The counter when the last frame began.
    last: Option<u64>,
    lengths: [f32; FRAMES],
    n: usize,
    /// Real time that wasn't stepped yet, in seconds.
    owed: f32,
    /// For the log: frames, how far their lengths were apart from one to the next, how far their steps, the last of each (seconds).
    told: (u32, f32, f32),
    before: [f32; 2],
}
static STEPS: Mutex<Even> = Mutex::new(Even::new());
/// When each of the last frames is, on the clock the game steps by: its beginning, less what wasn't stepped yet. What a frame shows belongs to that moment, and pictures come as evenly as the
/// steps when each is shown the same time after its own (`graphics::moments`).
static MOMENTS: Mutex<[(u64, Option<Instant>); 64]> = Mutex::new([(0, None); 64]);
pub fn time_of(frame: u64) -> Option<Instant> {
    let (n, at) = MOMENTS.lock().unwrap()[frame as usize % 64];
    at.filter(|_| n == frame)
}

impl Even {
    const fn new() -> Even {
        Even { last: None, lengths: [0.0; FRAMES], n: 0, owed: 0.0, told: (0, 0.0, 0.0), before: [0.0; 2] }
    }
    /// The step for a frame begun `d` seconds after the last; none: the clock's own.
    fn step(&mut self, d: f32) -> Option<f32> {
        let known = self.n.min(FRAMES);
        let mean = self.lengths[..known].iter().sum::<f32>() / known.max(1) as f32;
        if d > 0.04 || known == FRAMES && d > mean * 3.0 {
            (self.n, self.owed) = (0, 0.0);
            return None;
        }
        self.lengths[self.n % FRAMES] = d;
        self.n += 1;
        if self.n < FRAMES {
            return None;
        }
        let mean = self.lengths.iter().sum::<f32>() / FRAMES as f32;
        self.owed += d;
        let step = (mean + (self.owed - mean) * 0.1).clamp(mean * 0.8, mean * 1.2);
        self.owed -= step;
        Some(step)
    }
    fn note(&mut self, length: f32, step: f32) {
        if self.before[0] > 0.0 && length < 0.04 {
            self.told.0 += 1;
            self.told.1 += (length - self.before[0]).abs();
            self.told.2 += (step - self.before[1]).abs();
        }
        self.before = [length, step];
    }
}

/// Before the clock is updated for a frame, on the game's main thread.
pub fn begun(clock: *mut u8) {
    let (now, second) = (sys::counter(), sys::counter_frequency() as f64);
    let mut s = STEPS.lock().unwrap();
    let Some(last) = s.last.replace(now) else { return };
    let d = (now.wrapping_sub(last) as f64 / second) as f32;
    let step = if ON.load(Relaxed) { s.step(d) } else { None };
    s.note(d, step.unwrap_or(d));
    let (owed, begun) = (if step.is_some() { s.owed } else { 0.0 }, Instant::now());
    let apart = Duration::from_secs_f32(owed.abs().min(0.05));
    let at = if owed > 0.0 { begun.checked_sub(apart) } else { begun.checked_add(apart) };
    let next = crate::graphics::frame::handed_over() + 1;
    MOMENTS.lock().unwrap()[next as usize % 64] = (next, at);
    if let Some(step) = step {
        // SAFETY: the clock's own object, which the game's update is handed each frame.
        unsafe { (clock.add(READ) as *mut u64).write(now.wrapping_sub((step as f64 * second) as u64)) };
    }
}
/// How even frames and steps were since this was last asked.
pub fn told() -> Option<String> {
    let mut s = STEPS.lock().unwrap();
    let (n, lengths, steps) = std::mem::take(&mut s.told);
    (n > 0).then(|| format!("frames begun {:.2} ms apart in turns, the game's steps {:.2}", lengths * 1e3 / n as f32, steps * 1e3 / n as f32))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uneven_frames_step_evenly_and_lose_no_time() {
        let mut e = Even::new();
        // Short and long in turns, as frames begin while the card holds the game up.
        let l: Vec<f32> = (0..2000).map(|i| if i % 2 == 0 { 0.0035 } else { 0.0061 }).collect();
        let steps: Vec<f32> = l.iter().map(|d| e.step(*d).unwrap_or(*d)).collect();
        let (real, stepped): (f32, f32) = (l.iter().sum(), steps.iter().sum());
        assert!((real - stepped).abs() < 0.01, "{real} {stepped}");
        let apart = steps[100..].windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
        assert!(apart < 0.0005, "{apart}");
        // A stop counts as it was, and what follows begins anew.
        assert_eq!([e.step(0.2), e.step(0.005)], [None, None]);
        assert_eq!(e.owed, 0.0);
    }
    #[test]
    fn a_change_of_pace_is_followed() {
        let mut e = Even::new();
        let mut gone = [0.0f32; 2];
        for i in 0..600 {
            let d = if i < 300 { 0.004 } else { 0.009 };
            gone[0] += d;
            gone[1] += e.step(d).unwrap_or(d);
        }
        assert!((gone[0] - gone[1]).abs() < 0.003, "{gone:?}");
    }
}
