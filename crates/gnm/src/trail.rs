//! A trail of marks behind every dispatch and pass, to find out what the card was doing when it stopped answering
//! (`PORT_TRAIL=1`; slow, for looking for faults only).

use crate::textures::Texture;
use gpu::{Access, Buffer, Commands, Format, Gpu, ImageDesc, ImageKind, Region, usage};
use parking_lot::Mutex;
use std::sync::{Arc, OnceLock};
use std::sync::atomic::{AtomicU32, Ordering::*};

const MARKS: u32 = 1 << 18;

pub struct Trail {
    buffer: Buffer,
    next: AtomicU32,
    /// What was submitted, in order: each step's mark and name.
    steps: Mutex<std::collections::VecDeque<(u32, String)>>,
}

static TRAIL: OnceLock<Option<Trail>> = OnceLock::new();

/// A list of everything one frame did, without marks: lists begun while `TRACING` write down their steps.
pub static TRACING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static TRACE: Mutex<Vec<Step>> = Mutex::new(Vec::new());

/// What a list did, and where the arguments lie if the card made them.
pub struct Step {
    pub what: String,
    pub arguments: Option<(u64, u32)>,
}
#[inline]
pub fn tracing() -> bool {
    TRACING.load(Relaxed)
}
pub fn traced(l: Vec<Step>) {
    TRACE.lock().extend(l);
}
/// The steps so far, with the arguments as they stand in the game's memory now.
pub fn take_trace(space: &crate::space::Space) -> Vec<String> {
    let l = std::mem::take(&mut *TRACE.lock());
    l.into_iter()
        .map(|s| match s.arguments {
            Some((a, n)) => match (0..n as u64).map(|i| space.read(a + i * 4)).collect::<Option<Vec<_>>>() {
                Some(w) => format!("{} arguments at {a:#x} {w:?}", s.what),
                None => format!("{} arguments at {a:#x}, where only the card can look", s.what),
            },
            None => s.what,
        })
        .collect()
}

/// Times by the card's own clock, one entry where a part of a list ended: lists begun while `TIMING` take them.
pub static TIMING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static TIMES: Mutex<Vec<Vec<(u32, String)>>> = Mutex::new(Vec::new());
#[inline]
pub fn timing() -> bool {
    TIMING.load(Relaxed)
}
pub fn timed(list: Vec<(u32, String)>) {
    TIMES.lock().push(list);
}
/// What each part took in all and how often it came, longest first (nanoseconds); the card must have done them.
pub fn take_times(g: &Gpu) -> Vec<(f64, u32, String)> {
    let mut sums = std::collections::HashMap::<String, (f64, u32)>::new();
    for l in std::mem::take(&mut *TIMES.lock()) {
        let mut before = None;
        for (q, name) in l {
            let Some(t) = g.answer(gpu::Query::Time, q) else {
                g.forget(gpu::Query::Time, q);
                continue;
            };
            if let Some(b) = before {
                let s = sums.entry(name).or_default();
                s.0 += t.saturating_sub(b) as f64 * g.caps.timestamps_ns as f64;
                s.1 += 1;
            }
            before = Some(t);
        }
    }
    let mut l: Vec<_> = sums.into_iter().map(|(k, v)| (v.0, v.1, k)).collect();
    l.sort_by(|a, b| b.0.total_cmp(&a.0));
    l
}

/// Times of one frame as it really ran, whatever order its work was put in: entry by entry where a pass or a level ended.
/// Frames built while this isn't zero take them, and count it down.
pub static WHOLE: AtomicU32 = AtomicU32::new(0);
static FRAMES: Mutex<Vec<Vec<(u32, String)>>> = Mutex::new(Vec::new());
/// Only the frame's beginning and end are taken (they hold nothing up).
pub static COARSE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// Those of one list of commands; None: not wanted now.
#[derive(Default)]
pub struct Times(Option<Vec<(u32, String)>>, bool);
pub(crate) fn times() -> Times {
    Times((WHOLE.load(Relaxed) > 0).then(Vec::new), COARSE.load(Relaxed))
}
impl Times {
    pub(crate) fn wanted(&self) -> bool {
        self.0.is_some()
    }
    /// Where the frame begins or ends.
    pub(crate) fn edge(&mut self, c: &mut Commands, what: impl FnOnce() -> String) {
        let coarse = std::mem::replace(&mut self.1, false);
        self.note(c, what);
        self.1 = coarse;
    }
    #[inline]
    pub(crate) fn note(&mut self, c: &mut Commands, what: impl FnOnce() -> String) {
        if let (Some(l), false) = (&mut self.0, self.1) {
            if let Some(q) = c.gpu().query(gpu::Query::Time) {
                c.note_time(q);
                l.push((q, what()));
            }
        }
    }
}
/// A frame's lists are made.
pub(crate) fn keep(l: Vec<Times>) {
    let l: Vec<_> = l.into_iter().filter_map(|t| t.0).flatten().collect();
    if !l.is_empty() {
        FRAMES.lock().push(l);
        WHOLE.fetch_update(Relaxed, Relaxed, |n| n.checked_sub(1)).ok();
    }
}
/// The frames whose times were taken: what each part took (nanoseconds) and what it was. The card must have done them.
pub fn take_whole(g: &Gpu) -> Vec<Vec<(f64, String)>> {
    let mut out = vec![];
    for l in std::mem::take(&mut *FRAMES.lock()) {
        let (mut before, mut f) = (None, vec![]);
        for (q, name) in l {
            let Some(t) = g.answer(gpu::Query::Time, q) else {
                g.forget(gpu::Query::Time, q);
                continue;
            };
            f.push((before.map_or(0.0, |b| t.saturating_sub(b) as f64 * g.caps.timestamps_ns as f64), name));
            before = Some(t);
        }
        out.push(f);
    }
    out
}
// --- What each step of a frame leaves ---------------------------------------------------------------------------------------------

/// Small pictures of what every pass draws to and every compute step writes, in their order: lists begun while this is on
/// take them.
pub static LOOKING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
pub struct Look {
    pub what: String,
    /// Four 16-bit floats a pixel; of depth one 32-bit float, and behind all of them a byte of stencil for each.
    pub buffer: Arc<Buffer>,
    pub size: (u32, u32),
    pub depth: bool,
}
static LOOKS: Mutex<Vec<Look>> = Mutex::new(Vec::new());
/// Only of the parts of a frame with these names, and then in their full size (empty: of all, small).
pub static ONLY: Mutex<Vec<String>> = Mutex::new(Vec::new());
const WIDEST: u32 = 400;
const MOST: usize = 1500;
#[inline]
pub fn looking() -> bool {
    LOOKING.load(Relaxed)
}
pub fn take_looks() -> Vec<Look> {
    std::mem::take(&mut *LOOKS.lock())
}
/// The commands that take one. None: not of this one.
pub(crate) fn look(g: &'static Gpu, t: &Arc<Texture>, mip: u32, layer: u32, part: &str, what: String) -> Option<impl Fn(&mut Commands) + Send + Sync + 'static> {
    let d = t.image.desc;
    let full = {
        let l = ONLY.lock();
        // (A name may go on with @ and a part of the picture's own name.)
        if !l.is_empty() && !l.iter().any(|x| x.split_once('@').map_or(x == part, |(p, of)| p == part && t.name.contains(of))) {
            return None;
        }
        !l.is_empty()
    };
    if crate::programs::whole(d.format) && !t.is_depth() || LOOKS.lock().len() >= MOST {
        return None;
    }
    let (w, h) = ((d.width >> mip).max(1), (d.height >> mip).max(1));
    let k = if full { 1 } else { w.div_ceil(WIDEST).max(1) };
    let (sw, sh, depth) = ((w / k).max(1), (h / k).max(1), t.is_depth());
    let small = ImageDesc { kind: ImageKind::D2, format: if depth { d.format } else { Format(10) }, width: sw, height: sh, depth: 1, layers: 1, mips: 1, samples: 1, usage: usage::SAMPLED | if depth { usage::DEPTH } else { 0 }, cube: false };
    let small = Arc::new(g.image(&small).ok()?);
    let b = Arc::new(g.readback_buffer((sw * sh * if depth { 5 } else { 8 }) as u64).ok()?);
    LOOKS.lock().push(Look { what, buffer: b.clone(), size: (sw, sh), depth });
    let (t, deep) = (t.clone(), d.kind == ImageKind::D3);
    Some(move |c: &mut Commands| {
        let from = Region { mip, layer: if deep { 0 } else { layer }, layers: 1, offset: [0; 3], size: [w, h, 1] };
        let to = Region { mip: 0, layer: 0, layers: 1, offset: [0; 3], size: [sw, sh, 1] };
        c.buffers(Access::All, Access::CopyFrom);
        c.image(&small, Access::Nothing, Access::CopyTo);
        c.barriers();
        c.blit(&t.image, &from, &small, &to, !depth);
        c.buffers(Access::CopyTo, Access::CopyFrom);
        c.barriers();
        c.copy_from_image(&small, &to, &b, 0, false);
        if depth {
            c.copy_from_image(&small, &to, &b, (sw * sh * 4) as u64, true);
        }
        c.buffers(Access::CopyTo, Access::All);
        c.buffers(Access::CopyFrom, Access::All);
        c.barriers();
    })
}

/// Whether the names of a frame's parts are wanted.
#[inline]
pub fn naming() -> bool {
    tracing() || looking() || timing() || WHOLE.load(Relaxed) > 0 || on().is_some()
}

pub fn start(g: &'static Gpu) {
    let on = std::env::var("PORT_TRAIL").is_ok_and(|v| v == "1");
    TRAIL.set(on.then(|| g.readback_buffer(MARKS as u64 * 4).ok()).flatten().map(|buffer| Trail { buffer, next: AtomicU32::new(1), steps: Default::default() })).ok();
}

#[inline]
pub fn on() -> Option<&'static Trail> {
    TRAIL.get().and_then(|t| t.as_ref())
}

impl Trail {
    /// The number of a new mark, and its name kept.
    pub fn number(&self, name: String, list: &mut Vec<(u32, String)>) -> u32 {
        let n = self.next.fetch_add(1, Relaxed);
        list.push((n, name));
        n
    }
    /// A mark after what was just recorded (outside a pass).
    pub fn mark(&self, c: &mut Commands, n: u32) {
        c.buffers(Access::All, Access::CopyTo);
        c.barriers();
        c.write_buffer(&self.buffer, (n % MARKS) as u64 * 4, &[n]);
        c.buffers(Access::CopyTo, Access::All);
        c.barriers();
    }
    pub fn submitted(&self, list: Vec<(u32, String)>) {
        let mut s = self.steps.lock();
        s.extend(list);
        let too_many = s.len().saturating_sub(MARKS as usize / 2);
        s.drain(..too_many);
    }
    /// The last steps the card finished and the first ones it didn't.
    pub fn report(&self) -> Vec<String> {
        let s = self.steps.lock();
        // SAFETY: the buffer is mapped and as long as that; the card writes whole words.
        let done = |n: u32| unsafe { (self.buffer.ptr() as *const u32).add((n % MARKS) as usize).read_volatile() } == n;
        let first = s.iter().position(|x| !done(x.0)).unwrap_or(s.len());
        s.iter().enumerate().skip(first.saturating_sub(6)).take(12).map(|(i, x)| format!("{} {}", if i < first { "done   " } else { "not yet" }, x.1)).collect()
    }
}
