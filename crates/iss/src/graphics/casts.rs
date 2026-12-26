//! The maps of shadows in the pictures between two frames.
//!
//! Whoever moves stands a little further on in such a picture. With the maps left as the frame had them he stood partly in his own shadow of a moment before: a back
//! went dark in every second picture. So a map is drawn again with the frame. Bones, and the corners the engine puts in their places by them, are the picture's
//! own by then; a thing's way into the map is made anew from where it is (`camera::Casts`).
//!
//! The engine draws each map by a job (0x442ba0; long ones with the help of others, 0x443030): a lamp's, one of the sun's rounds from near to far, or the rain's
//! (from above: where it is dry). The sun's far round, some 3,000 draws with points wider than anybody's step, is kept from the frame (`between::keep_apart`).
//!
//! (That they have to be drawn again: the owner's First Light port, `crates/ifl/src/between.rs`, and his Demon's Souls port, `render/between.rs`.)

use super::calls::{self, rd};
use super::camera::Light;
use super::core;
use std::sync::Mutex;
use std::sync::atomic::Ordering::Relaxed;

/// A job's context: what it was given; first in that, the light's own part of the engine.
const GIVEN: usize = 0xdea0;
/// There: the set of rounds it is one of (nothing: a lamp's), which of them; the view it sees the world with.
const SET: usize = 0xf0;
const ROUND: usize = 0xf8;
const VIEW: usize = 0x8d0;
/// The sun's set. (Two more look from above.)
const SUN: u32 = 0x7d45120;
/// These of its rounds are drawn again: 0 for faces in scenes (2 m wide), 1 near (19 m), 2 middle (70 m).
const NEAR: i32 = 3;

/// The lights whose maps are drawn again with the frame at hand.
static LIGHTS: Mutex<Vec<Light>> = Mutex::new(Vec::new());
pub fn lights() -> Vec<Light> {
    std::mem::take(&mut *LIGHTS.lock().unwrap())
}
/// The same, left there.
pub fn known() -> Vec<Light> {
    LIGHTS.lock().unwrap().clone()
}

/// (`ISS_CASTS=0`, to compare: the maps stay as the frame had them.)
static ON: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| !std::env::var("ISS_CASTS").is_ok_and(|v| v == "0"));

fn drawn(context: usize, its: host::game_fn!(fn(usize)), begins: bool) {
    let mut again = core().keeping.load(Relaxed) && *ON;
    if again {
        // SAFETY: the engine's own job, with a light's part in front of what it is given.
        unsafe {
            let light = rd::<usize>(rd::<usize>(context + GIVEN));
            let set = rd::<usize>(light + SET);
            again = set == 0 || set == host::at(SUN) && rd::<i32>(light + ROUND) < NEAR;
            if again && begins && let Some(l) = Light::of(std::slice::from_raw_parts(rd::<usize>(light + VIEW) as *const f32, Light::NUMBERS)) {
                LIGHTS.lock().unwrap().push(l);
            }
        }
    }
    if again {
        calls::repeat(context, true);
    }
    let told = gnm::trail::CASTERS.load(Relaxed);
    if told {
        // SAFETY: as above.
        unsafe {
            let light = rd::<usize>(rd::<usize>(context + GIVEN));
            let set = rd::<usize>(light + SET);
            let map = if set == 0 { 1 << 16 | (light >> 4) as u32 & 0xffff } else { ((set - host::at(0)) as u32) << 4 | rd::<i32>(light + ROUND) as u32 & 15 };
            calls::casting(context, map);
            if begins && let Some(l) = Light::of(std::slice::from_raw_parts(rd::<usize>(light + VIEW) as *const f32, Light::NUMBERS)) {
                SEEN.lock().unwrap().push((map, l));
            }
        }
    }
    its(context);
    if told {
        calls::casting(context, 0);
    }
    if again {
        calls::repeat(context, false);
    }
}
/// The maps of shadows drawn in this frame and their lights' views, while a test wants to know (`casters`).
static SEEN: Mutex<Vec<(u32, Light)>> = Mutex::new(Vec::new());
/// What the light's program was given in the frame that is whole now, held against the frames beside it: words that are others for one frame alone.
fn numbers(frame: u64) {
    type Given = Vec<Vec<(u64, Vec<u32>)>>;
    static LAST: Mutex<std::collections::VecDeque<(u64, Given)>> = Mutex::new(std::collections::VecDeque::new());
    let mut l = LAST.lock().unwrap();
    let given = gnm::trail::take_given();
    {
        // (For `flashed`: a file's worth, where from and how long before each piece.)
        let mut g = LIGHTS_NUMBERS.lock().unwrap();
        let words = given.iter().flatten().flat_map(|(at, w)| [*at as u32, (*at >> 32) as u32, w.len() as u32].into_iter().chain(w.iter().copied())).flat_map(u32::to_le_bytes).collect::<Vec<u8>>();
        g.push_back((frame, words));
        if g.len() > 90 {
            g.pop_front();
        }
    }
    l.push_back((frame, given));
    if l.len() < 3 {
        return;
    }
    let (a, b, c) = (&l[0].1, &l[1].1, &l[2].1);
    if frame.is_multiple_of(120) {
        crate::say!("the light's program: {} times, {}", b.len(), b.iter().flatten().map(|g| format!("{:x}+{:x}", g.0, g.1.len() * 4)).collect::<Vec<_>>().join(" "));
    }
    let mut out = vec![];
    for (step, ((a, b), c)) in a.iter().zip(b).zip(c).enumerate() {
        for (piece, ((a, b), c)) in a.iter().zip(b).zip(c).enumerate() {
            let near = |x: u32, y: u32| {
                let (x, y) = (f32::from_bits(x), f32::from_bits(y));
                (x - y).abs() <= 0.02 * x.abs().max(y.abs()).max(1e-3)
            };
            let odd: Vec<usize> = (0..b.1.len().min(a.1.len()).min(c.1.len())).filter(|&i| (a.1[i] == c.1[i] || near(a.1[i], c.1[i])) && b.1[i] != a.1[i] && !near(a.1[i], b.1[i])).collect();
            if !odd.is_empty() || a.1.len() != b.1.len() && b.1.len() != c.1.len() {
                let some: Vec<String> = odd.iter().take(10).map(|&i| format!("+{:x} {:.4} not {:.4}", i * 4, f32::from_bits(b.1[i]), f32::from_bits(a.1[i]))).collect();
                out.push(format!("{step}.{piece} ({:x} long, {:x} before) {} words: {}", b.1.len() * 4, a.1.len() * 4, odd.len(), some.join(", ")));
            }
        }
    }
    if out.len() > 100 {
        crate::say!("numbers of frame {}: {}", l[1].0, out.join(" | "));
    }
    l.pop_front();
}
/// The frame's lamps: which are there, or missing, for one frame alone. (176 bytes each: `both`.)
fn lamps(frame: u64) {
    type Lamps = Vec<Vec<f32>>;
    static LAST: Mutex<std::collections::VecDeque<(u64, Lamps)>> = Mutex::new(std::collections::VecDeque::new());
    let (tables, n) = super::both::lamps();
    if tables[0] == 0 {
        return;
    }
    // SAFETY: the engine's own table of this frame, whose jobs are through.
    let now: Lamps = (0..n as usize).map(|i| unsafe { std::slice::from_raw_parts((tables[0] as usize + i * 0xb0) as *const f32, 0x2c) }.to_vec()).collect();
    let mut l = LAST.lock().unwrap();
    l.push_back((frame, now));
    if l.len() < 3 {
        return;
    }
    let (a, b, c) = (&l[0].1, &l[1].1, &l[2].1);
    // (As good as the same: most of its numbers are within a twentieth, or within a metre and a half where they are places.)
    let like = |x: &[f32], y: &[f32]| x.iter().zip(y).filter(|(x, y)| x.to_bits() == y.to_bits() || (*x - *y).abs() <= 0.05 * x.abs().max(y.abs()) || (*x - *y).abs() < 150.0 && x.abs() > 100.0).count() >= 36;
    let has = |l: &Lamps, r: &[f32]| l.iter().any(|x| like(x, r));
    let line = |r: &Vec<f32>| format!("[{}]", r.iter().map(|w| format!("{w:.2}")).collect::<Vec<_>>().join(" "));
    // (One that is new, and stands elsewhere a frame later: places are told from the camera, so what most lamps move by is the camera's own way.)
    let kin = |x: &[f32], y: &[f32]| [4, 5, 6, 7, 8, 9, 10, 15, 16, 17].iter().all(|&i| x[i].to_bits() == y[i].to_bits() || (x[i] - y[i]).abs() < 1e-3);
    let off = |x: &[f32], y: &[f32]| (0..3).map(|i| y[i] - x[i]).collect::<Vec<f32>>();
    let nearest = |l: &Lamps, r: &[f32]| l.iter().filter(|x| kin(x, r)).map(|x| off(r, x)).min_by(|x, y| x.iter().map(|v| v.abs()).sum::<f32>().total_cmp(&y.iter().map(|v| v.abs()).sum()));
    let way: Vec<f32> = (0..3)
        .map(|i| {
            let mut m: Vec<f32> = b.iter().filter_map(|r| nearest(c, r)).map(|v| v[i]).collect();
            m.sort_by(f32::total_cmp);
            m.get(m.len() / 2).copied().unwrap_or(0.0)
        })
        .collect();
    let far = |v: &Option<Vec<f32>>, way: &[f32]| v.as_ref().is_none_or(|v| v.iter().zip(way).any(|(a, b)| (a - b).abs() > 80.0));
    for (i, r) in b.iter().enumerate().filter(|(_, r)| r[4..7].iter().any(|c| *c > 0.05)) {
        let (before, next) = (nearest(a, r), nearest(c, r));
        if far(&before, &way.iter().map(|w| -w).collect::<Vec<_>>()) && next.is_some() && far(&next, &way) {
            crate::say!("a lamp is born in frame {} and stands {:.0?} elsewhere a frame later (the camera {way:.0?}): {i}{}", l[1].0, next.unwrap(), line(r));
        }
    }
    let once: Vec<String> = b.iter().enumerate().filter(|(_, r)| !has(a, r) && !has(c, r)).map(|(i, r)| format!("{i}{}", line(r))).collect();
    let gone: Vec<String> = a.iter().enumerate().filter(|(_, r)| !has(b, r) && has(c, r)).map(|(i, r)| format!("{i}{}", line(r))).collect();
    if !once.is_empty() || !gone.is_empty() || frame.is_multiple_of(120) {
        crate::say!("lamps of frame {}: {} ({} before, {} after); there alone {}: {}; missing {}: {}", l[1].0, b.len(), a.len(), c.len(), once.len(), once.iter().take(4).cloned().collect::<Vec<_>>().join(" "), gone.len(), gone.iter().take(4).cloned().collect::<Vec<_>>().join(" "));
    }
    l.pop_front();
}
/// The lamps of the last frames as the card has them, and the light's first numbers, while a test wants to know: by the picture the frame became.
struct Kept {
    picture: u64,
    frame: u64,
    lamps: u32,
    buffer: gnm::gpu::Buffer,
    also: Vec<(u64, gnm::gpu::Buffer, u32, u32)>,
    submission: u64,
}
/// Targets kept with them, by their addresses (`casters on <program> <address>...`), as they are at the frame's end.
pub static ALSO: Mutex<Vec<u64>> = Mutex::new(Vec::new());
/// What `keep_lamps` asked for of a frame.
pub struct Asked(u32, gnm::gpu::Buffer, Vec<(u64, gnm::gpu::Buffer, u32, u32)>);
static KEPT: Mutex<std::collections::VecDeque<Kept>> = Mutex::new(std::collections::VecDeque::new());
/// What the light's program was given in the last frames, by the frame.
static LIGHTS_NUMBERS: Mutex<std::collections::VecDeque<(u64, Vec<u8>)>> = Mutex::new(std::collections::VecDeque::new());
const TABLE: [u64; 2] = [0xb0, 0x50];
const HEAD: u64 = 0x120;
/// Asks for them behind this frame's commands.
pub fn keep_lamps(l: &mut Vec<gnm::gpu::Submission>) -> Option<Asked> {
    use gnm::gpu::Access;
    if !gnm::trail::CASTERS.load(Relaxed) {
        return None;
    }
    let (tables, n) = super::both::lamps();
    // SAFETY: the engine's object of lamps: where the light's numbers of this frame lie.
    let head = unsafe { rd::<u64>(host::at(0xe18098)) };
    let g = core().g;
    let long = TABLE.map(|b| (n as u64 + 1) * b);
    let to = g.readback_buffer(HEAD + long[0] + long[1]).ok()?;
    let mut c = g.commands().ok()?;
    c.buffers(Access::All, Access::CopyFrom);
    c.barriers();
    let mut at = 0;
    for (from, long) in [(head, HEAD), (tables[0], long[0]), (tables[1], long[1])] {
        if let Some((b, o)) = core().space.find(from) {
            c.copy_buffer(b, o, &to, at, long);
        }
        at += long;
    }
    c.buffers(Access::CopyTo, Access::All);
    l.push(c.finish());
    let (want, mut also) = (ALSO.lock().unwrap().clone(), vec![]);
    if !want.is_empty() {
        for (at, t) in super::pictures::targets().into_iter().filter(|t| want.contains(&t.0) && !t.1.is_depth()) {
            if let Ok((s, b, w, h)) = super::frame::take(&t.image) {
                l.push(s);
                also.push((at, b, w, h));
            }
        }
    }
    Some(Asked(n, to, also))
}
/// They are on their way: the picture has this number.
pub fn kept(x: Option<Asked>, picture: u64, submission: u64) {
    if let Some(Asked(lamps, buffer, also)) = x {
        let mut k = KEPT.lock().unwrap();
        let most = if also.is_empty() { 90 } else { 45 };
        k.push_back(Kept { picture, frame: core().frames_so_far(), lamps, buffer, also, submission });
        if k.len() > most {
            k.pop_front();
        }
    }
}
/// The picture check has seen something that lasts for one picture: the lamps of the pictures around it go into files, `lamps-<picture>.bin`.
pub fn flashed(kind: &str, by: f32, picture: u64) {
    static LAST: Mutex<u64> = Mutex::new(0);
    if !gnm::trail::CASTERS.load(Relaxed) || by < 250.0 || !["flash", "shade", "pop"].contains(&kind) {
        return;
    }
    let mut last = LAST.lock().unwrap();
    if picture < *last + 6 {
        return;
    }
    *last = picture;
    for k in KEPT.lock().unwrap().iter().filter(|k| k.picture + 2 >= picture && k.picture <= picture + 2) {
        if core().g.wait(k.submission) {
            // SAFETY: the card is done with the buffer.
            let bytes = unsafe { std::slice::from_raw_parts(k.buffer.ptr(), k.buffer.size as usize) };
            let own = &crate::places::get().own;
            let _ = std::fs::write(own.join(format!("lamps-{}.bin", k.picture)), [&k.lamps.to_le_bytes(), bytes].concat());
            for (at, b, w, h) in &k.also {
                // SAFETY: as above, four bytes for each pixel.
                let px = unsafe { std::slice::from_raw_parts(b.ptr(), (w * h * 4) as usize) };
                let _ = std::fs::write(own.join(format!("target-{}-{at:x}.png", k.picture)), super::frame::png(*w, *h, px));
            }
            for (f, b) in LIGHTS_NUMBERS.lock().unwrap().iter().filter(|g| g.0 + 1 >= k.frame && g.0 <= k.frame + 1) {
                let _ = std::fs::write(own.join(format!("given-{}-frame{f}-of{}.bin", k.picture, k.frame)), b);
            }
        }
    }
    crate::say!("a {kind} of {by:.0} in picture {picture}: its lamps are kept");
}
/// For tests (`casters on|off`): what was drawn into the maps in the frame that is whole now is held against the three before it. Told is what is missing, or there, for one frame alone.
pub fn told(frame: u64) {
    type Draws = std::collections::HashMap<gnm::trail::Cast, u32>;
    static LAST: Mutex<std::collections::VecDeque<(u64, Draws, Vec<(u32, Light)>)>> = Mutex::new(std::collections::VecDeque::new());
    if !gnm::trail::CASTERS.load(Relaxed) {
        return;
    }
    numbers(frame);
    lamps(frame);
    let mut now = Draws::new();
    gnm::trail::take_casts().into_iter().for_each(|c| *now.entry(c).or_default() += 1);
    let mut l = LAST.lock().unwrap();
    l.push_back((frame, now, std::mem::take(&mut *SEEN.lock().unwrap())));
    if l.len() < 3 {
        return;
    }
    let (a, b, c) = (&l[0], &l[1], &l[2]);
    let (mut gone, mut only) = (vec![], vec![]);
    for (k, n) in &a.1 {
        if c.1.contains_key(k) && !b.1.contains_key(k) {
            gone.push((k, *n));
        }
    }
    for (k, n) in &b.1 {
        if !a.1.contains_key(k) && !c.1.contains_key(k) {
            only.push((k, *n));
        }
    }
    let line = |l: &mut Vec<(&gnm::trail::Cast, u32)>| {
        l.sort_by_key(|x| std::cmp::Reverse(x.0.2 as u64 * x.0.3 as u64));
        l.iter().take(12).map(|(k, n)| format!("{:x}:{:x} {}x{} {:x} ({n})", k.0, k.1, k.2, k.3, k.4)).collect::<Vec<_>>().join(", ")
    };
    let maps = |x: &(u64, Draws, Vec<(u32, Light)>)| {
        let mut m: Vec<String> = x.2.iter().map(|(m, l)| format!("{m:x} {:.0?} {:.4?} {}", l.numbers()[..3].to_vec(), l.numbers()[3..6].to_vec(), x.1.iter().filter(|k| k.0.0 == *m).map(|k| *k.1).sum::<u32>())).collect();
        m.sort();
        m.join("; ")
    };
    if b.0.is_multiple_of(120) {
        crate::say!("casters: {} draws in frame {}; its maps {}", b.1.values().sum::<u32>(), b.0, maps(b));
    }
    if !gone.is_empty() || !only.is_empty() {
        crate::say!("casters of frame {}: missing {} [{}], there alone {} [{}]", b.0, gone.len(), line(&mut gone), only.len(), line(&mut only));
        crate::say!("  its maps {} | the one before {}", maps(b), maps(a));
    }
    l.pop_front();
}
host::for_game! {
    fn map(context: usize) {
        drawn(context, own::map(), true)
    }
    fn rest(context: usize) {
        drawn(context, own::rest(), false)
    }
}
host::ours! {
    map(also): 0x442ba0, fn(usize), map;
    rest(also): 0x443030, fn(usize), rest;
}
