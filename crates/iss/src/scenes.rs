//! The time of a scene that goes by its sound, made even.
//!
//! What people do and say in a scene of the engine's own ("polycut": 0x3cd430, once a frame) is shown by the time of its sound (0x3d1630), so that lips and words stay together. The sound
//! engine says how far a sound is in whole milliseconds, counted on from the last piece it made, and it makes pieces on a thread of its own, now a little sooner, now a little later. In
//! the console's frames of 16 to 33 ms nobody saw that. In frames of 2 to 6 ms everything in a scene goes a third of its way more or less from picture to picture.
//!
//! So a scene goes on by the frame's own time here and is drawn towards the sound's: what they come apart by is gone in a quarter of a second, nobody hears it, and nothing jumps. Where
//! the sound is somewhere else altogether (it stopped, or the PC did) it counts at once.

use crate::graphics::calls::rd;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

/// Of a sound: the number it is played by, how far it is in seconds as the sound engine said last.
const PLAYS: usize = 0x50;
const SAID: usize = 0x58;
/// The game's step of this frame.
const STEP: u32 = 0xe16298;
/// So far apart they may be (seconds), so long it takes to bring them together, so long a sound stands still before the scene does.
const APART: f32 = 0.12;
const TOGETHER: f32 = 0.25;
const STILL: f32 = 0.1;

/// `ISS_SCENES=0`, or `scenes off` in a script: the sound's own word, to compare.
static ON: std::sync::LazyLock<AtomicBool> = std::sync::LazyLock::new(|| AtomicBool::new(std::env::var("ISS_SCENES").map_or(true, |v| v != "0")));

struct Heard {
    sound: usize,
    plays: u32,
    /// The frame it was asked in last, what the sound engine said then and what we did, how long it has said the same.
    frame: u64,
    said: f32,
    at: f32,
    still: f32,
}
impl Heard {
    /// Another frame, `step` seconds on. `real`: the sound goes on by the same clock as the frames (it doesn't where a test pretends a rate).
    fn on(&mut self, said: f32, step: f32, real: bool) {
        self.still = if said == self.said { self.still + step } else { 0.0 };
        self.said = said;
        self.at += step;
        if !real {
            return;
        }
        let apart = said - self.at;
        if apart.abs() > APART || self.still > STILL {
            self.at = said;
        } else {
            self.at += apart * (step / TOGETHER).min(1.0);
        }
    }
}
#[derive(Default)]
struct Told {
    frames: u32,
    /// By how much the sound's own steps and ours were off the frames' (sums and the worst, in seconds), and how often the sound's went back.
    off: [f32; 2],
    worst: [f32; 2],
    back: u32,
}
static HEARD: Mutex<(Vec<Heard>, Told)> = Mutex::new((Vec::new(), Told { frames: 0, off: [0.0; 2], worst: [0.0; 2], back: 0 }));

host::for_game! {
    /// How far a sound is, in seconds (0x482820 only read what 0x482c00 had noted this frame).
    fn heard(sound: usize) -> f32 {
        // SAFETY: the engine's own sound, on the thread that asks for it, and its clock.
        let (said, plays, step) = unsafe { (rd::<f32>(sound + SAID), rd::<u32>(sound + PLAYS), rd::<f32>(host::at(STEP))) };
        let frame = crate::display::SHOWN.load(Relaxed);
        let mut l = HEARD.lock().unwrap();
        let (l, told) = &mut *l;
        l.retain(|h| frame - h.frame < 600);
        let Some(h) = l.iter_mut().find(|h| h.sound == sound && h.plays == plays) else {
            l.push(Heard { sound, plays, frame, said, at: said, still: 0.0 });
            return said;
        };
        if h.frame != frame {
            let (asked, before) = (h.frame + 1 == frame, [h.said, h.at]);
            h.frame = frame;
            h.on(said, step, crate::steps::pretended().is_none());
            if asked && step > 0.0 {
                told.frames += 1;
                told.back += (h.said < before[0]) as u32;
                for (i, now) in [h.said, h.at].into_iter().enumerate() {
                    let off = (now - before[i] - step).abs();
                    told.off[i] += off;
                    told.worst[i] = told.worst[i].max(off);
                }
            }
        }
        if ON.load(Relaxed) || crate::steps::pretended().is_some() { h.at } else { h.said }
    }
}
host::ours! {
    heard: 0x482820, fn(usize) -> f32, heard;
}

pub fn set(what: &str) -> Result<(), String> {
    match what {
        "on" => ON.store(true, Relaxed),
        "off" => ON.store(false, Relaxed),
        _ => return Err("on or off".into()),
    }
    crate::say!("scenes go by {}", if what == "on" { "the frames' time, drawn towards their sound" } else { "the sound engine's word" });
    Ok(())
}
/// For the log: how evenly scenes went since this was last asked.
pub fn told() -> String {
    let t = std::mem::take(&mut HEARD.lock().unwrap().1);
    if t.frames == 0 {
        return String::new();
    }
    let ms = |v: f32| v * 1000.0;
    let n = t.frames as f32;
    format!(
        "; a scene's sound went {:.2} ms off the frames' steps on the mean, {:.1} at worst, {} times back; the scene {:.2} and {:.1}",
        ms(t.off[0] / n), ms(t.worst[0]), t.back, ms(t.off[1] / n), ms(t.worst[1])
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    fn new() -> Heard {
        Heard { sound: 0, plays: 1, frame: 0, said: 0.0, at: 0.0, still: 0.0 }
    }
    /// Pieces of 21 ms made up to 5 ms late, told in whole milliseconds: the scene goes evenly all the same, and stays with the sound.
    #[test]
    fn a_scene_goes_evenly() {
        for rate in [30.0f32, 60.0, 165.0, 450.0] {
            let (mut h, step) = (new(), 1.0 / rate);
            let (mut worst, mut sounds) = (0.0f32, 0.0f32);
            for i in 1..(rate as usize * 20) {
                let now = i as f32 * step;
                let late = [0.0, 0.004, 0.001, 0.005, 0.002][(now / 0.0213) as usize % 5];
                let said = ((now - late).max(0.0) * 1000.0).floor() / 1000.0;
                let (before, was) = (h.at, h.said);
                h.on(said, step, true);
                if now > 2.0 {
                    worst = worst.max((h.at - before - step).abs());
                    sounds = sounds.max((h.said - was - step).abs());
                    assert!((h.at - now).abs() < 0.008, "{rate}: {} at {now}", h.at);
                }
            }
            assert!(worst < 0.03 * step + 1e-4 && (rate < 100.0 || sounds > 0.7 * step.min(0.005)), "{rate}: {worst}, the sound's own {sounds}");
        }
    }
    /// It stops: so does the scene, a tenth of a second later at most. It jumps: the scene goes there at once.
    #[test]
    fn a_scene_stays_with_its_sound() {
        let mut h = new();
        (1..=165).for_each(|i| h.on(i as f32 / 165.0, 1.0 / 165.0, true));
        (0..60).for_each(|_| h.on(1.0, 1.0 / 165.0, true));
        assert_eq!(h.at, 1.0);
        h.on(5.0, 1.0 / 165.0, true);
        assert_eq!(h.at, 5.0);
        // (Where a test pretends a rate, the scene goes by that.)
        h.on(5.1, 0.002, false);
        assert!((h.at - 5.002).abs() < 1e-6);
    }
}
