//! The time of a scene that goes by its sound, made even.
//!
//! What people do and say in a scene of the engine's own ("polycut": 0x3cd430, once a frame) is shown by the time of its sound (0x3d1630), so that lips and words stay together. The sound
//! engine says how far a sound is in whole milliseconds, counted on from the last piece it made, and it makes pieces on a thread of its own, now a little sooner, now a little later. In
//! the console's frames of 16 to 33 ms nobody saw that. In frames of 2 to 6 ms everything in a scene goes a third of its way more or less from picture to picture.
//!
//! So a scene goes on by the frame's own time here and is drawn towards the sound's: what they come apart by is gone in a quarter of a second, nobody hears it, and nothing jumps. Where
//! the sound is somewhere else altogether (it stopped, or the PC did) it counts at once.
//!
//! **At a cut** the camera, its focus and the lamps switch one after the other within the last millisecond before a thirtieth of a second of the scene's time (measured in steps of 0.67 ms: the camera at
//! 5.3662 s, the focus at 5.3668, the cut lies at 161 thirtieths). The console's times are whole milliseconds and a thirtieth, thirty a second, and hardly ever fall into that. The times here can be any: by
//! the gap's length about one cut in ten at 165 frames a second had its first picture blurred by the focus and lit by the lamps of the shot before. So no scene is ever shown there: its time keeps clear of that gap, by
//! 0.65 ms at most (`clear`). Found on 2026-12-27 by the picture check, which had seen it since the 25th.
//!
//! **Films** go by their sound as well (0x290ad0, a thread of their own, once for each frame that has gone out), and the same is done for them, but by the time itself: the game stands still behind a film,
//! and a frame's step is nought there. (From 2026-12-25 until the 27th a film's clock went by that step: it stood still until it was 0.12 s behind and jumped, so that eight of a film's thirty pictures a
//! second were seen, in the logos, the opening and every other one, however many frames the game showed. The owner saw it. The log says now how many are left out, `moments::Evenly`.)

//! **Subtitles** go by the same place (`place`): each frame a voice, a scene or a film tells its subtitle how far it is (0x502de0), and one whose time is less than before is over for good. The place goes back a
//! few milliseconds whenever a piece came later than the one before it (a device that takes 10 ms at a time takes the pieces of 21 ms after 20 and 30 in turns). In the console's frames nobody sees that, for a
//! frame is longer. From some 60 a second on a line lost its subtitle by chance, at its beginning or in the middle, the more often the more frames there were. (A player with Turkish, 2026-12-31.) So a place never
//! goes back but where the sound itself does, and a scene that is ahead of its sound waits for it.

use crate::graphics::calls::rd;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::Instant;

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
        let (last, to) = (self.said, self.at + step);
        self.still = if said == last { self.still + step } else { 0.0 };
        self.said = said;
        if !real {
            self.at = to;
            return;
        }
        let apart = said - to;
        self.at = if said < last || apart > APART {
            // It began anew, or is somewhere else altogether.
            said
        } else if said == 0.0 || apart < -APART || self.still > STILL {
            // It hasn't begun yet, or stands still: whoever goes by it waits where it is.
            self.at.max(said.min(to))
        } else {
            to + apart * (step / TOGETHER).min(1.0)
        };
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
        if ON.load(Relaxed) || crate::steps::pretended().is_some() { clear(h.at) } else { h.said }
    }
}
/// A sound that was asked for its place: the number it is played by; in milliseconds its own place then, without what is counted on since its last piece, and what was said; when.
struct Asked {
    plays: u32,
    own: u32,
    said: u32,
    at: Instant,
}
impl Asked {
    /// What is said now. A sound goes on, only what is counted on goes back; one whose own place is less than before has begun anew.
    fn now(&mut self, own: u32, counted: u32) -> u32 {
        self.said = if own < self.own { counted } else { counted.max(self.said) };
        self.own = own;
        self.said
    }
}
/// Those lately asked; how often what is counted on had gone back since this was last asked.
static ASKED: Mutex<(Vec<Asked>, u32)> = Mutex::new((Vec::new(), 0));
/// (`voices off` in a script: the sound engine's own word, to compare.)
pub static VOICES: AtomicBool = AtomicBool::new(true);
host::for_game! {
    /// How far a sound is, in whole milliseconds, for who plays it (0x482c00 notes it once a frame). `on`: counted on from the last piece the sound engine made.
    fn place(plays: u32, to: *mut u32, on: bool) -> u32 {
        const KNOWN: u32 = 1;
        let known = own::place()(plays, to, on);
        let mut piece = 0u32;
        if known != KNOWN || !on || own::place()(plays, &mut piece, false) != KNOWN {
            return known;
        }
        // SAFETY: the engine's own place for the answer, just written.
        let counted = unsafe { to.read_unaligned() };
        let mut l = ASKED.lock().unwrap();
        let (l, back) = &mut *l;
        let now = Instant::now();
        l.retain(|a| now.saturating_duration_since(a.at).as_secs() < 10);
        let said = match l.iter_mut().find(|a| a.plays == plays) {
            Some(a) => {
                a.at = now;
                *back += (counted < a.said && piece >= a.own) as u32;
                a.now(piece, counted)
            }
            None => {
                l.push(Asked { plays, own: piece, said: counted, at: now });
                counted
            }
        };
        if VOICES.load(Relaxed) {
            // SAFETY: as above.
            unsafe { to.write_unaligned(said) };
        }
        known
    }
}
/// A subtitle in the engine's list of them (up to so many, at +0x90; how many: +0xd0): its number, its kind, its text's times, what it is at (0 not begun, 1 on, 2 over), how far it is.
mod subtitle {
    pub const ALL: usize = 0x90;
    pub const COUNT: usize = 0xd0;
    pub const KIND: usize = 4;
    pub const DOES: usize = 0x10;
    pub const TIME: usize = 0x14;
    pub const ON: i32 = 1;
}
/// Subtitles that began, and those that ended because their time went back, since this was last asked.
static SUBTITLES: Mutex<[u32; 2]> = Mutex::new([0; 2]);
host::for_game! {
    /// A voice (0x482c00), a scene (0x3cd430) or a film (0x28a550) says how far it is: the engine ends a subtitle whose time is less than before.
    fn subtitle_at(time: f32, all: usize, which: i32) {
        // SAFETY: the engine's list of subtitles, on its main thread.
        let of = |i: usize| unsafe { rd::<usize>(all + subtitle::ALL + i * 8) };
        // SAFETY: as above.
        let found = unsafe { (0..rd::<i32>(all + subtitle::COUNT).clamp(0, 8) as usize).map(of).find(|s| which != -1 && rd::<i32>(*s) == which) };
        if let Some(s) = found {
            // SAFETY: as above.
            let (kind, does, before) = unsafe { (rd::<i32>(s + subtitle::KIND), rd::<i32>(s + subtitle::DOES), rd::<f32>(s + subtitle::TIME)) };
            if does == 0 {
                SUBTITLES.lock().unwrap()[0] += 1;
                // (For lists of steps, to take a picture while it is there.)
                if crate::drive::driven() {
                    crate::say!("a subtitle begins (kind {kind})");
                }
            } else if does == subtitle::ON && time < before {
                SUBTITLES.lock().unwrap()[1] += 1;
                crate::say!("a subtitle ended early: its time went back from {before:.3} s to {time:.3} (kind {kind})");
            }
        }
        own::subtitle_at()(time, all, which);
    }
}
/// For the log: subtitles since this was last asked.
pub fn subtitles() -> String {
    let [began, early] = std::mem::take(&mut *SUBTITLES.lock().unwrap());
    let back = std::mem::take(&mut ASKED.lock().unwrap().1);
    if began + early + back == 0 { String::new() } else { format!("; {began} subtitles began, {early} ended early, voices' places would have gone back {back} times") }
}
/// The gap before each thirtieth of a second of a scene's time in which not all of a cut has been made, and what lies safely behind it, in seconds.
const GAP: (f64, f64) = (0.0011, 0.0002);
/// How far from there a time is to go, forth or back.
fn off_the_gap(time: f64) -> f64 {
    let behind = time - (time * 30.0).round() / 30.0;
    match behind {
        b if b <= -GAP.0 || b >= GAP.1 => 0.0,
        b if b < (GAP.1 - GAP.0) / 2.0 => -GAP.0 - b,
        b => GAP.1 - b,
    }
}
/// A sound's time, a thirtieth of a second behind the scene's, kept clear of that.
fn clear(at: f32) -> f32 {
    (at as f64 + off_the_gap(at as f64)).max(0.0) as f32
}
/// Of a scene: when it began by the game's clock, where it goes by that and not by a sound; the clock, 1440 a second.
const BEGAN: usize = 0x130;
const NEVER: i32 = -0x3840;
const NOW: u32 = 0xe16294;
host::for_game! {
    /// Where a scene is: its time, its part, the time in that, its shot. (Without a sound it goes by the clock: a step of that further or back, where it would fall into the gap.)
    fn where_it_is(scene: usize, time: *mut f32, part: *mut i32, within: *mut f32, shot: *mut i32) {
        // SAFETY: the engine's scene and its clock, on the main thread.
        let (began, now) = unsafe { (rd::<i32>(scene + BEGAN), rd::<i32>(host::at(NOW))) };
        let by = if began == NEVER || !ON.load(Relaxed) { 0.0 } else { off_the_gap((now - began) as f64 / 1440.0) };
        let put = |v: i32| {
            // SAFETY: as above.
            unsafe { ((scene + BEGAN) as *mut i32).write(v) }
        };
        if by != 0.0 {
            put(began - if by > 0.0 { 1 } else { -1 });
        }
        own::where_it_is()(scene, time, part, within, shot);
        if by != 0.0 {
            put(began);
        }
    }
}
/// The sounds of the films under way (the city's TVs show some beside each other), and when each was asked last.
static FILMS: Mutex<Vec<(Heard, Instant)>> = Mutex::new(Vec::new());
host::for_game! {
    /// How far a film's sound is, for the film's thread.
    fn of_film(sound: usize) -> f32 {
        // SAFETY: the engine's own sound, which the film holds.
        let (said, plays) = unsafe { (rd::<f32>(sound + SAID), rd::<u32>(sound + PLAYS)) };
        let now = Instant::now();
        let mut l = FILMS.lock().unwrap();
        l.retain(|f| now.saturating_duration_since(f.1).as_secs() < 5);
        match l.iter_mut().find(|(h, _)| h.sound == sound && h.plays == plays) {
            Some((h, asked)) => {
                h.on(said, now.saturating_duration_since(std::mem::replace(asked, now)).as_secs_f32().min(1.0), true);
                if ON.load(Relaxed) { h.at } else { said }
            }
            None => {
                l.push((Heard { sound, plays, frame: 0, said, at: said, still: 0.0 }, now));
                said
            }
        }
    }
}
pub fn calls() -> Vec<host::Call> {
    vec![host::Call { at: 0x290bc4, from: 0x482820, ours: of_film as *const () as usize }]
}
host::for_game! {
    /// A scene goes on, once a frame.
    fn goes_on(scene: usize) {
        own::goes_on()(scene);
        if CUTS.load(Relaxed) {
            // SAFETY: the engine's scene: its time, which of its parts and shots that is.
            *SCENE.lock().unwrap() = unsafe { (rd(scene + 0x104), rd(scene + 0x108), rd(scene + 0x110)) };
        }
    }
}
host::ours! {
    heard: 0x482820, fn(usize) -> f32, heard;
    place(also): 0x7fccc0, fn(u32, *mut u32, bool) -> u32, place;
    subtitle_at(also): 0x502de0, fn(f32, usize, i32), subtitle_at;
    where_it_is(also): 0x3d1630, fn(usize, *mut f32, *mut i32, *mut f32, *mut i32), where_it_is;
    goes_on(also): 0x3cd430, fn(usize), goes_on;
}

/// (`cuts on` in a script: what the frames around each cut are given.)
static CUTS: AtomicBool = AtomicBool::new(false);
/// The last scene's time, part and shot.
static SCENE: Mutex<(f32, i32, i32)> = Mutex::new((0.0, 0, 0));
/// The last frames' lines, where the camera was in the last one (its place, which way it looked, how wide it saw), and how many more are to be told.
static LINES: Mutex<(std::collections::VecDeque<String>, [f64; 6], u32)> = Mutex::new((std::collections::VecDeque::new(), [0.0; 6], 0));
/// Where the camera stood in the two frames before, with what its boom did in the last of them.
static WAY: Mutex<([[f64; 3]; 2], String)> = Mutex::new(([[0.0; 3]; 2], String::new()));
/// For one frame somewhere else: a camera that goes there and comes back at once.
fn there_and_back(at: [f64; 3], line: &str) {
    let far = |a: [f64; 3], b: [f64; 3]| (0..3).map(|k| (a[k] - b[k]).powi(2)).sum::<f64>().sqrt();
    let b = crate::boom::last();
    let boom = format!("{line}; the boom {:.3} of {:.3}, now {:.3}{}, from {:.0?} to {:.0?}", b.was, b.may, b.is, if b.hurries { " in a hurry" } else { "" }, b.from, b.to);
    let mut w = WAY.lock().unwrap();
    let ([first, last], before) = &*w;
    let (out, home, whole) = (far(*last, *first), far(at, *last), far(at, *first));
    if out.min(home) > 20.0 && whole < 0.5 * out.max(home) {
        crate::say!("the camera went {out:.0} cm for one frame and {home:.0} back");
        crate::say!("  {before}");
        crate::say!("  {boom}");
    }
    *w = ([*last, at], boom);
}
pub fn cuts(on: bool) {
    CUTS.store(on, Relaxed);
}
/// A frame is over, on the main thread.
pub fn frame() {
    /// The picture's effects as this frame had them: focus, its width, how much what is far is blurred, the blur by motion.
    const EFFECTS: u32 = 0xe87b30;
    /// How many lamps it had.
    const LAMPS: u32 = 0xe17f90 + 0x154;
    if !CUTS.load(Relaxed) {
        return;
    }
    let (time, part, shot) = *SCENE.lock().unwrap();
    let (c, wide, cut) = crate::graphics::between::seen().unwrap_or_default();
    let [round, up] = crate::graphics::between::faces().unwrap_or_default();
    // SAFETY: the engine's record and its clock, on its main thread.
    let lamps = unsafe { rd::<i32>(host::at(LAMPS)) };
    // SAFETY: as above.
    let ([focus, width, far, blur], step) = unsafe { ([0xb0, 0xc4, 0xe4, 0xe8].map(|o| rd::<f32>(host::at(EFFECTS) + o)), rd::<f32>(host::at(STEP))) };
    let line = format!(
        "frame {} (picture {}, {:.2} ms): scene at {time:.4} part {part} shot {shot}; camera {:.1} {:.1} {:.1} faces {round:.2} {up:.2} wide {wide:.3} cut {cut}; focus {focus:.1} {width:.1} {far:.2} blur {blur:.3}; {lamps} lamps",
        crate::display::SHOWN.load(Relaxed), crate::graphics::watching::latest(), step * 1e3, c[0], c[1], c[2]
    );
    there_and_back(c, &line);
    let mut l = LINES.lock().unwrap();
    let (lines, was, more) = &mut *l;
    // (A cut: the camera is somewhere else, or looks another way, or closer.)
    let is = [c[0], c[1], c[2], round, up, wide];
    let off: Vec<f64> = is.iter().zip(&*was).map(|(a, b)| (a - b).abs()).collect();
    if *more == 0 && (off[..3].iter().any(|d| *d > 50.0) || off[3] > 10.0 && off[3] < 350.0 || off[4] > 10.0 || off[5] > 0.1 * wide) {
        crate::say!("a cut by {off:.1?}");
        lines.drain(..).for_each(|x| crate::say!("  {x}"));
        // (Where a test goes through a cut in the smallest steps, all of them.)
        *more = if crate::steps::pretended().is_some_and(|r| r as f64 > 500.0) { 24 } else { 4 };
    }
    *was = is;
    if *more > 0 {
        *more -= 1;
        crate::say!("  {line}");
        return;
    }
    lines.push_back(line);
    if lines.len() > 2 {
        lines.pop_front();
    }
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
                // (What a voice is at never goes back, `Asked`.)
                let said = h.said.max(((now - late).max(0.0) * 1000.0).floor() / 1000.0);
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
    /// No time of a scene falls into the gap before a thirtieth, none is moved far, and none goes back.
    #[test]
    fn a_cut_is_whole_or_not_yet() {
        for rate in [30.0f64, 60.0, 144.0, 165.0, 240.0, 450.0] {
            let (mut last, mut moved) = (0.0f64, 0);
            for i in 0..(rate as usize * 60) {
                let at = i as f64 / rate + 0.0001 * (i % 7) as f64;
                let to = clear(at as f32) as f64;
                let behind = to - (to * 30.0).round() / 30.0;
                assert!(behind <= -0.00105 || behind >= 0.00015, "{at}: {to}");
                assert!((to - at).abs() < 0.0007 && to > last - 1e-9 || i == 0, "{at}: {to} after {last}");
                moved += ((to - at).abs() > 1e-5) as usize;
                last = to;
            }
            assert!(rate < 100.0 || moved < rate as usize * 60 / 15, "{rate}: {moved}");
        }
        // The clock's steps (0.69 ms): one more or less is enough.
        for t in 0..14_400 {
            let by = off_the_gap(t as f64 / 1440.0);
            let to = (t + if by > 0.0 { 1 } else if by < 0.0 { -1 } else { 0 }) as f64 / 1440.0;
            assert_eq!(off_the_gap(to), 0.0, "{t}");
        }
    }
    /// It stops: so does the scene, a tenth of a second later at most, and waits there: it never goes back but with the sound. It jumps: the scene goes there at once.
    #[test]
    fn a_scene_stays_with_its_sound() {
        let step = 1.0 / 165.0;
        let mut h = new();
        // (It hasn't begun: nothing goes on.)
        (0..40).for_each(|_| h.on(0.0, step, true));
        assert_eq!(h.at, 0.0);
        (1..=165).for_each(|i| h.on(i as f32 * step, step, true));
        let stopped = h.at;
        (0..60).for_each(|_| {
            let before = h.at;
            h.on(h.said, step, true);
            assert!(h.at >= before);
        });
        assert!(h.at - stopped < STILL + 2.0 * step, "{} after {stopped}", h.at);
        // (And on: nothing goes back, and they are together again soon.)
        let from = h.said;
        (1..=330).for_each(|i| {
            let before = h.at;
            h.on(from + i as f32 * step, step, true);
            assert!(h.at >= before);
        });
        assert!((h.at - h.said).abs() < 0.005, "{} beside {}", h.at, h.said);
        h.on(9.0, step, true);
        assert_eq!(h.at, 9.0);
        h.on(0.5, step, true);
        assert_eq!(h.at, 0.5);
        // (Where a test pretends a rate, the scene goes by that.)
        h.on(0.6, 0.002, false);
        assert!((h.at - 0.502).abs() < 1e-6);
    }
    /// Pieces of 1,024 samples taken by devices that take 480 or 441 or 1,056 at a time, asked for at many rates: what the sound engine counts on goes back at high ones, what is said never does,
    /// and a sound that begins anew is told so.
    #[test]
    fn a_voice_never_goes_back() {
        for takes in [480.0f64, 441.0, 1056.0] {
            for rate in [30.0f64, 60.0, 90.0, 144.0, 165.0, 240.0, 450.0] {
                // (When the piece that begins at a time is made: once the device has taken so much.)
                let made = |piece: f64| (piece * 1024.0 / takes).ceil() * takes / 48_000.0;
                let place = |now: f64| {
                    let mut piece = 0.0;
                    while made(piece + 1.0) <= now {
                        piece += 1.0;
                    }
                    let own = piece * 1024.0 / 48.0;
                    (own as u32, (own + (now - made(piece)) * 1000.0) as u32)
                };
                let (mut asked, mut last, mut back) = (Asked { plays: 1, own: 0, said: 0, at: Instant::now() }, 0, 0);
                for i in 0..(rate as usize * 20) {
                    let (own, counted) = place(i as f64 / rate);
                    back += (counted < last) as u32;
                    last = counted;
                    let before = asked.said;
                    let said = asked.now(own, counted);
                    assert!(said >= before && said - counted < 25, "{takes} at {rate}: {said} after {before}, counted {counted}");
                }
                // (That is the fault: none on the console, some from a hundred on.)
                assert!(if rate < 40.0 { back == 0 } else { rate < 140.0 || takes != 480.0 || back > 5 }, "{takes} at {rate}: back {back} times");
                assert_eq!(asked.now(0, 3), 3);
            }
        }
    }
}
