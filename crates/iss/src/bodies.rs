//! For tests: every body of the physics' world that falls by itself, in every frame (`bodies film <name> <seconds>`): what is hit, falls, breaks or flies off, to compare its ways at
//! different rates (`local/scripts/bodystat.py`).
//!
//! The world (Havok's `hknpWorld`): its bodies at +0x20 (0x90 bytes each: the turned axes and, at +0x30, the place in metres; what it is at +0x58: 1 stands for good, 2 moves by the
//! physics, 4 is moved by the game, 8 awake; its motion's number at +0x68), the highest one's number at +0x70; the motions at +0xe0 (0x80 each: how it is turned at +0x10, its
//! speed at +0x40, how fast it turns at +0x50). A body's +0x88 leads to the game's own object (0x3a4920), whose class tells its number by the sixth of its functions; the classes'
//! names stand in a table at 0xdae140.

use crate::graphics::calls::rd;
use crate::say;
use std::sync::Mutex;

/// The world, once there is one.
const WORLD: u32 = 0x7f76e70;
/// The game's step of this frame.
const STEP: u32 = 0xe16298;

struct Film {
    name: String,
    long: f32,
    gone: f32,
    frames: u32,
    to: Vec<u8>,
}
static FILM: Mutex<Option<Film>> = Mutex::new(None);
pub fn film(name: &str, long: f32) {
    *FILM.lock().unwrap() = Some(Film { name: name.into(), long, gone: 0.0, frames: 0, to: Vec::new() });
}
/// Asked for by a script: everything that moves by the physics within so many metres of the camera is thrown up this fast, and as fast away from it (metres a second).
static PUSH: Mutex<Option<[f32; 3]>> = Mutex::new(None);
pub fn push(up: f32, away: f32, within: f32) {
    *PUSH.lock().unwrap() = Some([up, away, within]);
}
/// Asked for by a script: everything that can break within so many metres of the camera breaks, all its parts at once, by the engine's own function.
pub fn break_all(within: f32) {
    // SAFETY: there the game's main thread is between two frames' scripts.
    crate::probe::soon(move || unsafe { broken(within) });
}
/// # Safety
/// The game's main thread, between two frames.
unsafe fn broken(within: f32) {
    // (The engine's lists by class; a breakable is of the 21st. Its function at +0x200: which part, -1 for all, and by whom.)
    const LISTS: u32 = 0x7f111e0 + 0x18058;
    const NEXT: usize = 0x88;
    let eye = crate::graphics::between::stands().unwrap_or_default();
    let mut near = Vec::new();
    let mut all = 0;
    for class in [21, 22] {
        // SAFETY: as the engine goes through them.
        let mut o = unsafe { rd::<usize>(host::at(LISTS) + class * 16) };
        while o != 0 && all < 100_000 {
            all += 1;
            if let Ok(p) = crate::probe::in_world(o)
                && (0..3).map(|k| (p[k] as f64 - eye[k]).powi(2)).sum::<f64>().sqrt() < within as f64 * 100.0
            {
                near.push(o);
            }
            o = unsafe { rd::<usize>(o + NEXT) };
        }
    }
    for o in &near {
        // SAFETY: the object's own function, with what the engine itself gives it (0x2676e0).
        unsafe {
            let f = rd::<usize>(rd::<usize>(*o) + 0x200);
            std::mem::transmute::<usize, host::game_fn!(fn(usize, i64, usize))>(f)(*o, -1, 0);
        }
    }
    say!("bodies: {} of {all} things that can break are broken", near.len());
}
/// The class of the game's object a body belongs to: its number and its name.
///
/// # Safety
/// `b` is one of the world's bodies.
unsafe fn class(b: usize) -> (u32, String) {
    const NAMES: u32 = 0xdae140;
    unsafe {
        let of = rd::<usize>(b + 0x88);
        let object = if of == 0 { 0 } else { theirs::object_of()(of) };
        if object == 0 {
            return (0, "nobody's".into());
        }
        // (`mov eax, <number>; ret`, with or without a frame.)
        let f = rd::<usize>(rd::<usize>(object) + 5 * 8);
        let f = if rd::<u8>(f) == 0x55 { f + 4 } else { f };
        if rd::<u8>(f) != 0xb8 {
            return (0, "unknown".into());
        }
        let n = rd::<u32>(f + 1);
        let name = if n < 520 { rd::<usize>(host::at(NAMES) + n as usize * 8) } else { 0 };
        (n, if name == 0 { "unnamed".into() } else { clib::string(name as *const u8) })
    }
}
/// How strongly what moves is blurred in the frame at hand (of the picture's effects, 0xe87b30: +0xe8).
const BLUR: u32 = 0xe87c18;
/// Delsin's way (`hero film <name> <seconds>` of the game's time): a line a frame into `<name>.way`: how much time had gone, his place, the speed the game keeps for him, where the camera looks,
/// where it stands, how much its angle draws the picture out, whether the engine marked a cut, how strongly what moves is blurred, the number of the
/// picture the check had last, then the camera's boom (`boom.rs`: how much of it there was, how much there may be, whether it hurries, how much there is, its two ends).
static WAY: Mutex<Option<(String, f32, f32, String)>> = Mutex::new(None);
pub fn way(name: &str, long: f32) {
    *WAY.lock().unwrap() = Some((name.into(), long, 0.0, String::new()));
}
fn walked() {
    let mut l = WAY.lock().unwrap();
    let Some((name, long, gone, text)) = l.as_mut() else { return };
    let hero = crate::scripts::hero() as usize;
    if hero == 0 {
        return;
    }
    // SAFETY: the game's hero and its clock, on its main thread.
    let (step, speed) = unsafe { (rd::<f32>(host::at(STEP)), rd::<[f32; 3]>(hero + 0x210)) };
    *gone += step.max(0.0);
    let p = crate::probe::in_world(hero).unwrap_or_default();
    let [round, up] = crate::graphics::between::faces().unwrap_or_default();
    let (c, wide, cut) = crate::graphics::between::seen().unwrap_or_default();
    // SAFETY: as above.
    let blur = unsafe { rd::<f32>(host::at(BLUR)) };
    *text += &format!("{gone:.5} {:.3} {:.3} {:.3} {:.2} {:.2} {:.2} {round:.4} {up:.4}", p[0], p[1], p[2], speed[0], speed[1], speed[2]);
    *text += &format!(" {:.3} {:.3} {:.3} {wide:.5} {cut} {blur:.3} {}", c[0], c[1], c[2], crate::graphics::watching::latest());
    let b = crate::boom::last();
    *text += &format!(" {:.6} {:.6} {} {:.6}", b.was, b.may, b.hurries as u8, b.is);
    b.from.iter().chain(&b.to).for_each(|v| *text += &format!(" {v:.4}"));
    text.push('\n');
    if *gone > *long {
        let file = crate::places::get().own.join(format!("{name}.way"));
        say!("the way {name}: {}", std::fs::write(&file, text).map_or_else(|e| e.to_string(), |_| "kept".into()));
        *l = None;
    }
}
static LIST: Mutex<bool> = Mutex::new(false);
/// How many bodies of which class move by the physics, how many of them are awake, and the nearest one (asked for by a script).
pub fn list() {
    *LIST.lock().unwrap() = true;
}
/// # Safety
/// The physics' world, between two of its steps.
unsafe fn listed(world: usize) {
    let eye = crate::graphics::between::stands().unwrap_or_default();
    let (bodies, last) = unsafe { (rd::<usize>(world + 0x20), rd::<u32>(world + 0x70) as usize) };
    let mut l: std::collections::BTreeMap<String, (u32, u32, f32)> = Default::default();
    let mut kinds: std::collections::BTreeMap<u16, u32> = Default::default();
    for b in (1..=last.min(0xffff)).map(|i| bodies + i * 0x90) {
        // SAFETY: as laid out above.
        let (what, p) = unsafe { (rd::<u32>(b + 0x58), rd::<[f32; 3]>(b + 0x30)) };
        if what & 7 != 2 {
            continue;
        }
        let far = (0..3).map(|k| (p[k] - eye[k] as f32 / 100.0).powi(2)).sum::<f32>().sqrt();
        let e = l.entry(unsafe { class(b) }.1).or_insert((0, 0, f32::MAX));
        *e = (e.0 + 1, e.1 + (what >> 3 & 1), e.2.min(far));
        *kinds.entry(unsafe { rd::<u16>(rd::<usize>(world + 0xe0) + rd::<u32>(b + 0x68) as usize * 0x80 + 0x36) }).or_default() += 1;
    }
    for (k, n) in kinds {
        // SAFETY: the world's list of kinds of motion (0x40 bytes each), of which each motion has one's number.
        let of = unsafe { rd::<[f32; 16]>(rd::<usize>(rd::<usize>(world + 0x4a0) + 0x28) + k as usize * 0x40) };
        say!(
            "motion of kind {k}: {n} bodies; weight {}, at most {} m/s, {} rad/s, damping {} and {}; under {} m/s slower by {} m/s2; at rest within {:.3} m, {} times 4 looks",
            of[2], of[3], of[4], of[5], of[6], of[7], of[8], of[9].sqrt(), of[13].to_bits() & 0xff
        );
    }
    say!("bodies that move by the physics: {}", l.iter().map(|(n, (all, awake, near))| format!("{n} {all} ({awake} awake, the nearest {near:.0} m off)")).collect::<Vec<_>>().join(", "));
}
host::theirs! {
    // The game's object behind what a body keeps for it.
    object_of: 0x3a4920, fn(usize) -> usize;
    // A body's speed and how fast it turns, by its number: it wakes up.
    speed: 0x765af0, fn(usize, i32, *const [f32; 4], *const [f32; 4]);
}
/// # Safety
/// The physics' world, between two of its steps.
unsafe fn pushed(world: usize, [up, away, within]: [f32; 3]) {
    let Some(eye) = crate::graphics::between::stands() else { return };
    let eye: [f32; 3] = std::array::from_fn(|k| (eye[k] / 100.0) as f32);
    let (bodies, last) = unsafe { (rd::<usize>(world + 0x20), rd::<u32>(world + 0x70) as usize) };
    let mut n = 0;
    for i in 1..=last.min(0xffff) {
        let b = bodies + i * 0x90;
        // SAFETY: as laid out above.
        let (what, p) = unsafe { (rd::<u32>(b + 0x58), rd::<[f32; 3]>(b + 0x30)) };
        let d: [f32; 3] = std::array::from_fn(|k| p[k] - eye[k]);
        let far = d.iter().map(|v| v * v).sum::<f32>().sqrt();
        if what & 7 != 2 || far > within {
            continue;
        }
        let k = away / d[0].hypot(d[1]).max(0.1);
        #[repr(align(16))]
        struct Four([f32; 4]);
        let (speed, turns) = (Four([d[0] * k, d[1] * k, up, 0.0]), Four([1.0, 0.5, 0.3, 0.0]));
        theirs::speed()(world, i as i32, &speed.0, &turns.0);
        n += 1;
    }
    say!("bodies: {n} thrown up at {up} m/s");
}
/// The end of a frame, on the game's main thread, with the physics' step behind it. A record: how much of the game's time the frame was, how many bodies; of each its number, what it is,
/// its place, its speed, how fast it turns (three numbers each), how it is turned (four). (In the upper half of what it is: its class.)
pub fn frame() {
    walked();
    if std::mem::take(&mut *LIST.lock().unwrap()) {
        // SAFETY: the main thread's, between two steps.
        unsafe {
            let world = rd::<usize>(host::at(WORLD));
            if world != 0 {
                listed(world);
            }
        }
    }
    if let Some(p) = PUSH.lock().unwrap().take() {
        // SAFETY: the main thread's, between two steps.
        unsafe {
            let world = rd::<usize>(host::at(WORLD));
            if world != 0 {
                pushed(world, p);
            }
        }
    }
    let mut film = FILM.lock().unwrap();
    let Some(f) = film.as_mut() else { return };
    // SAFETY: the physics' world as laid out above; between two steps nobody changes it.
    unsafe {
        let world = rd::<usize>(host::at(WORLD));
        if world == 0 {
            return;
        }
        let step = rd::<f32>(host::at(STEP));
        let (bodies, last, motions) = (rd::<usize>(world + 0x20), rd::<u32>(world + 0x70) as usize, rd::<usize>(world + 0xe0));
        // (Only what has a weight of its own: people, cars and the like are moved by the game, their bodies go along.)
        let kinds = rd::<usize>(rd::<usize>(world + 0x4a0) + 0x28);
        let heavy = |b: usize| rd::<f32>(kinds + rd::<u16>(motions + rd::<u32>(b + 0x68) as usize * 0x80 + 0x36) as usize * 0x40 + 8) != 0.0;
        let l: Vec<(usize, u32, usize)> =
            (1..=last.min(0xffff)).map(|i| (i, bodies + i * 0x90)).map(|(i, b)| (i, rd::<u32>(b + 0x58), b)).filter(|x| x.1 & 7 == 2 && heavy(x.2)).collect();
        f.to.extend(step.to_le_bytes());
        f.to.extend((l.len() as u32).to_le_bytes());
        for (i, what, b) in l {
            let m = motions + rd::<u32>(b + 0x68) as usize * 0x80;
            f.to.extend((i as u32).to_le_bytes());
            f.to.extend((what & 0xffff | class(b).0 << 16).to_le_bytes());
            for (at, n) in [(b + 0x30, 3), (m + 0x40, 3), (m + 0x50, 3), (m + 0x10, 4)] {
                (0..n).for_each(|k| f.to.extend(rd::<f32>(at + k * 4).to_le_bytes()));
            }
        }
        (f.gone, f.frames) = (f.gone + step.max(0.0), f.frames + 1);
    }
    if f.gone > f.long {
        let file = crate::places::get().own.join(format!("{}.bodies", f.name));
        match std::fs::write(&file, &f.to) {
            Ok(()) => say!("bodies in {}: {} frames, {} KB", f.name, f.frames, f.to.len() >> 10),
            Err(e) => say!("bodies in {} can't be written: {e}", f.name),
        }
        *film = None;
    }
}
