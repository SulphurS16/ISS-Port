//! What the card was busy with when the frame rate fell far below what it just was: for the log, so that a player's says what no test here shows.
//!
//! As long as the rate holds only each frame's length is looked at. Once it has stayed under three quarters of what it was for a good number of frames, the card notes for a few of them when it was through with each part, then for
//! a few more when it was through with each program's draws in the dearest passes, and how many pixels and triangles they had. Some lines tell of it: those parts, for how long the card waited, what its second queue did, what the
//! game's threads waited for, how fast the card runs and whether others use it. Once the rate is back the same again, to compare.
//!
//! (A player with an RTX 5080 fell from 144 to 75 in the chain's attack, where nothing here came near that, and their log only said that somebody waited. 2027-01-01.)

use crate::graphics::between::{self, Took};
use crate::graphics::{core, frame, screen};
use crate::say;
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Condvar, LazyLock, Mutex};
use std::time::{Duration, Instant};

/// What a frame is held up by, and where: the game's thread before it begins, for the card, for the effects' results, by a limit; the thread that sends frames in all, and that one for an image of the window; the one that shows them while it
/// hands them over.
#[derive(Clone, Copy)]
pub enum At {
    Begin,
    Card,
    Effects,
    Limit,
    Sends,
    Image,
    Handing,
}
const PLACES: usize = 7;
/// Microseconds since the start.
static WAITED: [AtomicU64; PLACES] = [const { AtomicU64::new(0) }; PLACES];
pub fn waited(at: At, since: Instant) {
    WAITED[at as usize].fetch_add(since.elapsed().as_micros() as u64, Relaxed);
}

/// What the card notes around putting each picture into the window's image, and the submission that does it.
static SHOWS: Mutex<Vec<(Took, u64)>> = Mutex::new(Vec::new());
/// Has the card note when it begins to put a picture into the window's image and when it is through, while frames are taken apart. (A frame's own time ends before that: whatever holds the picture up behind it, the window or
/// a program that draws on it, stands between these and the next frame.)
pub fn shows(l: &mut Vec<gnm::gpu::Submission>) -> Took {
    if RUNS.load(Relaxed) { between::timed(l) } else { None }
}
pub fn shown(took: Took, submission: u64) {
    if took.is_some() {
        SHOWS.lock().unwrap().push((took, submission));
    }
}
/// From when to when that was for all so far. (Each is answered once, so none is left.)
fn shows_so_far() -> Vec<[u64; 2]> {
    let l = std::mem::take(&mut *SHOWS.lock().unwrap());
    l.into_iter().filter_map(|(t, n)| core().g.wait(n).then(|| between::when(t)).flatten()).collect()
}

/// The last so many frames are looked at together, against the middle of so many before them.
const NOW: usize = 16;
const USUAL: usize = 240;
/// The rate has fallen: to less than so much of the usual one. It is back: at more than so much of it, for so many frames.
const FELL: f32 = 0.74;
const BACK: f32 = 0.9;
const STAYS: u32 = 40;
/// Shorter frames than this aren't told of (ms), unless they take so many times as long as they did: without a limit a fast card's rate goes up and down by half with the view alone.
const FAST: f32 = 8.5;
const TIMES: f32 = 2.0;
/// Slow for so long: that is what is usual here.
const LONG: Duration = Duration::from_secs(20);
/// From one time to the next, longer after every few of them, and so many times in all. One that is worse than all before it is told of in any case.
const APART: Duration = Duration::from_secs(8);
const FEW: u32 = 8;
const MOST: u32 = 40;
/// Frames whose parts are timed, and those behind them whose dearest passes are told apart by their programs; so many passes.
const TIMED: usize = 5;
const APART_BY: usize = 3;
const PASSES: usize = 3;

struct Watch {
    now: VecDeque<f32>,
    before: VecDeque<f32>,
    usual: f32,
    frames: u32,
    /// Since when it has been slow, what was usual then, whether it was told, for how many frames the rate has been back.
    slow: Option<(Instant, f32, bool, u32)>,
    told: u32,
    last: Option<Instant>,
    /// So many times as long as before the frames were at the worst of those told.
    worst: f32,
}
static WATCH: Mutex<Watch> = Mutex::new(Watch { now: VecDeque::new(), before: VecDeque::new(), usual: 0.0, frames: 0, slow: None, told: 0, last: None, worst: 0.0 });
/// Whether anything is told at all (`slowed off` in a script), and for tests: as soon as the card needs longer than this for a frame, in microseconds (`slowed <ms>`).
static ON: AtomicBool = AtomicBool::new(true);
static OVER: AtomicU32 = AtomicU32::new(0);

/// A frame of the game's is over, on its main thread. `step`: what a limit gives each (ms; 0: none).
pub fn frame(length: Duration, step: f32) {
    if RUNS.load(Relaxed) {
        let us = (sys::time::of_this_thread().unwrap_or(0.0) * 1e6) as u64;
        OWN[0].store(us, Relaxed);
        if OWN[1].load(Relaxed) == 0 {
            OWN[1].store(us, Relaxed);
        } else {
            OWN[2].fetch_add(1, Relaxed);
        }
    }
    if !ON.load(Relaxed) {
        return;
    }
    let mut w = WATCH.lock().unwrap();
    let w = &mut *w;
    if crate::packages::HOLDS.load(Relaxed) || crate::packages::hurries() {
        (w.now.clear(), w.before.clear());
        (w.usual, w.slow) = (0.0, None);
        return;
    }
    w.now.push_back(length.as_secs_f32() * 1e3);
    if w.now.len() > NOW {
        let old = w.now.pop_front().unwrap();
        if w.slow.is_none() {
            w.before.push_back(old);
            if w.before.len() > USUAL {
                w.before.pop_front();
            }
        }
    }
    w.frames = w.frames.wrapping_add(1);
    if w.frames % 16 == 0 && w.before.len() >= USUAL / 2 && w.slow.is_none() {
        let mut l: Vec<f32> = w.before.iter().copied().collect();
        l.sort_by(f32::total_cmp);
        w.usual = l[l.len() / 2];
    }
    if w.now.len() < NOW || w.usual == 0.0 {
        return;
    }
    // (Without the two longest: one long frame is no lower rate, and `hitches` tells of those.)
    let (mut all, mut long) = (0.0, [0.0f32; 2]);
    for t in &w.now {
        all += t;
        if *t > long[0] {
            long = [*t, long[0]];
        } else if *t > long[1] {
            long[1] = *t;
        }
    }
    let is = (all - long[0] - long[1]) / (NOW - 2) as f32;
    let times = is / w.usual;
    let since = |long: Duration| w.last.is_none_or(|l| l.elapsed() >= long);
    let free = since(APART) && (w.told < MOST && since(APART * (1 + w.told / FEW)) || times > w.worst * 1.1);
    match &mut w.slow {
        None if times > 1.0 / FELL && (is > FAST || times > TIMES) && is > step * 1.12 => {
            let told = free && begin(Why::Fell, w.usual, is);
            if told {
                (w.told, w.last, w.worst) = (w.told + 1, Some(Instant::now()), w.worst.max(times));
            }
            w.slow = Some((Instant::now(), w.usual, told, 0));
        }
        None => {}
        Some((since, was, told, back)) => {
            *back = if is < *was / BACK { *back + 1 } else { 0 };
            if *back >= STAYS {
                if *told {
                    begin(Why::Back, *was, is);
                }
                w.slow = None;
            } else if since.elapsed() > LONG {
                (w.slow, w.usual) = (None, 0.0);
                w.before.clear();
            }
        }
    }
}
/// The card needed so long for a frame (ms). For tests.
pub fn card(ms: f64) {
    static LAST: Mutex<Option<Instant>> = Mutex::new(None);
    let over = OVER.load(Relaxed);
    if over == 0 || ms * 1e3 < over as f64 {
        return;
    }
    let mut l = LAST.lock().unwrap();
    if l.is_none_or(|l| l.elapsed() > Duration::from_millis(700)) && begin(Why::Asked, ms as f32, ms as f32) {
        *l = Some(Instant::now());
    }
}
/// `slowed off|on|now|<ms>` in a script.
pub fn set(word: &str) {
    match word {
        "now" => {
            begin(Why::Asked, 0.0, 0.0);
        }
        "off" | "on" => ON.store(word == "on", Relaxed),
        ms => OVER.store((ms.parse::<f32>().unwrap_or(0.0) * 1e3) as u32, Relaxed),
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Why {
    Fell,
    Back,
    Asked,
}
/// What is counted from one moment to another: what was waited for, frames handed over.
#[derive(Clone, Copy)]
struct Counts {
    at: Instant,
    /// Frames that blurred what is out of focus (`gnm::Spots`).
    focus: u32,
    waited: [u64; PLACES],
    frames: u64,
}
impl Counts {
    fn now() -> Counts {
        Counts { at: Instant::now(), focus: core().spots.lately().0, waited: WAITED.each_ref().map(|w| w.load(Relaxed)), frames: frame::handed_over() }
    }
}
/// The card notes when each part is over; somebody thinks about that; it notes the same of each program's draws in the dearest passes, and their work; all is noted.
#[derive(Clone, Copy, PartialEq)]
enum Stage {
    Parts,
    Between,
    Programs,
    Over,
}
struct Run {
    why: Why,
    /// A frame's length before and now (ms).
    was: f32,
    is: f32,
    from: Counts,
    stage: Stage,
    /// Frames sent in this stage, and how many recordings and passes had been noted by the end of each.
    sent: usize,
    ends: Vec<[usize; 2]>,
    /// Pictures on their way to the display and drawn ones in front of them, as each frame was sent.
    line: Vec<[usize; 2]>,
    /// The last of them on the card.
    submission: u64,
}
static RUN: Mutex<Option<Run>> = Mutex::new(None);
static RUNS: AtomicBool = AtomicBool::new(false);
static ON_IT: Condvar = Condvar::new();
/// The main thread's own work at the end of its last frame, and at the first since a run began (microseconds; 0: none yet), and how many frames lay between.
static OWN: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

/// Nothing is noted any longer.
fn quiet() {
    gnm::trail::WHOLE.store(0, Relaxed);
    gnm::trail::WORK.store(false, Relaxed);
    gnm::trail::SPLIT.store(0, Relaxed);
}
/// Begins to look at the next frames. False: somebody else has the card note times.
fn begin(why: Why, was: f32, is: f32) -> bool {
    if RUNS.load(Relaxed) || frame::asks() {
        return false;
    }
    *RUN.lock().unwrap() = Some(Run { why, was, is, from: Counts::now(), stage: Stage::Parts, sent: 0, ends: vec![], line: vec![], submission: 0 });
    OWN.iter().for_each(|o| o.store(0, Relaxed));
    gnm::trail::WHOLE.store(u32::MAX, Relaxed);
    RUNS.store(true, Relaxed);
    let r = std::thread::Builder::new().name("slowed".into()).spawn(|| {
        let r = look();
        quiet();
        shows_so_far();
        *RUN.lock().unwrap() = None;
        RUNS.store(false, Relaxed);
        if let Some(l) = r {
            l.iter().for_each(|l| say!("{l}"));
        }
    });
    if r.is_err() {
        quiet();
        RUNS.store(false, Relaxed);
    }
    r.is_ok()
}
/// A frame has gone to the card, as this submission. (On whichever thread sends it.)
pub fn went(submission: u64) {
    if !RUNS.load(Relaxed) {
        return;
    }
    let mut r = RUN.lock().unwrap();
    let Some(run) = r.as_mut() else { return };
    let (frames, next) = match run.stage {
        Stage::Parts => (TIMED, Stage::Between),
        Stage::Programs => (APART_BY, Stage::Over),
        _ => return,
    };
    // (What was being recorded as it began was noted in part: the first one only says where the next begins.)
    if run.sent <= frames {
        run.ends.push([gnm::trail::whole_so_far(), gnm::trail::works_so_far()]);
        if run.stage == Stage::Parts {
            run.line.push(screen::in_line());
        }
    }
    run.sent += 1;
    if run.sent == frames + 1 {
        quiet();
    } else if run.sent == frames + 3 {
        // (Two more, until nothing that is being recorded asks any longer.)
        (run.stage, run.submission) = (next, submission);
        ON_IT.notify_all();
    }
}
/// What was noted until this stage: where each frame ends in it. None: no frames come any more.
fn noted(until: Stage) -> Option<Vec<[usize; 2]>> {
    let r = RUN.lock().unwrap();
    let (mut r, late) = ON_IT.wait_timeout_while(r, Duration::from_secs(5), |r| r.as_ref().is_some_and(|r| r.stage != until)).unwrap();
    let run = r.as_mut().filter(|_| !late.timed_out())?;
    let (ends, n) = (std::mem::take(&mut run.ends), run.submission);
    drop(r);
    core().g.wait(n).then_some(ends)
}

static CARD: LazyLock<Option<sys::card::Card>> = LazyLock::new(|| sys::card::Card::open(core().g.caps.number?));

/// Milliseconds by what it was, the largest first.
type Dear = Vec<(f64, String)>;
/// One frame on the card, or a list on its second queue: from when to when.
struct Stretch {
    beside: bool,
    begun: u64,
    ended: u64,
    each: Dear,
}
fn stretches(moments: &[Vec<(u64, String)>], of: &[[usize; 2]]) -> Vec<Stretch> {
    let ms = core().g.caps.timestamps_ns / 1e6;
    let (from, to) = (of.first().map_or(0, |e| e[0]), of.last().map_or(0, |e| e[0]));
    let one = |l: &Vec<(u64, String)>| Stretch {
        beside: l[0].1.ends_with("beside"),
        begun: l[0].0,
        ended: l[l.len() - 1].0,
        each: l.iter().zip(l.iter().skip(1)).map(|(a, b)| (b.0.saturating_sub(a.0) as f64 * ms, frame::part_of(&b.1))).collect(),
    };
    moments.get(from..to.min(moments.len())).unwrap_or_default().iter().filter(|l| l.len() > 1).map(one).collect()
}
/// The sums by name, for each frame.
fn by_name(l: impl Iterator<Item = (f64, String)>, frames: f64) -> Dear {
    let mut all: HashMap<String, f64> = HashMap::new();
    l.for_each(|(ms, name)| *all.entry(name).or_default() += ms);
    let mut l: Dear = all.into_iter().map(|(n, ms)| (ms / frames, n)).collect();
    l.sort_by(|a, b| b.0.total_cmp(&a.0));
    l
}
/// The engine's own number of a pass.
fn number(name: &str) -> Option<u32> {
    name.split_once(':')?.0.trim().parse().ok()
}
/// A pass in few words: its number, how large what it draws to is.
fn short(name: &str) -> String {
    let Some((n, to)) = name.split_once(": pass to ") else { return name.trim().into() };
    let mut l: Vec<(String, u32)> = vec![];
    for t in to.split("a ").filter(|t| !t.trim().is_empty()) {
        let (depth, size) = (t.starts_with("depth"), t.split_whitespace().last().unwrap_or("?"));
        let what = if depth { format!("depth {size}") } else { size.to_string() };
        match l.iter_mut().find(|x| x.0 == what) {
            Some(x) => x.1 += 1,
            None => l.push((what, 1)),
        }
    }
    let l: Vec<String> = l.into_iter().map(|(w, n)| if n > 1 { format!("{n} of {w}") } else { w }).collect();
    format!("pass {}, {}", n.trim(), l.join(" and "))
}
/// Takes the next frames apart: the lines about them.
fn look() -> Option<Vec<String>> {
    let g = core().g;
    let engines = CARD.as_ref().map(|c| (c.engines(), Instant::now()));
    let ends = noted(Stage::Between)?;
    // (Until here nothing but the times was asked for.)
    let (to, own) = (Counts::now(), OWN.each_ref().map(|o| o.load(Relaxed)));
    let (why, was, is, from, line) = {
        let r = RUN.lock().unwrap();
        let r = r.as_ref()?;
        (r.why, r.was, r.is, r.from, r.line.clone())
    };
    let itself = CARD.as_ref().zip(engines).map(|(c, e)| card_itself(c, e));
    let frames = (ends.len().max(2) - 1) as f64;
    let mut l = stretches(&gnm::trail::take_moments(g), &ends);
    let parts = by_name(l.iter_mut().filter(|s| !s.beside).flat_map(|s| std::mem::take(&mut s.each)), frames);
    let beside = by_name(l.iter_mut().filter(|s| s.beside).flat_map(|s| std::mem::take(&mut s.each)), frames);
    let ms = g.caps.timestamps_ns / 1e6;
    let drawn: Vec<&Stretch> = l.iter().filter(|s| !s.beside).collect();
    let at = drawn.iter().map(|p| p.ended.saturating_sub(p.begun) as f64 * ms).sum::<f64>() / frames;
    let rest = drawn.iter().zip(drawn.iter().skip(1)).map(|(a, b)| b.begun.saturating_sub(a.ended) as f64 * ms).sum::<f64>() / (drawn.len().max(2) - 1) as f64;
    let waits: f64 = parts.iter().filter(|x| x.1 == WAITS).map(|x| x.0).sum();
    // Into the window: how long the card is at that, how long after its frame, and how long before the next frame's first work.
    let mut shows = [0.0f64; 4];
    for [a, b] in shows_so_far() {
        if let (Some(before), Some(after)) = (drawn.iter().rfind(|s| s.ended <= a), drawn.iter().find(|s| s.begun >= b)) {
            let to = |x: u64, y: u64| y.saturating_sub(x) as f64 * ms;
            [to(before.ended, a), to(a, b), to(b, after.begun), 1.0].iter().zip(&mut shows).for_each(|(n, s)| *s += n);
        }
    }

    // The dearest passes once more, their programs apart.
    let dear: Vec<u32> = parts.iter().filter(|x| x.0 > 0.06 * at && x.1.contains(": pass to ")).filter_map(|x| number(&x.1)).take(PASSES).collect();
    let mut programs: Vec<(Dear, HashMap<String, [f64; 4]>)> = vec![];
    if why != Why::Back && !dear.is_empty() {
        if let Some(r) = RUN.lock().unwrap().as_mut() {
            (r.stage, r.sent) = (Stage::Programs, 0);
        }
        gnm::trail::SPLIT.store(dear.iter().fold(0, |m, n| m | 1 << (n & 63)), Relaxed);
        gnm::trail::WORK.store(g.caps.counts, Relaxed);
        gnm::trail::WHOLE.store(u32::MAX, Relaxed);
        if let Some(ends) = noted(Stage::Over) {
            let frames = (ends.len().max(2) - 1) as f64;
            let (moments, work) = (gnm::trail::take_moments(g), gnm::trail::take_work(g));
            let mut l = stretches(&moments, &ends);
            // (How many draws stands behind the name.)
            let (mut times, mut counts) = (vec![], HashMap::<String, [f64; 4]>::new());
            for (ms, name) in l.iter_mut().filter(|s| !s.beside).flat_map(|s| std::mem::take(&mut s.each)) {
                if let Some((name, draws)) = name.split_once('#') {
                    counts.entry(name.into()).or_default()[0] += draws.parse::<f64>().unwrap_or(0.0) / frames;
                    times.push((ms, name.to_string()));
                }
            }
            let (a, b) = (ends.first().map_or(0, |e| e[1]), ends.last().map_or(0, |e| e[1]).min(work.len()));
            for (name, k) in work.get(a..b).unwrap_or_default() {
                // (Of a pass that isn't told apart under its own name.)
                let c = counts.entry(name.split('#').next().unwrap_or(name).into()).or_default();
                // (Triangles, vertices, and pixels worked out.)
                [k[0], k[1], k[3]].iter().zip(&mut c[1..]).for_each(|(n, c)| *c += *n as f64 / frames);
            }
            programs.push((by_name(times.into_iter(), frames), counts));
        }
    }

    let mut out = vec![];
    let rate = |ms: f32| 1e3 / ms.max(0.01);
    let size = crate::graphics::size::wished().1;
    let how = format!("{}x{}, {}, {}", size.0, size.1, screen::how(), crate::begins::named());
    out.push(match why {
        Why::Fell => format!("the rate fell from {:.0} to {:.0} frames a second ({how})", rate(was), rate(is)),
        Why::Back => format!("the rate is back at {:.0} frames a second ({how})", rate(is)),
        Why::Asked => format!("frames taken apart ({how})"),
    });
    let picture = size.0 as f64 * size.1 as f64;
    let (times, counts) = programs.pop().unwrap_or_default();
    let all: f64 = counts.values().map(|c| c[3]).sum::<f64>() / picture;
    let pixels = if all > 0.0 { format!("; {all:.1} pictures' worth of pixels") } else { String::new() };
    let (focus, spots) = core().spots.lately();
    let spots = if focus != from.focus { format!("; out of focus in part, with {spots} spots of light") } else { String::new() };
    out.push(format!("  the card: {at:.2} ms at each frame, {waits:.2} of them waiting, and {rest:.2} without one before the next{pixels}{spots}"));
    for (t, name) in parts.iter().filter(|x| x.1 != WAITS && x.0 > 0.02 * at && x.0 > 0.1).take(if why == Why::Back { 4 } else { 8 }) {
        out.push(format!("    {t:.2} ms {}", short(name)));
        for (t, whole, programs) in times.iter().filter_map(|(t, n)| n.split_once('|').map(|(pass, p)| (*t, n, (pass, p)))).filter(|x| x.2.0 == name && x.0 > 0.04 * at.min(4.0)).take(4) {
            let c = counts.get(whole).copied().unwrap_or_default();
            out.push(format!("        {t:.2} ms {}: {:.0} draws, {:.1} thousand triangles, {:.1} vertices, {:.2} pictures' worth of pixels", programs.1, c[0], c[1] / 1e3, c[2] / 1e3, c[3] / picture));
        }
    }
    let lists = l.iter().filter(|s| s.beside).count();
    if lists > 0 {
        let all: f64 = beside.iter().filter(|x| x.1 != WAITS).map(|x| x.0).sum();
        let first: Vec<String> = beside.iter().filter(|x| x.1 != WAITS).take(3).map(|(t, n)| format!("{t:.2} {}", n.trim())).collect();
        out.push(format!("  its second queue: {all:.2} ms a frame in {:.0} lists, the dearest {}", lists as f64 / frames, first.join(", ")));
    }
    if shows[3] > 0.0 {
        let [after, at, before] = [0, 1, 2].map(|i| shows[i] / shows[3]);
        out.push(format!("  into the window: {at:.2} ms of the card, {after:.2} after the frame and {before:.2} before the next one's first work"));
    }
    // The game's threads, from the moment it began.
    let n = to.frames.saturating_sub(from.frames).max(1) as f64;
    let w: [f64; PLACES] = std::array::from_fn(|i| to.waited[i].saturating_sub(from.waited[i]) as f64 / 1e3 / n);
    let line = |k: usize| line.iter().map(|l| l[k]).sum::<usize>() as f64 / line.len().max(1) as f64;
    out.push(format!(
        "  each frame took {:.2} ms: the game's thread worked for {:.2} and waited {:.2} to begin, {:.2} for the card, {:.2} for the effects, {:.2} for a limit; sending took {:.2}, {:.2} of them waiting for an image of the window, handing it over {:.2}; {:.1} pictures on their way to the display, {:.1} drawn",
        to.at.saturating_duration_since(from.at).as_secs_f64() * 1e3 / n,
        own[0].saturating_sub(own[1]) as f64 / 1e3 / own[2].max(1) as f64,
        w[At::Begin as usize],
        w[At::Card as usize],
        w[At::Effects as usize],
        w[At::Limit as usize],
        w[At::Sends as usize],
        w[At::Image as usize],
        w[At::Handing as usize],
        line(0),
        line(1)
    ));
    out.extend(itself);
    Some(out)
}
/// How the card runs, and what of it everybody has had since then.
fn card_itself(c: &sys::card::Card, (before, since): (Vec<sys::card::Engine>, Instant)) -> String {
    use sys::card::Kind;
    let (l, all) = (c.engines(), since.elapsed().as_secs_f64() * 1e7);
    let part = |k: Kind, own: bool| {
        let of = |e: &sys::card::Engine| if own { e.own } else { e.all };
        l.iter().zip(&before).filter(|x| x.0.kind == k).map(|(a, b)| of(a).saturating_sub(of(b)) as f64 / all * 100.0).sum::<f64>()
    };
    let s = c.state();
    let draws = (part(Kind::Draws, true), part(Kind::Draws, false));
    let others: Vec<String> = [(Kind::Calculates, "calculating"), (Kind::Copies, "copying"), (Kind::Packs, "recording"), (Kind::Unpacks, "playing films")]
        .into_iter()
        .map(|(k, what)| (part(k, false), what))
        .filter(|x| x.0 >= 1.0)
        .map(|(p, what)| format!(", {p:.0} % {what}"))
        .collect();
    format!(
        "  the card itself: {} of {} MHz, its memory {} of {}, {:.0} degrees, {:.0} % of its power; {:.0} % busy drawing, {:.0} of them for other programs{}{}",
        s.clock[0],
        s.clock[1],
        s.memory[0],
        s.memory[1],
        s.warm,
        s.power * 100.0,
        draws.1,
        (draws.1 - draws.0).max(0.0),
        others.concat(),
        match s.orders_itself {
            Some(true) => "; it puts its work in order itself",
            Some(false) => "; the system puts its work in order",
            None => "",
        }
    )
}
/// What the card's parts are called where it only waited (`gnm::tape`).
const WAITS: &str = "waits";

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn passes_in_few_words() {
        assert_eq!(short(" 1: pass to a target 7887440000 1920x1080 a target 78a6e80000 1920x1080 a depth target 7800000000 1920x1080"), "pass 1, 2 of 1920x1080 and depth 1920x1080");
        assert_eq!(short("11: pass to a depth target 7100000000 4096x4096"), "pass 11, depth 4096x4096");
        assert_eq!(short("cs 03b42968cb2948fa"), "cs 03b42968cb2948fa");
        assert_eq!((number("11: pass to"), number("cs 1")), (Some(11), None));
    }
}
