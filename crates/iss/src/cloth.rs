//! Cloth, hair and whatever else hangs on a body, at the console's pace at any frame rate.
//!
//! The engine has a cloth of its own (0x12af90, once a frame for each cloth of each character, on its helpers' threads): points with a place now and one before, moved on by the frame's
//! time, then pulled into shape by links, strands and the body's own shapes, and at last the bones that hang by them are put where the points are. Speed, weight and damping follow the
//! time. What holds a cloth together doesn't: each link takes away the same share of its error once a frame, however short that is. Made for 30 to 60 frames a second; at 240 a coat
//! is four times as stiff. And its points stand in the world: a kilometre from its middle a place goes in steps of a hundredth of a centimetre, and what weight adds in a thousandth of
//! a second is less than half of that. At high rates cloth lost its weight altogether.
//!
//! So a cloth takes the console's steps here, one every sixtieth of a second, whatever the frame rate. Between two of them each frame shows it on the way from the one to the other, a
//! hundredth of a second behind at most (`Clock`), and held to the body as it stands in that very frame: what comes a little later is only how far each point is from where the
//! animation alone would have it, in the body's own directions. A frame that lasts about as long as a step is one, as on the console, and shown at once.
//!
//! What counts for the steps is how long a frame really is, not how much of the game's time goes by in it: in slow motion the console makes its sixty steps a second too, each with
//! little time.
//!
//! (After the owner's Bloodborne port, `crates/runtime/src/cloth.rs`, whose game has another cloth: there each frame works out the step under way, here the solver runs only at the steps.)

use crate::graphics::calls::rd as read;
use crate::say;
use std::cell::Cell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, LazyLock, Mutex};

/// A step of the console's at its best.
pub const STEP: f32 = 1.0 / 60.0;
/// How long the frame really is, of the engine's clock.
const FRAME: u32 = 0xe16290;

/// `ISS_CLOTH=0`, or `cloth off` in a script: one step a frame, as the engine has it, to compare.
pub static THEIRS: LazyLock<AtomicU8> = LazyLock::new(|| AtomicU8::new(std::env::var("ISS_CLOTH").is_ok_and(|v| v == "0") as u8));

/// The engine's own memory.
fn rd<T: Copy>(at: usize) -> T {
    // SAFETY: a place in one of the engine's objects, as its own functions read it, on the thread that is at the object just now.
    unsafe { read(at) }
}
type Place = [f32; 4];
/// As the engine reads them.
#[derive(Clone, Copy, Default)]
#[repr(C, align(16))]
struct Point(Place);

/// Of a cloth's state (0x40 bytes a cloth: two lists of places, before and now, which change places with each step; where the body was; how long the last step was): it is to begin anew.
const BEGINS: usize = 0x34;
/// Of what a cloth is made of: how many points.
const POINTS: usize = 0x18;

/// When steps are made, and what is shown between them: the state so long ago (`behind`) that a step has always been made since, so that what goes on evenly is shown so, however long the
/// frames are and however they change.
#[derive(Default)]
pub struct Clock {
    /// How long ago the last step was, and how long it was itself, by the real time.
    since: f32,
    long: f32,
    behind: f32,
}
impl Clock {
    pub const NEW: Clock = Clock { since: 0.0, long: 0.0, behind: 0.0 };
    /// Another frame, of this length. Whether a step is due in it (the frame that is nearest to its moment makes it).
    pub fn on(&mut self, frame: f32) -> bool {
        self.since += frame;
        // (No less than that is certain between two steps, no more needed. Where each frame is a step, none.)
        let wanted = if frame * 1.5 >= STEP { 0.0 } else { STEP - frame * 0.5 };
        // (It changes slowly: what is shown never goes back.)
        self.behind += (wanted - self.behind).clamp(-0.25 * frame, 0.25 * frame);
        let due = self.since + frame * 0.5 >= STEP;
        if due {
            (self.long, self.since) = (self.since, 0.0);
        }
        due
    }
    /// What is shown now: so much of the way from the step before the last to the last one.
    fn share(&self) -> f32 {
        if self.long > 0.0 { (1.0 - (self.behind - self.since) / self.long).clamp(0.0, 1.0) } else { 1.0 }
    }
}

/// How a cloth is shown between two steps.
#[derive(Default)]
struct Cloth {
    /// The frame it was looked at in last.
    frame: u32,
    clock: Clock,
    /// How much of the game's time went by since its last step.
    time: f32,
    /// How far each point is from where the animation has it, in the body's own directions, after the last step but one and after the last.
    before: Vec<[f32; 3]>,
    last: Vec<[f32; 3]>,
    /// What the bones are put by.
    out: Vec<Point>,
}

/// The body's directions and what turns a way in the world into one along them.
struct Body([[f32; 3]; 3], [f32; 3]);
impl Body {
    /// Four rows of four numbers.
    fn of(m: usize) -> Body {
        let axes: [[f32; 3]; 3] = std::array::from_fn(|i| std::array::from_fn(|k| rd::<f32>(m + i * 16 + k * 4)));
        let long = axes.map(|a| a.iter().map(|v| v * v).sum::<f32>().max(1e-12));
        Body(axes, long)
    }
    fn inside(&self, d: [f32; 3]) -> [f32; 3] {
        std::array::from_fn(|i| (0..3).map(|k| self.0[i][k] * d[k]).sum::<f32>() / self.1[i])
    }
    fn outside(&self, l: [f32; 3]) -> [f32; 3] {
        std::array::from_fn(|k| (0..3).map(|i| self.0[i][k] * l[i]).sum())
    }
}

/// All there are, by where the engine keeps them, in parts: many threads ask at once.
static CLOTHS: [Mutex<Option<HashMap<usize, Arc<Mutex<Cloth>>>>>; 16] = [const { Mutex::new(None) }; 16];
static NOW: AtomicU32 = AtomicU32::new(0);
/// Steps made, and frames shown between them, for the log.
static MADE: [AtomicU32; 2] = [const { AtomicU32::new(0) }; 2];
thread_local! {
    /// The cloth this thread is at begins anew: the engine makes five steps then.
    static ANEW: Cell<bool> = const { Cell::new(false) };
}

fn cloth(at: usize) -> Arc<Mutex<Cloth>> {
    CLOTHS[at >> 6 & 15].lock().unwrap().get_or_insert_default().entry(at).or_default().clone()
}
/// A frame is over. (Cloths that aren't there any more are forgotten now and then.)
pub fn frame() {
    let n = NOW.fetch_add(1, Relaxed);
    if n % 1024 == 0 {
        for l in &CLOTHS {
            if let Some(l) = l.lock().unwrap().as_mut() {
                l.retain(|_, c| c.try_lock().is_ok_and(|c| n.wrapping_sub(c.frame) < 1024));
            }
        }
    }
}
/// For the log: how many steps and how many frames between them since this was last asked.
pub fn told() -> String {
    let [made, between] = [0, 1].map(|i| MADE[i].swap(0, Relaxed));
    if made + between == 0 { String::new() } else { format!("; cloth: {made} steps, {between} shown between them") }
}

// SAFETY, for both: the engine's own cloth, which one thread at a time is at, as its functions read it.
host::for_game! {
    fn all(time: f32, state: usize, of: usize, body: usize, joints: usize, bones: usize) {
        ANEW.set(rd::<u8>(state + BEGINS) != 0);
        own::all()(time, state, of, body, joints, bones);
        ANEW.set(false);
    }
    /// The solver: where the points are now.
    fn solve(time: f32, state: usize, body: usize, of: usize, targets: usize, shapes: usize, a: usize, bb: usize, cc: usize, d: usize, e: usize, f: usize, g: usize) -> usize {
        let step = |time: f32| own::solve()(time, state, body, of, targets, shapes, a, bb, cc, d, e, f, g);
        let (n, frame) = (rd::<i32>(of + POINTS).max(0) as usize, rd::<f32>(host::at(FRAME)));
        if crate::settings::TEST.load(Relaxed) {
            seen(of, n, body);
        }
        let (filming, compares) = (FILM.lock().unwrap().is_some(), BESIDE.load(Relaxed) && n > 0 && time > 0.0);
        let film = |at: usize| {
            if compares {
                let mut l = TWINS.lock().unwrap();
                l.get_or_insert_default().entry(state).or_default().on(state, n, sum(of, n), frame, time, ANEW.get(), &Body::of(body), targets, at, &|time, state| own::solve()(time, state, body, of, targets, shapes, a, bb, cc, d, e, f, g));
            }
            if filming && n > 0 {
                // SAFETY: as many places as the cloth has points, each of four numbers.
                let (at, t) = unsafe { (std::slice::from_raw_parts(at as *const Place, n), std::slice::from_raw_parts(targets as *const Place, n)) };
                let b = Body::of(body);
                let l: Vec<_> = at.iter().zip(t).map(|(p, t)| b.inside([p[0] - t[0], p[1] - t[1], p[2] - t[2]])).collect();
                filmed(frame, time, state, of, n, body, &l);
            }
            at
        };
        let step = |time: f32| film(step(time));
        if THEIRS.load(Relaxed) != 0 || n == 0 || !(frame > 0.0 && frame.is_finite()) {
            return step(time);
        }
        let cloth = cloth(state);
        let mut cloth = cloth.lock().unwrap();
        let c = &mut *cloth;
        let now = NOW.load(Relaxed);
        let away = now.wrapping_sub(c.frame) > 2;
        c.frame = now;
        // SAFETY: as many places as the cloth has points, each of four numbers.
        let targets = unsafe { std::slice::from_raw_parts(targets as *const Place, n) };
        let b = Body::of(body);
        let from = |at: usize| -> Vec<[f32; 3]> {
            // SAFETY: as above.
            let at = unsafe { std::slice::from_raw_parts(at as *const Place, n) };
            at.iter().zip(targets).map(|(p, t)| b.inside([p[0] - t[0], p[1] - t[1], p[2] - t[2]])).collect()
        };
        if ANEW.get() || away || c.last.len() != n {
            // (It begins, or wasn't seen for a while: as the engine has it.)
            let at = step(time);
            c.last = from(at);
            c.before.clone_from(&c.last);
            (c.clock, c.time) = (Clock::default(), 0.0);
            return at;
        }
        // (The game stands still: so does the cloth, on its body.)
        let mut made = None;
        if time > 0.0 {
            c.time += time;
            if c.clock.on(frame) {
                let at = own::solve()(c.time, state, body, of, targets.as_ptr() as usize, shapes, a, bb, cc, d, e, f, g);
                std::mem::swap(&mut c.before, &mut c.last);
                c.last = from(at);
                c.time = 0.0;
                made = Some(at);
            }
            MADE[made.is_none() as usize].fetch_add(1, Relaxed);
        }
        let share = c.clock.share();
        // (A step in each frame: just as the engine leaves it.)
        if let Some(at) = made.filter(|_| share >= 1.0) {
            return film(at);
        }
        c.out.clear();
        c.out.extend(targets.iter().zip(c.before.iter().zip(&c.last)).map(|(t, (p, l))| {
            let d = b.outside(std::array::from_fn(|k| p[k] + (l[k] - p[k]) * share));
            Point([t[0] + d[0], t[1] + d[1], t[2] + d[2], t[3]])
        }));
        film(c.out.as_ptr() as usize)
    }
}
host::ours! {
    all(also): 0x12af90, fn(f32, usize, usize, usize, usize, usize), all;
    solve(also): 0x12c650, fn(f32, usize, usize, usize, usize, usize, usize, usize, usize, usize, usize, usize, usize) -> usize, solve;
}

/// For tests (`cloth beside on`): each cloth is stepped by the engine's own solver four times more, on the same body in the same frames: once a frame, as the engine has it at this rate; every
/// sixtieth of a second, as a console has it at 60 frames; the same half a step later (another console: so far apart they are by themselves); every thirtieth. How far what we show is from
/// the second, and how the others are, `cloth beside tell` puts into the log.
static BESIDE: AtomicBool = AtomicBool::new(false);
static TWINS: Mutex<Option<HashMap<usize, Beside>>> = Mutex::new(None);
/// By a cloth's sum: how many times compared, at thirtieths; how far from the console's (ours, the engine's, the other console's, the one's at 30), in centimetres; how far each went (ours, the
/// engine's, the console's, the other's).
static FOUND: Mutex<std::collections::BTreeMap<u32, [f64; 10]>> = Mutex::new(std::collections::BTreeMap::new());
#[derive(Default)]
#[repr(C, align(16))]
struct State([usize; 8]);
#[derive(Default)]
struct Twin {
    state: Box<State>,
    places: [Vec<Point>; 2],
    since: f32,
    time: f32,
    now: Vec<[f32; 3]>,
}
#[derive(Default)]
struct Beside {
    twins: [Twin; 4],
    /// What each showed when they were compared last (ours first), and whether that is known.
    were: [Vec<[f32; 3]>; 4],
    warm: u32,
}
impl Beside {
    #[allow(clippy::too_many_arguments)]
    fn on(&mut self, state: usize, n: usize, sum: u32, frame: f32, time: f32, anew: bool, body: &Body, targets: usize, ours: usize, step: &dyn Fn(f32, usize) -> usize) {
        const EVERY: [f32; 4] = [0.0, STEP, STEP, STEP * 2.0];
        // SAFETY: as many places as the cloth has points, each of four numbers.
        let list = |at: usize| unsafe { std::slice::from_raw_parts(at as *const Point, n) };
        let from = |at: usize| -> Vec<[f32; 3]> { list(at).iter().zip(list(targets)).map(|(p, t)| body.inside([p.0[0] - t.0[0], p.0[1] - t.0[1], p.0[2] - t.0[2]])).collect() };
        if anew || self.twins[0].places[0].len() != n {
            // (All begin where the cloth itself is now.)
            for (i, t) in self.twins.iter_mut().enumerate() {
                t.state.0 = std::array::from_fn(|k| rd(state + k * 8));
                t.places = [0, 1].map(|k| list(t.state.0[k]).to_vec());
                (t.state.0[0], t.state.0[1]) = (t.places[0].as_ptr() as usize, t.places[1].as_ptr() as usize);
                (t.since, t.time, t.now) = (if i == 2 { STEP / 2.0 } else { 0.0 }, 0.0, from(ours));
            }
            self.warm = 0;
            return;
        }
        let mut due = [false; 4];
        for (i, t) in self.twins.iter_mut().enumerate() {
            (t.since, t.time) = (t.since + frame, t.time + time);
            due[i] = t.since + 1e-4 >= EVERY[i];
            if due[i] {
                let at = step(t.time, &*t.state as *const State as usize);
                t.now = from(at);
                // (After a long frame its next step is a whole one again, as a console's would be.)
                (t.since, t.time) = (if t.since < EVERY[i] * 1.5 { (t.since - EVERY[i]).max(0.0) } else { 0.0 }, 0.0);
            }
        }
        if !due[1] {
            return;
        }
        let apart = |a: &[[f32; 3]], b: &[[f32; 3]]| a.iter().zip(b).map(|(a, b)| (0..3).map(|k| (a[k] - b[k]).powi(2)).sum::<f32>().sqrt()).sum::<f32>() as f64 / n as f64;
        let ours = from(ours);
        let [each, sixty, other, thirty] = &self.twins;
        let now = [&ours, &each.now, &sixty.now, &other.now];
        self.warm += 1;
        // (The first second they grow apart from one place.)
        if self.warm > 60 {
            let mut f = FOUND.lock().unwrap();
            let f = f.entry(sum).or_default();
            f[0] += 1.0;
            for (k, x) in [&ours, &each.now, &other.now].into_iter().enumerate() {
                f[2 + k] += apart(x, &sixty.now);
            }
            if due[3] {
                f[1] += 1.0;
                f[5] += apart(&thirty.now, &sixty.now);
            }
            for (k, x) in now.iter().enumerate() {
                f[6 + k] += apart(x, &self.were[k]);
            }
        }
        self.were = now.map(|x| x.clone());
    }
}
fn beside(what: &str) -> Result<(), String> {
    match what {
        "on" | "off" => {
            BESIDE.store(what == "on", Relaxed);
            *TWINS.lock().unwrap() = None;
            FOUND.lock().unwrap().clear();
        }
        _ if what.starts_with("tell") => {
            for (sum, f) in std::mem::take(&mut *FOUND.lock().unwrap()) {
                let (n, m) = (f[0].max(1.0), f[1].max(1.0));
                let goes = |i: usize| f[6 + i] / n * 60.0;
                say!(
                    "beside{} {sum:08x}, {n} steps: from the console's at 60 ours is {:.2} cm off, the engine's own {:.2}, another console's {:.2}, one's at 30 {:.2}; they go {:.1} cm/s, {:.1}, {:.1} and the console's {:.1}",
                    &what[4..], f[2] / n, f[3] / n, f[4] / n, f[5] / m, goes(0), goes(1), goes(3), goes(2)
                );
            }
            *TWINS.lock().unwrap() = None;
        }
        _ => return Err("on, off or tell [<a name>]".into()),
    }
    Ok(())
}

/// For tests: each cloth when it is first there: how many points, groups of links, strands and shapes it has, its damping, how much of the body's way it goes along with, how many rounds the
/// solver makes, a sum of its points' own numbers to know it by; and where it is.
fn seen(of: usize, n: usize, body: usize) {
    static SEEN: Mutex<Vec<(usize, u32)>> = Mutex::new(Vec::new());
    let sum = sum(of, n);
    let mut l = SEEN.lock().unwrap();
    if l.iter().any(|x| *x == (n, sum)) {
        return;
    }
    l.push((n, sum));
    let at: [f32; 3] = std::array::from_fn(|k| rd(body + 0x30 + k * 4));
    let far = crate::graphics::between::stands().map_or(0.0, |c| (0..3).map(|k| (c[k] as f32 - at[k]).powi(2)).sum::<f32>().sqrt() / 100.0);
    let [links, strands, shapes] = [0x28, 0x38, 0x48].map(|o| rd::<i32>(of + o));
    let stiff: Vec<String> = (0..links.clamp(0, 8) as usize).map(|i| format!("{:.2}", rd::<f32>(rd::<usize>(of + 0x20) + i * 0x18 + 0x10))).collect();
    say!("cloth {sum:08x}: {n} points, {links} groups of links ({}), {strands} strands, {shapes} shapes, damping {:.2}, {:.2} of the body's way, {} rounds; at {:.0} {:.0} {:.0}, {far:.0} m off", stiff.join(" "), rd::<f32>(of), rd::<f32>(of + 4), rd::<i32>(of + 8), at[0], at[1], at[2]);
}

/// What a cloth is known by, in any run: a sum of its points' own numbers.
fn sum(of: usize, n: usize) -> u32 {
    let points = rd::<usize>(of + 0x10);
    (0..n * 12).fold(0u32, |s, i| s.rotate_left(5) ^ rd::<u32>(points + i * 4))
}

/// For tests (`cloth film <name> <seconds> [<sum>]`, of the game's time; it begins when the cloth of that sum is there): each cloth in each frame, as it is shown. A record: the frame's
/// number, how long it was and how much of the game's time, the cloth's state and its sum, how many points, the body's matrix (16 numbers), then each point against where the
/// animation has it, in the body's own directions.
static FILM: Mutex<Option<Film>> = Mutex::new(None);
struct Film {
    name: String,
    /// The cloth it waits for.
    waits: Option<u32>,
    /// How long it goes on, and has so far; the last frame in it.
    long: f32,
    gone: f32,
    frame: u32,
    to: Vec<u8>,
}
pub fn film(name: &str, long: f32, waits: Option<u32>) {
    *FILM.lock().unwrap() = Some(Film { name: name.into(), waits, long, gone: 0.0, frame: 0, to: Vec::new() });
}
fn filmed(frame: f32, time: f32, state: usize, of: usize, n: usize, body: usize, l: &[[f32; 3]]) {
    let mut film = FILM.lock().unwrap();
    let Some(f) = film.as_mut() else { return };
    let (now, sum) = (NOW.load(Relaxed), sum(of, n));
    if let Some(w) = f.waits {
        if w != sum {
            return;
        }
        f.waits = None;
        say!("the film {} begins", f.name);
    }
    let words = [now, frame.to_bits(), time.to_bits(), state as u32, (state >> 32) as u32, sum, 0, n as u32];
    f.to.extend(words.into_iter().chain((0..16).map(|i| rd::<u32>(body + i * 4))).chain(l.iter().flatten().map(|v| v.to_bits())).flat_map(u32::to_le_bytes));
    if f.frame != now {
        (f.gone, f.frame) = (f.gone + time, now);
    }
    if f.gone > f.long {
        let file = crate::places::get().own.join(format!("{}.cloth", f.name));
        match std::fs::write(&file, &f.to) {
            Ok(()) => say!("cloths in {}: {} KB", f.name, f.to.len() >> 10),
            Err(e) => say!("cloths in {} can't be written: {e}", f.name),
        }
        *film = None;
    }
}
pub fn set(what: &str) -> Result<(), String> {
    if let Some(w) = what.strip_prefix("beside ") {
        return beside(w);
    }
    match what {
        "on" => THEIRS.store(0, Relaxed),
        "off" => THEIRS.store(1, Relaxed),
        _ => return Err("on or off".into()),
    }
    say!("cloth: {}", if what == "on" { "in the console's steps" } else { "a step a frame" });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// At any rate as many steps as the console has at 50 to 60 frames, evenly shown; at the console's own rates one a frame, shown at once.
    #[test]
    fn steps_as_on_the_console() {
        for (rate, wanted) in [(30.0, 30.0), (45.0, 45.0), (60.0, 60.0), (75.0, 75.0), (120.0, 60.0), (165.0, 55.0), (240.0, 60.0), (450.0, 60.0), (1000.0, 60.0)] {
            let frame = 1.0f32 / rate;
            // (A thing that goes on evenly: its place is the time.)
            let (mut c, mut now, mut before, mut last, mut made, mut shown) = (Clock::default(), 0.0f32, 0.0f32, 0.0f32, 0, Vec::new());
            for _ in 0..(rate as usize * 10) {
                now += frame;
                if c.on(frame) {
                    made += 1;
                    (before, last) = (last, now);
                }
                shown.push((before + (last - before) * c.share(), now));
            }
            assert!((made as f32 / 10.0 - wanted).abs() < 5.0, "{rate}: {made} in 10 s");
            for w in shown[shown.len() / 2..].windows(2) {
                assert!(((w[1].0 - w[0].0) / frame - 1.0).abs() < 0.02, "{rate}: {w:?}");
                assert!(w[1].1 - w[1].0 < if rate < 90.0 { 1e-6 } else { STEP }, "{rate}: {w:?}");
            }
        }
    }
    /// Long frames among short ones: nothing goes back, nothing is left behind, and what goes on evenly is shown nearly so.
    #[test]
    fn frames_that_jump_about() {
        let (mut c, mut now, mut before, mut last, mut shown) = (Clock::default(), 0.0f64, 0.0f64, 0.0f64, 0.0f64);
        let (mut worst, mut n) = (0.0f64, 0);
        for i in 0..6000usize {
            let frame = [0.004f32, 0.0021, 0.011, 0.05, 0.003, 0.017, 0.0065, 0.0024, 0.0024, 0.0031][(i * i + i * 7) / 3 % 10];
            now += frame as f64;
            if c.on(frame) {
                (before, last) = (last, now);
            }
            let next = before + (last - before) * c.share() as f64;
            assert!(next >= shown - 1e-9 && now - next < 0.02, "{i}: {next} after {shown} at {now}");
            if i > 100 {
                let off = ((next - shown) / frame as f64 - 1.0).abs();
                worst = worst.max(off);
                n += (off > 0.3) as u32;
            }
            shown = next;
        }
        assert!(n < 480, "{n} of 5900 frames uneven, the worst by {worst}");
    }
    #[test]
    fn the_bodys_own_directions() {
        // (Turned a quarter, twice as large.)
        let m: [[f32; 4]; 4] = [[0.0, 2.0, 0.0, 0.0], [-2.0, 0.0, 0.0, 0.0], [0.0, 0.0, 2.0, 0.0], [5.0, 6.0, 7.0, 1.0]];
        let b = Body::of(m.as_ptr() as usize);
        let d = [1.0, -3.0, 0.5];
        let (l, back) = (b.inside(d), b.outside(b.inside(d)));
        assert!((l[0] + 1.5).abs() < 1e-6 && (l[1] + 0.5).abs() < 1e-6 && back.iter().zip(d).all(|(a, b)| (a - b).abs() < 1e-6), "{l:?} {back:?}");
    }
}
