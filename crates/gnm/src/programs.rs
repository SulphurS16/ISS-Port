//! Programs and pipelines: each program translated once, as soon as the game loads it; compute pipelines made then too. A draw's
//! pipeline is joined from parts where the card can (`Caps::parts`): each vertex and pixel program's part is made with it, ahead,
//! and joining them at the first draw takes a fraction of a millisecond. Elsewhere the whole pipeline is made then.

use crate::made::Made;
use crate::own::ByHand;
use crate::sets::{self, FORMATS, Sets};
use crate::uses::{Uses, Way};
use gpu::{Blend, Format, Gpu, Module, Part, Pipeline, PipelineDesc, Topology};
use parking_lot::{Condvar, Mutex, RwLock};
use shaders::{Class, Options, Shader, Shape, Stage, Variant};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, OnceLock};
use std::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering::*};

const SHAPES: [Shape; 7] = [Shape::D1, Shape::D2, Shape::D3, Shape::Cube, Shape::D1Array, Shape::D2Array, Shape::CubeArray];
const CLASSES: [Class; 3] = [Class::Float, Class::Int, Class::Uint];

pub struct Program {
    pub hash: u64,
    /// What its finished work is kept by (`Programs::kept_by`).
    made: u64,
    /// The hash of its code alone, which its name shows.
    pub code: u64,
    pub name: String,
    pub source: shaders::Program,
    /// What its translation says of it. (The program for the card isn't kept there: `words`, until the driver has it.)
    shader: OnceLock<Option<Shader>>,
    words: Mutex<Option<Vec<u32>>>,
    form: OnceLock<Form>,
    /// One that ours stands in for, as it is translated: where it is drawn with otherwise than ours counts on, and to compare (`own::BY_HAND`).
    theirs: OnceLock<Form>,
    /// One of ours stands in for it where it can.
    pub(crate) ours: bool,
    compute: OnceLock<Option<Pipeline>>,
    /// The user register an indirect draw's first instance goes into (vertex programs).
    pub instance_register: Option<u8>,
    /// User registers in use.
    pub registers: u32,
    /// The program again with what its images turned out to be, where that isn't what their use suggests.
    images: OnceLock<Vec<(u32, Shape, Class)>>,
    again: (OnceLock<Form>, OnceLock<Option<Pipeline>>),
    /// It has been given a sampler that turns display values into light: from then on it looks for that (`Variant::degamma`).
    degamma: std::sync::atomic::AtomicBool,
    light: OnceLock<Option<Pipeline>>,
    /// How often its images may still be looked at; 0: settled.
    looks: AtomicU32,
    /// It was read from a package ahead of its first use, and hasn't been used yet.
    ahead: std::sync::atomic::AtomicBool,
    /// It stayed on the disk then (`LEAVE`).
    left: std::sync::atomic::AtomicBool,
    /// Helpers were asked for the compute pipeline it needs at once: as it is, again, with light (a bit each).
    wanted: std::sync::atomic::AtomicU8,
    /// The last visit that used it (`Uses`).
    visit: AtomicU32,
    /// A vertex program run for its corners (`rays`).
    corners: OnceLock<Option<Pipeline>>,
    /// Which targets of its own pass it was seen reading (1 colours, 2 depth), and above that how often it was drawn with (`Context::reads_own`).
    pub(crate) own: AtomicU32,
    /// The formats its buffers were met with so far.
    sets: sets::Known,
}

/// A program in one of its forms, as pipelines take it. The driver's finished work for it is kept by names (`Made`): its module is only made where the driver has
/// to compile it, and stays only where pipelines can't be joined from parts.
pub struct Form {
    program: &'static Program,
    variant: Variant,
    /// The same in every run.
    key: u64,
    module: OnceLock<Option<Module>>,
    /// One of ours stands in for it.
    by_hand: Option<&'static ByHand>,
}
impl Form {
    fn new(program: &'static Program, variant: Variant) -> Form {
        let by_hand = by_hand(program.code, &variant);
        Form { program, key: made_key(program.made, &variant, by_hand), variant, module: OnceLock::new(), by_hand }
    }
    /// As it is translated, where one of ours would stand in for it otherwise.
    fn theirs(program: &'static Program, variant: Variant) -> Form {
        Form { program, key: form_key(program.made, &variant), variant, module: OnceLock::new(), by_hand: None }
    }
    fn is_plain(&self) -> bool {
        self.key == form_key(self.program.made, &Variant::default())
    }
}
/// Whether one of ours stands in for a program in this form: as it is, or with what its images and samplers turned out to be.
fn by_hand(code: u64, v: &Variant) -> Option<&'static ByHand> {
    crate::own::instead(code).filter(|_| *v == Variant { images: v.images.clone(), degamma: v.degamma, ..Default::default() })
}
/// The number its finished work is kept by.
fn made_key(program: u64, v: &Variant, by_hand: Option<&'static ByHand>) -> u64 {
    let theirs = form_key(program, v);
    by_hand.map_or(theirs, |o| o.key(theirs))
}
/// Which form of which program (by its hash). (Probes and pictures of registers are for looking for faults: never kept.)
fn form_key(program: u64, v: &Variant) -> u64 {
    let mix = |h: u64, x: u64| (h ^ x).wrapping_mul(0x100_0000_01b3).rotate_left(23);
    let h = [v.missing_inputs as u64, v.flip_targets as u64, v.two_colors as u64 | (v.degamma as u64) << 1, v.record.map_or(0, |r| r as u64 + 1)].into_iter().fold(program, mix);
    let h = if v.cut { mix(h, 1 << 52) } else { h };
    let h = if v.corners { mix(h, 1 << 53) } else { h };
    v.images.iter().fold(h, |h, i| mix(h, i.0 as u64 | (SHAPES.iter().position(|s| *s == i.1).unwrap_or(0) as u64) << 32 | (CLASSES.iter().position(|c| *c == i.2).unwrap_or(0) as u64) << 40 | 1 << 48))
}

impl Program {
    /// Whether one of ours would stand in for it and doesn't, for once.
    #[inline]
    pub fn not_by_hand(&self) -> bool {
        self.ours && !crate::own::BY_HAND.load(Relaxed)
    }
    #[inline]
    pub fn settled(&self) -> bool {
        self.looks.load(Relaxed) == 0
    }
    /// Whether its work goes by the formats of its buffers. None: it hasn't been looked at yet.
    pub fn goes_by_formats(&self) -> Option<bool> {
        self.shader.get().map(|s| s.as_ref().is_some_and(|s| !s.formats.is_empty()))
    }
    /// Whether it was made again for its images.
    #[inline]
    pub fn again(&self) -> bool {
        self.images.get().is_some()
    }
    /// Whether it looks for samplers that turn display values into light.
    #[inline]
    pub fn degamma(&self) -> bool {
        self.degamma.load(Relaxed)
    }
}

/// How many draws a program's images are looked at for, when some of its descriptions are empty at first.
const LOOKS: u32 = 64;

/// What a draw's pipeline depends on.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Key {
    /// The programs, by where they lie (they live as long as the port runs); 0: no pixel program.
    pub vertex: usize,
    pub pixel: usize,
    pub blend: [u32; 8],
    /// Four bits of channels for each target.
    pub mask: u32,
    pub colors: [Format; 8],
    pub depth: Format,
    pub topology: Topology,
    pub lines: bool,
    /// The programs were made again for their images: bit 0 the vertex program, bit 1 the pixel program; for samplers that turn
    /// display values into light: bits 2 and 3.
    pub again: u8,
    /// Draws whose arguments and own pointers the card wrote: the register each program has that pointer in (`NO_RECORD`: it
    /// takes none).
    pub record: [u8; 2],
    /// A plane cuts what is drawn (`Context::plane`).
    pub cut: bool,
    /// The formats the vertex and the pixel program's buffers have, by the numbers of their sets (`Programs::formats`); 0: it reads them while running.
    pub formats: [u16; 2],
}
pub const NO_RECORD: u8 = 0xFF;

/// When a program is made: at once, when nothing else waits, or only by whoever asks for it.
#[derive(Clone, Copy, PartialEq)]
enum When {
    Now,
    Later,
    Never,
}

/// A pipeline an earlier run made, by its programs' hashes: the store from which the next runs make them before any draw needs
/// them (`Programs::keep_pipelines`).
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Kept {
    pub vertex: u64,
    /// 0: none.
    pub pixel: u64,
    blend: [u32; 8],
    mask: u32,
    colors: [u8; 8],
    depth: u8,
    topology: u8,
    lines: bool,
    record: [u8; 2],
    cut: bool,
}

impl Kept {
    /// Out of a line of such a list: numbers in hex, one behind the other.
    pub fn from_line(l: &str) -> Option<Kept> {
        let n: Vec<u64> = l.split_whitespace().filter_map(|x| u64::from_str_radix(x, 16).ok()).collect();
        let [vertex, pixel, rest @ ..] = &n[..] else { return None };
        let [b0, b1, b2, b3, b4, b5, b6, b7, mask, c0, c1, c2, c3, c4, c5, c6, c7, depth, topology, lines, r0, r1, ref cut @ ..] = rest[..] else { return None };
        Some(Kept {
            vertex: *vertex,
            pixel: *pixel,
            blend: [b0, b1, b2, b3, b4, b5, b6, b7].map(|b| b as u32),
            mask: mask as u32,
            colors: [c0, c1, c2, c3, c4, c5, c6, c7].map(|c| c as u8),
            depth: depth as u8,
            topology: topology as u8,
            lines: lines != 0,
            record: [r0 as u8, r1 as u8],
            cut: cut.first().is_some_and(|c| *c != 0),
        })
    }
}

#[derive(Default)]
struct Store {
    /// By the hash of each of their programs.
    by_program: HashMap<u64, Vec<Kept>>,
    known: HashSet<Kept>,
    file: Option<std::fs::File>,
}

fn topology(n: u8) -> Topology {
    [Topology::Points, Topology::Lines, Topology::LineStrip, Topology::Triangles, Topology::TriangleStrip, Topology::TriangleFan][(n as usize).min(5)]
}

/// Of a pipeline's key (`Key::again`): smoke's, for a pass in which its large squares are worked out by blocks of points (`blocks`).
pub const BY_BLOCKS: u8 = 64;
/// The same: its vertex program as it is translated, though one of ours stands in for it elsewhere; a bit further its pixel program.
pub const THEIRS: u8 = 16;

/// A draw's pipeline, made by a helper thread or by whoever needs it first (`Planned::get`). What the game's threads record names
/// the slot; only the frame builder needs the pipeline itself.
pub struct Planned {
    key: Key,
    made: OnceLock<Option<Pipeline>>,
    /// The same that reads its buffers' formats while running, where only that is there (`instead`).
    instead: OnceLock<Option<&'static Planned>>,
}

impl Planned {
    pub(crate) fn key(&self) -> &Key {
        &self.key
    }
    /// Its programs, for the log: the one for pixels (none where only depth is drawn), the one for vertices.
    pub(crate) fn names(&self) -> String {
        // SAFETY: programs are never freed; the key was made from references to them.
        let (v, p) = unsafe { ((self.key.vertex as *const Program).as_ref(), (self.key.pixel as *const Program).as_ref()) };
        let l: Vec<&str> = [p, v].into_iter().flatten().map(|p| p.name.trim_start_matches("a program ")).collect();
        l.join(" behind ")
    }
    /// Whether it is made, so that nobody would wait for it.
    pub fn is_there(&self) -> bool {
        matches!(self.made.get(), Some(Some(_)))
    }
    /// The pipeline, made now if nobody has begun it; None: it can't be made.
    pub fn get(&self, p: &Programs) -> Option<&Pipeline> {
        if let Some(x) = self.made.get() {
            return x.as_ref();
        }
        if let Some(x) = self.instead(p) {
            p.plain.fetch_add(1, Relaxed);
            return x.get(p);
        }
        let t = std::time::Instant::now();
        let slow = |t: std::time::Instant| {
            static TOLD: AtomicUsize = AtomicUsize::new(0);
            let ms = t.elapsed().as_secs_f64() * 1e3;
            if in_frame() && ms > 4.0 && TOLD.fetch_add(1, Relaxed) < 100 {
                // SAFETY: programs are never freed; the key was made from references to them.
                let (v, p) = unsafe { (&*(self.key.vertex as *const Program), (self.key.pixel as *const Program).as_ref()) };
                gpu::say(0, &format!("a frame waited {ms:.0} ms for {} with {}", v.name, p.map_or("no pixel program", |p| &p.name)));
            }
        };
        let r = self
            .made
            .get_or_init(|| {
                if in_frame() {
                    p.in_frame.1.fetch_add(1, Relaxed);
                }
                p.make(&self.key).map_err(|e| gpu::say(2, &e)).ok()
            })
            .as_ref();
        p.note(t);
        slow(t);
        r
    }
    /// Formats nobody foresaw: the draw takes the programs that read them while running, which are prepared for every one, for as long as this run lasts. Nothing is compiled for them beside that, for
    /// NVIDIA's driver then keeps whoever wants something that is ready waiting for it, 15 to 65 ms. (After the owner's SOTC port, ff9a465, 2026-12-28. Until then only what was already in memory
    /// counted, where hardly any lies, and the frame waited for a compiler.) None: what the key asks for is there, or nothing of either is.
    fn instead(&self, p: &Programs) -> Option<&'static Planned> {
        if self.key.formats == [0; 2] {
            return None;
        }
        *self.instead.get_or_init(|| {
            let plain = Key { formats: [0; 2], ..self.key };
            (!p.ready(&self.key) && p.ready(&plain)).then(|| {
                // (For the log: it costs the card more, and one that isn't among those prepared has to be added to them.)
                static TOLD: AtomicUsize = AtomicUsize::new(0);
                if TOLD.fetch_add(1, Relaxed) < 200 {
                    gpu::say(0, &format!("a draw takes the general form of {}: formats {:x}, {:x} weren't foreseen", self.names(), self.key.formats[0], self.key.formats[1]));
                }
                p.plan(&plain, false)
            })
        })
    }
}

pub struct Programs {
    g: &'static Gpu,
    options: Options,
    by_hash: Mutex<HashMap<u64, &'static Program>>,
    pipelines: RwLock<crate::quick::Map<Key, &'static Planned>>,
    /// Pipelines planned for the helpers to make, before any program.
    slots: Mutex<VecDeque<&'static Planned>>,
    store: Mutex<Store>,
    /// Variants of programs for counted draws to make ahead: the program, the register of the draw's own pointer, whether it is
    /// a pixel program.
    ahead: Mutex<VecDeque<(&'static Program, u8, bool)>>,
    /// Vertex programs wanted for their corners (`corners`).
    cornered: Mutex<VecDeque<&'static Program>>,
    /// Programs for a special use: pixel programs joined with a vertex program that lacks some of their inputs, or with targets
    /// of another kind, and those for draws of the card's own making (program, way, made again for its images, light).
    variants: Mutex<HashMap<(usize, Way, u8, bool), &'static Form>>,
    /// What earlier runs made.
    pub store_made: Made,
    /// Programs translated in this run.
    pub translated: AtomicUsize,
    queue: Mutex<VecDeque<&'static Program>>,
    /// Programs read from packages ahead of their first use, made when nothing else waits: by how rarely they are used (`Uses::rarity`).
    later: Mutex<[VecDeque<&'static Program>; 3]>,
    /// Which programs the game uses.
    pub uses: Uses,
    /// When a frame of play last began (milliseconds since the first): while they come one after another, few helpers make what nobody waits for.
    played: AtomicU64,
    /// How many make such now, and how many take such as are made out of the store.
    behind: AtomicUsize,
    taking: AtomicUsize,
    /// Programs used for the first time: made ahead of that, and not.
    pub first_used: (AtomicUsize, AtomicUsize),
    /// Pipelines made by a thread that records or builds a frame, not by a helper: compute, drawing.
    pub in_frame: (AtomicUsize, AtomicUsize),
    more: Condvar,
    /// Programs whose images had to be put right in earlier runs, by their hash; and the file that remembers.
    known: RwLock<(HashMap<u64, Vec<(u32, Shape, Class)>>, Option<std::path::PathBuf>)>,
    /// Which formats programs' buffers have.
    pub sets: Sets,
    /// How often a draw took the pipeline for any formats because the one for its own wasn't there yet.
    pub plain: AtomicUsize,
    /// Pipelines made while something waited for them, and the time that took (us).
    pub waited: (AtomicUsize, AtomicU64),
    /// The same since the start.
    pub waited_all: (AtomicUsize, AtomicU64),
    pub made: AtomicUsize,
    /// Parts of pipelines by form, kind (`PIXEL_PART`, `FRONT_PART`, `LINES_PART`) and formats (`Key::formats`), by topology, by targets and blending.
    parts: RwLock<HashMap<(usize, u8, u16), Arc<Part>>>,
    inputs: Mutex<HashMap<Topology, Arc<Part>>>,
    outputs: Mutex<HashMap<([Format; 9], [Blend; 8]), Arc<Part>>>,
    /// The part for draws without a pixel program.
    no_pixel: OnceLock<Option<Arc<Part>>>,
    /// Pipelines joined from parts, and the microseconds that took; parts made while a draw waited.
    pub joined: (AtomicUsize, AtomicU64),
    pub parts_waited: AtomicUsize,
    /// Microseconds spent making pipelines: translating and finding modules, making parts; variants translated, and their
    /// microseconds.
    pub spent: [AtomicU64; 7],
}

thread_local! {
    /// This thread is one of the helpers (anything else making a pipeline makes a frame wait).
    static HELPER: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}
/// Puts the calling thread behind the others while it makes what nobody waits for, and back.
pub static BEHIND: OnceLock<fn(bool)> = OnceLock::new();
/// How many helpers take programs read ahead out of the store at once.
const TAKING: usize = 5;
/// Which of the programs that the store has stay on the disk until they are asked for: 0 those nobody has seen used, 1 also those used only here and there, 2 all. (What the driver has of a program
/// it keeps, a third of a megabyte of the PC's memory each and some of the card's: more than a gigabyte in the city, where a third of it is drawn with. From the disk one is there in half a
/// millisecond. After the owner's First Light port. A PC with memory to spare has the first two made: a fight's first seconds use some hundreds nobody has used before, half a millisecond of some
/// frame each (`iss`, `graphics::start`; until 2026-12-30 all stayed there on every PC). `PORT_LEAVE=<n>`, or `leave <n>` in a script, to compare.)
pub static LEAVE: std::sync::LazyLock<AtomicUsize> = std::sync::LazyLock::new(|| AtomicUsize::new(std::env::var("PORT_LEAVE").ok().and_then(|v| v.parse().ok()).unwrap_or(2)));
/// Programs left there since the start; those of them that a draw asked for.
pub static LEFT: [AtomicUsize; 2] = [const { AtomicUsize::new(0) }; 2];
fn now() -> u64 {
    static BEGIN: OnceLock<std::time::Instant> = OnceLock::new();
    // (Never 0: that is "not yet".)
    BEGIN.get_or_init(std::time::Instant::now).elapsed().as_millis() as u64 + 1
}
/// Leave to make something nobody waits for; ends when it is let go.
pub struct Turn(&'static Programs);
impl Drop for Turn {
    fn drop(&mut self) {
        self.0.behind.fetch_sub(1, Relaxed);
    }
}
fn in_frame() -> bool {
    !HELPER.with(|h| h.get())
}

const PIXEL_PART: u8 = 0;
const FRONT_PART: u8 = 1;
const LINES_PART: u8 = 2;
/// A compute program's pipeline, in the store.
const COMPUTE_KIND: u8 = 3;
/// A vertex program's as one that leaves its corners.
const CORNERS_KIND: u8 = 4;
fn variant_of((missing, flip, record, two, cut): Way, images: Vec<(u32, Shape, Class)>, degamma: bool) -> Variant {
    Variant { missing_inputs: missing, flip_targets: flip, two_colors: two, cut, degamma, images, record: (record != NO_RECORD).then_some(record), ..Default::default() }
}
/// What a program's images may be instead of what its code suggests: one taken for a body flat (a program that asks for a picture by three numbers can't tell, and two in three of those play uses get a
/// flat one from their draws), one taken for a cube an array of flat ones; each by itself, and all of them. Only what is other than its code says, in the order the program has them, as play names them.
fn other_shapes(l: Vec<(u32, Shape, Class)>) -> Vec<Vec<(u32, Shape, Class)>> {
    let flat = |s| match s {
        Shape::D3 => Some(Shape::D2),
        Shape::Cube => Some(Shape::D2Array),
        _ => None,
    };
    let other: Vec<(u32, Shape, Class)> = l.iter().filter_map(|&(r, s, c)| Some((r, flat(s)?, c))).collect();
    // (Many with many such: all of them, and the first few by themselves and in pairs.)
    let few = &other[..other.len().min(4)];
    let mut out: Vec<_> = few.iter().map(|x| vec![*x]).collect();
    if other.len() > 2 {
        out.extend(few.iter().enumerate().flat_map(|(i, x)| few[i + 1..].iter().map(|y| vec![*x, *y])));
    }
    if other.len() > 1 {
        out.push(other);
    }
    // (A program that takes what it reads as whole numbers may be given pictures of light.)
    let light: Vec<_> = l.iter().filter(|x| x.2 != Class::Float).map(|&(r, s, _)| (r, s, Class::Float)).collect();
    if !light.is_empty() {
        out.push(light);
    }
    out
}
/// What is made of a program ahead of its first draw.
fn kind_of(s: Stage) -> u8 {
    match s {
        Stage::Compute => COMPUTE_KIND,
        Stage::Pixel => PIXEL_PART,
        _ => FRONT_PART,
    }
}
/// What one kind of a form's finished work is known by in the store.
fn kind_key(form: u64, kind: u8) -> u64 {
    (form ^ (kind as u64 + 1) << 56).wrapping_mul(0x9e37_79b9_7f4a_7c15)
}

/// The program ends (`Programs::end`).
static ENDS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
impl Programs {
    /// `moves`: the game's programs that move things, by their slots.
    pub fn new(g: &'static Gpu, moves: Option<shaders::Moves>) -> &'static Programs {
        let c = &g.caps;
        let options = Options {
            barycentric: c.barycentric,
            blends: c.blends,
            subgroup_size: if (c.lanes.0..=c.lanes.1).contains(&32) { 32 } else { c.usual_lanes },
            max_reconverge: c.reconverge,
            denorm_flush32: c.flush_denormals,
            quads: c.quads,
            keep_nan: c.keeps_nan,
            group_memory: c.group_memory,
            guard: !std::env::var("PORT_GUARD").is_ok_and(|v| v == "0"),
            moves,
        };
        let p: &'static Programs = Box::leak(Box::new(Programs {
            g,
            options,
            by_hash: Mutex::default(),
            pipelines: RwLock::default(),
            slots: Mutex::default(),
            store: Mutex::default(),
            ahead: Mutex::default(),
            cornered: Mutex::default(),
            variants: Mutex::default(),
            store_made: Made::default(),
            translated: AtomicUsize::new(0),
            queue: Mutex::default(),
            later: Mutex::default(),
            uses: Uses::default(),
            played: AtomicU64::new(0),
            behind: AtomicUsize::new(0),
            taking: AtomicUsize::new(0),
            first_used: Default::default(),
            in_frame: Default::default(),
            more: Condvar::new(),
            known: RwLock::default(),
            sets: Sets::default(),
            plain: AtomicUsize::new(0),
            waited: Default::default(),
            waited_all: Default::default(),
            made: AtomicUsize::new(0),
            parts: RwLock::default(),
            inputs: Mutex::default(),
            outputs: Mutex::default(),
            no_pixel: OnceLock::new(),
            joined: Default::default(),
            parts_waited: AtomicUsize::new(0),
            spent: Default::default(),
        }));
        let n = std::thread::available_parallelism().map_or(4, |n| n.get());
        for i in 0..(n * 3 / 4).clamp(1, 16) {
            std::thread::Builder::new()
                .name(format!("programs {i}"))
                .stack_size(16 << 20)
                .spawn(move || {
                    if let Some(f) = crate::crew::STARTED.get() {
                        f(&format!("programs {i}"), true);
                    }
                    HELPER.with(|h| h.set(true));
                    p.helper()
                })
                .ok();
        }
        p
    }

    /// The number a program's finished work is kept by: its own, and another one where 0.1.4 makes another translation of it (`shaders::Program::changed`) and the card's compiler did with the old one what the console doesn't
    /// (`Caps::merges`). So whoever has such a card prepares these 4,188 once more and nothing else, and all others keep what they have.
    fn kept_by(&self, source: &shaders::Program, h: u64) -> u64 {
        if self.g.caps.merges && source.changed() { (h ^ 0x0104).wrapping_mul(0x9e37_79b9_7f4a_7c15) } else { h }
    }

    /// A program of the game's, translated once however often it comes; helpers begin with it at once.
    pub fn add(&self, name: &str, source: shaders::Program) -> &'static Program {
        self.put(name, source, When::Now)
    }
    /// A program read from a package before the game uses it: helpers make it when nothing else waits.
    pub fn add_later(&self, name: &str, source: shaders::Program) -> &'static Program {
        self.put(name, source, When::Later)
    }
    /// These are about to be used: those that stayed on the disk (`LEAVE`) are taken from there by the helpers. How many that are.
    pub fn soon(&self, keys: impl Iterator<Item = u64>) -> usize {
        let there: Vec<_> = {
            let l = self.by_hash.lock();
            keys.filter_map(|k| l.get(&k).copied()).filter(|p| p.left.swap(false, Relaxed)).collect()
        };
        let n = there.len();
        if n > 0 {
            self.later.lock()[0].extend(there);
            let _q = self.queue.lock();
            self.more.notify_all();
        }
        n
    }
    fn put(&self, name: &str, source: shaders::Program, when: When) -> &'static Program {
        let later = when != When::Now;
        let h = source.key();
        let mut l = self.by_hash.lock();
        if let Some(p) = l.get(&h) {
            if !later && p.ahead.swap(false, Relaxed) {
                self.first_used.0.fetch_add(1, Relaxed);
                // (Left on the disk so far: the game binds it now, the draw comes in a moment.)
                if p.left.swap(false, Relaxed) {
                    LEFT[1].fetch_add(1, Relaxed);
                }
            }
            if !later {
                self.uses.used(h, &p.visit);
            }
            return p;
        }
        if !later {
            self.first_used.1.fetch_add(1, Relaxed);
        }
        let code = shaders::program::hash(&source.code);
        let p: &'static Program = Box::leak(Box::new(Program {
            hash: h,
            made: self.kept_by(&source, h),
            code,
            name: format!("{name} {code:016x}"),
            instance_register: source.instance_register(),
            registers: source.user_registers().min(16) as u32,
            source,
            shader: OnceLock::new(),
            words: Mutex::new(None),
            form: OnceLock::new(),
            theirs: OnceLock::new(),
            ours: crate::own::instead(code).is_some(),
            compute: OnceLock::new(),
            images: OnceLock::new(),
            again: Default::default(),
            degamma: Default::default(),
            light: Default::default(),
            looks: AtomicU32::new(LOOKS),
            ahead: std::sync::atomic::AtomicBool::new(later),
            left: Default::default(),
            wanted: Default::default(),
            visit: AtomicU32::new(0),
            own: AtomicU32::new(0),
            corners: OnceLock::new(),
            sets: Default::default(),
        }));
        for w in self.sets.of(h) {
            self.sets.add(&p.sets, h, &w);
        }
        if let Some(k) = self.known.read().0.get(&h) {
            p.images.set(k.clone()).ok();
            p.looks.store(0, Relaxed);
        }
        l.insert(h, p);
        if when == When::Never {
            return p;
        }
        let kept = self.kept_with(h, &l);
        drop(l);
        if later {
            // (One in the store: there in half a millisecond should it be needed, and a third of a megabyte of the driver's until then: `LEAVE`. What is said of it is looked up now: the
            // first draw picks its pipeline by that.)
            let rarity = self.uses.rarity(h);
            if rarity + LEAVE.load(Relaxed) < 2 || !self.is_made(p) {
                self.later.lock()[rarity].push_back(p);
                // (Under the queue's lock, so that no helper misses it on its way to sleep.)
                let _q = self.queue.lock();
                self.more.notify_one();
            } else {
                LEFT[0].fetch_add(1, Relaxed);
                p.left.store(true, Relaxed);
                self.shader(p);
            }
        } else {
            self.uses.used(h, &p.visit);
            self.queue.lock().push_back(p);
            self.more.notify_one();
        }
        for k in kept {
            self.graphics(&k);
        }
        p
    }

    /// The program ends: the helpers begin nothing more. Waits until what is being compiled is made, at most so long; false: something still is. (After the owner's port of Shadow of the Colossus, 5054254: Intel's
    /// driver faulted as it was asked for what it keeps while programs were still being compiled into that.)
    pub fn end(&self, most: std::time::Duration) -> bool {
        ENDS.store(true, Relaxed);
        let t = std::time::Instant::now();
        while gpu::guard::ACTIVE.load(Relaxed) > 0 {
            if t.elapsed() > most {
                return false;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        true
    }
    fn helper(&'static self) {
        loop {
            while ENDS.load(Relaxed) {
                std::thread::sleep(std::time::Duration::from_secs(1));
            }
            let p = {
                let mut q = self.queue.lock();
                loop {
                    // (Pipelines first: a frame waits for them. Taken out before the slots' lock is let go: an `if let` would
                    // keep it to the end, under the queue's, while the others take the two the other way round.)
                    let planned = self.slots.lock().pop_front();
                    if let Some(s) = planned {
                        drop(q);
                        let s = s.instead(self).unwrap_or(s);
                        s.made.get_or_init(|| self.make(&s.key).map_err(|e| gpu::say(2, &e)).ok());
                        q = self.queue.lock();
                        continue;
                    }
                    let cornered = self.cornered.lock().pop_front();
                    if let Some(p) = cornered {
                        drop(q);
                        p.corners.get_or_init(|| self.make_corners(p));
                        q = self.queue.lock();
                        continue;
                    }
                    let ahead = self.ahead.lock().pop_front();
                    if let Some((p, record, pixel)) = ahead {
                        drop(q);
                        let f = self.variant(p, (0, 0, record, false, false));
                        if self.g.caps.parts {
                            self.part(f, if pixel { PIXEL_PART } else { FRONT_PART }, 0);
                        }
                        q = self.queue.lock();
                        continue;
                    }
                    if let Some(p) = q.pop_front() {
                        break p;
                    }
                    // (Taken in a statement of its own: in a `match` its lock would be held while this helper sleeps.)
                    // (The newest first: what the game loaded last is what it is about to use. What is used nearly everywhere at the helpers'
                    // usual rank: a frame may come to need this very program and wait for it. The rest behind the game's own threads, unless
                    // it comes out of the store, which takes no time.)
                    // (Out of the store by a few at once: the driver takes one after another, and eighteen that wait for each other there took five times
                    // the processor's time of four.)
                    let taking = self.taking.fetch_add(1, Relaxed) < TAKING;
                    let mine = |p: Option<&&'static Program>| p.is_some_and(|p| taking || !self.is_made(p));
                    let known = {
                        let mut l = self.later.lock();
                        if mine(l[0].back()) { l[0].pop_back() } else { None }
                    };
                    if let Some(p) = known {
                        drop(q);
                        let made = self.is_made(p);
                        if !made {
                            self.taking.fetch_sub(1, Relaxed);
                        }
                        self.prepare_known(p);
                        if made {
                            self.taking.fetch_sub(1, Relaxed);
                        }
                        q = self.queue.lock();
                        continue;
                    }
                    let (made, later, turn, once) = {
                        let mut l = self.later.lock();
                        let i = if l[1].is_empty() { 2 } else { 1 };
                        let made = l[i].back().is_some_and(|p| self.is_made(p));
                        let turn = if made || l[i].is_empty() { None } else { self.turn() };
                        (made, if made && taking || turn.is_some() { l[i].pop_back() } else { None }, turn, i == 2 && !made)
                    };
                    if !made || later.is_none() {
                        self.taking.fetch_sub(1, Relaxed);
                    }
                    if let Some(p) = later {
                        drop(q);
                        let behind = BEHIND.get().filter(|_| !made);
                        behind.iter().for_each(|f| f(true));
                        // (One that nobody has seen used is made for the store alone: there in a millisecond should it be needed, and a third of a megabyte of the
                        // driver's until then. Three in five of a package's programs are such; before 2026-12-24 a first visit kept them all.)
                        if once && p.ahead.load(Relaxed) && self.store_made.keeps() {
                            if let Err(e) = self.make_once(&p.source) {
                                gpu::say(1, &format!("{}: {e}", p.name));
                            }
                        } else {
                            self.prepare_known(p);
                        }
                        behind.iter().for_each(|f| f(false));
                        drop(turn);
                        if made {
                            self.taking.fetch_sub(1, Relaxed);
                        }
                        q = self.queue.lock();
                        continue;
                    }
                    if self.later.lock().iter().all(|l| l.is_empty()) {
                        self.more.wait(&mut q);
                    } else {
                        // (Others are at it, as many as may be; more of them once no frame of play comes.)
                        self.more.wait_for(&mut q, std::time::Duration::from_millis(100));
                    }
                }
            };
            self.prepare(p);
        }
    }
    /// Has the driver make a program's pipeline, or its part of one, and keeps nothing of it but in the store: it is there for later runs then (all programs of
    /// a game once, ahead of play), in every way it is known to be used. False: all of it was in the store already. Err: one of its forms can't be made; the others are there all the same.
    pub fn make_once(&self, source: &shaders::Program) -> Result<bool, String> {
        let h = source.key();
        let images = self.known.read().0.get(&h).cloned().unwrap_or_default();
        // (For each set of formats its buffers are known with, and in any case as one that reads them while running: what a draw nobody foresaw takes, `Planned::instead`. Until 2026-12-28 that one was
        // made only where no set was known.)
        let mut sets = if FORMATS.load(Relaxed) { self.sets.of(h) } else { vec![] };
        sets.push(vec![]);
        let (mut new, mut bad) = (false, None);
        let mut go = |r: Result<bool, String>| match r {
            Ok(n) => new |= n,
            Err(e) => _ = bad.get_or_insert(e),
        };
        let light = self.uses.is_light(h);
        for f in &sets {
            for degamma in [false, true].into_iter().filter(|d| light || !d) {
                go(self.make_form(source, h, Variant { images: images.clone(), degamma, ..Default::default() }, f));
                for w in self.uses.ways(h) {
                    go(self.make_form(source, h, variant_of(w, images.clone(), degamma), f));
                }
            }
        }
        for v in self.others(source, h, &images) {
            for f in &sets {
                go(self.make_form(source, h, v.clone(), f));
            }
        }
        // (Its corners alone, for ray tracing, which can be switched on at any time.)
        if self.g.caps.rays && source.stage == Stage::Vertex {
            go(self.make_form(source, h, Variant { images, corners: true, ..Default::default() }, &[]));
        }
        bad.map_or(Ok(new), Err)
    }
    /// What else a program may turn out to be once something is drawn with it, which nothing in its package says: a vertex program cut by a plane; a pixel program with two outputs that blends with the
    /// second; one whose pictures aren't of the shape its code suggests, a compute program too. (The owner's First Light port found on 2026-12-26 that a first session with every program made
    /// beforehand still met 57 such forms in eight places, some of which held a frame up by 20 to 300 ms. Its `keep_others`.)
    fn others(&self, source: &shaders::Program, h: u64, images: &[(u32, Shape, Class)]) -> Vec<Variant> {
        // (What play is known to use was put right where it needed that: `remember`. The others may be as their code says or not.)
        let mut shapes = vec![images.to_vec()];
        let mut targets = 0;
        if let Some(s) = self.store_made.said(h) {
            targets = s.targets;
            if images.is_empty() {
                shapes.extend(other_shapes(s.sources.iter().map(|x| (x.image.resource, x.image.shape, x.image.class)).collect()));
            }
        }
        let form = |images: &Vec<(u32, Shape, Class)>| Variant { images: images.clone(), ..Default::default() };
        match source.stage {
            Stage::Compute => shapes[1..].iter().map(form).collect(),
            Stage::Pixel => {
                let two = shapes.iter().filter(|_| targets == 3).map(|l| Variant { two_colors: true, ..form(l) });
                shapes[1..].iter().map(form).chain(two).collect()
            }
            _ => vec![Variant { cut: true, ..form(&shapes[0]) }],
        }
    }
    /// The form for flat pictures of a program that asks for a picture by three numbers without saying of what kind it is. A program can't tell then whether that is a body or a flat one, and it is taken
    /// for a body; two in three of those play uses get a flat one from their draws (the third number is left over), and would be made once more at the first of them (`settle`).
    fn make_flat(&self, source: &shaders::Program, h: u64) -> Result<bool, String> {
        let flat: Vec<_> = self.store_made.said(h).iter().flat_map(|s| &s.sources).filter(|x| x.image.shape == Shape::D3).map(|x| (x.image.resource, Shape::D2, x.image.class)).collect();
        if flat.is_empty() || source.stage == Stage::Compute { Ok(false) } else { self.make_form(source, h, Variant { images: flat, ..Default::default() }, &[]) }
    }
    fn make_form(&self, source: &shaders::Program, h: u64, v: Variant, formats: &[u32]) -> Result<bool, String> {
        let ours = by_hand(shaders::program::hash(&source.code), &v);
        let key = sets::key(kind_key(made_key(self.kept_by(source, h), &v, ours), if v.corners { CORNERS_KIND } else { kind_of(source.stage) }), formats);
        if self.store_made.name(key).is_some_and(|n| self.g.is_kept(&n)) && self.store_made.has_said(h) {
            return Ok(false);
        }
        // (Without parts a program that draws is made with the one it is drawn with: `make_whole`. Only what is said of it is of use before.)
        if !self.g.caps.parts && source.stage != Stage::Compute && !v.corners {
            let new = !self.store_made.has_said(h);
            if new {
                self.translated.fetch_add(1, Relaxed);
                self.store_made.put_said(h, &source.translate(&self.options, &Variant::default())?);
            }
            return Ok(new);
        }
        self.translated.fetch_add(1, Relaxed);
        let s = source.translate(&self.options, &v)?;
        // (What is said of a program is that of its plain form.)
        if form_key(h, &v) == form_key(h, &Variant::default()) {
            self.store_made.put_said(h, &s);
        } else if !self.store_made.has_said(h) {
            self.store_made.put_said(h, &source.translate(&self.options, &Variant::default())?);
        }
        let words = s.spirv;
        let m = self.g.module(&match ours {
            Some(o) => o.words(|| Ok(words))?,
            None => words,
        })?;
        let d = PipelineDesc { samples: 1, clamp_depth: true, ..Default::default() };
        match source.stage {
            Stage::Compute => self.store_made.put_name(key, self.g.compute(&m, if s.wave64 { 64 } else { self.options.subgroup_size })?.name()),
            _ if v.corners => self.store_made.put_name(key, self.g.compute(&m, 0)?.name()),
            Stage::Pixel => self.store_made.put_name(key, self.g.part_pixel(&PipelineDesc { pixel: Some(&m), constants: [&[], formats], ..d })?.name()),
            _ => self.store_made.put_name(key, self.g.part_front(&PipelineDesc { vertex: Some(&m), constants: [formats, &[]], ..d })?.name()),
        }
        Ok(true)
    }
    /// Opens the store of what earlier runs made, before any program is there. `writes`: what this one makes goes into it.
    pub fn keep_made(&self, file: &std::path::Path, writes: bool) {
        // (Which translator, told what of the device, and what of a pipeline is told while recording. Programs changed to look for faults aren't for keeping.)
        if std::env::var_os("PORT_SHOW").is_some() {
            return;
        }
        let c = &self.g.caps;
        let mark = format!("{} {:?} {:?}", shaders::VERSION, self.options, (c.parts, c.lanes, c.depth_bounds)).bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3));
        self.store_made.open(file, mark, writes);
        if writes {
            self.g.version(mark);
        }
        let (programs, forms) = self.store_made.count();
        gpu::say(0, &format!("programs made by earlier runs: {programs}, {forms} finished forms"));
    }
    /// The same, and the ways it is known to be used in.
    fn prepare_known(&self, p: &'static Program) {
        // (One that ours stands in for: in every form it is used in, now. What players prepared with an older version has it as it is translated only and counts as ready, so its second form was made at
        // the first draw, and the first smoke after an update came late. Found 2026-12-31 with 0.1.2's first package.)
        if crate::own::instead(p.code).is_some()
            && let Err(e) = self.make_once(&p.source)
        {
            gpu::say(1, &format!("{}: {e}", p.name));
        }
        self.prepare(p);
        if p.images.get().is_none() && self.g.caps.parts && self.uses.rarity(p.hash) > 1 && self.shader(p).is_some_and(|s| s.sources.iter().any(|x| x.image.shape == Shape::D3)) {
            let _ = self.make_flat(&p.source, p.hash);
        }
        for w in self.uses.ways(p.hash) {
            let f = self.variant(p, w);
            if self.g.caps.parts {
                self.parts_known(p, f);
            }
        }
    }
    /// A form's part of its kind, for each set of formats its buffers are known to have and that was made before, or as it reads them while running. (What a draw of this run brought isn't compiled now:
    /// `Planned::instead`. Until 2026-12-28 helpers made some 120 such parts in the first seconds, up to 0.7 s each, and whoever wanted anything of the driver waited behind them.)
    fn parts_known(&self, p: &Program, f: &'static Form) -> bool {
        let kind = kind_of(p.source.stage);
        let made = |n: &u16| self.store_made.name(sets::key(kind_key(f.key, kind), self.sets.words(*n))).is_some_and(|x| self.g.is_kept(&x));
        let l: Vec<u16> = sets::numbers(&p.sets).into_iter().filter(made).collect();
        if l.is_empty() { self.part(f, kind, 0).is_some() } else { l.iter().all(|n| self.part(f, kind, *n).is_some()) }
    }
    /// What can be made of a program before any draw: its compute pipeline, or its module and the part of its kind.
    fn prepare(&self, p: &'static Program) {
        let _ = match p.source.stage {
            Stage::Compute => self.compute(p).is_some(),
            // (The part of its kind made ahead, where pipelines are joined from parts.)
            _ if self.g.caps.parts => self.shader(p).is_some() && self.parts_known(p, self.form(p)),
            _ => self.module(self.form(p)).is_some(),
        };
    }

    /// Whether a program comes out of the store as it is first used.
    fn is_made(&self, p: &Program) -> bool {
        let v = Variant { images: p.images.get().cloned().unwrap_or_default(), ..Default::default() };
        let kept = |formats: &[u32]| self.store_made.name(sets::key(kind_key(made_key(p.made, &v, by_hand(p.code, &v)), kind_of(p.source.stage)), formats)).is_some_and(|n| self.g.is_kept(&n));
        let l = sets::numbers(&p.sets);
        kept(&[]) || !l.is_empty() && l.iter().all(|n| kept(self.sets.words(*n)))
    }
    /// The formats of a draw's buffers as its registers lead to them, by the number of their set, for `Key::formats`; 0: they aren't known, or the program has met too
    /// many: it reads them while running. (So it does while a helper is still at its translation, which says where they stand: the next draws know.)
    #[inline]
    pub fn formats(&self, p: &'static Program, user: &[u32], space: &crate::space::Space) -> u16 {
        let Some(Some(s)) = p.shader.get() else { return 0 };
        if s.formats.is_empty() || !FORMATS.load(Relaxed) {
            return 0;
        }
        let w = s.formats.read(user, &|a| space.read(a));
        self.sets.number(&p.sets, p.hash, &w[..s.formats.len()])
    }
    /// Whether what is made for a draw's formats is there: nobody would wait for the driver.
    fn there(&self, k: &Key) -> bool {
        if !self.g.caps.parts {
            return self.pipelines.read().get(k).is_some_and(|p| p.made.get().is_some());
        }
        // SAFETY: programs are never freed; the key was made from references to them.
        let (v, p): (&'static Program, Option<&'static Program>) = unsafe { (&*(k.vertex as *const Program), (k.pixel as *const Program).as_ref()) };
        let there = |f: Option<&'static Form>, kind, formats| f.is_some_and(|f| self.parts.read().contains_key(&(f as *const Form as usize, kind, formats)));
        there(self.vertex_form(v, k, false), if k.lines { LINES_PART } else { FRONT_PART }, k.formats[0]) && p.is_none_or(|p| there(self.pixel_form(p, v, k, false), PIXEL_PART, k.formats[1]))
    }
    /// Whether nobody would have to wait for a compiler: both its parts are made, or lie in the store. (Asked once for each pipeline.)
    fn ready(&self, k: &Key) -> bool {
        if self.there(k) {
            return true;
        }
        if !self.g.caps.parts {
            return false;
        }
        // SAFETY: as in `there`.
        let (v, p): (&'static Program, Option<&'static Program>) = unsafe { (&*(k.vertex as *const Program), (k.pixel as *const Program).as_ref()) };
        let lies = |f: Option<&'static Form>, kind, n: u16| {
            f.is_some_and(|f| self.parts.read().contains_key(&(f as *const Form as usize, kind, n)) || self.store_made.name(sets::key(kind_key(f.key, kind), self.sets.words(n))).is_some_and(|x| self.g.is_kept(&x)))
        };
        lies(self.vertex_form(v, k, true), if k.lines { LINES_PART } else { FRONT_PART }, k.formats[0]) && p.is_none_or(|p| lies(self.pixel_form(p, v, k, true), PIXEL_PART, k.formats[1]))
    }
    /// The form of its vertex program a draw takes. `new`: made if there is none yet.
    fn vertex_form(&self, v: &'static Program, k: &Key, new: bool) -> Option<&'static Form> {
        let theirs = k.again & THEIRS != 0;
        if k.record[0] == NO_RECORD && !v.degamma() && !k.cut { self.form_there(v, new, theirs) } else { self.variant_there(v, (0, 0, k.record[0], false, k.cut), new, theirs) }
    }
    /// The same of its pixel program: with inputs the vertex program doesn't hand over, targets of the other kind of number and so on.
    fn pixel_form(&self, p: &'static Program, v: &'static Program, k: &Key, new: bool) -> Option<&'static Form> {
        let theirs = k.again & THEIRS << 1 != 0;
        let (vs, ps) = if new { (self.shader(v)?, self.shader(p)?) } else { (v.shader.get()?.as_ref()?, p.shader.get()?.as_ref()?) };
        let missing = ps.inputs & !vs.outputs;
        let flip = (0..8).filter(|&i| ps.targets >> i & 1 != 0 && k.colors[i] != Format::NONE && whole(k.colors[i]) != (ps.whole_targets >> i & 1 != 0)).fold(0u8, |f, i| f | 1 << i);
        let two = two_colors(k.blend[0]);
        if missing == 0 && flip == 0 && k.record[1] == NO_RECORD && !two && !p.degamma() { self.form_there(p, new, theirs) } else { self.variant_there(p, (missing, flip, k.record[1], two, false), new, theirs) }
    }
    fn form_there(&self, p: &'static Program, new: bool, theirs: bool) -> Option<&'static Form> {
        if new { Some(self.form_of(p, theirs)) } else if theirs { p.theirs.get() } else if p.again() { p.again.0.get() } else { p.form.get() }
    }
    fn variant_there(&self, p: &'static Program, way: Way, new: bool, theirs: bool) -> Option<&'static Form> {
        if new { Some(self.variant_of(p, way, theirs)) } else { self.variants.lock().get(&(p as *const Program as usize, way, p.again() as u8 | (theirs as u8) << 1, p.degamma())).copied() }
    }
    /// Parts of pipelines kept.
    pub fn parts_kept(&self) -> usize {
        self.parts.read().len()
    }
    pub fn waiting(&self) -> usize {
        self.queue.lock().len()
    }
    /// Whether programs the game has loaded still wait for a helper.
    pub fn busy(&self) -> bool {
        self.waiting() > 0 || self.later.lock().iter().any(|l| !l.is_empty()) || !self.slots.lock().is_empty() || !self.ahead.lock().is_empty()
    }
    pub fn count(&self) -> usize {
        self.by_hash.lock().len()
    }

    pub fn shader<'a>(&self, p: &'a Program) -> Option<&'a Shader> {
        p.shader
            .get_or_init(|| {
                if let Some(s) = self.store_made.said(p.hash) {
                    return Some(s);
                }
                match self.timed(p, &Variant::default(), "default") {
                    Ok(mut s) => {
                        self.store_made.put_said(p.hash, &s);
                        // (Only until the driver has it: all of them together are hundreds of megabytes.)
                        *p.words.lock() = Some(std::mem::take(&mut s.spirv));
                        Some(s)
                    }
                    Err(e) => {
                        gpu::say(2, &format!("{}: not translated: {e}", p.name));
                        None
                    }
                }
            })
            .as_ref()
    }
    /// A frame of play begins.
    pub fn plays(&self) {
        self.played.store(now(), Relaxed);
    }
    /// Leave to make something nobody waits for: any number while something is loaded (or a frame stands still, waiting for a program), a sixth of the
    /// processor's threads in play.
    pub fn turn(&'static self) -> Option<Turn> {
        static THREADS: OnceLock<usize> = OnceLock::new();
        let last = self.played.load(Relaxed);
        let most = if last != 0 && now() < last + 300 { (THREADS.get_or_init(|| std::thread::available_parallelism().map_or(4, |n| n.get())) / 6).max(1) } else { usize::MAX };
        if self.behind.fetch_add(1, Relaxed) >= most {
            self.behind.fetch_sub(1, Relaxed);
            return None;
        }
        Some(Turn(self))
    }
    /// Reads what earlier runs learned about programs' images from a file, and keeps it there. `known`: what is known from the start, in the same form.
    pub fn remember(&self, file: std::path::PathBuf, known: &str) {
        let mut k = self.known.write();
        for l in known.lines().chain(std::fs::read_to_string(&file).unwrap_or_default().lines()) {
            let w: Vec<&str> = l.split_whitespace().collect();
            let [hash, rest @ ..] = &w[..] else { continue };
            let Ok(hash) = u64::from_str_radix(hash, 16) else { continue };
            let one = |x: &str| {
                let n: Vec<u32> = x.split(',').filter_map(|v| v.parse().ok()).collect();
                let [r, s, c] = n[..] else { return None };
                Some((r, *SHAPES.get(s as usize)?, *CLASSES.get(c as usize)?))
            };
            k.0.insert(hash, rest.iter().filter_map(|x| one(x)).collect());
        }
        k.1 = Some(file);
    }

    /// Reads which formats programs were met with, from the list that comes with the port and from earlier runs; before the first program is loaded.
    pub fn keep_formats(&self, file: &std::path::Path, shipped: &str) {
        self.sets.open(file, shipped);
    }

    /// Reads the pipelines earlier runs made from a file, to make each again as soon as its programs are there; new ones go there.
    ///
    /// `shipped`: those the port's own test runs met. They count on cards that can't join a pipeline from parts (AMD's RX 400 and 500 and Vega): there every pair of programs is a pipeline of its own, which
    /// takes a compiler up to half a second, and a pair can only be made ahead of play where it is known. (2026-12-28. Until then such a card had nothing ready that draws, and said it had.)
    pub fn keep_pipelines(&self, file: std::path::PathBuf, shipped: &str) {
        let shipped = if self.g.caps.parts {
            ""
        } else {
            // (With a pipeline for each set of formats besides there would be several times as many.)
            FORMATS.store(false, Relaxed);
            shipped
        };
        let mut s = self.store.lock();
        for k in shipped.lines().chain(std::fs::read_to_string(&file).unwrap_or_default().lines()).filter_map(Kept::from_line) {
            if s.known.insert(k) {
                s.by_program.entry(k.vertex).or_default().push(k);
                if k.pixel != 0 {
                    s.by_program.entry(k.pixel).or_default().push(k);
                }
            }
        }
        s.file = std::fs::OpenOptions::new().append(true).create(true).open(&file).map_err(|e| gpu::say(1, &format!("pipelines made can't be kept: {e}"))).ok();
    }

    /// The pipelines known from lists, where the card needs each in one piece (`keep_pipelines`); none where it joins them from parts.
    /// The second time, `true`, for those one of whose programs looks for light in display values from some moment on (`Variant::degamma`): made once all others are.
    pub fn whole_ones(&self) -> Vec<(Kept, bool)> {
        if self.g.caps.parts {
            return vec![];
        }
        let l: Vec<Kept> = self.store.lock().known.iter().copied().collect();
        let light = l.iter().filter(|k| self.uses.is_light(k.vertex) || self.uses.is_light(k.pixel)).map(|k| (*k, true)).collect::<Vec<_>>();
        l.into_iter().map(|k| (k, false)).chain(light).collect()
    }
    /// Has the driver make one of them, for the store: with its programs, as they lie in the game's packages.
    pub fn make_whole(&self, k: &Kept, light: bool, vertex: &shaders::Program, pixel: Option<&shaders::Program>) -> Result<(), String> {
        let v = self.put("vs", vertex.clone(), When::Never);
        let p = pixel.map(|p| self.put("ps", p.clone(), When::Never));
        if light {
            [Some(v), p].into_iter().flatten().filter(|x| self.uses.is_light(x.hash)).for_each(|x| x.degamma.store(true, Relaxed));
        }
        self.make(&Programs::key_of(k, v, p)).map(drop)
    }
    fn key_of(k: &Kept, v: &'static Program, p: Option<&'static Program>) -> Key {
        Key {
            vertex: v as *const Program as usize,
            pixel: p.map_or(0, |p| p as *const Program as usize),
            blend: k.blend,
            mask: k.mask,
            colors: k.colors.map(Format),
            depth: Format(k.depth),
            topology: topology(k.topology),
            lines: k.lines,
            again: v.again() as u8 | (p.is_some_and(|p| p.again()) as u8) << 1 | (v.degamma() as u8) << 2 | (p.is_some_and(|p| p.degamma()) as u8) << 3,
            record: k.record,
            cut: k.cut,
            formats: [0; 2],
        }
    }

    /// The pipelines kept from earlier runs that a program just there completes.
    fn kept_with(&self, h: u64, programs: &HashMap<u64, &'static Program>) -> Vec<Key> {
        let s = self.store.lock();
        let Some(list) = s.by_program.get(&h) else { return Vec::new() };
        list.iter()
            .filter_map(|k| {
                let v = *programs.get(&k.vertex)?;
                let p = if k.pixel == 0 { None } else { Some(*programs.get(&k.pixel)?) };
                // (One for each set of formats its programs are known with; as they read them while running where none is.)
                let known = |p: Option<&'static Program>| Some(p.map_or(vec![], |p| sets::numbers(&p.sets))).filter(|l| !l.is_empty()).unwrap_or(vec![0]);
                let (fronts, pixels) = (known(Some(v)), known(p));
                let one = Programs::key_of(k, v, p);
                Some(fronts.iter().flat_map(|a| pixels.iter().map(|b| Key { formats: [*a, *b], ..one })).collect::<Vec<_>>())
            })
            .flatten()
            .collect()
    }

    /// A pipeline made: into the store, if it is new there.
    fn kept(&self, k: &Key) {
        // SAFETY: as in `make`.
        let (v, p): (&Program, Option<&Program>) = unsafe { (&*(k.vertex as *const Program), (k.pixel as *const Program).as_ref()) };
        let x = Kept {
            vertex: v.hash,
            pixel: p.map_or(0, |p| p.hash),
            blend: k.blend,
            mask: k.mask,
            colors: k.colors.map(|c| c.0),
            depth: k.depth.0,
            topology: k.topology as u8,
            lines: k.lines,
            record: k.record,
            cut: k.cut,
        };
        let mut s = self.store.lock();
        if s.file.is_none() || s.known.len() > 500_000 || !s.known.insert(x) {
            return;
        }
        let hex = |n: &[u32]| n.iter().map(|b| format!("{b:x}")).collect::<Vec<_>>().join(" ");
        let line = format!(
            "{:016x} {:016x} {} {:x} {} {:x} {:x} {:x} {:x} {:x}{}\n",
            x.vertex,
            x.pixel,
            hex(&x.blend),
            x.mask,
            hex(&x.colors.map(|c| c as u32)),
            x.depth,
            x.topology,
            x.lines as u8,
            x.record[0],
            x.record[1],
            if x.cut { " 1" } else { "" }
        );
        if let Some(f) = s.file.as_mut() {
            let _ = std::io::Write::write_all(f, line.as_bytes());
        }
    }

    /// Looks whether a program's images are what it takes them for, with the registers of a draw; if not, the program is made
    /// again. True: it was.
    pub fn settle(&self, p: &'static Program, user: &[u32], space: &crate::space::Space) -> bool {
        let Some(s) = self.shader(p) else { return false };
        let read = |a: u64| space.read(a);
        let (mut wrong, mut empty) = (vec![], false);
        for x in &s.sources {
            match x.look(user, &read) {
                Ok((shape, class)) if (shape, class) != (x.image.shape, x.image.class) => wrong.push((x.image.resource, shape, class)),
                Ok(_) | Err(false) => {}
                Err(true) => empty = true,
            }
        }
        if wrong.is_empty() {
            if empty { p.looks.fetch_sub(1, Relaxed) } else { p.looks.swap(0, Relaxed) };
            return false;
        }
        p.looks.store(0, Relaxed);
        if p.images.set(wrong.clone()).is_err() {
            return false;
        }
        gpu::say(0, &format!("{}: images are {wrong:?}", p.name));
        let k = self.known.read();
        if let Some(f) = &k.1 {
            let number = |x: &(u32, Shape, Class)| format!("{},{},{}", x.0, SHAPES.iter().position(|s| *s == x.1).unwrap_or(1), CLASSES.iter().position(|c| *c == x.2).unwrap_or(0));
            let l = format!("{:016x} {}\n", p.hash, wrong.iter().map(number).collect::<Vec<_>>().join(" "));
            let mut o = std::fs::OpenOptions::new();
            if let Err(e) = o.append(true).create(true).open(f).and_then(|mut f| std::io::Write::write_all(&mut f, l.as_bytes())) {
                gpu::say(1, &format!("what programs' images are can't be kept: {e}"));
            }
        }
        true
    }

    /// A program is about to run with a sampler bound that turns display values into light: if it really uses it, it is told to
    /// look for such, and the images it reads that way get their twins.
    pub fn light(&self, p: &'static Program, user: &[u32], space: &crate::space::Space, textures: &crate::textures::Textures) {
        let Some(s) = self.shader(p) else { return };
        let (mut images, mut any) = (Vec::new(), false);
        for x in &s.samplers {
            any |= x.degamma(user, &|a| space.read(a), &mut images);
        }
        if any {
            images.iter().for_each(|n| textures.twin(*n));
            if !p.degamma.swap(true, Relaxed) {
                self.uses.light(p.hash);
            }
        }
    }

    /// The form a program is used in: as it is, or with what its images turned out to be.
    fn form(&self, p: &'static Program) -> &'static Form {
        self.form_of(p, p.not_by_hand())
    }
    /// `theirs`: as it is translated, where one of ours would stand in for it.
    fn form_of(&self, p: &'static Program, theirs: bool) -> &'static Form {
        if theirs {
            return p.theirs.get_or_init(|| Form::theirs(p, Variant { images: p.images.get().cloned().unwrap_or_default(), ..Default::default() }));
        }
        match p.images.get() {
            Some(images) => p.again.0.get_or_init(|| {
                *p.words.lock() = None;
                Form::new(p, Variant { images: images.clone(), ..Default::default() })
            }),
            None => p.form.get_or_init(|| Form::new(p, Variant::default())),
        }
    }
    /// A form's program for the card.
    fn words(&self, f: &Form) -> Result<Vec<u32>, String> {
        if let Some(o) = f.by_hand {
            return o.words(|| Ok(self.timed(f.program, &f.variant, "a form of ours")?.spirv));
        }
        if f.is_plain() {
            // (What says more of it is asked for first, and brings it along if nobody has made it yet.)
            self.shader(f.program).ok_or("it isn't translated")?;
            if let Some(w) = f.program.words.lock().take() {
                return Ok(w);
            }
        }
        Ok(self.timed(f.program, &f.variant, "a form")?.spirv)
    }
    /// A form's module, for pipelines that can't be joined from parts.
    fn module<'a>(&self, f: &'a Form) -> Option<&'a Module> {
        f.module.get_or_init(|| self.words(f).and_then(|w| self.g.module(&w)).map_err(|e| gpu::say(2, &format!("{}: {e}", f.program.name))).ok()).as_ref()
    }

    /// A compute program's pipeline if it is made (Some(None): it can't be); else helpers begin with it at once. (An effect brings forty new ones: made
    /// one after another by whoever records the frame they held it up for six seconds, by all helpers side by side for a tenth of that.)
    pub fn compute_there(&self, p: &'static Program) -> Option<Option<&'static Pipeline>> {
        let (cell, bit) = if p.degamma() { (&p.light, 4) } else if p.again() { (&p.again.1, 2) } else { (&p.compute, 1) };
        if let Some(x) = cell.get() {
            return Some(x.as_ref());
        }
        if p.wanted.fetch_or(bit, Relaxed) & bit == 0 {
            self.queue.lock().push_back(p);
            self.more.notify_one();
        }
        None
    }
    /// A compute program's pipeline; waits for it if it isn't done.
    pub fn compute(&self, p: &'static Program) -> Option<&'static Pipeline> {
        let cell = if p.degamma() { &p.light } else if p.again() { &p.again.1 } else { &p.compute };
        if let Some(x) = cell.get() {
            return x.as_ref();
        }
        let t = std::time::Instant::now();
        let r = cell
            .get_or_init(|| {
                let light;
                let f = if p.degamma() {
                    light = Form::new(p, Variant { images: p.images.get().cloned().unwrap_or_default(), degamma: true, ..Default::default() });
                    &light
                } else {
                    self.form(p)
                };
                let s = self.shader(p)?;
                let (lanes, key) = (if s.wave64 { 64 } else { self.options.subgroup_size }, kind_key(f.key, COMPUTE_KIND));
                self.made.fetch_add(1, Relaxed);
                slowly();
                if in_frame() {
                    self.in_frame.0.fetch_add(1, Relaxed);
                }
                let known = self.store_made.name(key).and_then(|n| self.g.compute_known(&n, lanes));
                // (Where the driver hands no finished work out, it finds what it once made by itself.)
                let made = self.store_made.name(key).is_some_and(|n| self.g.is_kept(&n));
                let x = known.map_or_else(|| { if !made { self.unprepared(f, &[]) }; self.words(f) }.and_then(|w| self.g.compute(&self.g.module(&w)?, lanes)).inspect(|x| self.store_made.put_name(key, x.name())), Ok).map_err(|e| gpu::say(2, &format!("{}: {e}", p.name))).ok()?;
                self.g.call_pipeline(&x, || p.name.clone());
                Some(x)
            })
            .as_ref();
        self.note(t);
        r
    }

    /// A vertex program as one that leaves its corners (`shaders::Variant::corners`), if it is made by now; else a helper begins with it.
    pub fn corners(&self, p: &'static Program) -> Option<&'static Pipeline> {
        if let Some(x) = p.corners.get() {
            return x.as_ref();
        }
        if p.wanted.fetch_or(8, Relaxed) & 8 == 0 {
            self.cornered.lock().push_back(p);
            let _q = self.queue.lock();
            self.more.notify_one();
        }
        None
    }
    fn make_corners(&self, p: &'static Program) -> Option<Pipeline> {
        let v = Variant { images: p.images.get().cloned().unwrap_or_default(), corners: true, ..Default::default() };
        let key = kind_key(form_key(p.made, &v), CORNERS_KIND);
        self.made.fetch_add(1, Relaxed);
        let known = self.store_made.name(key).and_then(|n| self.g.compute_known(&n, 0));
        let new = || self.timed(p, &v, "its corners").and_then(|s| self.g.compute(&self.g.module(&s.spirv)?, 0)).inspect(|x| self.store_made.put_name(key, x.name()));
        known.map_or_else(new, Ok).map_err(|e| gpu::say(1, &format!("{} for its corners: {e}", p.name))).ok()
    }
    /// A draw's pipeline with another pixel program than its own, one of the port's.
    pub fn with_pixel(&self, x: &Planned, pixel: &Module) -> Result<Pipeline, String> {
        self.with_pixel_of(&x.key, pixel)
    }
    /// The same for one of a list, for the store, ahead of play: with its vertex program, as it lies in the game's packages.
    pub fn make_with_pixel(&self, k: &Kept, vertex: &shaders::Program, pixel: &Module) -> Result<(), String> {
        let v = self.put("vs", vertex.clone(), When::Never);
        self.with_pixel_of(&Programs::key_of(k, v, None), pixel).map(drop)
    }
    fn with_pixel_of(&self, k: &Key, pixel: &Module) -> Result<Pipeline, String> {
        // SAFETY: programs are never freed; the key was made from references to them.
        let v: &'static Program = unsafe { &*(k.vertex as *const Program) };
        let mut d = PipelineDesc { depth: k.depth, colors: k.colors, topology: k.topology, samples: 1, clamp_depth: true, ..Default::default() };
        for i in 0..8 {
            d.blend[i] = blend(k.blend[i], (k.mask >> (4 * i) & 15) as u8);
        }
        let vertex = self.module(self.form(v)).ok_or_else(|| format!("{}: no vertex program", v.name))?;
        self.g.graphics(&PipelineDesc { vertex: Some(vertex), pixel: Some(pixel), ..d })
    }

    /// A compute program's pipeline with probes in it, for looking for faults.
    pub fn with_probes(&self, p: &Program, at: &[(u32, Option<u16>)]) -> Result<Pipeline, String> {
        let s = p.source.translate(&self.options, &Variant { images: p.images.get().cloned().unwrap_or_default(), probes: at.to_vec(), ..Default::default() })?;
        self.g.compute(&self.g.module(&s.spirv)?, if s.wave64 { 64 } else { self.options.subgroup_size })
    }

    pub(crate) fn note(&self, t: std::time::Instant) {
        let us = t.elapsed().as_micros() as u64;
        for w in [&self.waited, &self.waited_all] {
            w.0.fetch_add(1, Relaxed);
            w.1.fetch_add(us, Relaxed);
        }
    }

    /// A translation. Slow ones are told. (They took 17 ms on average while every one waited for the process heap's lock; 2 since.)
    fn timed(&self, p: &Program, v: &Variant, what: &str) -> Result<Shader, String> {
        self.translated.fetch_add(1, Relaxed);
        let t = std::time::Instant::now();
        // (`PORT_SHOW=<part of a program's name>:<place>:<register>[u],...`, for looking for faults: what it writes to images is
        // what its registers hold there, up to three as red, green and blue; u: as whole numbers. Places in hex, v12 or s3.)
        static SHOW: OnceLock<Option<(String, Vec<(u32, u16, bool)>)>> = OnceLock::new();
        let show = SHOW.get_or_init(|| {
            let w = std::env::var("PORT_SHOW").ok()?;
            let (name, rest) = w.split_once(':')?;
            let one = |x: &str| {
                let (at, reg) = x.split_once(':')?;
                let (whole, reg) = reg.strip_suffix('u').map_or((false, reg), |r| (true, r));
                let n: u16 = reg.get(1..)?.parse().ok()?;
                Some((u32::from_str_radix(at, 16).ok()?, if reg.starts_with('v') { 256 + n } else { n }, whole))
            };
            Some((name.into(), rest.split(',').filter_map(one).collect()))
        });
        let shown = show.as_ref().filter(|s| p.name.contains(&s.0)).map(|s| Variant { show: s.1.clone(), ..v.clone() });
        let v = shown.as_ref().unwrap_or(v);
        let s = p.source.translate(&self.options, v)?;
        static TOLD: AtomicUsize = AtomicUsize::new(0);
        // (While the game runs every one of them is told: nothing should be left for then.)
        let slow = t.elapsed().as_millis() >= 50;
        if (slow || gpu::SAYS_COMPILED.load(Relaxed)) && TOLD.fetch_add(1, Relaxed) < 60 {
            gpu::say(u32::from(slow) as _, &format!("{} ({what}): translated in {} ms, {} words", p.name, t.elapsed().as_millis(), s.spirv.len()));
        }
        Ok(s)
    }

    /// A program for a special use.
    fn variant(&self, p: &'static Program, way: Way) -> &'static Form {
        self.variant_of(p, way, p.not_by_hand())
    }
    fn variant_of(&self, p: &'static Program, way: Way, theirs: bool) -> &'static Form {
        let (missing, flip, record, ..) = way;
        let k = (p as *const Program as usize, way, p.again() as u8 | (theirs as u8) << 1, p.degamma());
        if let Some(f) = self.variants.lock().get(&k) {
            return f;
        }
        let v = variant_of(way, p.images.get().cloned().unwrap_or_default(), p.degamma());
        self.uses.way(p.hash, way);
        self.spent[2].fetch_add(1, Relaxed);
        // (Why: inputs the vertex program doesn't hand over, targets of the other kind of number, a counted draw's pointer.)
        for (i, why) in [missing != 0, flip != 0, record != NO_RECORD].into_iter().enumerate() {
            if why {
                self.spent[4 + i].fetch_add(1, Relaxed);
            }
        }
        self.variants.lock().entry(k).or_insert_with(|| Box::leak(Box::new(if theirs { Form::theirs(p, v) } else { Form::new(p, v) })))
    }

    /// The variant of a program its counted draws take, for the helpers to make ahead with its part. (A section of the static
    /// world names its programs before they are drawn; on a first visit frames waited for these variants.) The draw's own pointer
    /// goes where the program takes the caller's few words, the register the engine's table of slots names too (the same in all
    /// 5.9 million bindings of run 20261217-083430).
    pub fn ahead(&self, p: &'static Program) {
        let Some(u) = p.source.usage.iter().find(|u| u.kind == shaders::program::usage::TABLE_OF_RESOURCES && u.register < 15) else { return };
        let pixel = p.source.stage == Stage::Pixel;
        self.ahead.lock().push_back((p, u.register, pixel));
        let _q = self.queue.lock();
        self.more.notify_one();
    }

    /// The slot of a draw's pipeline; a helper begins making it if it is new.
    pub fn graphics(&self, k: &Key) -> &'static Planned {
        // (Each thread remembers those it has asked for: they are never taken back, and ten threads that ask all at once hold each other up at the lock they share.)
        thread_local!(static SEEN: std::cell::RefCell<crate::quick::Map<Key, &'static Planned>> = std::cell::RefCell::default());
        SEEN.with_borrow_mut(|m| *m.entry(*k).or_insert_with(|| self.plan(k, true)))
    }
    /// Smoke was drawn point by point with this pipeline: the one that works out its large squares by blocks is made by a helper, if it isn't yet.
    pub fn wants_blocks(&self, k: &Key) {
        self.graphics(&Key { again: k.again | BY_BLOCKS, ..*k });
    }
    /// Whether that one is there.
    pub fn has_blocks(&self, k: &Key) -> bool {
        let k = Key { again: k.again | BY_BLOCKS, ..*k };
        self.pipelines.read().get(&k).is_some_and(|p| p.is_there())
    }
    /// `begin`: whether a helper is to begin with it if it is new.
    fn plan(&self, k: &Key, begin: bool) -> &'static Planned {
        if let Some(p) = self.pipelines.read().get(k) {
            return p;
        }
        let mut l = self.pipelines.write();
        if let Some(p) = l.get(k) {
            return p;
        }
        let s: &'static Planned = Box::leak(Box::new(Planned { key: *k, made: OnceLock::new(), instead: OnceLock::new() }));
        l.insert(*k, s);
        drop(l);
        if !begin {
            return s;
        }
        self.slots.lock().push_back(s);
        // (Under the queue's lock, so that no helper misses it on its way to sleep.)
        let _q = self.queue.lock();
        self.more.notify_one();
        s
    }

    /// A form's part of pipelines, made now if it isn't yet: out of the store, or compiled. `formats`: for buffers with that set of them (0: any).
    fn part(&self, f: &'static Form, kind: u8, formats: u16) -> Option<Arc<Part>> {
        let key = (f as *const Form as usize, kind, formats);
        if let Some(p) = self.parts.read().get(&key) {
            return Some(p.clone());
        }
        let (words, pixel) = (self.sets.words(formats), kind == PIXEL_PART);
        let d = PipelineDesc { samples: 1, clamp_depth: true, wireframe: kind == LINES_PART, constants: if pixel { [&[], words] } else { [words, &[]] }, ..Default::default() };
        let kept = sets::key(kind_key(f.key, kind), words);
        let known = self.store_made.name(kept).and_then(|n| self.g.part_known(&n, &d, pixel));
        let compiled = || {
            self.unprepared(f, words);
            let m = self.g.module(&self.words(f)?)?;
            if pixel { self.g.part_pixel(&PipelineDesc { pixel: Some(&m), ..d }) } else { self.g.part_front(&PipelineDesc { vertex: Some(&m), ..d }) }.inspect(|p| self.store_made.put_name(kept, p.name()))
        };
        let p = Arc::new(known.map_or_else(compiled, Ok).map_err(|e| gpu::say(2, &format!("{}: {e}", f.program.name))).ok()?);
        Some(self.parts.write().entry(key).or_insert(p).clone())
    }

    /// Something is compiled in play that no preparation made: for the log, so that it can be made beforehand the next time.
    fn unprepared(&self, f: &Form, formats: &[u32]) {
        static TOLD: AtomicUsize = AtomicUsize::new(0);
        if self.played.load(Relaxed) > 0 && TOLD.fetch_add(1, Relaxed) < 200 {
            let v = &f.variant;
            let how: Vec<String> = [
                (v.missing_inputs != 0).then(|| format!("without inputs {:x}", v.missing_inputs)),
                (v.flip_targets != 0).then(|| format!("targets of another kind {:x}", v.flip_targets)),
                v.record.map(|r| format!("a pointer in {r}")),
                v.two_colors.then(|| "two colours".into()),
                v.cut.then(|| "cut".into()),
                v.degamma.then(|| "light".into()),
                (!v.images.is_empty()).then(|| format!("images {:?}", v.images)),
                (!formats.is_empty()).then(|| format!("{} formats", formats.len())),
            ]
            .into_iter()
            .flatten()
            .collect();
            gpu::say(0, &format!("not prepared: {} ({:016x}, {}){}", f.program.name, f.program.hash, ["used everywhere", "used somewhere", "never seen used"][self.uses.rarity(f.program.hash).min(2)], if how.is_empty() { String::new() } else { format!(": {}", how.join(", ")) } + if self.store_made.has_said(f.program.hash) { "" } else { "; nothing of it was" }));
        }
    }
    /// A draw's pipeline joined from parts; None: one of them can't be had.
    fn join(&self, d: &PipelineDesc, vertex: &'static Form, pixel: Option<&'static Form>, formats: [u16; 2]) -> Result<Pipeline, String> {
        let input = {
            let mut l = self.inputs.lock();
            match l.get(&d.topology) {
                Some(p) => p.clone(),
                None => {
                    let p = Arc::new(self.g.part_input(&PipelineDesc { topology: d.topology, ..Default::default() })?);
                    l.insert(d.topology, p.clone());
                    p
                }
            }
        };
        let ready = |f: &Form, k, n| self.parts.read().contains_key(&(f as *const Form as usize, k, n));
        if !ready(vertex, FRONT_PART, formats[0]) || !pixel.is_none_or(|f| ready(f, PIXEL_PART, formats[1])) {
            self.parts_waited.fetch_add(1, Relaxed);
        }
        let t = std::time::Instant::now();
        let front = self.part(vertex, if d.wireframe { LINES_PART } else { FRONT_PART }, formats[0]).ok_or("no part of the vertex program")?;
        let pixel = match pixel {
            Some(f) => self.part(f, PIXEL_PART, formats[1]),
            None => self.no_pixel.get_or_init(|| self.g.part_pixel(&PipelineDesc { samples: 1, ..Default::default() }).map(Arc::new).map_err(|e| gpu::say(2, &e)).ok()).clone(),
        }
        .ok_or("no part of the pixel program")?;
        self.spent[1].fetch_add(t.elapsed().as_micros() as u64, Relaxed);
        let output = {
            let mut formats = [Format::NONE; 9];
            formats[..8].copy_from_slice(&d.colors);
            formats[8] = d.depth;
            let key = (formats, d.blend);
            let mut l = self.outputs.lock();
            match l.get(&key) {
                Some(p) => p.clone(),
                None => {
                    let p = Arc::new(self.g.part_output(&PipelineDesc { colors: d.colors, depth: d.depth, blend: d.blend, samples: 1, ..Default::default() })?);
                    l.insert(key, p.clone());
                    p
                }
            }
        };
        let t = std::time::Instant::now();
        let r = self.g.join([input, front, pixel, output]);
        self.joined.0.fetch_add(1, Relaxed);
        self.joined.1.fetch_add(t.elapsed().as_micros() as u64, Relaxed);
        r
    }

    pub(crate) fn make(&self, k: &Key) -> Result<Pipeline, String> {
        // SAFETY: programs are never freed; the key was made from references to them.
        let (v, p): (&'static Program, Option<&'static Program>) = unsafe { (&*(k.vertex as *const Program), (k.pixel as *const Program).as_ref()) };
        let t = std::time::Instant::now();
        let vertex = self.shader(v).and_then(|_| self.vertex_form(v, k, true)).ok_or_else(|| format!("{}: no vertex program", v.name))?;
        let mut pixel = None;
        // (What lies beyond the near or far plane is drawn with the depth held there.)
        let constants = k.formats.map(|n| self.sets.words(n));
        let mut d = PipelineDesc { depth: k.depth, colors: k.colors, topology: k.topology, samples: 1, wireframe: k.lines, clamp_depth: true, constants, ..Default::default() };
        let mut written = 0;
        if let Some(p) = p {
            written = self.shader(p).ok_or_else(|| format!("{}: no pixel program", p.name))?.targets;
            pixel = self.pixel_form(p, v, k, true);
        }
        self.spent[0].fetch_add(t.elapsed().as_micros() as u64, Relaxed);
        for i in 0..8 {
            let mask = k.mask >> (4 * i) & 15;
            d.blend[i] = blend(k.blend[i], if written >> i & 1 != 0 { mask as u8 } else { 0 });
            if k.colors[i] == Format::NONE || whole(k.colors[i]) {
                d.blend[i].enable = false;
            }
        }
        self.made.fetch_add(1, Relaxed);
        // (Smoke's for a pass with an image of rates: both halves and what they draw to have to be made for it, so it is made in one piece.)
        d.coarse = k.again & BY_BLOCKS != 0;
        // (Of parts where the card can. One that can't be joined is made in one piece.)
        let joined = (self.g.caps.parts && !d.coarse).then(|| self.join(&d, vertex, pixel, k.formats));
        if let Some(Err(e)) = &joined {
            gpu::say(1, &format!("{} with {}: {e}. It is made in one piece", v.name, p.map_or("no pixel program", |p| &p.name)));
        }
        let r = if let Some(Ok(x)) = joined {
            Ok(x)
        } else {
            d.vertex = Some(self.module(vertex).ok_or_else(|| format!("{}: no vertex program", v.name))?);
            d.pixel = pixel.map(|f| self.module(f).ok_or_else(|| format!("{}: no pixel program", f.program.name))).transpose()?;
            self.g.graphics(&d)
        };
        if let Ok(x) = &r {
            self.g.call_pipeline(x, || format!("{} with {}", v.name, p.map_or("no pixel program", |p| &p.name)));
            if !d.coarse {
                self.kept(k);
            }
        }
        r.map_err(|e| format!("{} with {}: {e}", v.name, p.map_or("no pixel program", |p| &p.name)))
    }
}

/// For tests (`PORT_SLOW=<milliseconds>`): every compute program takes that long, as on a first start with other programs at work, and the processor is free meanwhile.
fn slowly() {
    static MS: OnceLock<u64> = OnceLock::new();
    let ms = *MS.get_or_init(|| std::env::var("PORT_SLOW").ok().and_then(|v| v.parse().ok()).unwrap_or(0));
    if ms > 0 {
        std::thread::sleep(std::time::Duration::from_millis(ms));
    }
}

/// Whether a format's numbers are whole ones.
pub fn whole(f: Format) -> bool {
    matches!(f.0, 3 | 4 | 7 | 8 | 12 | 14 | 17 | 18 | 25 | 30 | 32 | 36 | 38 | 42 | 43 | 50 | 52 | 57 | 59 | 62 | 64)
}

/// CB_BLENDn_CONTROL's factors; those of alpha count only where it is blended apart.
fn factors(w: u32) -> impl Iterator<Item = u32> {
    let n = if w >> 30 & 1 == 0 { 0 } else if w >> 29 & 1 != 0 { 4 } else { 2 };
    [w, w >> 8, w >> 16, w >> 24].into_iter().take(n).map(|v| v & 31)
}
/// Whether it blends with a second colour of the program's.
fn two_colors(w: u32) -> bool {
    factors(w).any(|f| (15..=18).contains(&f))
}
/// Whether it blends with the constant colour.
pub fn constant_color(w: u32) -> bool {
    factors(w).any(|f| matches!(f, 13 | 14 | 19 | 20))
}

/// CB_BLENDn_CONTROL and a target's channel mask.
fn blend(w: u32, mask: u8) -> Blend {
    let op = |v: u32| [1u8, 2, 4, 5, 3][(v & 7).min(4) as usize];
    let factor = |v: u32| (v & 31) as u8 + 1;
    let color = [factor(w), factor(w >> 8), op(w >> 5)];
    let alpha = if w >> 29 & 1 != 0 { [factor(w >> 16), factor(w >> 24), op(w >> 21)] } else { color };
    Blend { enable: w >> 30 & 1 != 0, color, alpha, mask }
}

#[cfg(test)]
mod tests {
    use super::*;
    use shaders::package;

    /// How far the rule goes for pictures that aren't of the kind their program's code suggests (`other_shapes`), against those play has put right:
    /// `ISS_CACHE=<the game's art/cache> cargo test -p gnm --release -- --ignored shapes_by_rule --nocapture`.
    #[test]
    #[ignore]
    fn shapes_by_rule() {
        let of = |n: &str, l: &str| l.split(',').nth(if n == "shape" { 1 } else { 2 }).unwrap().parse::<usize>().unwrap();
        let mut list: HashMap<u64, Vec<(u32, Shape, Class)>> = include_str!("../../../data/images-put-right.txt")
            .lines()
            .filter_map(|l| {
                let mut w = l.split_whitespace();
                let k = u64::from_str_radix(w.next()?, 16).ok()?;
                Some((k, w.map(|x| (x.split(',').next().unwrap().parse().unwrap(), SHAPES[of("shape", x)], CLASSES[of("class", x)])).collect()))
            })
            .collect();
        let all = list.len();
        let (mut right, mut wrong, mut seen, mut forms) = (0, vec![], HashSet::new(), HashMap::<usize, usize>::new());
        for e in std::fs::read_dir(std::env::var("ISS_CACHE").unwrap()).unwrap().flatten() {
            let name = e.file_name().to_string_lossy().to_lowercase();
            if !name.ends_with(".xpps") || name.ends_with(".hires.xpps") {
                continue;
            }
            for (stage, head, code) in package::find(&e.path()) {
                let Ok(p) = shaders::Program::new(stage, &head, &code) else { continue };
                if !seen.insert(p.key()) {
                    continue;
                }
                // (`ISS_ALL=1`: how many forms the rule asks for in all, which takes a while.)
                let want = list.remove(&p.key());
                if want.is_none() && std::env::var("ISS_ALL").is_err() {
                    continue;
                }
                let Ok(s) = p.translate(&Options::default(), &Variant::default()) else { continue };
                let is: Vec<_> = s.sources.iter().map(|x| (x.image.resource, x.image.shape, x.image.class)).collect();
                *forms.entry(other_shapes(is.clone()).len()).or_default() += 1;
                let Some(want) = want else { continue };
                if other_shapes(is.clone()).iter().any(|l| l.len() == want.len() && l.iter().all(|x| want.contains(x))) {
                    right += 1;
                } else {
                    let was: Vec<_> = want.iter().map(|w| is.iter().find(|i| i.0 == w.0).map(|i| (i.1, i.2))).collect();
                    wrong.push(format!("{:016x} {:?}: {want:?} where its code says {was:?}, of {} pictures {:?}", p.key(), stage, is.len(), is.iter().map(|x| x.1).collect::<Vec<_>>()));
                }
            }
        }
        println!("{all} programs put right: {right} by rule, {} not, {} not found", wrong.len(), list.len());
        wrong.iter().for_each(|w| println!("  {w}"));
        let mut l: Vec<_> = forms.into_iter().collect();
        l.sort();
        println!("programs by how many further forms the rule asks for: {l:?}, {} forms", l.iter().map(|x| x.0 * x.1).sum::<usize>());
    }
}
