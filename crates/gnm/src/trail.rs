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

/// Whether passes and compute steps have their names in the commands, for profilers (`GPU_LABELS=1`).
pub fn labels() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("GPU_LABELS").is_some())
}
#[inline]
pub(crate) fn name(c: &mut Commands, what: impl FnOnce() -> String) {
    if labels() {
        c.label(what().trim());
    }
}
#[inline]
pub(crate) fn named(c: &mut Commands) {
    if labels() {
        c.label_end();
    }
}

/// Times of one frame as it really ran, whatever order its work was put in: entry by entry where a pass or a level ended.
/// Frames built while this isn't zero take them, and count it down.
pub static WHOLE: AtomicU32 = AtomicU32::new(0);
static FRAMES: Mutex<Vec<Vec<(u32, String)>>> = Mutex::new(Vec::new());
/// Only the frame's beginning and end are taken (they hold nothing up).
pub static COARSE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// Each compute program waits for the one before, to see what it takes by itself.
pub static ALONE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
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
    pub(crate) fn alone(&self) -> bool {
        self.0.is_some() && ALONE.load(Relaxed)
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
/// How many are taken so far (each hand-over to the card counts as one: where a frame ends, only who hands them over knows).
pub fn whole_so_far() -> usize {
    FRAMES.lock().len()
}
/// The frames whose times were taken: what each part took (nanoseconds) and what it was. The card must have done them.
pub fn take_whole(g: &Gpu) -> Vec<Vec<(f64, String)>> {
    let ns = g.caps.timestamps_ns as f64;
    let since = |l: Vec<(u64, String)>| {
        let mut before = None;
        l.into_iter().map(|(t, name)| (before.replace(t).map_or(0.0, |b| t.saturating_sub(b) as f64 * ns), name)).collect()
    };
    take_moments(g).into_iter().map(since).collect()
}
/// The same as moments on the card's clock (one for both its queues): when each part was over.
pub fn take_moments(g: &Gpu) -> Vec<Vec<(u64, String)>> {
    let mut out = vec![];
    for l in std::mem::take(&mut *FRAMES.lock()) {
        let mut f = vec![];
        for (q, name) in l {
            match g.answer(gpu::Query::Time, q) {
                Some(t) => f.push((t, name)),
                None => g.forget(gpu::Query::Time, q),
            }
        }
        out.push(f);
    }
    out
}
/// While it is on, every pass counts its work. (Counts, unlike times, are the same whatever else is on the card.)
pub static WORK: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static WORKS: Mutex<Vec<(u32, String)>> = Mutex::new(Vec::new());
/// Passes whose draws are told apart by their programs, in both (`WORK`, `WHOLE`): by the engine's numbers of the passes, one bit each.
pub static SPLIT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
pub(crate) fn splits(part: i32) -> bool {
    SPLIT.load(Relaxed) >> (part as u32 & 63) & 1 != 0
}
/// Within a pass that has just begun.
pub(crate) fn begin_work(c: &mut Commands) -> Option<u32> {
    let q = if WORK.load(Relaxed) { c.gpu().query(gpu::Query::Work)? } else { return None };
    c.count_work(q, true);
    Some(q)
}
/// Before that pass ends.
pub(crate) fn end_work(c: &mut Commands, q: Option<u32>, what: impl FnOnce() -> String) {
    if let Some(q) = q {
        c.count_work(q, false);
        WORKS.lock().push((q, what()));
    }
}
/// How many passes are counted so far.
pub fn works_so_far() -> usize {
    WORKS.lock().len()
}
/// The passes counted, and what each had to do. The card must have done them.
pub fn take_work(g: &Gpu) -> Vec<(String, gpu::Work)> {
    std::mem::take(&mut *WORKS.lock()).into_iter().filter_map(|(q, name)| Some((name, g.answer_work(q)?))).collect()
}

// --- Who draws a pixel ---------------------------------------------------------------------------------------------------------------

/// For looking for faults: while this names a pixel (x | y << 16, and the highest bit), draws to targets of the screen's size touch
/// nothing but it, and the card counts for each whether it did.
pub static PICK: AtomicU32 = AtomicU32::new(0);
/// A draw counted: the question, what it was, its programs with their registers.
pub struct Picked {
    pub question: u32,
    pub what: String,
    pub programs: Vec<(String, [u32; 16])>,
}
static PICKED: Mutex<Vec<Picked>> = Mutex::new(Vec::new());
#[inline]
pub(crate) fn picked() -> Option<(i32, i32)> {
    let v = PICK.load(Relaxed);
    (v >> 31 != 0).then_some(((v & 0xffff) as i32, (v >> 16 & 0x7fff) as i32))
}
pub(crate) fn pick(p: Picked) {
    PICKED.lock().push(p);
}
/// The draws since the last time.
pub fn take_picked() -> Vec<Picked> {
    std::mem::take(&mut *PICKED.lock())
}

// --- What a frame's programs reach for ---------------------------------------------------------------------------------------------

/// For looking for what costs: every stretch of the game's memory a frame's steps touch, as far as it can be told.
pub static COUNTING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static TOUCHED: Mutex<Vec<(String, u64, u64, char)>> = Mutex::new(Vec::new());
#[inline]
pub fn counting() -> bool {
    COUNTING.load(Relaxed)
}
/// What a step with these programs (each with its registers) reads (r) and writes (w), and its indices (i).
pub(crate) fn touched(core: &crate::Core, of: &[(&crate::programs::Program, &[u32])], indices: Option<(u64, u64)>) {
    let mut out = vec![];
    for (p, words) in of {
        let Some(s) = core.programs.shader(p) else { continue };
        let mut l = vec![];
        let all = s.reach.look(&words[..(p.registers as usize).clamp(1, 16)], &|a| core.space.read(a), &mut l);
        for t in l {
            if let shaders::Touch::Memory { from, to, how } = t {
                out.push((p.name.clone(), from, to, if how == shaders::How::Read { 'r' } else { 'w' }));
            }
        }
        if !all {
            out.push((p.name.clone(), 0, 0, '?'));
        }
    }
    if let Some((from, to)) = indices {
        out.push((of.first().map_or(String::new(), |p| p.0.name.clone()), from, to, 'i'));
    }
    TOUCHED.lock().extend(out);
}
/// A trace names the numbers in the small ones too.
pub static VALUES: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// The same as words, for one program: what it reads and writes, the small things (constants, tables) only where asked for.
pub(crate) fn memory(core: &crate::Core, p: &crate::programs::Program, words: &[u32], small: bool) -> String {
    let Some(s) = core.programs.shader(p) else { return String::new() };
    let mut l = vec![];
    let all = s.reach.look(&words[..(p.registers as usize).clamp(1, 16)], &|a| core.space.read(a), &mut l);
    let mut out = String::new();
    for t in l {
        match t {
            shaders::Touch::Memory { from, to, how } if small || to - from > 0x100 || how != shaders::How::Read => {
                out += &format!(" {} {from:x}+{:x}", if how == shaders::How::Read { "r" } else { "w" }, to - from);
                if VALUES.load(Relaxed) && to - from <= 0x140 {
                    let l: Vec<String> = (0..(to - from) / 4).map(|i| core.space.read(from + i * 4).map_or("?".into(), |w| format!("{:.6}", f32::from_bits(w)).trim_end_matches('0').to_string())).collect();
                    out += &format!(" ({})", l.join(" "));
                }
            }
            _ => {}
        }
    }
    if all { out } else { out + " and more" }
}
/// Something is copied to a place.
#[inline]
pub(crate) fn copied(to: u64, n: u64) {
    if counting() {
        TOUCHED.lock().push(("a copy".into(), to, to + n, 'w'));
    }
}
pub fn take_touched() -> Vec<(String, u64, u64, char)> {
    std::mem::take(&mut *TOUCHED.lock())
}

// --- What each step of a frame leaves ---------------------------------------------------------------------------------------------

/// Small pictures of what every pass draws to and every compute step writes, in their order: lists begun while this is on
/// take them, and they count once such a list becomes the card's commands.
pub static LOOKING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
pub struct Look {
    pub what: String,
    /// Four 16-bit floats a pixel; of depth one 32-bit float, and behind all of them a byte of stencil for each.
    pub buffer: Arc<Buffer>,
    pub size: (u32, u32),
    pub depth: bool,
}
static LOOKS: Mutex<Vec<Look>> = Mutex::new(Vec::new());
static ASKED: AtomicU32 = AtomicU32::new(0);
/// Only of the parts of a frame with these names, and then in their full size (empty: of all, small).
pub static ONLY: Mutex<Vec<String>> = Mutex::new(Vec::new());
const WIDEST: u32 = 400;
const MOST: u32 = 3000;
#[inline]
pub fn looking() -> bool {
    LOOKING.load(Relaxed)
}
/// Those of the frames built since the last time.
pub fn take_looks() -> Vec<Look> {
    ASKED.store(0, Relaxed);
    let mut l = std::mem::take(&mut *LOOKS.lock());
    l.sort_by(|a, b| a.what.cmp(&b.what));
    l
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
    if crate::programs::whole(d.format) && !t.is_depth() || ASKED.fetch_add(1, Relaxed) >= MOST {
        return None;
    }
    let (w, h) = ((d.width >> mip).max(1), (d.height >> mip).max(1));
    let k = if full { 1 } else { w.div_ceil(WIDEST).max(1) };
    let (sw, sh, depth) = ((w / k).max(1), (h / k).max(1), t.is_depth());
    let small = ImageDesc { kind: ImageKind::D2, format: if depth { d.format } else { Format(10) }, width: sw, height: sh, depth: 1, layers: 1, mips: 1, samples: 1, usage: usage::SAMPLED | if depth { usage::DEPTH } else { 0 }, cube: false };
    let small = Arc::new(g.image(&small).ok()?);
    let b = Arc::new(g.readback_buffer((sw * sh * if depth { 5 } else { 8 }) as u64).ok()?);
    let (t, deep) = (t.clone(), d.kind == ImageKind::D3);
    Some(move |c: &mut Commands| {
        LOOKS.lock().push(Look { what: what.clone(), buffer: b.clone(), size: (sw, sh), depth });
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
    tracing() || looking() || timing() || PICK.load(Relaxed) != 0 || WHOLE.load(Relaxed) > 0 || on().is_some()
}

fn tell_report() {
    on().into_iter().flat_map(|t| t.report()).for_each(|l| gpu::say(2, &l));
}

pub fn start(g: &'static Gpu) {
    gpu::TELL_MORE.set(tell_report).ok();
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

/// For tests: so many frames' counts of visible points are told (`counts`).
pub static COUNTS: AtomicU32 = AtomicU32::new(0);
/// The frame they belong to, each count's place in memory, its questions.
type Counted = (u64, Vec<(u64, Vec<u32>)>);
static COUNTED: Mutex<std::collections::VecDeque<Counted>> = Mutex::new(std::collections::VecDeque::new());
pub(crate) fn note_counts(core: &crate::Core, l: &[(u64, Vec<u32>)]) {
    if COUNTS.load(Relaxed) > 0 && !l.is_empty() {
        COUNTED.lock().push_back((core.frames_so_far(), l.to_vec()));
    }
}
/// Those the card has answered by now: the frame, then each count's place and how many points it saw.
pub fn counts(core: &crate::Core) -> Vec<(u64, Vec<(u64, u64)>)> {
    let mut out = vec![];
    let mut w = COUNTED.lock();
    while let Some((frame, l)) = w.front() {
        // (Two frames later at the earliest: one still under way has the answers of whoever asked before.)
        if core.frames_so_far() < frame + 4 {
            break;
        }
        let Some(l) = l.iter().map(|(at, q)| q.iter().map(|q| core.g.samples(*q)).sum::<Option<u64>>().map(|n| (*at, n))).collect::<Option<Vec<_>>>() else { break };
        out.push((*frame, l));
        w.pop_front();
        COUNTS.fetch_update(Relaxed, Relaxed, |n| Some(n.saturating_sub(1))).ok();
    }
    out
}

/// For tests: what is drawn into maps of shadows is noted (`casters`).
pub static CASTERS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// One draw into such a map: which map, where its corners' numbers lie, how many, how many times, its vertex program.
pub type Cast = (u32, u64, u32, u32, u64);
static CAST: Mutex<Vec<Cast>> = Mutex::new(Vec::new());
#[cold]
pub(crate) fn cast(map: u32, index: u64, count: u32, instances: u32, program: u64) {
    CAST.lock().push((map, index, count, instances, program));
}
/// All of them since this was last asked.
pub fn take_casts() -> Vec<Cast> {
    std::mem::take(&mut CAST.lock())
}

/// And the memory this compute program is given, as the processor has it when the step is written down: where from, and the words.
pub static GIVEN_TO: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
type Given = Vec<(u64, Vec<u32>)>;
static GIVEN: Mutex<Vec<Given>> = Mutex::new(Vec::new());
/// (By the name in a trace, or by its code.)
pub(crate) fn given_to(p: &crate::programs::Program) -> bool {
    let n = GIVEN_TO.load(Relaxed);
    n != 0 && (p.hash == n || p.name.contains(&format!("{n:016x}")))
}
pub(crate) fn give(core: &crate::Core, p: &crate::programs::Program, words: &[u32]) {
    let Some(s) = core.programs.shader(p) else { return };
    let mut l = vec![];
    s.reach.look(&words[..(p.registers as usize).clamp(1, 16)], &|a| core.space.read(a), &mut l);
    let l = l.into_iter().filter_map(|t| match t {
        shaders::Touch::Memory { from, to, how: shaders::How::Read } if to - from <= 1 << 18 => Some((from, (0..(to - from) / 4).map(|i| core.space.read(from + i * 4).unwrap_or(0)).collect())),
        _ => None,
    });
    GIVEN.lock().push(l.collect());
}
pub fn take_given() -> Vec<Given> {
    std::mem::take(&mut GIVEN.lock())
}
