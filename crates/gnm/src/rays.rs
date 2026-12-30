//! Rays in the place of some of a frame's steps: how open each point is, whether the sun sees it, asked of the triangles the frame has drawn.
//!
//! Whoever knows the game names a step by its pixel program (`Places`) and gives the program that sends rays instead. Where the step comes, what it is about is run
//! once more as compute by its own vertex programs (`shaders::Variant::corners`): what bends, sways or stands there many times is where it is in the picture,
//! or on the map. Those triangles are sorted for rays, anew for each frame, and the step's pixels ask them. Everything else about the step stays: where it
//! draws, what it is given, how it is mixed.
//!
//! It is found as a frame's lists come in, and put into them in the step's place. All of it goes by address and keeps nothing: a list that is played again for a
//! picture between two frames does it again for that picture's camera.
//! (After the owner's First Light port, `crates/draw/src/rays.rs`, 143a4ae.)

use crate::Core;
use crate::programs::{Planned, Program};
use crate::tape::{Op, Tape};
use gpu::{Access, Buffer, Commands, Format, Gpu, IDENTITY, Image, ImageDesc, ImageKind, Load, Pass, Pipeline, RasterState, Rect, Slots, Topology, Tree, Triangles, View, ViewDesc, ViewKind, Viewport, place, usage};
use parking_lot::Mutex;
use shaders::{CORNER_FROM, CORNER_LANES};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};

/// What a step is given, as far as its rays need it.
pub struct Given {
    /// The number of the image whose draws the rays meet.
    pub meets: u32,
    /// What the program is told behind the tree's address, how many rays, and the number of the map of what has holes (`NONE`: there is none).
    pub words: Vec<u32>,
}
/// The steps whose place they take.
pub struct Places {
    /// Their pixel programs, by the hashes of their code.
    pub steps: &'static [u64],
    /// The image is a depth map: the rays meet all that was drawn into it since it was cleared, where that stands on the map, which looks straight along one axis;
    /// what has holes isn't there, but drawn into a map of its own, for the program to look at as the step looked at the whole one. Else a picture: all that was
    /// drawn into it before, where that stands in the picture.
    pub on_map: bool,
    /// So many of a frame's steps at most, the first ones that come; the others stay the game's.
    pub most: usize,
    /// The program that sends them, in the place of the step's own; its words stand where a pixel program's registers do.
    pub program: &'static [u8],
    pub rays: u32,
    /// Reads from the step's own registers what the program needs.
    pub given: fn(&Core, &[u32]) -> Option<Given>,
}
pub const NONE: u32 = u32::MAX;
/// Two kinds at most: how open things are, and what the sun sees.
pub const KINDS: usize = 2;

struct Kind {
    places: Places,
    module: Option<gpu::Module>,
    /// Its pipelines, by the steps' own.
    made: Vec<(*const Planned, Arc<Pipeline>)>,
}
// SAFETY: a step's pipeline is only compared by where it lies.
unsafe impl Send for Kind {}

/// What is kept from one frame to the next for one of a frame's steps.
#[derive(Default)]
struct Room {
    corners: Option<Arc<Buffer>>,
    tree: Option<Arc<Tree>>,
    top: Option<Arc<Tree>>,
}
/// A depth map of the port's own, and its entry in the card's table.
struct OwnMap {
    view: View,
    image: Image,
    slots: Slots,
    _look: View,
    /// Nobody has used it yet.
    new: AtomicBool,
}
#[derive(Default)]
struct Kept {
    kinds: [Option<Kind>; KINDS],
    rooms: Vec<Room>,
    work: Option<Arc<Buffer>>,
    places: Option<Arc<Buffer>>,
    holes: Option<Arc<OwnMap>>,
}
/// Whether steps are looked for, what is kept, and for the log, all of the frames since it was asked: for each of a frame's steps triangles, draws and how often it
/// came; and draws whose program wasn't made yet.
#[derive(Default)]
pub struct Rays {
    on: AtomicBool,
    kept: Mutex<Kept>,
    counts: [[AtomicU32; 3]; STEPS],
    late: AtomicU32,
}

/// One of the frame's draws, to be run for its corners; or, with holes, to be drawn once more.
#[derive(Clone)]
struct Cast {
    pipeline: &'static Planned,
    words: [u32; 32],
    /// Its indices (none: its corners as they come), and whether they have 32 bits.
    index: Option<(&'static Buffer, u64, bool)>,
    count: u32,
    instances: u32,
    first: u32,
    first_instance: u32,
    raster: Option<RasterState>,
    view: Option<(Viewport, Rect)>,
    topology: Topology,
    holes: bool,
}
/// The same, ready to run: its program, and its first corner's place among all.
struct Run {
    program: &'static Pipeline,
    words: [u32; 16],
    indices: u64,
    bits: u32,
    each: u32,
    instances: u32,
    first: u32,
}
/// What a frame has drawn so far, as far as a step may ask about it. (Images by where they lie.)
#[derive(Default)]
pub struct Casts {
    /// Into colours, each with its targets.
    drawn: Vec<([usize; 8], Cast)>,
    /// Into depth maps since each was cleared.
    maps: Vec<(usize, Vec<Cast>)>,
    steps: usize,
    /// How many of each kind's steps have come.
    came: [usize; KINDS],
}
/// What takes the place of one step.
pub struct Sending {
    runs: Vec<Run>,
    /// Corners that nothing shines through, and behind them those of things with holes.
    whole: u32,
    holed: u32,
    /// Draws that go into the map of what has holes.
    holes: Vec<Cast>,
    map: Option<Arc<OwnMap>>,
    /// It is the first that draws into that map.
    fresh: AtomicBool,
    corners: Arc<Buffer>,
    work: (Arc<Buffer>, u64),
    places: Arc<Buffer>,
    place: u64,
    tree: Arc<Tree>,
    top: Arc<Tree>,
    pipeline: Arc<Pipeline>,
    words: Vec<u32>,
    /// The step's own, for whatever else its pass draws.
    own: (&'static Planned, [u32; 16]),
}
/// More corners than this aren't sorted for one step (what comes after them is left out).
const MOST: u32 = 24 << 20;
/// Steps a frame has at most, and the bytes of a place in a top tree.
const STEPS: usize = 8;
const PLACE: u64 = 64;
/// How many groups one run may have.
const GROUPS: u32 = 65535;

impl Rays {
    /// Rays in the place of some of the frame's steps from the next frame on (`which` of the `KINDS`); None: the steps themselves again.
    pub fn send(&self, g: &'static Gpu, which: usize, places: Option<Places>) -> Result<(), String> {
        if places.is_some() && !g.caps.rays {
            return Err("the graphics card or its driver has no ray tracing".into());
        }
        let mut k = self.kept.lock();
        k.kinds[which] = match places {
            Some(p) => {
                let words: Vec<u32> = p.program.as_chunks::<4>().0.iter().map(|b| u32::from_le_bytes(*b)).collect();
                Some(Kind { module: Some(g.module(&words)?), places: p, made: Vec::new() })
            }
            None => None,
        };
        let any = k.kinds.iter().any(Option::is_some);
        self.on.store(any, Relaxed);
        if !any {
            *k = Kept::default();
        }
        Ok(())
    }
    #[inline]
    pub fn on(&self) -> bool {
        self.on.load(Relaxed)
    }
    /// For the log: of each of a frame's steps how many triangles its rays could meet and how many draws those came from, in the middle of the frames since this was
    /// last asked; and how many draws' programs weren't made yet.
    pub fn met(&self) -> (Vec<(u32, u32)>, u32) {
        let l = self.counts.iter().map(|c| c.each_ref().map(|c| c.swap(0, Relaxed))).filter(|c| c[2] > 0).map(|c| (c[0] / c[2], c[1] / c[2])).collect();
        (l, self.late.swap(0, Relaxed))
    }

    /// Goes through a list as it comes in: notes what it draws, and puts rays in the place of the steps it has.
    pub fn look(&self, core: &'static Core, l: &mut Tape, casts: &mut Casts) {
        let mut kept = self.kept.lock();
        let (mut words, mut index, mut raster, mut view, mut topology) = ([0u32; 32], None, None, None, Topology::Triangles);
        let (mut pipeline, mut pass): (Option<&'static Planned>, Option<(usize, usize)>) = (None, None);
        for i in 0..l.ops.len() {
            match &l.ops[i] {
                Op::Begin(p) => {
                    let p = *p as usize;
                    pass = Some((i, p));
                    let b = &l.passes[p];
                    if let (true, Some((_, load, ..)), Some(t)) = (b.colors.iter().all(Option::is_none), &b.depth, b.keep.last())
                        && !matches!(load, Load::Keep)
                    {
                        let image = Arc::as_ptr(&t.image) as usize;
                        casts.maps.retain(|m| m.0 != image);
                    }
                }
                Op::End => pass = None,
                Op::Pipeline(p) => pipeline = Some(*p),
                Op::Raster(r) => raster = Some(l.rasters[*r as usize]),
                Op::View(v) => view = Some(l.views[*v as usize]),
                Op::Topology(t) => topology = *t,
                Op::Words { at, n, from } => words[*at as usize..*at as usize + *n as usize].copy_from_slice(&l.words[*from as usize..*from as usize + *n as usize]),
                Op::Index(b, at, wide) => index = Some((*b, *at, *wide)),
                Op::Draw { count, instances, first, first_instance } | Op::DrawIndexed { count, instances, first, first_instance } => {
                    let (Some((begun, p)), Some(planned)) = (pass, pipeline) else { continue };
                    let indexed = matches!(l.ops[i], Op::DrawIndexed { .. });
                    let (count, instances, first, first_instance) = (*count, *instances, *first, *first_instance);
                    if !indexed && count == 3 && casts.steps < STEPS && let Some(kind) = planned.pixel().and_then(|x| kept.kinds.iter().position(|k| k.as_ref().is_some_and(|k| k.places.steps.contains(&x.code)))) {
                        casts.came[kind] += 1;
                        if casts.came[kind] > kept.kinds[kind].as_ref().map_or(0, |k| k.places.most) {
                            continue;
                        }
                        if let Some(s) = kept.sending(core, self, kind, planned, &words, casts) {
                            let n = l.rays.len() as u32;
                            l.rays.push(s);
                            l.ops[begun] = Op::BeginRays { pass: p as u32, n };
                            l.ops[i] = Op::DrawRays(n);
                        }
                        continue;
                    }
                    if !raster.is_some_and(|r: RasterState| r.depth_test && r.depth_write) {
                        continue;
                    }
                    let b = &l.passes[p];
                    let holes = planned.pixel().is_some_and(|x| x.source.leaves_out());
                    let c = Cast { pipeline: planned, words, index: index.filter(|_| indexed), count, instances, first, first_instance, raster, view, topology, holes };
                    if b.colors.iter().any(Option::is_some) {
                        // (Its colours come first among what the pass keeps, its depth last.)
                        let n = b.colors.iter().flatten().count();
                        let mut to = [0; 8];
                        b.keep.iter().take(n).zip(&mut to).for_each(|(t, x)| *x = Arc::as_ptr(&t.image) as usize);
                        casts.drawn.push((to, c));
                    } else if let Some(t) = b.keep.last() {
                        let image = Arc::as_ptr(&t.image) as usize;
                        match casts.maps.iter_mut().find(|m| m.0 == image) {
                            Some(m) => m.1.push(c),
                            None => casts.maps.push((image, vec![c])),
                        }
                    }
                }
                _ => {}
            }
        }
    }
}

impl Kept {
    /// One step's: its draws' corners get their places, its trees are there. None: it stays as it is.
    fn sending(&mut self, core: &'static Core, rays: &Rays, kind: usize, step: &'static Planned, words: &[u32; 32], casts: &mut Casts) -> Option<Arc<Sending>> {
        let g = core.g;
        let said = |e: String| gpu::say(1, &e);
        let places = &self.kinds[kind].as_ref()?.places;
        let (on_map, number) = (places.on_map, casts.steps);
        let given = (places.given)(core, &words[16..])?;
        let meets = core.textures.whose(given.meets) as usize;
        if meets == 0 {
            return None;
        }
        let draws: Vec<Cast> = if on_map {
            let i = casts.maps.iter().position(|m| m.0 == meets)?;
            casts.maps.swap_remove(i).1
        } else {
            casts.drawn.iter().filter(|d| d.0.contains(&meets)).map(|d| d.1.clone()).collect()
        };
        let (mut whole, mut holed, mut holes, mut next, mut late) = (Vec::new(), Vec::new(), Vec::new(), 0u32, 0);
        for c in draws {
            if on_map && c.holes {
                holes.push(c);
                continue;
            }
            if c.topology != Topology::Triangles || c.count < 3 || c.instances == 0 {
                continue;
            }
            let Some(program) = core.programs.corners(c.pipeline.vertex()) else {
                late += 1;
                continue;
            };
            let (indices, wide) = c.index.map_or((0, false), |(b, at, wide)| (b.address + at + c.first as u64 * if wide { 4 } else { 2 }, wide));
            let r = Run { program, words: c.words[..16].try_into().unwrap(), indices, bits: wide as u32 | (on_map as u32) << 1, each: c.count / 3 * 3, instances: c.instances, first: 0 };
            if c.holes { &mut holed } else { &mut whole }.push(r);
        }
        let mut give = |l: &mut Vec<Run>| {
            let from = next;
            l.retain_mut(|c| {
                let n = c.each as u64 * c.instances as u64;
                let fits = next as u64 + n <= MOST as u64;
                if fits {
                    c.first = next;
                    next += n as u32;
                }
                fits
            });
            next - from
        };
        let (a, b) = (give(&mut whole), give(&mut holed));
        whole.append(&mut holed);
        for (c, n) in rays.counts[number].iter().zip([(a + b) / 3, whole.len() as u32, 1]) {
            c.fetch_add(n, Relaxed);
        }
        rays.late.fetch_add(late, Relaxed);
        // Trees and memory to work in, larger where this frame needs more than any before it.
        while self.rooms.len() <= number {
            self.rooms.push(Room::default());
        }
        let room = &mut self.rooms[number];
        let corners = grown(g, &mut room.corners, next as u64 * 12)?;
        let need = g.size_of(&triangles(0, a, b));
        if room.tree.as_ref().is_none_or(|t| t.size < need.tree) {
            room.tree = Some(Arc::new(g.tree(need.tree + need.tree / 2, false).map_err(said).ok()?));
        }
        if room.top.is_none() {
            room.top = Some(Arc::new(g.tree(g.size_of_top(1).tree, true).map_err(said).ok()?));
        }
        let (tree, top) = (room.tree.clone()?, room.top.clone()?);
        let align = g.caps.scratch_align;
        let work = grown(g, &mut self.work, need.scratch.max(g.size_of_top(1).scratch) + align)?;
        let at = work.address.next_multiple_of(align);
        let place = grown(g, &mut self.places, STEPS as u64 * PLACE)?;
        // The map of what has holes.
        let mut map = None;
        if !holes.is_empty() {
            let t = core.textures.by_number(given.meets)?.0;
            let size = (t.image.desc.width, t.image.desc.height);
            if self.holes.as_ref().is_none_or(|h| (h.image.desc.width, h.image.desc.height) != size) {
                self.holes = Some(Arc::new(OwnMap::new(g, size, t.format).map_err(said).ok()?));
            }
            map = self.holes.clone();
        }
        let kind = self.kinds[kind].as_mut()?;
        let pipeline = match kind.made.iter().find(|x| std::ptr::eq(x.0, step)) {
            Some(x) => x.1.clone(),
            None => {
                let p = Arc::new(core.programs.with_pixel(step, kind.module.as_ref()?).map_err(said).ok()?);
                gpu::say(0, &format!("rays in the place of {:016x} behind {:016x}", step.pixel().map_or(0, |x| x.hash), step.vertex().hash));
                kind.made.push((step, p.clone()));
                p
            }
        };
        casts.steps += 1;
        let mut w = vec![top.address as u32, (top.address >> 32) as u32, kind.places.rays, map.as_ref().map_or(NONE, |m| m.slots.first)];
        w.extend(given.words);
        let own = (step, words[16..].try_into().unwrap());
        // (Steps are planned in the frame's order and recorded by several threads at once: the first in order gives a new map its first state, whoever records first.)
        let fresh = AtomicBool::new(map.as_ref().is_some_and(|m| m.new.swap(false, Relaxed)));
        Some(Arc::new(Sending { runs: whole, whole: a, holed: b, holes, map, fresh, corners, work: (work, at), places: place, place: number as u64 * PLACE, tree, top, pipeline, words: w, own }))
    }
}
/// Memory that is as large as it has to be.
fn grown(g: &'static Gpu, b: &mut Option<Arc<Buffer>>, n: u64) -> Option<Arc<Buffer>> {
    if b.as_ref().is_none_or(|b| b.size < n) {
        *b = Some(Arc::new(g.buffer((n + n / 2).max(1 << 16)).map_err(|e| gpu::say(1, &e)).ok()?));
    }
    b.clone()
}
/// The two kinds, in memory one behind the other.
fn triangles(from: u64, whole: u32, holed: u32) -> [Triangles; 2] {
    [Triangles { corners: from, count: whole / 3, opaque: true }, Triangles { corners: from + whole as u64 * 12, count: holed / 3, opaque: false }]
}

impl OwnMap {
    fn new(g: &'static Gpu, (width, height): (u32, u32), format: Format) -> Result<OwnMap, String> {
        let image = g.image(&ImageDesc { kind: ImageKind::D2, format, width, height, depth: 1, layers: 1, mips: 1, samples: 1, usage: usage::SAMPLED | usage::DEPTH, cube: false })?;
        let one = |usage: u32| ViewDesc { kind: ViewKind::D2, format, mip: 0, mips: 1, layer: 0, layers: 1, stencil: false, swizzle: IDENTITY, usage };
        let (view, look, slots) = (g.view(&image, &one(usage::DEPTH))?, g.view(&image, &one(usage::SAMPLED))?, g.slots(1)?);
        g.put(&[(slots.first, &look, false)]);
        Ok(OwnMap { view, image, slots, _look: look, new: AtomicBool::new(true) })
    }
}

impl Sending {
    /// In front of the step's pass: what it is about is run and sorted.
    pub(crate) fn work(&self, core: &Core, c: &mut Commands) {
        // (All that was drawn and run before is done, and the frame before this one with the same memory.)
        c.buffers(Access::All, Access::All);
        if let Some(m) = &self.map {
            if self.fresh.swap(false, Relaxed) {
                c.image(&m.image, Access::Nothing, Access::Depth);
            }
            self.draw_holes(core, c, m);
        }
        c.barriers();
        c.write_buffer(&self.places, self.place, &place(self.tree.address));
        let mut last = None;
        for t in &self.runs {
            if last != Some(t.program as *const Pipeline) {
                last = Some(t.program as *const Pipeline);
                c.pipeline(t.program);
            }
            c.words(0, &t.words);
            let (n, to) = (t.each * t.instances, self.corners.address + t.first as u64 * 12);
            let mut from = 0;
            while from < n {
                c.words(CORNER_FROM, &[t.indices as u32, (t.indices >> 32) as u32, t.bits, t.each, n, from, to as u32, (to >> 32) as u32]);
                let groups = (n - from).div_ceil(CORNER_LANES).min(GROUPS);
                c.dispatch(groups, 1, 1);
                from += groups * CORNER_LANES;
            }
        }
        c.buffers(Access::Storage, Access::Build);
        c.buffers(Access::CopyTo, Access::Build);
        c.barriers();
        c.build(&self.tree, &triangles(self.corners.address, self.whole, self.holed), self.work.1);
        c.buffers(Access::Build, Access::Build);
        c.barriers();
        c.build_top(&self.top, self.places.address + self.place, 1, self.work.1);
        c.buffers(Access::Build, Access::Trace);
        c.barriers();
        let _ = &self.work.0;
    }
    /// Draws once more what has holes, into a map of its own, which is empty at first.
    fn draw_holes(&self, core: &Core, c: &mut Commands, m: &OwnMap) {
        let (width, height) = (m.image.desc.width, m.image.desc.height);
        // (Far is what the game clears its maps to: whatever it is drawn with takes the place of that.)
        let far = if self.holes.iter().filter_map(|h| h.raster).any(|r| matches!(r.depth_compare, gpu::Compare::Greater | gpu::Compare::GreaterEqual)) { 0.0 } else { 1.0 };
        c.begin(&Pass { colors: [const { None }; 8], depth: Some((&m.view, Load::Clear([far, 0.0, 0.0, 0.0]), Load::Clear([0.0; 4]), false)), width, height, layers: 1 });
        c.blend_constants([0.0; 4]);
        let mut raster: Option<RasterState> = None;
        for h in &self.holes {
            let Some(p) = h.pipeline.get(core.programs) else { continue };
            c.pipeline(p);
            if let Some(r) = h.raster {
                c.raster(&r, raster.as_ref());
                raster = Some(r);
            }
            if let Some((v, r)) = h.view {
                c.viewports(&[v], &[r]);
            }
            c.topology(h.topology);
            c.words(0, &h.words);
            match h.index {
                Some((b, at, wide)) => {
                    c.index_buffer(b, at, wide);
                    c.draw_indexed(h.count, h.instances, h.first, 0, h.first_instance);
                }
                None => c.draw(h.count, h.instances, h.first, h.first_instance),
            }
        }
        c.end();
        c.buffers(Access::Depth, Access::All);
    }
    /// The step's draw: its pixels ask.
    pub(crate) fn draw(&self, core: &Core, c: &mut Commands) {
        c.pipeline(&self.pipeline);
        c.words(16, &self.words);
        c.draw(3, 1, 0, 0);
        if let Some(p) = self.own.0.get(core.programs) {
            c.pipeline(p);
        }
        c.words(16, &self.own.1);
    }
}

impl Planned {
    pub(crate) fn vertex(&self) -> &'static Program {
        // SAFETY: programs are never freed; the key was made from references to them.
        unsafe { &*(self.key().vertex as *const Program) }
    }
    pub(crate) fn pixel(&self) -> Option<&'static Program> {
        // SAFETY: as above.
        unsafe { (self.key().pixel as *const Program).as_ref() }
    }
}
