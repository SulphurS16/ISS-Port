//! The blur of what moves spans a sixtieth of a second of the camera's way as it was.
//!
//! The engine blurs each point by its way since the frame before, times the time its blur spans (a sixtieth of a second) over the frame's (`effects.rs`). On the console a
//! frame is as long as that or longer. At 450 frames a second it is 7.5 times what one single frame did, and single frames differ: at a wall the game moves Delsin and the
//! camera on by 44 cm in one frame (as in one of the console's), and that frame was blurred over 3.3 m; a frame in which the camera hardly moves, sharp between blurred ones;
//! and a mouse tells its way 125 to 1,000 times a second, so that frames get now more, now less of it.
//!
//! So the camera's part of it is worked out from where the camera really was a sixtieth of a second ago: a step of the port's own behind the game's pass 29 (how far
//! everything moved), in front of 30 (the blur; `programs/shutter.comp`). What things did by themselves counts as before. The game's own smoothing goes by the way since the
//! frame before: that is put back behind the blur. **A leap is blurred in the frame it happens in, once**, as on the console: what comes behind it looks back as if there had been none, for
//! Delsin went along with it, and nobody could tell the card so any more. While the camera goes evenly both are the same, and the step is left out. Pictures between two frames (`between`) have it
//! as well: a leap of the camera's is shared out among them.
//!
//! **What the mouse turns is hardly blurred** (since 2026-12-26). A sixtieth of a second is right for a thumb on a stick, which turns the view by three degrees in that time. A hand on a mouse turns
//! it by fifteen, and the whole picture was smeared over a fifth of its width. So of the camera's way what the mouse did, a swing round whom it follows, counts for half the time the picture is
//! shown, as it is on the console with its thirtieth of a second, and never further than `FAR`. Everything else keeps its blur: who runs, what flies, the camera's own way behind them.
//! (After the owner's SOTC port, whose `told_of_the_mouse` came the same evening.)

use super::calls::rd;
use super::camera::{Camera, V3};
use super::core;
use super::resolve::{Inputs, Ours};
use gnm::gpu::{Access, Format, Submission};
use gnm::own::Own;
use std::collections::VecDeque;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};

pub(super) static SHUTTER: Own = Own::new("the blur's way", include_bytes!("../../programs/shutter.spv"));

/// The time the engine's blur spans.
pub const SPAN: f64 = 0.0166;
/// The farthest the turning by mouse blurs, in parts of the picture's width.
const FAR: f64 = 0.005;
/// When a camera was there, how far leaps had taken it by then in all, and how far the mouse had turned it (to the left, up).
struct Went(f64, Camera, V3, [f64; 2]);
/// The camera's way as the last frames had it.
#[derive(Default)]
struct Line {
    /// The clock slow motion doesn't slow (the blur goes by it), and when each of the last cameras was there.
    now: f64,
    went: VecDeque<Went>,
    /// What the frame at hand is given.
    plan: Option<Plan>,
    /// Where he stands whom the camera follows.
    hero: Option<V3>,
}
static LINE: Mutex<Option<Line>> = Mutex::new(None);
/// Whether the frame at hand is given anything.
static WANTED: AtomicBool = AtomicBool::new(false);
/// (`shutter off`, for tests: the engine's own way.)
static ON: AtomicBool = AtomicBool::new(true);
/// Frames that were given their camera's real way.
static GIVEN: AtomicU64 = AtomicU64::new(0);
pub fn set(on: bool) {
    ON.store(on, Relaxed);
}
pub fn wanted() -> bool {
    WANTED.load(Relaxed)
}
/// Whether a frame is to leave room for the step: pictures between may want it where the frame itself doesn't.
static ROOM: AtomicBool = AtomicBool::new(false);
pub fn room() -> bool {
    wanted() || ROOM.load(Relaxed) && super::between::on()
}
/// A picture between the last two frames: from where it is seen, from where the one before it was, and how far on the way both are.
pub struct Between<'a> {
    pub from: &'a Camera,
    pub before: &'a Camera,
    pub parts: [f64; 2],
}
/// How many frames were, since last asked, for a line of the log.
pub fn given() -> Option<String> {
    let n = GIVEN.swap(0, Relaxed);
    (n > 0).then(|| format!("; the blur by the camera's real way in {n} frames"))
}
/// What a picture's blur is given.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plan {
    /// From a point of the picture to where it was in the frame before, and a sixtieth of a second ago.
    frame: [f32; 12],
    span: [f32; 12],
    /// The frame's time over the blur's.
    part: f32,
    /// How much of what things did by themselves counts.
    own: f32,
}

fn less(a: V3, b: V3) -> V3 {
    std::array::from_fn(|k| a[k] - b[k])
}
fn long(a: V3) -> f64 {
    a.iter().map(|x| x * x).sum::<f64>().sqrt()
}
/// Where a point of a picture came from, in parts of the picture.
fn way(m: &[f32; 12], at: [f32; 3]) -> Option<[f32; 2]> {
    let row = |r: usize| m[r * 4] * at[0] + m[r * 4 + 1] * at[1] + m[r * 4 + 2] * at[2] + m[r * 4 + 3];
    let z = row(2);
    (z > 0.0).then(|| [at[0] - row(0) / z, at[1] - row(1) / z])
}
/// How many points of a picture so large a turn to the left and one upwards move what is far off, where they move it most: in the middle, or halfway to the corners.
/// (Whoever looks down from a roof turns the picture round its middle, which stays where it is. Until 2026-12-27 only the middle was looked at, and a quick turn smeared the rest: found by the
/// owner's First Light port, 24b2d02.)
fn moves(from: &Camera, left: f64, up: f64, size: (u32, u32)) -> f64 {
    let m = from.since(&from.swung(from.place, left, up));
    let points = |[x, y]: [f32; 2]| way(&m, [x, y, 0.0]).map_or(size.0 as f64, |d| (d[0] as f64 * size.0 as f64).hypot(d[1] as f64 * size.1 as f64));
    [[0.5, 0.5], [0.25, 0.25], [0.75, 0.25], [0.25, 0.75], [0.75, 0.75]].map(points).into_iter().fold(0.0, f64::max)
}
/// For a picture from `now` so long after the one before it (`before`), with the camera a blur's time ago: nothing where the game's own does as well.
fn plan(now: &Camera, before: &Camera, then: &Camera, step: f64, size: (u32, u32)) -> Option<Plan> {
    /// So far apart (points, and of the longest blur) the two may be at the places looked at: at the corners and in the middle, 3 m and 12 m off and as far as one sees.
    /// (A blur is straight and a turn isn't: they never are quite the same.)
    const ALIKE: (f32, f32) = (0.75, 0.08);
    let (frame, span) = (now.since(before), now.since(then));
    let times = (SPAN / step) as f32;
    let far = |a: &Camera, b: &Camera| long(less(a.place, b.place));
    // What goes along with the camera in a leap (Delsin at a wall) did that part of its own way in that one frame too, not as much in each of the others.
    let (one, all) = (far(now, before), far(now, then));
    let own = if one > 20.0 { (all / (one * times as f64)).min(1.0) as f32 } else { 1.0 };
    let places = [[0.05, 0.05], [0.95, 0.05], [0.5, 0.5], [0.05, 0.95], [0.95, 0.95]].into_iter().flat_map(|[x, y]| [10.0 / 300.0, 10.0 / 1200.0, 0.0].map(|d| [x, y, d]));
    let points = |v: [f32; 2]| (v[0] * size.0 as f32).hypot(v[1] * size.1 as f32);
    // (What lay behind the camera in the frame before isn't known: it turned by more than a right angle since. The game would smear the picture right across then.)
    let ways: Vec<_> = places.map(|p| way(&frame, p).zip(way(&span, p))).collect();
    let (longest, apart) = ways.iter().flatten().fold((0f32, 0f32), |m, (a, b)| (m.0.max(points(*b)), m.1.max(points([a[0] * times - b[0], a[1] * times - b[1]]))));
    let alike = ways.iter().all(Option::is_some) && apart <= ALIKE.0 + ALIKE.1 * longest;
    (!alike || own < 0.95).then_some(Plan { frame, span, part: 1.0 / times, own })
}
impl Line {
    /// `turned`: how far the mouse has turned it in all; `hero`: whom it follows.
    fn seen(&mut self, now: Option<&Camera>, cut: bool, step: f64, size: (u32, u32), turned: [f64; 2], hero: Option<V3>) {
        self.plan = None;
        self.hero = hero;
        self.now += step;
        let Some(now) = now else { return self.went.clear() };
        if cut {
            self.went.clear();
        }
        if step <= 0.0 {
            // (The clock stands: the camera is where it is now.)
            self.went.pop_back();
        }
        let leapt = self.leapt(now, step);
        self.went.push_back(Went(self.now, now.clone(), leapt, turned));
        // (Pictures between the frame before and this one look back from there.)
        let ago = self.went[self.went.len().saturating_sub(2)].0 - SPAN;
        while self.went.len() > 2 && self.went[1].0 <= ago {
            self.went.pop_front();
        }
        // (The console's rates and below, and for a sixtieth of a second behind a cut: as the game has it.)
        if self.went.len() > 2 {
            self.plan = self.plan(now, &self.went[self.went.len() - 2].1, self.now, step, size);
        }
    }
    /// How far leaps have taken it in all with this frame: a step out of all proportion to the one before.
    fn leapt(&self, now: &Camera, step: f64) -> V3 {
        let Some(last) = self.went.back() else { return [0.0; 3] };
        let one = less(now.place, last.1.place);
        // (As it would have gone on.)
        let usual = match self.went.len() {
            0 | 1 => [0.0; 3],
            n => less(last.1.place, self.went[n - 2].1.place).map(|x| x * step / (last.0 - self.went[n - 2].0).max(1e-6)),
        };
        if long(one) > 20.0 && long(one) > 3.0 * long(usual) { std::array::from_fn(|k| last.2[k] + one[k] - usual[k]) } else { last.2 }
    }
    /// For a picture at a time, so long after the one before it.
    fn plan(&self, from: &Camera, before: &Camera, at: f64, step: f64, size: (u32, u32)) -> Option<Plan> {
        let k = self.went.iter().position(|w| w.0 > at - SPAN).filter(|k| *k > 0)?;
        // How far the mouse turned the view by a time, and in the time the blur spans.
        let turned = |t: f64| {
            let k = self.went.iter().position(|w| w.0 >= t).unwrap_or(self.went.len() - 1).max(1);
            let (a, b) = (&self.went[k - 1], &self.went[k]);
            let f = ((t - a.0) / (b.0 - a.0).max(1e-9)).clamp(0.0, 1.0);
            [0, 1].map(|i| a.3[i] + (b.3[i] - a.3[i]) * f)
        };
        let (now, then) = (turned(at), turned(at - SPAN));
        let mouse = [now[0] - then[0], now[1] - then[1]];
        let far = moves(from, mouse[0], mouse[1], size);
        // (By a point or two it doesn't matter.)
        let by_hand = far > 2.0;
        if step <= 0.0 || step > if by_hand { 0.5 } else { 0.95 * SPAN } {
            return None;
        }
        // (Leaps before this frame are taken out of the way: where it would have been, had they come before. One in this very frame isn't.)
        let known = self.went[self.went.len() - 2].2;
        let on = |w: &Went| {
            let mut c = w.1.clone();
            let by = less(known, w.2);
            [&mut c.place, &mut c.own[3]].into_iter().for_each(|p| *p = std::array::from_fn(|k| p[k] + by[k]));
            c
        };
        let (a, b) = (&self.went[k - 1], &self.went[k]);
        let mut there = on(a).between(&on(b), (at - SPAN - a.0) / (b.0 - a.0), [0.0; 2]);
        if by_hand {
            // (As if the hand had begun later by as much.)
            let time = (0.5 * step / SPAN).min(1.0);
            let counts = time * (FAR * size.0 as f64 / (far * time)).min(1.0);
            let round = self.hero.map_or(there.place, |h| there.ahead_at(h));
            there = there.swung(round, mouse[0] * (1.0 - counts), mouse[1] * (1.0 - counts));
        }
        plan(from, before, &there, step, size)
    }
    /// For one between the last two frames.
    fn between(&self, b: &Between, size: (u32, u32)) -> Option<Plan> {
        let n = self.went.len();
        let (from, to) = (self.went.get(n.checked_sub(2)?)?.0, self.went[n - 1].0);
        self.plan(b.from, b.before, from + (to - from) * b.parts[0], (to - from) * (b.parts[0] - b.parts[1]), size)
    }
}
/// The engine has set its main view up for a frame: where the camera is, whether a cut brought it there, and how long the frame is by the clock the blur goes by.
pub fn seen(now: Option<&Camera>, cut: bool, step: f32, size: (u32, u32)) {
    /// How strongly the engine blurs what moves.
    const STRONG: u32 = 0xe87c18;
    let mut l = LINE.lock().unwrap();
    let l = l.get_or_insert_default();
    l.seen(now, cut, step.clamp(0.0, 0.1) as f64, size, crate::mouse::turned(), super::between::hero());
    // SAFETY: a number of the engine's, on its main thread.
    let blurs = unsafe { rd::<f32>(host::at(STRONG)) } > 0.0;
    let on = blurs && ON.load(Relaxed);
    ROOM.store(on, Relaxed);
    WANTED.store(on && l.plan.is_some(), Relaxed);
}

/// The game's motion, kept until the blur is done; whether it is.
struct Kept {
    motion: Ours,
    holds: bool,
}
static KEPT: Mutex<Option<Kept>> = Mutex::new(None);
/// Two halves of a number of 16 bits a point: the motion's format.
const TWO: Format = Format::RG16F;

/// The commands that hand the blur the camera's real way, behind the step that draws how far everything moved.
pub fn commands(i: &Inputs, between: Option<Between>) -> Result<Option<Submission>, String> {
    let (depth, motion) = i.over.as_ref().map_or((&i.depth, &i.motion), |o| (&o.depth, &o.motion));
    let d = motion.image.desc;
    let plan = LINE.lock().unwrap().as_ref().and_then(|l| match between {
        None => l.plan.filter(|_| wanted()),
        Some(b) => l.between(&b, (d.width, d.height)),
    });
    let Some(p) = plan else { return Ok(None) };
    let g = core().g;
    let mut kept = KEPT.lock().unwrap();
    let new = kept.as_ref().is_none_or(|k| (k.motion.image.desc.width, k.motion.image.desc.height) != (d.width, d.height));
    if new {
        *kept = Some(Kept { motion: Ours::new(TWO, (d.width, d.height))?, holds: false });
    }
    let (Some(k), Some(program)) = (kept.as_mut(), SHUTTER.pipeline(g)) else { return Err("the port's own programs aren't there".into()) };
    let groups = [d.width.div_ceil(8), d.height.div_ceil(8)];
    let mut c = g.commands()?;
    c.buffers(Access::All, Access::All);
    if new {
        c.image(&k.motion.image, Access::Nothing, Access::Storage);
    }
    c.barriers();
    let words = |from: u32, to: u32, part: f32| -> Vec<u32> { p.frame.iter().chain(&p.span).map(|x| x.to_bits()).chain([d.width, d.height, depth.slots.first, from, to, part.to_bits(), p.own.to_bits()]).collect() };
    c.compute(program, &words(motion.slots.first, k.motion.slots.first, 0.0), groups[0], groups[1], 1);
    c.buffers(Access::Storage, Access::All);
    c.barriers();
    c.writing(&[&motion.image], |c| c.compute(program, &words(k.motion.slots.first, motion.slots.first, p.part), groups[0], groups[1], 1));
    c.buffers(Access::Storage, Access::All);
    k.holds = true;
    GIVEN.fetch_add(1, Relaxed);
    Ok(Some(c.finish()))
}
/// The commands that put the game's motion back, behind its blur.
pub fn back(i: &Inputs) -> Result<Option<Submission>, String> {
    let mut kept = KEPT.lock().unwrap();
    let Some(k) = kept.as_mut().filter(|k| k.holds) else { return Ok(None) };
    k.holds = false;
    let motion = i.over.as_ref().map_or(&i.motion, |o| &o.motion);
    let d = motion.image.desc;
    let g = core().g;
    let Some(program) = SHUTTER.pipeline(g) else { return Err("the port's own programs aren't there".into()) };
    let mut words = [0u32; 31];
    words[24..29].copy_from_slice(&[d.width, d.height, i.depth.slots.first, k.motion.slots.first, motion.slots.first]);
    let mut c = g.commands()?;
    c.buffers(Access::All, Access::All);
    c.barriers();
    c.writing(&[&motion.image], |c| c.compute(program, &words, d.width.div_ceil(8), d.height.div_ceil(8), 1));
    c.buffers(Access::Storage, Access::All);
    Ok(Some(c.finish()))
}
/// It doesn't work here: the engine's own way from now on.
pub fn failed(why: &str) {
    if ON.swap(false, Relaxed) {
        crate::say!("the blur goes by each frame's own way: {why}");
    }
    WANTED.store(false, Relaxed);
    ROOM.store(false, Relaxed);
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: (u32, u32) = (2560, 1440);
    /// A camera at a place, turned so far round the axis up (degrees), as the game's own are.
    fn at(place: [f64; 3], round: f64) -> Camera {
        let (s, c) = round.to_radians().sin_cos();
        let (ahead, right, up) = ([c, s, 0.0], [s, -c, 0.0], [0.0, 0.0, 1.0]);
        Camera { own: [ahead, [-s, c, 0.0], up, place], right, up, ahead, place, scale: [1.43, 2.54], shift: [0.0; 2], depth: [0.0, 10.0] }
    }
    /// How long the blur is at a place of the picture, in points, as the engine takes it: its strength times what is in the picture then.
    fn blur(p: &Plan, spot: [f32; 3]) -> f32 {
        let b = way(&p.span, spot).unwrap();
        (b[0] * SIZE.0 as f32).hypot(b[1] * SIZE.1 as f32)
    }
    #[test]
    fn an_even_way_is_left_to_the_game() {
        for rate in [30.0, 60.0, 90.0, 165.0, 450.0, 1000.0] {
            let mut l = Line::default();
            for i in 0..100 {
                l.seen(Some(&at([8.9e4 + i as f64 * 900.0 / rate, -5.9e4, 2200.0], i as f64 * 60.0 / rate)), i == 0, 1.0 / rate, SIZE, [0.0; 2], None);
                assert_eq!(l.plan, None, "{rate}: {i}");
            }
        }
    }
    #[test]
    fn a_leap_is_blurred_over_its_own_length() {
        // At 450 frames a second: walking on at 2 m/s, and one frame that goes 44 cm.
        let mut l = Line::default();
        let mut x = 0.0;
        let mut long = vec![];
        for i in 0..40 {
            x += if i == 20 { 44.0 } else { 0.45 };
            l.seen(Some(&at([x, 0.0, 200.0], 0.0)), i == 0, 1.0 / 450.0, SIZE, [0.0; 2], None);
            long.push(l.plan.map(|p| (blur(&p, [0.05, 0.05, 10.0 / 1200.0]), p.own, p.part)));
        }
        assert!(long[..20].iter().all(Option::is_none), "{long:?}");
        // The leap has its own length once, and things that went along count for that one frame's part. Behind it all is as before: an even walk.
        let (_, own, part) = long[20].unwrap();
        assert!((own - 47.0 / (44.0 * 7.47)).abs() < 0.01 && (part - 1.0 / 7.47).abs() < 1e-3, "{own} {part}");
        assert!(long[21..].iter().all(Option::is_none), "{long:?}");
    }
    #[test]
    fn a_leap_while_it_turns_leaves_the_turn_blurred() {
        // At 240 with a mouse that tells its way 125 times a second, one leap in the middle: every frame has some three reports' worth of a blur, the one that leaps more.
        let mut l = Line::default();
        let (mut round, mut told, mut x) = (0.0, 0, 0.0);
        let mut blurs = vec![];
        for i in 0..120 {
            let now = (i as f64 / 240.0 * 125.0) as i32;
            round += (now - told) as f64 * 0.8;
            told = now;
            x += if i == 60 { 44.0 } else { 0.0 };
            l.seen(Some(&at([0.0, x, 200.0], round)), i == 0, 1.0 / 240.0, SIZE, [0.0; 2], None);
            blurs.push(l.plan.map(|p| blur(&p, [0.5, 0.5, 10.0 / 2000.0])));
        }
        let mean = blurs[10..60].iter().flatten().sum::<f32>() / blurs[10..60].iter().flatten().count() as f32;
        assert!(blurs[61..].iter().flatten().all(|b| (b / mean - 1.0).abs() < 0.5), "{mean} {blurs:?}");
    }
    #[test]
    fn a_frame_without_the_mouse_is_blurred_as_the_others() {
        // A mouse that tells its way 125 times a second, a game at 165: some frames turn by nothing.
        let mut l = Line::default();
        let (mut round, mut told) = (0.0, 0);
        let (mut shown, mut games) = (vec![], vec![]);
        let mut last = at([0.0, 0.0, 200.0], 0.0);
        for i in 0..165 {
            let now = (i as f64 / 165.0 * 125.0) as i32;
            round += (now - told) as f64 * 0.8;
            told = now;
            let camera = at([0.0, 0.0, 200.0], round);
            l.seen(Some(&camera), i == 0, 1.0 / 165.0, SIZE, [0.0; 2], None);
            let by_frame = way(&camera.since(&last), [0.5, 0.5, 0.0]).unwrap()[0].abs() * SIZE.0 as f32 * (SPAN * 165.0) as f32;
            last = camera;
            if i > 4 {
                games.push(by_frame);
                shown.push(l.plan.map_or(by_frame, |p| blur(&p, [0.5, 0.5, 0.0])));
            }
        }
        let spread = |l: &[f32]| {
            let mean = l.iter().sum::<f32>() / l.len() as f32;
            l.iter().map(|x| (x / mean - 1.0).abs()).fold(0.0, f32::max)
        };
        assert!(spread(&games) > 0.95 && spread(&shown) < 0.4, "{} {}: {shown:?}", spread(&games), spread(&shown));
    }
    #[test]
    fn a_leap_between_two_frames_is_shared_out() {
        // At 100 frames a second with a picture between: each of the two has half of the leap, and no more of a blur than the leap itself.
        let mut l = Line::default();
        for i in 0..10 {
            l.seen(Some(&at([i as f64 * 2.0 + if i == 9 { 44.0 } else { 0.0 }, 0.0, 200.0], 0.0)), i == 0, 0.01, SIZE, [0.0; 2], None);
        }
        let (a, b) = (at([16.0, 0.0, 200.0], 0.0), at([62.0, 0.0, 200.0], 0.0));
        let half = a.between(&b, 0.5, [0.0; 2]);
        let p = l.between(&Between { from: &half, before: &a, parts: [0.5, 0.0] }, SIZE).unwrap();
        // (23 cm in this picture, which stands for 5 ms; 1.16 frames before it, at the usual 2 cm.)
        let real = half.since(&at([16.0 - 2.32, 0.0, 200.0], 0.0));
        let spot = [0.05, 0.05, 10.0 / 1200.0];
        let (x, y) = (way(&p.span, spot).unwrap(), way(&real, spot).unwrap());
        assert!((x[0] / y[0] - 1.0).abs() < 0.02 && (p.part - 0.005 / 0.0166).abs() < 1e-4, "{x:?} {y:?} {}", p.part);
        // Evenly on: the engine's own.
        let mut l = Line::default();
        for i in 0..10 {
            l.seen(Some(&at([i as f64 * 2.0, 0.0, 200.0], 0.0)), i == 0, 0.01, SIZE, [0.0; 2], None);
        }
        let (a, b) = (at([16.0, 0.0, 200.0], 0.0), at([18.0, 0.0, 200.0], 0.0));
        assert_eq!(l.between(&Between { from: &a.between(&b, 0.5, [0.0; 2]), before: &a, parts: [0.5, 0.0] }, SIZE), None);
    }
    #[test]
    fn a_hand_on_the_mouse_smears_nothing() {
        // The view swings round somebody four metres ahead, by 600 degrees a second.
        let hero = [100.0, 50.0, 180.0];
        for rate in [30.0, 60.0, 165.0, 450.0] {
            let stands = |round: f64| {
                let c = at([0.0; 3], round);
                at([hero[0] - 400.0 * c.ahead[0], hero[1] - 400.0 * c.ahead[1], hero[2]], round)
            };
            let (mut hand, mut stick) = (Line::default(), Line::default());
            for i in 0..60 {
                let round = i as f64 * 600.0 / rate;
                hand.seen(Some(&stands(round)), i == 0, 1.0 / rate, SIZE, [round.to_radians(), 0.0], Some(hero));
                stick.seen(Some(&stands(round)), i == 0, 1.0 / rate, SIZE, [0.0; 2], Some(hero));
            }
            let far = [0.5, 0.5, 0.0];
            let b = blur(&hand.plan.unwrap(), far);
            assert!(b > 1.0 && b < 0.0056 * SIZE.0 as f32, "{rate}: {b}");
            // Whom it swings about stays as he is; by the stick all is as it was.
            assert!(blur(&hand.plan.unwrap(), [0.5, 0.5, 10.0 / 400.0]) < 1.0);
            // (None: the engine's own way, all of it.)
            assert!(stick.plan.is_none_or(|p| blur(&p, far) > 10.0 * b), "{rate}");
        }
        // Slowly it is half the picture's time: 20 degrees a second at 60, a twelfth of a degree.
        let mut l = Line::default();
        for i in 0..30 {
            let round = i as f64 / 3.0;
            l.seen(Some(&at([0.0; 3], round)), i == 0, 1.0 / 60.0, SIZE, [round.to_radians(), 0.0], None);
        }
        let b = blur(&l.plan.unwrap(), [0.5, 0.5, 0.0]);
        let whole = (20.0 * SPAN).to_radians() * 1.43 * 1280.0;
        assert!((b as f64 / whole - 0.5).abs() < 0.02, "{b} of {whole}");
    }
    #[test]
    fn a_quick_hand_smears_little_wherever_one_looks() {
        // 400 degrees a second, looking ahead and further and further down; and a picture every third of a second, each turned by more than a right angle.
        for (rate, down) in [(60.0, 0.0), (165.0, 0.0), (165.0, 45.0), (60.0, 80.0), (165.0, 80.0), (165.0, 89.0), (3.0, 0.0)] {
            let mut l = Line::default();
            for i in 0..40 {
                let round = i as f64 * 400.0 / rate;
                let c = at([0.0, 0.0, 3000.0], round).swung([0.0, 0.0, 3000.0], 0.0, -f64::to_radians(down));
                l.seen(Some(&c), i == 0, 1.0 / rate, SIZE, [round.to_radians(), 0.0], None);
            }
            let p = l.plan.unwrap();
            let most = [[0.5, 0.5], [0.25, 0.25], [0.75, 0.25], [0.25, 0.75], [0.75, 0.75]].map(|[x, y]| blur(&p, [x, y, 0.0])).into_iter().fold(0.0, f32::max);
            assert!(most > 1.0 && most < 1.1 * FAR as f32 * SIZE.0 as f32, "{rate} {down}: {most}");
        }
    }
    #[test]
    fn a_cut_begins_anew() {
        let mut l = Line::default();
        for i in 0..20 {
            l.seen(Some(&at([i as f64 * 5.0, 0.0, 200.0], 0.0)), i == 0, 1.0 / 450.0, SIZE, [0.0; 2], None);
        }
        l.seen(Some(&at([9e4, 0.0, 200.0], 90.0)), true, 1.0 / 450.0, SIZE, [0.0; 2], None);
        assert!(l.plan.is_none() && l.went.len() == 1);
        l.seen(None, true, 1.0 / 450.0, SIZE, [0.0; 2], None);
        assert!(l.went.is_empty());
    }
}
