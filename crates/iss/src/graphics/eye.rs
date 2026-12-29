//! The eye gets used to light and dark in the same time at every frame rate.
//!
//! Each frame the engine reads how bright the card found the picture of two frames ago (0x171610), puts that into a ring of ten and makes the picture as bright as the mean of the ring wants it (0x192df0). Ten frames
//! are a third of a second at 30 a second, as the PS4 makes them, and 0.06 s at 165: behind a flash, or out of a dark place, the picture changed sooner than there. Here the mean is over a third of a second whatever the
//! rate, each measure counting for as long as its frame was. The ring itself is left alone: the engine keeps how many there are and their sum beside it, and with these set (`measured`) its own division gives that
//! mean. After a cut it begins with none, and its pace grows with how many of the ten there are; so it does here, by the time since then.
//!
//! From there the picture's brightness glides to what is wanted, each frame by the place's speed x the frame's time of what is left. Such steps are longer than the curve they follow, the longer the frame, so at high
//! rates the glide itself was a few per cent slower. Here a frame does its share of what one at 30 a second does (`adapt`).
//!
//! `eye off` in a list of steps, or `ISS_EYE=0`: as the engine has it. (The owner's SOTC port found the same in its game: `crates/runtime/src/bytime.rs`, 9f2a08c, where a place of the ring is a sixtieth of a second.)

use super::calls::rd;
use crate::say;
use std::collections::VecDeque;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

/// How many frames a second the engine's numbers were made for.
const RATE: f64 = 30.0;

/// The one renderer. Of it: the brightness the place is made for and the one there is now; how many places the ring has, how many are taken, which was the last, their sum; whether a scene says how bright it is, and
/// whether it glides there.
const RENDERER: u32 = 0xe682b0;
const NOW: usize = 0x17264;
const PLACES: usize = 0x1eb50;
const TAKEN: usize = 0x1eb54;
const LAST: usize = 0x1eb58;
const SUM: usize = 0x1eb5c;
const SCENE: usize = 0x1eb69;
const GLIDES: usize = 0x1eb6a;
/// How long the frame was, and that by the clock the glide goes by.
const FRAME: u32 = 0xe16290;
const ITS_FRAME: u32 = 0xe162b8;
/// The light of the place and the time of day there is, and the one there is without any. Of it: whether the eye gets used to it, and how fast.
const LIGHT: u32 = 0x7f8e800;
const ADAPTS: usize = 0x2d4;
const SPEED: usize = 0x2e4;

static OURS: AtomicBool = AtomicBool::new(true);
pub fn start() {
    OURS.store(!std::env::var("ISS_EYE").is_ok_and(|v| v == "0"), Relaxed);
}

/// What was measured since the last cut, the newest first: for how long, and how bright.
struct Seen(VecDeque<(f64, f64)>);
static SEEN: Mutex<Seen> = Mutex::new(Seen(VecDeque::new()));
impl Seen {
    /// One more, of a frame so long. The mean over as long as a ring of so many places holds at 30 frames a second, and how many of them that would be by now.
    fn add(&mut self, frame: f64, bright: f64, places: u32) -> (f64, u32) {
        if frame > 0.0 || self.0.is_empty() {
            self.0.push_front((frame, bright));
        }
        let all = places as f64 / RATE;
        let (mut long, mut sum, mut n) = (0.0, 0.0, 0);
        for (t, b) in &self.0 {
            let t = t.min(all - long);
            (long, sum, n) = (long + t, sum + t * b, n + 1);
            if long >= all {
                break;
            }
        }
        self.0.truncate(n);
        // (The clock's thirtieths aren't quite one.)
        (if long > 0.0 { sum / long } else { bright }, ((long * RATE - 0.01).ceil() as u32).clamp(1, places.max(1)))
    }
}

/// What the engine is to put into its ring for what the card measured.
pub fn measured(bright: f32) -> f32 {
    let bright = bright * times();
    let r = host::at(RENDERER);
    let mut seen = SEEN.lock().unwrap();
    // SAFETY: the engine's main thread, in the middle of its own function that goes on with these words next.
    unsafe {
        if !OURS.load(Relaxed) {
            // (Its ring begins anew: nothing of ours is in it.)
            if !seen.0.is_empty() {
                seen.0.clear();
                ((r + TAKEN) as *mut u32).write(0);
                ((r + LAST) as *mut i32).write(-1);
                ((r + SUM) as *mut f32).write(0.0);
            }
            return bright;
        }
        // (It forgets them at a cut, and once more when the card has measured the first picture behind it.)
        if rd::<u32>(r + TAKEN) == 0 {
            seen.0.clear();
        }
        let (mean, n) = seen.add(rd::<f32>(host::at(FRAME)) as f64, bright as f64, rd(r + PLACES));
        // (It takes the next place, adds one to how many there are and this to their sum, and divides.)
        ((r + TAKEN) as *mut u32).write(n - 1);
        ((r + LAST) as *mut i32).write(-1);
        ((r + SUM) as *mut f32).write((mean * (n - 1) as f64) as f32);
        mean as f32
    }
}

/// How much more than speed x time a frame has to glide, so that all frames of a thirtieth together go as far as one of that length: `most` is what that one does.
fn more(most: f64, frame: f64) -> f64 {
    let part = frame * RATE;
    if most <= 0.0 || part <= 0.0 { 1.0 } else { (1.0 - (1.0 - most.min(1.0)).powf(part)) / (most * part) }
}

host::for_game! {
    fn adapt(renderer: usize, a: usize, b: usize) {
        // SAFETY: the engine's own objects, on its main thread.
        unsafe {
            let now = (renderer + NOW) as *mut f32;
            let before = now.read();
            own::adapt()(renderer, a, b);
            let after = now.read();
            if OURS.load(Relaxed) && after != before {
                let light = match rd::<usize>(host::at(LIGHT)) { 0 => rd::<usize>(host::at(LIGHT) + 8), l => l };
                let gets_used = light != 0 && rd::<u8>(renderer + SCENE) == 0 && rd::<u8>(light + ADAPTS) != 0;
                let share = match (gets_used, rd::<u8>(renderer + GLIDES)) {
                    (true, _) => rd::<u32>(renderer + TAKEN) as f64 / rd::<u32>(renderer + PLACES).max(1) as f64,
                    // (Without a glide it is there at once.)
                    (_, 0) => 0.0,
                    _ => 1.0,
                };
                let speed = if light == 0 { 0.0 } else { rd::<f32>(light + SPEED) as f64 };
                let by = more(speed * share / RATE, rd::<f32>(host::at(ITS_FRAME)) as f64);
                now.write((before as f64 + (after as f64 - before as f64) * by) as f32);
            }
            told(rd(host::at(FRAME)), now.read());
        }
    }
}
host::ours! {
    adapt(also): 0x192df0, fn(usize, usize, usize), adapt;
}

// --- For tests ----------------------------------------------------------------------------------------------------------------------------

/// What is noted: each frame's time since the beginning and the brightness there was, and a light that comes and goes: how many times as bright every picture is measured, from when until when.
struct Noted {
    l: Vec<(f64, f32)>,
    at: f64,
    light: (f32, f64, f64),
}
static NOTED: Mutex<Option<Noted>> = Mutex::new(None);
fn times() -> f32 {
    NOTED.lock().unwrap().as_ref().map_or(1.0, |n| if (n.light.1..n.light.2).contains(&n.at) { n.light.0 } else { 1.0 })
}
fn told(frame: f32, now: f32) {
    if let Some(n) = NOTED.lock().unwrap().as_mut() {
        n.at += frame as f64;
        n.l.push((n.at, now));
    }
}
/// `eye on|off`: ours, or as the engine has it. `eye light <times> <from> <until>` notes each frame's brightness from now on, with a light so many times as bright from the one second to the other; `eye <name>` writes
/// what was noted (`tools/eye.py` lays such lists beside each other).
pub fn step(w: &[&str]) -> Result<(), String> {
    let number = |t: &str| t.parse::<f64>().map_err(|e| format!("{t}: {e}"));
    match w {
        ["on" | "off"] => OURS.store(w[0] == "on", Relaxed),
        ["light", times, from, until] => *NOTED.lock().unwrap() = Some(Noted { l: Vec::new(), at: 0.0, light: (number(times)? as f32, number(from)?, number(until)?) }),
        [name] => {
            let n = NOTED.lock().unwrap().take().ok_or("nothing was noted")?;
            // SAFETY: the engine's own words.
            let speed = unsafe { rd::<f32>(rd::<usize>(host::at(LIGHT)).max(host::at(RENDERER)) + SPEED) };
            say!("eye: {} frames in {:.2} s, the place's speed is {speed}, written to {name}.txt", n.l.len(), n.at);
            let t: String = n.l.iter().map(|(t, e)| format!("{t:.5} {e}\n")).collect();
            std::fs::write(crate::places::get().own.join(format!("{name}.txt")), t).map_err(|e| e.to_string())?;
        }
        _ => return Err("eye: on, off, light <times> <from> <until>, or a name".into()),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The engine's own way: a ring of ten, and a glide of speed x time x how many of the ten there are.
    fn engine(rate: f64, light: impl Fn(f64) -> f64, speed: f64, until: f64) -> Vec<(f64, f64)> {
        let (mut l, mut now, mut out) = (VecDeque::new(), 0.0, Vec::new());
        for k in 0..(until * rate) as u32 {
            l.push_front(light(k as f64 / rate));
            l.truncate(10);
            now += speed / rate * l.len() as f64 / 10.0 * (l.iter().sum::<f64>() / l.len() as f64 - now);
            out.push(((k + 1) as f64 / rate, now));
        }
        out
    }
    fn ours(rate: f64, light: impl Fn(f64) -> f64, speed: f64, until: f64) -> Vec<(f64, f64)> {
        let (mut l, mut now, mut out) = (Seen(VecDeque::new()), 0.0, Vec::new());
        for k in 0..(until * rate) as u32 {
            let (mean, n) = l.add(1.0 / rate, light(k as f64 / rate), 10);
            let share = n as f64 / 10.0;
            now += speed / rate * share * (mean - now) * more(speed * share / RATE, 1.0 / rate);
            out.push(((k + 1) as f64 / rate, now));
        }
        out
    }
    fn at(l: &[(f64, f64)], t: f64) -> f64 {
        l.iter().find(|x| x.0 >= t - 1e-6).unwrap().1
    }

    #[test]
    fn at_thirty_it_is_the_engines_own() {
        let light = |t: f64| if t < 1.0 { 1.0 } else if t < 1.4 { 9.0 } else { 2.0 };
        for (a, b) in engine(30.0, light, 4.0, 3.0).iter().zip(ours(30.0, light, 4.0, 3.0)) {
            assert!((a.1 - b.1).abs() < 1e-3, "{a:?} {b:?}");
        }
    }

    #[test]
    fn at_other_rates_it_takes_as_long() {
        // Out of the dark, for good and for a moment: how far it is after some time, against a frame rate of 30.
        for light in [|t: f64| if t < 1.0 { 1.0 } else { 9.0 }, |t: f64| if (1.0..1.2).contains(&t) { 9.0 } else { 1.0 }] {
            let thirty = engine(30.0, light, 4.0, 3.0);
            for rate in [60.0, 120.0, 165.0, 450.0] {
                let l = ours(rate, light, 4.0, 3.0);
                for t in [0.1, 0.5, 1.0, 1.1, 1.2, 1.4, 1.7, 2.5] {
                    let (a, b) = (at(&thirty, t), at(&l, t));
                    assert!((a - b).abs() < 0.25, "{rate} at {t}: {a} {b}");
                }
            }
        }
        // (The engine's own at 165: a flash of a fifth of a second brings it nearly twice as far in the middle of it.)
        let flash = |t: f64| if (1.0..1.2).contains(&t) { 9.0 } else { 1.0 };
        assert!(at(&engine(165.0, flash, 4.0, 3.0), 1.1) > at(&engine(30.0, flash, 4.0, 3.0), 1.1) + 0.5);
    }

    #[test]
    fn a_ring_begins_anew_and_a_frame_without_length_changes_nothing() {
        let mut l = Seen(VecDeque::new());
        assert_eq!(l.add(0.0, 5.0, 10), (5.0, 1));
        assert_eq!(l.add(1.0 / 30.0, 3.0, 10).1, 1);
        for _ in 0..400 {
            l.add(1.0 / 165.0, 3.0, 10);
        }
        let (mean, n) = l.add(0.0, 100.0, 10);
        assert!((55..=56).contains(&l.0.len()) && (mean - 3.0).abs() < 1e-9 && n == 10);
        l.0.clear();
        assert_eq!(l.add(1.0 / 165.0, 7.0, 10), (7.0, 1));
    }
}
