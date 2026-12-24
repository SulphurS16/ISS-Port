//! A list of work as the game's threads write it down: what will be told the card, in order, but not yet in its own commands.
//! Writing is cheap; making commands of it isn't, and that happens later, for a whole frame at once and on several threads
//! (`build`). So a list can be cut where it says how things stand (`State`), and compute work put into a better order (`order`).

use crate::Core;
use crate::order::{self, Run};
use crate::programs::{Planned, Program};
use crate::rays::{Casts, Sending};
use crate::textures::Texture;
use crate::trail::{self, Times};
use gpu::{Access, Buffer, Commands, Load, Pass, Pipeline, RasterState, Rect, Submission, Topology, View, Viewport};
use shaders::Touch;
use std::ops::Range;
use std::sync::Arc;

/// After as many draws a list says how things stand.
const PIECE: u32 = 200;
/// What one thread makes commands of at once: about as many entries.
const SHARE: usize = 1200;

/// A pass: its targets, and what keeps them.
#[derive(Clone)]
pub struct Begun {
    pub colors: [Option<(*const View, Load)>; 8],
    pub depth: Option<(*const View, Load, Load, bool)>,
    pub size: (u32, u32, u32),
    pub keep: Vec<Arc<Texture>>,
}
// SAFETY: the views belong to the textures kept beside them, which don't let go of any while they live.
unsafe impl Send for Begun {}
unsafe impl Sync for Begun {}

impl Begun {
    /// `again`: the pass goes on where another list of commands left off.
    fn begin(&self, c: &mut Commands, again: bool) {
        let load = |l: Load| if again { Load::Keep } else { l };
        // SAFETY: see above.
        let v = |p: *const View| unsafe { &*p };
        let pass = Pass {
            colors: self.colors.map(|x| x.map(|(p, l)| (v(p), load(l)))),
            depth: self.depth.map(|(p, d, s, r)| (v(p), load(d), load(s), r)),
            width: self.size.0,
            height: self.size.1,
            layers: self.size.2,
        };
        c.begin(&pass);
    }
}

/// How things stand at a place of the list: all a new list of commands has to be told to go on there.
#[derive(Clone, Default)]
pub struct State {
    /// The number of the pass under way.
    pub pass: Option<u32>,
    pub pipeline: Option<&'static Planned>,
    pub raster: Option<RasterState>,
    pub view: Option<(Viewport, Rect)>,
    pub topology: Option<Topology>,
    pub index: Option<(&'static Buffer, u64, bool)>,
    pub words: [u32; 32],
    /// How many of the words, of each half, count.
    pub known: [u32; 2],
}

/// One piece of compute work, with all it needs.
pub struct Step {
    /// None beside a program: it wasn't made yet as this was recorded; helpers are at it, and whoever makes the commands waits for it.
    pub pipeline: Option<&'static Pipeline>,
    /// The game's program; None: one of ours, or no program.
    pub program: Option<&'static Program>,
    pub what: What,
    pub words: [u32; 16],
    pub count: u8,
    /// What it touches besides what the program's registers say: places in `Tape::touches`.
    pub own: (u32, u32),
    /// The part of the frame it belongs to, where names are kept (`trail::naming`).
    pub name: Option<Box<str>>,
    /// Images it writes that have to go out of a layout of their own for that (`Textures::apart`).
    pub apart: Vec<Arc<gpu::Image>>,
}

#[derive(Clone, Copy)]
pub enum What {
    Groups([u32; 3]),
    /// As many groups as three words in memory say: the buffer, the place in it, its address in the game's.
    Indirect { b: &'static Buffer, at: u64, address: u64 },
    /// The step's words go into memory, after all that came before. `shared`: the processor may be waiting for that.
    Write { b: &'static Buffer, at: u64, shared: bool },
}

impl Step {
    /// Where its program lies: steps with the same are best done together.
    pub fn place(&self) -> usize {
        self.pipeline.map_or(self.program.map_or(0, |p| p as *const Program as usize), |p| p as *const Pipeline as usize)
    }
    fn play(&self, c: &mut Commands, last: &mut usize, core: &Core) {
        c.barriers();
        let words = &self.words[..self.count as usize];
        if let What::Write { b, at, .. } = self.what {
            return c.write_buffer(b, at, words);
        }
        if self.place() != *last {
            match self.pipeline.or_else(|| core.programs.compute(self.program?)) {
                Some(p) => c.pipeline(p),
                // (It can't be made: said there.)
                None if self.program.is_some() => return,
                None => {}
            }
            *last = self.place();
        }
        c.words(0, words);
        if !self.apart.is_empty() {
            self.apart.iter().for_each(|i| c.image(i, Access::All, Access::Storage));
            c.barriers();
        }
        match self.what {
            What::Groups([x, y, z]) => c.dispatch(x, y, z),
            What::Indirect { b, at, .. } => c.dispatch_indirect(b, at),
            What::Write { .. } => {}
        }
        self.apart.iter().for_each(|i| c.image(i, Access::Storage, Access::All));
    }
    pub fn title(&self) -> String {
        let name = match (&self.what, self.program) {
            (What::Write { shared, .. }, _) => if *shared { "a label" } else { "words" }.to_string(),
            (_, Some(p)) => p.name.replace("a program ", ""),
            _ => "ours".to_string(),
        };
        format!("{} {name}", self.name.as_deref().unwrap_or(""))
    }
}

pub(crate) enum Op {
    Begin(u32),
    /// The same, with rays for its step made ready in front of it, and the step's draw (`rays`).
    BeginRays { pass: u32, n: u32 },
    DrawRays(u32),
    End,
    Pipeline(&'static Planned),
    Raster(u32),
    View(u32),
    Topology(Topology),
    Words { at: u8, n: u8, from: u32 },
    Index(&'static Buffer, u64, bool),
    Draw { count: u32, instances: u32, first: u32, first_instance: u32 },
    DrawIndexed { count: u32, instances: u32, first: u32, first_instance: u32 },
    Indirect { b: &'static Buffer, at: u64, indexed: bool },
    Counted(u32),
    Step(u32),
    Order(Access, Access),
    Carry,
    Other(u32),
    State,
    /// What follows depends on where the camera stands, or doesn't (`Tape::kind`).
    Kind,
}

/// Something a list's programs are given that a frame drawn again needs made anew: what it is (the port's part says), where it lies, how
/// long it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mark {
    pub what: u32,
    pub bytes: u32,
    pub at: u64,
}

struct Counted {
    b: &'static Buffer,
    at: u64,
    n: &'static Buffer,
    n_at: u64,
    most: u32,
}

type Other = Box<dyn Fn(&mut Commands) + Send + Sync>;

/// When a part of a list is done: once, in the frame itself; there and when it is drawn again; only when it is drawn again.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum When {
    Once,
    Both,
    Again,
}
impl When {
    fn of(again: bool) -> When {
        if again { When::Both } else { When::Once }
    }
}

#[derive(Default)]
pub struct Tape {
    pub(crate) ops: Vec<Op>,
    pub(crate) words: Vec<u32>,
    pub(crate) passes: Vec<Begun>,
    pub(crate) rasters: Vec<RasterState>,
    pub(crate) views: Vec<(Viewport, Rect)>,
    /// What takes the place of some of its steps.
    pub(crate) rays: Vec<Arc<Sending>>,
    counted: Vec<Counted>,
    others: Vec<Other>,
    states: Vec<State>,
    /// Where the states stand among the entries.
    cuts: Vec<u32>,
    since: u32,
    pub steps: Vec<Step>,
    /// Where they stand among the entries.
    at: Vec<u32>,
    pub touches: Vec<Touch>,
    /// Other work that may use images or draw: only for drawing's queue.
    drawing: u32,
    /// Where among the entries work begins that a frame drawn again does again, or doesn't: the list's stretches.
    kinds: Vec<(u32, bool)>,
    /// What is done in front of some of them (`in_front`): the entry that begins it; in the frame itself; when it is drawn again.
    front: Vec<(u32, [Other; 2])>,
    pub marks: Vec<Mark>,
    /// What each pass draws to, in order; while frames are kept also what compute steps that make pictures write, and while that is asked
    /// (`Core::learning`) what they look at.
    pub pictures: Vec<Pictures>,
    /// Which of the frame's passes it is, by the game's numbers, if the port's part says so; else -1.
    pub part: i32,
}
/// A pass or a compute step: whether a frame drawn again does it again, the pictures it writes and reads.
#[derive(Default)]
pub struct Pictures {
    pub again: bool,
    pub written: Vec<Arc<Texture>>,
    pub read: Vec<Arc<Texture>>,
    /// The depth target among them is written, not only there. (The game leaves old ones set.)
    pub deep: bool,
    /// It is emptied first.
    pub emptied: bool,
    /// A pass that is done again for the port's part's asking (`Context::repeat`), not for its shape.
    pub asked: bool,
    /// The list's stretch it belongs to, if one had begun.
    stretch: Option<u32>,
}
impl Pictures {
    /// Those it changes.
    pub fn changed(&self) -> impl Iterator<Item = &Arc<Texture>> {
        self.written.iter().filter(|t| self.deep || !t.is_depth())
    }
}

/// Whether draws with it change their depth target.
fn writes_depth(r: &RasterState) -> bool {
    r.depth_write || r.stencil && r.stencil_write != 0
}

impl Tape {
    pub fn is_empty(&self) -> bool {
        self.ops.is_empty()
    }
    /// Empty again, but with its memory.
    pub fn clear(&mut self) {
        self.ops.clear();
        self.words.clear();
        self.passes.clear();
        self.rasters.clear();
        self.views.clear();
        self.counted.clear();
        self.others.clear();
        self.drawing = 0;
        self.states.clear();
        self.cuts.clear();
        self.since = 0;
        self.steps.clear();
        self.at.clear();
        self.touches.clear();
        self.kinds.clear();
        self.front.clear();
        self.marks.clear();
        self.pictures.clear();
        self.rays.clear();
    }
    /// From here on it is work that a frame drawn again does `again`, or that is done once a frame. A list for draws says right after it how
    /// things stand (`state`): there it can be cut.
    pub fn kind(&mut self, again: bool) {
        self.kinds.push((self.ops.len() as u32, again));
        self.ops.push(Op::Kind);
    }
    fn is_again(&self, at: usize) -> bool {
        let i = self.kinds.partition_point(|k| k.0 as usize <= at);
        i > 0 && self.kinds[i - 1].1
    }

    /// How many entries it has.
    pub fn entries_made(&self) -> usize {
        self.ops.len()
    }
    /// Its stretches in order: the number of each (none: what came before the first), whether it is done again, and its pictures.
    pub fn stretches(&self) -> impl Iterator<Item = (Option<usize>, bool, &[Pictures])> {
        let from = |k: usize| self.pictures.partition_point(|p| p.stretch.is_none_or(|s| (s as usize) < k));
        let first = self.pictures.partition_point(|p| p.stretch.is_none());
        std::iter::once((None, false, &self.pictures[..first]))
            .chain(self.kinds.iter().enumerate().map(move |(k, x)| (Some(k), x.1, &self.pictures[from(k)..from(k + 1)])))
    }
    /// In front of one of its stretches (its number) something is done: `once` in the frame itself, `again` when it is drawn again. Both see
    /// to it themselves that they wait for what comes before and are waited for.
    pub fn in_front(&mut self, stretch: usize, once: impl Fn(&mut Commands) + Send + Sync + 'static, again: impl Fn(&mut Commands) + Send + Sync + 'static) {
        let at = self.kinds[stretch].0;
        let i = self.front.partition_point(|f| f.0 <= at);
        self.front.insert(i, (at, [Box::new(once), Box::new(again)]));
    }
    /// A pass or a step that makes pictures, in the stretch under way.
    pub fn note_pictures(&mut self, written: Vec<Arc<Texture>>, read: Vec<Arc<Texture>>) {
        self.pictures.push(Pictures { again: self.kinds.last().is_some_and(|k| k.1), written, read, deep: true, emptied: false, asked: false, stretch: (self.kinds.len() as u32).checked_sub(1) });
    }

    /// `counted`: only for the card to count points: it draws nothing. `asked`: `Pictures::asked`.
    pub fn begin(&mut self, b: Begun, counted: bool, asked: bool) {
        self.ops.push(Op::Begin(self.passes.len() as u32));
        self.note_pictures(if counted { vec![] } else { b.keep.clone() }, vec![]);
        let cleared = b.depth.is_some_and(|(_, d, s, _)| [d, s].iter().any(|l| !matches!(l, Load::Keep)));
        let p = self.pictures.last_mut().unwrap();
        (p.deep, p.emptied, p.asked) = (cleared || self.rasters.last().is_some_and(writes_depth), cleared, asked);
        self.passes.push(b);
    }
    pub fn end(&mut self) {
        self.ops.push(Op::End);
    }
    /// The number of the last pass begun.
    pub fn pass(&self) -> u32 {
        self.passes.len() as u32 - 1
    }
    #[inline]
    pub fn pipeline(&mut self, p: &'static Planned) {
        self.ops.push(Op::Pipeline(p));
    }
    #[inline]
    pub fn raster(&mut self, r: &RasterState) {
        if writes_depth(r) && let Some(p) = self.pictures.last_mut() {
            p.deep = true;
        }
        self.ops.push(Op::Raster(self.rasters.len() as u32));
        self.rasters.push(*r);
    }
    #[inline]
    pub fn view(&mut self, v: Viewport, r: Rect) {
        self.ops.push(Op::View(self.views.len() as u32));
        self.views.push((v, r));
    }
    #[inline]
    pub fn topology(&mut self, t: Topology) {
        self.ops.push(Op::Topology(t));
    }
    #[inline]
    pub fn words(&mut self, at: u32, w: &[u32]) {
        self.ops.push(Op::Words { at: at as u8, n: w.len() as u8, from: self.words.len() as u32 });
        self.words.extend_from_slice(w);
    }
    #[inline]
    pub fn index_buffer(&mut self, b: &'static Buffer, at: u64, wide: bool) {
        self.ops.push(Op::Index(b, at, wide));
    }
    #[inline]
    pub fn draw(&mut self, count: u32, instances: u32, first: u32, first_instance: u32) {
        self.since += 1;
        self.ops.push(Op::Draw { count, instances, first, first_instance });
    }
    #[inline]
    pub fn draw_indexed(&mut self, count: u32, instances: u32, first: u32, first_instance: u32) {
        self.since += 1;
        self.ops.push(Op::DrawIndexed { count, instances, first, first_instance });
    }
    #[inline]
    pub fn draw_indirect(&mut self, b: &'static Buffer, at: u64, indexed: bool) {
        self.since += 1;
        self.ops.push(Op::Indirect { b, at, indexed });
    }
    #[inline]
    pub fn draw_counted(&mut self, b: &'static Buffer, at: u64, n: &'static Buffer, n_at: u64, most: u32) {
        self.since += 1;
        self.ops.push(Op::Counted(self.counted.len() as u32));
        self.counted.push(Counted { b, at, n, n_at, most });
    }
    /// Compute work; `own`: what it touches that its program doesn't say.
    /// What it holds, for deciding where it may run: steps, steps that touch images, passes, other work (copies, uploads).
    pub fn kinds(&self) -> (usize, usize, usize, usize) {
        let images = self.steps.iter().filter(|s| self.touches[s.own.0 as usize..s.own.1 as usize].iter().any(|t| matches!(t, Touch::Image { .. }))).count();
        let passes = self.ops.iter().filter(|o| matches!(o, Op::Begin(_) | Op::BeginRays { .. })).count();
        let other = self.ops.iter().filter(|o| matches!(o, Op::Other(_) | Op::Carry)).count();
        (self.steps.len(), images, passes, other)
    }
    pub fn step(&mut self, mut s: Step, own: &[Touch]) {
        s.own = (self.touches.len() as u32, (self.touches.len() + own.len()) as u32);
        self.touches.extend_from_slice(own);
        self.at.push(self.ops.len() as u32);
        self.ops.push(Op::Step(self.steps.len() as u32));
        self.steps.push(s);
    }
    #[inline]
    pub fn buffers(&mut self, from: Access, to: Access) {
        self.ops.push(Op::Order(from, to));
    }
    #[inline]
    pub fn barriers(&mut self) {
        self.ops.push(Op::Carry);
    }
    /// Anything else.
    pub fn other(&mut self, f: impl Fn(&mut Commands) + Send + Sync + 'static) {
        self.drawing += 1;
        self.other_anywhere(f);
    }
    /// Anything else that only reads and writes buffers: a queue for compute alone may do it.
    pub fn other_anywhere(&mut self, f: impl Fn(&mut Commands) + Send + Sync + 'static) {
        self.ops.push(Op::Other(self.others.len() as u32));
        self.others.push(Box::new(f));
    }
    /// Whether some of its other work is for drawing's queue alone.
    pub fn needs_drawing(&self) -> bool {
        self.drawing > 0
    }

    /// Whether it is time to say how things stand.
    #[inline]
    pub fn due(&self) -> bool {
        self.since >= PIECE
    }
    pub fn state(&mut self, s: State) {
        self.since = 0;
        self.cuts.push(self.ops.len() as u32);
        self.ops.push(Op::State);
        self.states.push(s);
    }

    /// Makes commands of a part of the list, from where `state` stands (none: its beginning).
    fn play(&self, part: Range<usize>, state: Option<u32>, c: &mut Commands, times: &mut Times, core: &Core) {
        let mut raster: Option<RasterState> = None;
        let (mut inside, mut work) = (None, None);
        // (Whether the pipeline in place could be made: draws without one are left out.)
        let mut drawable = true;
        c.blend_constants([0.0; 4]);
        if let Some(s) = state.map(|i| &self.states[i as usize]) {
            if let Some(p) = s.pass {
                self.passes[p as usize].begin(c, true);
                (inside, work) = (Some(p), crate::trail::begin_work(c));
            }
            if let Some(p) = s.pipeline {
                match p.get(core.programs) {
                    Some(p) => c.pipeline(p),
                    None => drawable = false,
                }
            }
            if let Some(r) = &s.raster {
                c.raster(r, None);
                raster = Some(*r);
            }
            if let Some((v, r)) = s.view {
                c.viewports(&[v], &[r]);
            }
            if let Some(t) = s.topology {
                c.topology(t);
            }
            if let Some((b, at, wide)) = s.index {
                c.index_buffer(b, at, wide);
            }
            for half in 0..2 {
                let n = s.known[half] as usize;
                if n > 0 {
                    c.words(half as u32 * 16, &s.words[half * 16..half * 16 + n]);
                }
            }
        }
        let bare = BARE.load(std::sync::atomic::Ordering::Relaxed);
        for op in &self.ops[part] {
            match op {
                Op::Begin(p) => {
                    self.passes[*p as usize].begin(c, false);
                    (inside, work) = (Some(*p), crate::trail::begin_work(c));
                }
                Op::BeginRays { pass, n } => {
                    self.rays[*n as usize].work(core, c);
                    times.note(c, || "rays: triangles sorted".to_string());
                    self.passes[*pass as usize].begin(c, false);
                    (inside, work) = (Some(*pass), crate::trail::begin_work(c));
                }
                Op::End => {
                    crate::trail::end_work(c, work.take(), || self.title(inside));
                    c.end();
                    times.note(c, || self.title(inside));
                    inside = None;
                }
                Op::Pipeline(p) => match p.get(core.programs) {
                    Some(p) => {
                        c.pipeline(p);
                        drawable = true;
                    }
                    None => drawable = false,
                },
                Op::Raster(r) => {
                    let r = &self.rasters[*r as usize];
                    c.raster(r, raster.as_ref());
                    raster = Some(*r);
                }
                Op::View(v) => {
                    let (v, r) = self.views[*v as usize];
                    c.viewports(&[v], &[r]);
                }
                Op::Topology(t) => c.topology(*t),
                Op::Words { at, n, from } => c.words(*at as u32, &self.words[*from as usize..*from as usize + *n as usize]),
                Op::Index(b, at, wide) => c.index_buffer(b, *at, *wide),
                Op::Draw { .. } | Op::DrawIndexed { .. } | Op::Indirect { .. } | Op::Counted(_) if !drawable => {}
                Op::DrawRays(n) => self.rays[*n as usize].draw(core, c),
                Op::Draw { count, instances, first, first_instance } => c.draw(*count, if bare { 0 } else { *instances }, *first, *first_instance),
                Op::DrawIndexed { count, instances, first, first_instance } => c.draw_indexed(*count, if bare { 0 } else { *instances }, *first, 0, *first_instance),
                Op::Indirect { b, at, indexed } => c.draw_indirect(b, *at, *indexed, 1, 0),
                Op::Counted(i) => {
                    let d = &self.counted[*i as usize];
                    c.draw_counted(d.b, d.at, d.n, d.n_at, d.most, 20);
                }
                Op::Step(i) => {
                    self.steps[*i as usize].play(c, &mut 0, core);
                    times.note(c, || self.steps[*i as usize].title());
                }
                Op::Order(a, b) => c.buffers(*a, *b),
                Op::Carry => c.barriers(),
                Op::Other(i) => {
                    (self.others[*i as usize])(c);
                    if inside.is_none() {
                        raster = None;
                    }
                }
                Op::State | Op::Kind => {}
            }
        }
        // The pass goes on in the next list of commands.
        if inside.is_some() {
            crate::trail::end_work(c, work.take(), || self.title(inside));
            c.end();
            times.note(c, || format!("{}, its first part", self.title(inside)));
            c.buffers(Access::Color, Access::Color);
            c.buffers(Access::Depth, Access::Depth);
        }
    }
    fn title(&self, pass: Option<u32>) -> String {
        let l: Vec<&str> = pass.map(|p| self.passes[p as usize].keep.iter().map(|t| t.name.as_str()).collect()).unwrap_or_default();
        // (By the engine's own number of the pass it belongs to.)
        format!("{:2}: pass to {}", self.part, l.join(" "))
    }
}

/// What one thread makes commands of: entries of a list from a state on, or steps of a run in their new order.
enum Part {
    Entries(usize, Range<usize>, Option<u32>),
    Steps(usize, Range<usize>),
    /// What is done in front of one of a list's stretches: by its place among those, in the frame itself (0) or when it is drawn again (1).
    Front(usize, usize, usize),
}

/// Compute work in its new order.
fn play_run(lists: &[Tape], r: &Run, part: Range<usize>, c: &mut Commands, times: &mut Times, core: &Core) {
    let l = &r.placed;
    if part.start == 0 {
        c.buffers(Access::All, Access::Compute);
    }
    let (mut level, mut last, mut first) = (l[part.start.saturating_sub(1)].2, 0, part.start);
    let title = |part: Range<usize>| {
        let mut n: Vec<(String, u32)> = vec![];
        for &(t, s, _) in &l[part] {
            let x = lists[t as usize].steps[s as usize].title();
            match n.iter_mut().find(|n| n.0 == x) {
                Some(n) => n.1 += 1,
                None => n.push((x, 1)),
            }
        }
        n.iter().map(|n| if n.1 > 1 { format!("{} x {}", n.1, n.0) } else { n.0.clone() }).collect::<Vec<_>>().join(", ")
    };
    let alone = times.alone();
    for i in part.clone() {
        let (t, s, on) = l[i];
        if on != level || alone && i > first && lists[t as usize].steps[s as usize].place() != lists[l[i - 1].0 as usize].steps[l[i - 1].1 as usize].place() {
            times.note(c, || format!("level {level}: {}", title(first..i)));
            (level, first) = (on, i);
            c.buffers(Access::Compute, Access::Compute);
        }
        lists[t as usize].steps[s as usize].play(c, &mut last, core);
    }
    times.note(c, || format!("level {level}: {}", title(first..part.end)));
    if part.end == l.len() {
        c.buffers(Access::Compute, Access::All);
    }
}

/// For tests: every draw is told the card, with nothing in it. What a frame costs the processor then shows even while other programs keep the card busy.
pub static BARE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// Microseconds spent putting compute work in order and making commands, and after a frame's last list, since this was last asked.
pub static BUILT: [std::sync::atomic::AtomicU32; 3] = [const { std::sync::atomic::AtomicU32::new(0) }; 3];

/// Entries per thread's share (`PORT_SHARE` for trying others).
fn share_size() -> usize {
    static N: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *N.get_or_init(|| std::env::var("PORT_SHARE").ok().and_then(|v| v.parse().ok()).unwrap_or(SHARE))
}

/// Whether compute work is put into a new order (`PORT_ORDER=0`: as the game has it).
fn ordering() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("PORT_ORDER").map_or(true, |v| v != "0"))
}

/// A frame's commands, made as its lists come: what is whole is made at once, on several threads; compute work that may go on in
/// the next list waits for it. So after the flip only the last lists are left to make.
#[derive(Default)]
pub struct Frame {
    lists: Vec<Tape>,
    parts: Vec<(Part, When)>,
    runs: Vec<Run>,
    /// Runs put in order, parts made into commands so far.
    ordered: usize,
    made_parts: usize,
    /// Whether the last run may go on in the next list, and how many of the game's waits it has seen.
    open: bool,
    epoch: u32,
    /// Steps of the frame put in order so far, steps, levels, and steps that may write more than is known.
    counts: [u32; 4],
    made: Vec<(Submission, Times)>,
    /// What is made again is recorded so that it can be handed in more than once, apart from the rest.
    pub kept: bool,
    /// When each of what was made is done.
    when: Vec<When>,
    /// Entries handed over since commands were last made.
    waiting: usize,
    /// Recorded for the second queue, beside drawing (`gpu::Gpu::submit_beside`).
    pub beside: bool,
    /// What rays may meet, while some take the place of its steps (`rays`).
    casts: Casts,
}

/// Entries that are worth making commands of before the frame's end: enough for every thread of the crew.
const BATCH: usize = 8 * SHARE;

impl Frame {
    /// A recording for the queue these lists go to.
    pub(crate) fn commands(&self, core: &Core) -> Result<Commands, String> {
        if self.beside { core.g.commands_beside() } else { core.g.commands() }
    }
    /// A list handed over.
    pub fn add(&mut self, core: &'static Core, mut l: Tape) {
        self.waiting += l.ops.len();
        if core.rays.on() && !self.beside {
            core.rays.look(core, &mut l, &mut self.casts);
        }
        self.scan(l);
        if self.waiting >= BATCH {
            self.waiting = 0;
            self.make(core, false);
        }
    }

    fn scan(&mut self, l: Tape) {
        let t = self.lists.len();
        let wait = |o: &Op| matches!(o, Op::Order(..));
        let mut from = 0;
        for (k, &at) in l.at.iter().enumerate().filter(|_| ordering()) {
            let between = &l.ops[from..at as usize];
            let again = When::of(l.is_again(at as usize));
            if self.open && self.parts.last().is_some_and(|p| p.1 == again) && between.iter().all(|o| wait(o) || matches!(o, Op::Carry)) {
                self.epoch += between.iter().any(wait) as u32;
            } else {
                l.entries(t, from..at as usize, &mut self.parts);
                self.parts.push((Part::Steps(self.runs.len(), 0..0), again));
                self.runs.push(Run::default());
                (self.open, self.epoch) = (true, 0);
            }
            self.runs.last_mut().unwrap().steps.push((t as u32, k as u32, self.epoch));
            from = at as usize + 1;
        }
        let rest = &l.ops[from..];
        if self.open && rest.iter().all(|o| wait(o) || matches!(o, Op::Carry)) {
            self.epoch += rest.iter().any(wait) as u32;
        } else {
            l.entries(t, from..l.ops.len(), &mut self.parts);
            self.open = false;
        }
        self.lists.push(l);
    }

    /// Puts what is whole in order and makes its commands; `last`: all of it.
    fn make(&mut self, core: &Core, last: bool) {
        let closed = self.runs.len() - (self.open && !last) as usize;
        if closed > self.ordered {
            let t = std::time::Instant::now();
            let c = order::order(core, &core.crew, &self.lists, &mut self.runs[self.ordered..closed], self.counts[0]);
            (0..4).for_each(|i| self.counts[i] += c[i]);
            self.ordered = closed;
            BUILT[0].fetch_add(t.elapsed().as_micros() as u32, std::sync::atomic::Ordering::Relaxed);
        }
        let end = self.parts.len() - (self.open && !last) as usize;
        if end <= self.made_parts {
            return;
        }
        let t = std::time::Instant::now();
        let (lists, runs) = (&self.lists, &self.runs);
        // Shares of about the same size.
        let mut shares: Vec<(Vec<Part>, When)> = vec![];
        let mut room = 0usize;
        for (p, when) in &self.parts[self.made_parts..end] {
            let when = match when {
                When::Both if !self.kept => When::Once,
                When::Again if !self.kept => continue,
                w => *w,
            };
            if shares.last().is_some_and(|s| s.1 != when) {
                room = 0;
            }
            // (A step counts as three entries.)
            let (mut from, end, weight) = match p {
                Part::Entries(_, r, _) => (r.start, r.end, 1),
                Part::Steps(r, _) => (0, runs[*r].placed.len(), 3),
                Part::Front(..) => (0, 1, 1),
            };
            while from < end {
                if room == 0 {
                    shares.push((vec![], when));
                    room = share_size();
                }
                let s = &mut shares.last_mut().unwrap().0;
                match p {
                    Part::Entries(t, r, state) => {
                        // (Parts of one list that follow each other stay one part.)
                        match s.last_mut() {
                            Some(Part::Entries(t0, r0, _)) if t0 == t && r0.end == r.start => r0.end = r.end,
                            _ => s.push(Part::Entries(*t, r.clone(), *state)),
                        }
                        room = room.saturating_sub(end - from);
                        from = end;
                    }
                    Part::Steps(r, _) => {
                        let n = room.div_ceil(weight).min(end - from);
                        s.push(Part::Steps(*r, from..from + n));
                        room = room.saturating_sub(n * weight);
                        from += n;
                    }
                    Part::Front(t, i, which) => {
                        s.push(Part::Front(*t, *i, *which));
                        room -= 1;
                        from = end;
                    }
                }
            }
        }
        self.made_parts = end;
        let first = self.made.is_empty();
        let made: Vec<parking_lot::Mutex<Option<(Submission, Times)>>> = shares.iter().map(|_| Default::default()).collect();
        core.crew.run(shares.len(), &|i| match if shares[i].1 != When::Once { core.g.commands_again() } else { self.commands(core) } {
            Ok(mut c) => {
                // (The frame itself doesn't hand in what is only for drawing it again: no times of that.)
                let mut times = if shares[i].1 == When::Again { Times::default() } else { trail::times() };
                if i == 0 && first {
                    times.edge(&mut c, || "what came before".to_string());
                }
                for p in &shares[i].0 {
                    match p {
                        Part::Entries(t, r, state) => lists[*t].play(r.clone(), *state, &mut c, &mut times, core),
                        Part::Steps(r, steps) => play_run(lists, &runs[*r], steps.clone(), &mut c, &mut times, core),
                        Part::Front(t, i, which) => {
                            (lists[*t].front[*i].1[*which])(&mut c);
                            times.note(&mut c, || "a picture kept as it is".to_string());
                        }
                    }
                }
                *made[i].lock() = Some((c.finish(), times));
            }
            Err(e) => gpu::say(2, &format!("a list can't be recorded: {e}")),
        });
        for (m, s) in made.into_iter().zip(&shares) {
            if let Some(m) = m.into_inner() {
                self.made.push(m);
                self.when.push(s.1);
            }
        }
        BUILT[1].fetch_add(t.elapsed().as_micros() as u32, std::sync::atomic::Ordering::Relaxed);
    }

    /// The frame's last list has come: its commands, in order, and the lists (for their memory).
    /// Where it is kept, also what a frame drawn again hands in once more, each with whether something was left out right before it.
    pub fn finish(mut self, core: &'static Core, last: Option<Tape>) -> (Vec<Submission>, Vec<Tape>, Vec<(Submission, bool)>) {
        let t = std::time::Instant::now();
        if let Some(mut l) = last {
            if core.rays.on() && !self.beside {
                core.rays.look(core, &mut l, &mut self.casts);
            }
            self.scan(l);
        }
        self.make(core, true);
        order::frame_over(core, self.counts);
        // (Where the frame's work ends on the card, for `trail`'s times.)
        let mut times = trail::times();
        if times.wanted() {
            if let Ok(mut c) = self.commands(core) {
                times.edge(&mut c, || "the frame".to_string());
                self.made.push((c.finish(), times));
            }
        }
        let (l, times): (Vec<_>, Vec<_>) = self.made.into_iter().unzip();
        trail::keep(times);
        let (mut out, mut again) = (Vec::with_capacity(l.len()), Vec::new());
        let mut gap = true;
        for (s, w) in l.into_iter().zip(self.when.into_iter().chain(std::iter::repeat(When::Once))) {
            if w != When::Once {
                again.push((s.clone(), gap));
            }
            gap = w == When::Once;
            if w != When::Again {
                out.push(s);
            }
        }
        BUILT[2].fetch_add(t.elapsed().as_micros() as u32, std::sync::atomic::Ordering::Relaxed);
        (out, self.lists, again)
    }
}

impl Tape {
    /// Entries as parts, cut where the list says how things stand. (Nothing the card was told before them counts for them.)
    fn entries(&self, t: usize, r: Range<usize>, out: &mut Vec<(Part, When)>) {
        let (mut from, mut state) = (r.start, None);
        let first = self.cuts.partition_point(|c| (*c as usize) < r.start);
        for (i, c) in self.cuts.iter().enumerate().skip(first) {
            let c = *c as usize;
            if c >= r.end {
                break;
            }
            if c > from {
                out.push((Part::Entries(t, from..c, state), When::of(self.is_again(from))));
            }
            // (A stretch's own entry is the one before the cut.)
            for (i, _) in self.front.iter().enumerate().filter(|f| f.1.0 as usize + 1 == c) {
                out.extend([(Part::Front(t, i, 0), When::Once), (Part::Front(t, i, 1), When::Again)]);
            }
            (from, state) = (c, Some(i as u32));
        }
        if r.end > from {
            out.push((Part::Entries(t, from..r.end, state), When::of(self.is_again(from))));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A list with a pass's worth of work in each of its stretches.
    fn list(kinds: &[bool]) -> Tape {
        let mut t = Tape::default();
        for again in kinds {
            t.kind(*again);
            t.state(State::default());
            t.note_pictures(vec![], vec![]);
            t.draw(3, 1, 0, 0);
        }
        t
    }

    #[test]
    fn stretches_have_their_own_pictures() {
        let mut t = list(&[false, true, false]);
        t.note_pictures(vec![], vec![]);
        let l: Vec<_> = t.stretches().map(|(k, again, p)| (k, again, p.len())).collect();
        assert_eq!(l, [(None, false, 0), (Some(0), false, 1), (Some(1), true, 1), (Some(2), false, 2)]);
        let mut t = Tape::default();
        t.note_pictures(vec![], vec![]);
        assert_eq!(t.stretches().map(|x| x.2.len()).collect::<Vec<_>>(), [1]);
    }

    #[test]
    fn what_is_in_front_of_a_stretch_comes_behind_the_one_before() {
        let mut t = list(&[false, true, false, true]);
        t.in_front(3, |_| {}, |_| {});
        t.in_front(1, |_| {}, |_| {});
        let mut out = vec![];
        t.entries(0, 0..t.ops.len(), &mut out);
        let l: Vec<_> = out.iter().map(|(p, w)| (matches!(p, Part::Front(..)), if let Part::Front(_, i, which) = p { i * 2 + which } else { 0 }, *w)).collect();
        use When::*;
        // (A stretch's first entry still goes with the one before it: it does nothing.)
        let entries = |w| (false, 0, w);
        assert_eq!(
            l,
            [
                entries(Once),
                entries(Once),
                (true, 0, Once),
                (true, 1, Again),
                entries(Both),
                entries(Once),
                (true, 2, Once),
                (true, 3, Again),
                entries(Both),
            ]
        );
    }
}
