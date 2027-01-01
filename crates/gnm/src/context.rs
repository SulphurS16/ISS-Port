//! Recording: what the game tells Sony's library (programs, user registers, state, draws) as commands of the card. One
//! context is one list of the game's, recorded by one thread at a time and submitted once.
//!
//! What is recorded goes onto a tape (`tape`), of which the card's commands are made later. The state words are the console's; they are taken apart when they are set, so a draw only puts together what changed.

use crate::{Core, Spots};
use crate::programs::{Key, NO_RECORD, Planned, Program};
use crate::textures::Texture;
use crate::tape::{Begun, State, Step, Tape, What};
use gpu::{Access, Commands, Compare, Format, Load, Pipeline, RasterState, Rect, Region, StencilFace, Topology, Viewport};
use shaders::{How, Touch};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

/// Stages, by Sony's numbers.
pub const COMPUTE: usize = 0;
pub const PIXEL: usize = 1;
pub const VERTEX: usize = 2;

/// The kinds of slots a program can name its resources by (Sony's table of where each goes).
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Slot {
    Constants,
    /// Textures and buffers that are read.
    Read,
    /// The same, written.
    Write,
    Sampler,
}

/// Where a copy on the card reads or writes.
#[derive(Clone, Copy, Debug)]
pub enum Place {
    /// An address of the game's.
    Memory(u64),
    /// A byte of the counters.
    Counter(u32),
    /// (To read:) this word, over and over.
    Word(u32),
}

const SCRATCH: usize = 0x600;
/// Stands among the addresses of indices for `Core::quads`.
const OF_QUADS: u64 = 1;
/// How many draws of quads one step turns (`programs/quads.comp`).
const TURNS: u32 = 12;
/// With this bit they are places in `Core::turned_lists`.
const TURNED: u64 = 1 << 62;

/// A pixel program whose draws are left out, for tests (`without <its code's number>` in a script), and the only one whose meshes are drawn (`only <...>`; what shadows and depth alone are drawn with
/// stays). Nought: none, and all.
pub static WITHOUT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
pub static ONLY: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
/// Whether the port's own program puts ribbons' particles in order (`strands off` in a script: the game's, to compare); how often it ran since this was last asked, and for how many at most.
pub static OWN_STRANDS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
pub static STRANDS: [std::sync::atomic::AtomicU32; 2] = [const { std::sync::atomic::AtomicU32::new(0) }; 2];
/// Where the card counts those of each step of the frame at hand: known once it is through (`iss::graphics::particles`).
pub static STRANDS_OF: std::sync::Mutex<Vec<u64>> = std::sync::Mutex::new(Vec::new());

struct Bound {
    program: Option<&'static Program>,
    user: [u32; 16],
    /// Sony's table of the program's slots; 0: none.
    slots: u64,
    scratch: Box<[u32]>,
    dirty: bool,
    /// Whether the program's work goes by its buffers' formats (none: not known yet).
    typed: Option<bool>,
}

/// What our programs for flat particles are given (`nearer`, `programs/flat.frag`): the two numbers that lead from a depth to a distance and half the height of the picture in points, as words, and where what is the same for
/// the whole draw lies for the card.
#[derive(Clone, Copy)]
struct Flat {
    way: [u32; 2],
    half: u32,
    same: u64,
}
#[derive(Clone)]
struct Target {
    texture: Arc<Texture>,
    mip: u32,
    layer: u32,
    layers: u32,
    format: Format,
}

impl Target {
    fn size(&self) -> (u32, u32) {
        let d = &self.texture.image.desc;
        ((d.width >> self.mip).max(1), (d.height >> self.mip).max(1))
    }
}

/// What the recording under way has been told for its draws, since the last compute work.
#[derive(Default)]
struct Told {
    graphics: usize,
    raster: Option<RasterState>,
    view: Option<(Viewport, Rect)>,
    topology: Option<Topology>,
    index: Option<(u64, bool)>,
    words: [u32; 32],
    /// How many of the words, of each half, hold.
    known: [u32; 2],
}

/// What a list did, for the performance figures.
#[derive(Clone, Copy, Default, Debug)]
pub struct Counts {
    pub draws: u32,
    pub dispatches: u32,
    pub passes: u32,
    pub barriers: u32,
    /// Pipelines put in place.
    pub pipelines: u32,
    /// Draws and dispatches left out because something was missing.
    pub lost: u32,
    /// Counts of points put into memory: two for each lamp with a glare.
    pub points: u32,
}

/// Draws the card has counted (`Context::draw_counted`): addresses of the game's for the first one's arguments (20 bytes
/// each), the word that says how many there are, the first one's pointer (8 bytes each); the indices' buffer.
pub struct Counted {
    pub draws: u64,
    pub count: u64,
    pub records: u64,
    pub most: u32,
    pub indices: u64,
    pub wide: bool,
}

static CHECKS: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| std::env::var("ISS_SAME").is_ok_and(|v| v == "1"));
/// What a kind of draw needs, worked out once (`Context::prepare`).
#[derive(Clone)]
pub struct Prepared {
    pipeline: &'static Planned,
    raster: RasterState,
    indices: (u64, bool),
    /// The vertex program's first register for a draw's own pointer; how many registers each program takes, and what they hold.
    record: u8,
    /// A plane cuts it: where that lies goes behind the program's own registers.
    cut: bool,
    registers: [usize; 2],
    user: [[u32; 16]; 2],
}

/// Parts of the console's card that count points for themselves.
const COUNTERS: usize = 8;
/// Whether planes cut triangles where the game says so, and points are counted (off for a test: what they change).
pub static PLANES: AtomicBool = AtomicBool::new(true);
pub static POINTS: AtomicBool = AtomicBool::new(true);
/// Whether what the game keeps to a stretch of depth stays there (`bounds off` in a list of steps, to compare: it is drawn everywhere).
pub static BOUNDS: AtomicBool = AtomicBool::new(true);

pub struct Context {
    core: &'static Core,
    tape: Tape,
    stages: [Bound; 3],
    /// Memory of the game for tables of slots, where there is none of ours left: where the next goes, where it ends.
    tables: (u64, u64),
    colors: [Option<Target>; 8],
    depth: Option<Target>,
    targets_changed: bool,
    in_pass: bool,
    /// The pass goes without the depth target that is set: it's smaller, and nothing used it so far.
    left_out: bool,
    /// The draw at hand is a frame's flat particles, with our programs.
    flat: Option<Flat>,
    /// What says where its squares may be worked out by blocks of points: the draw at hand has a pass of its own for it.
    rates: Option<Arc<crate::blocks::Rates>>,
    /// Since the last draw nothing was set but registers, how many things and which indices: only those have to be told (`goes_on`).
    same: bool,
    area: (u32, u32, u32),
    clear_colors: [Option<[f32; 4]>; 8],
    clear_depth: Option<f32>,
    clear_stencil: Option<u8>,
    key: Key,
    key_changed: bool,
    pipeline: Option<&'static Planned>,
    mask: u32,
    colors_off: bool,
    raster: RasterState,
    /// Whether a plane is to cut what is drawn, and where it lies (the game's address; 0: none was set).
    cut: bool,
    plane: u64,
    viewport: Viewport,
    scissor: [i32; 4],
    scissor_on: bool,
    /// The constant colour some blend with.
    constant: [f32; 4],
    /// How far depth is moved (constant, at most, by the slope), and whether it is.
    offset: [f32; 3],
    offset_on: bool,
    /// Between which depths something is drawn, and whether only there.
    bounds: [f32; 2],
    bounded: bool,
    /// DB_STENCILREFMASK, and whether an operation writes its own value (the highest byte) and not the one compared with.
    stencil_word: u32,
    ops_value: bool,
    topology: Topology,
    /// Every four vertices are a quad.
    quads: bool,
    index: u64,
    /// How many indices there are at most, where the game said so.
    index_count: u32,
    wide: bool,
    instances: u32,
    arguments: u64,
    /// Where the next draws' arguments lie, though the game gives them itself (`drawn_by`), and what those draws needed.
    by: Option<u64>,
    kept: Vec<(Prepared, bool)>,
    wait: bool,
    told: Told,
    pub counts: Counts,
    labels: u32,
    /// Arguments of draws of quads that are made into ones of triangles before the list begins: words of the program that does it, and what it reads.
    turned: Vec<([u32; 16], [Touch; TURNS as usize])>,
    /// Which step the next ones may go with, as long as nothing was worked out since: its number in the list (none: the last of those before it begins), and its words.
    turning: Option<(Option<u32>, [u32; 16])>,
    /// Compute work or copies came before: the list may make such arguments itself.
    worked: bool,
    /// By stage: a sampler is bound that turns display values into light.
    light: [bool; 3],
    /// Pictures taken (`look_at`).
    looks: u32,
    drawn_to: Vec<(Arc<Texture>, u32, u32)>,
    /// Steps marked for `trail`, and the name of the part the game is in.
    steps: Vec<(u32, String)>,
    part: Vec<String>,
    trace: Vec<crate::trail::Step>,
    /// Times taken (`trail::TIMING`), and what has been done since the last.
    times: Vec<(u32, String)>,
    since: Vec<(String, u32)>,
    /// Whether what is recorded now is done again when the frame is drawn once more (`Core::keeping`); None: not said yet.
    kind: Option<bool>,
    /// What is drawn from here on is done again whatever its shape: the maps of shadows of what moves.
    pub repeat: bool,
    /// For tests: what is drawn from here on goes into a map of shadows, by a number for which (`trail::cast`); 0: none.
    pub casting: u32,
    /// The game has the card count points: that pass stands alone, and isn't done again when the frame is drawn once more.
    counting: bool,
    /// Where the count under way goes, with the questions the card was asked for it so far; and counts that are over, not in memory yet.
    count: Option<(u64, Vec<u32>)>,
    counted: Vec<(u64, Vec<u32>)>,
}

/// SAFETY: a context moves between threads only as a whole; the addresses in it are the game's.
unsafe impl Send for Context {}

const NO_KEY: Key = Key { vertex: 0, pixel: 0, blend: [0; 8], mask: 0, colors: [Format::NONE; 8], depth: Format::NONE, topology: Topology::Triangles, lines: false, again: 0, cut: false, record: [NO_RECORD; 2], formats: [0; 2] };

/// # Safety
/// `a` is readable memory of the game.
#[inline]
unsafe fn rd<T: Copy>(a: u64) -> T {
    unsafe { std::ptr::read_unaligned(a as *const T) }
}

impl Context {
    pub fn new(core: &'static Core) -> Context {
        Context::with(core, std::array::from_fn(|_| vec![0; SCRATCH].into_boxed_slice()))
    }
    /// The same with tables that are there already.
    fn with(core: &'static Core, tables: [Box<[u32]>; 3]) -> Context {
        let face = StencilFace { ops: [0; 3], compare: 7 };
        Context {
            core,
            tape: Tape::default(),
            stages: tables.map(|scratch| Bound { program: None, user: [0; 16], slots: 0, scratch, dirty: false, typed: None }),
            tables: (0, 0),
            colors: [const { None }; 8],
            depth: None,
            targets_changed: true,
            in_pass: false,
            left_out: false,
            flat: None,
            rates: None,
            same: false,
            area: (0, 0, 1),
            clear_colors: [None; 8],
            clear_depth: None,
            clear_stencil: None,
            key: NO_KEY,
            key_changed: true,
            pipeline: None,
            mask: 0xFFFF_FFFF,
            colors_off: false,
            raster: RasterState {
                cull_front: false,
                cull_back: false,
                front_ccw: true,
                clamp: false,
                bias: [0.0; 3],
                depth_test: false,
                depth_write: false,
                depth_compare: Compare::Always,
                stencil: false,
                stencil_read: 255,
                stencil_write: 255,
                front: face,
                back: face,
                stencil_ref: 0,
                own: 0,
                bounds: None,
            },
            cut: false,
            plane: 0,
            viewport: Viewport { x: 0.0, y: 0.0, width: 1.0, height: 1.0, min: 0.0, max: 1.0 },
            scissor: [0, 0, 16384, 16384],
            scissor_on: true,
            constant: [0.0; 4],
            offset: [0.0; 3],
            offset_on: false,
            bounds: [0.0, 1.0],
            bounded: false,
            stencil_word: 0xFF_FF00,
            ops_value: false,
            topology: Topology::Triangles,
            quads: false,
            index: 0,
            index_count: 0,
            wide: false,
            instances: 1,
            arguments: 0,
            by: None,
            kept: Vec::new(),
            wait: false,
            told: Told::default(),
            counts: Counts::default(),
            labels: 0,
            turned: Vec::new(),
            turning: None,
            worked: false,
            light: [false; 3],
            looks: 0,
            drawn_to: Vec::new(),
            steps: Vec::new(),
            part: Vec::new(),
            trace: Vec::new(),
            times: Vec::new(),
            since: Vec::new(),
            kind: None,
            repeat: false,
            casting: 0,
            counting: false,
            count: None,
            counted: Vec::new(),
        }
    }

    /// Ready for the game's next list. (Its programs' scratch tables may keep what they hold: nobody reads it unset.)
    pub fn reset(&mut self, tables: (u64, u64)) {
        let core = self.core;
        let kept = self.stages.each_mut().map(|s| std::mem::take(&mut s.scratch));
        *self = Context::with(core, kept);
        self.tape = core.tape();
        self.tables = tables;
        self.time();
    }
    /// Its list is handed over: it holds on to no textures until it is used again.
    pub fn let_go(&mut self) {
        (self.colors, self.depth) = Default::default();
    }

    /// Goes on with what another list was told so far of how things are drawn, but for programs and what those are given: a card that takes one list after the other
    /// still has it.
    pub fn go_on_from(&mut self, o: &Context) {
        (self.key.blend, self.mask, self.colors_off, self.constant) = (o.key.blend, o.mask, o.colors_off, o.constant);
        (self.raster, self.cut, self.plane) = (o.raster, o.cut, o.plane);
        (self.offset, self.offset_on, self.stencil_word, self.ops_value) = (o.offset, o.offset_on, o.stencil_word, o.ops_value);
        (self.bounds, self.bounded) = (o.bounds, o.bounded);
        (self.topology, self.quads, self.instances) = (o.topology, o.quads, o.instances);
        (self.viewport, self.scissor, self.scissor_on) = (o.viewport, o.scissor, o.scissor_on);
        (self.clear_colors, self.clear_depth, self.clear_stencil) = Default::default();
        self.repeat = o.repeat;
        self.key_changed = true;
        self.same = false;
    }

    pub fn core(&self) -> &'static Core {
        self.core
    }

    // --- Programs and their registers ---------------------------------------------------------------------------------

    pub fn program(&mut self, stage: usize, p: Option<&'static Program>, slots: u64) {
        let b = &mut self.stages[stage];
        if slots == 0 && b.slots == 0 && b.program.map_or(0, |p| p as *const Program as usize) == p.map_or(0, |p| p as *const Program as usize) {
            return;
        }
        b.program = p;
        b.slots = slots;
        b.dirty = true;
        b.typed = None;
        if stage != COMPUTE {
            let a = p.map_or(0, |p| p as *const Program as usize);
            let k = if stage == VERTEX { &mut self.key.vertex } else { &mut self.key.pixel };
            if *k != a {
                *k = a;
                self.key_changed = true;
            }
        }
    }

    /// Words for user registers from `first` on.
    #[inline]
    pub fn user(&mut self, stage: usize, first: usize, words: &[u32]) {
        let n = words.len().min(16usize.saturating_sub(first));
        self.stages[stage].user[first..first + n].copy_from_slice(&words[..n]);
    }

    /// Whether one of the samplers bound for a stage turns display values into light.
    #[inline]
    pub fn light(&mut self, stage: usize, on: bool) {
        self.same &= !on;
        self.light[stage] = on;
    }
    /// What a stage's registers hold now.
    #[inline]
    pub fn registers(&self, stage: usize) -> &[u32; 16] {
        &self.stages[stage].user
    }

    /// The few words a program with one table of resources takes; they go where its slots say.
    ///
    /// # Safety
    /// `words` is readable for as many words as the program's table names.
    pub unsafe fn table(&mut self, stage: usize, words: u64) {
        let s = self.stages[stage].slots;
        if s == 0 || words == 0 {
            return;
        }
        // SAFETY: Sony's table of slots is 0xD8 bytes; the words are the caller's.
        unsafe {
            let (first, n) = (rd::<u8>(s + 0x10) as usize, rd::<u8>(s + 0x11) as usize);
            if first < 16 && n <= 16 {
                let w: [u32; 16] = std::array::from_fn(|i| if i < n { rd(words + i as u64 * 4) } else { 0 });
                self.user(stage, first, &w[..n]);
            }
        }
    }

    /// Descriptions for slots of a program: each goes into the registers or the place of the table the program says.
    ///
    /// # Safety
    /// `from` holds `count` descriptions of `words` words.
    pub unsafe fn slots(&mut self, stage: usize, kind: Slot, first: u32, count: u32, from: u64, words: usize) {
        let b = &mut self.stages[stage];
        if b.slots == 0 || from == 0 {
            return;
        }
        let (at, most) = match kind {
            Slot::Read => (0x22, 16),
            Slot::Write => (0x42, 16),
            Slot::Sampler => (0x62, 16),
            Slot::Constants => (0x82, 20),
        };
        for i in 0..count {
            if first + i >= most {
                break;
            }
            // SAFETY: as above.
            let (entry, w) = unsafe { (rd::<u16>(b.slots + at + 2 * (first + i) as u64), from + i as u64 * words as u64 * 4) };
            if entry == 0xFFFF {
                continue;
            }
            let (to, n): (&mut [u32], usize) = if entry & 0x8000 != 0 { (&mut b.user[..], (entry & 0x3FFF) as usize) } else { (&mut b.scratch[..], (entry & 0x3FFF) as usize) };
            for k in 0..words {
                if let Some(t) = to.get_mut(n + k) {
                    // SAFETY: as above.
                    *t = unsafe { rd(w + k as u64 * 4) };
                }
            }
            if entry & 0x8000 == 0 {
                b.dirty = true;
            }
        }
    }

    /// Hands a program's table of slots over: a copy in the frame's memory, its address in the registers named.
    fn hand_over(&mut self, stage: usize) {
        let b = &mut self.stages[stage];
        if !b.dirty {
            return;
        }
        b.dirty = false;
        if b.slots == 0 {
            return;
        }
        // SAFETY: Sony's table of slots; the frame's memory was given by the game for this.
        unsafe {
            let n = rd::<u16>(b.slots) as usize;
            if n == 0 || n > SCRATCH {
                return;
            }
            let at = match self.core.frames().and_then(|f| f.take(n as u64 * 4, 16)) {
                Some(a) => a,
                None => {
                    let at = self.tables.0.next_multiple_of(16);
                    if at == 0 || at + n as u64 * 4 > self.tables.1 {
                        return;
                    }
                    self.tables.0 = at + n as u64 * 4;
                    at
                }
            };
            std::ptr::copy_nonoverlapping(b.scratch.as_ptr(), at as *mut u32, n);
            for (register, begin) in [(7u64, None), (8, Some(0x16u64)), (9, Some(0x1A)), (10, Some(0x1C)), (11, Some(0x1E)), (5, Some(0x18))] {
                let r = rd::<u8>(b.slots + register) as usize;
                if r < 15 {
                    let a = at + begin.map_or(0, |x| rd::<u16>(b.slots + x) as u64 * 4);
                    b.user[r] = a as u32;
                    b.user[r + 1] = (a >> 32) as u32;
                }
            }
        }
    }

    // --- Targets and state --------------------------------------------------------------------------------------------

    fn target_changes(&mut self) {
        // (What was to be cleared belongs to the targets before.)
        self.settle_clears();
        self.targets_changed = true;
        self.key_changed = true;
    }

    /// A colour target: its texture and which level, layers and format are drawn to.
    pub fn color(&mut self, slot: usize, t: Option<(Arc<Texture>, u32, u32, u32, Format)>) {
        let same = match (&self.colors[slot], &t) {
            (None, None) => true,
            (Some(a), Some(b)) => Arc::ptr_eq(&a.texture, &b.0) && (a.mip, a.layer, a.layers, a.format) == (b.1, b.2, b.3, b.4),
            _ => false,
        };
        if !same {
            self.target_changes();
            self.colors[slot] = t.map(|t| Target { texture: t.0, mip: t.1, layer: t.2, layers: t.3, format: t.4 });
        }
    }

    pub fn depth(&mut self, t: Option<(Arc<Texture>, u32, u32, u32)>) {
        let same = match (&self.depth, &t) {
            (None, None) => true,
            (Some(a), Some(b)) => Arc::ptr_eq(&a.texture, &b.0) && (a.mip, a.layer, a.layers) == (b.1, b.2, b.3),
            _ => false,
        };
        if !same {
            self.target_changes();
            self.depth = t.map(|t| Target { format: t.0.format, texture: t.0, mip: t.1, layer: t.2, layers: t.3 });
        }
    }

    /// The rectangle drawn to, and what becomes of depth.
    pub fn viewport(&mut self, l: i32, t: i32, r: i32, b: i32, scale: f32, offset: f32) {
        self.same = false;
        self.viewport = Viewport { x: l as f32, y: t as f32, width: (r - l) as f32, height: (b - t) as f32, min: offset, max: offset + scale };
    }
    pub fn scissor(&mut self, l: i32, t: i32, r: i32, b: i32) {
        self.same = false;
        self.scissor = [l, t, r, b];
    }
    pub fn scissor_on(&mut self, on: bool) {
        self.same = false;
        self.scissor_on = on;
    }
    pub fn target_mask(&mut self, m: u32) {
        if self.mask != m {
            self.mask = m;
            self.key_changed = true;
        }
    }
    /// Whether colours are written at all.
    pub fn colors_on(&mut self, on: bool) {
        self.same = false;
        if self.colors_off == on {
            self.colors_off = !on;
            self.key_changed = true;
        }
    }
    /// CB_BLENDn_CONTROL.
    pub fn blend(&mut self, target: usize, w: u32) {
        if let Some(b) = self.key.blend.get_mut(target) {
            if *b != w {
                *b = w;
                self.key_changed = true;
            }
        }
    }
    pub fn blend_constant(&mut self, c: [f32; 4]) {
        self.same = false;
        self.constant = c;
    }
    /// DB_DEPTH_CONTROL.
    pub fn depth_control(&mut self, w: u32) {
        self.same = false;
        let r = &mut self.raster;
        (r.stencil, r.depth_test, r.depth_write) = (w & 1 != 0, w & 2 != 0, w & 4 != 0);
        self.bounded = w & 8 != 0;
        r.depth_compare = Compare::from_index(w >> 4);
        r.front.compare = (w >> 8 & 7) as u8;
        r.back.compare = if w & 0x80 != 0 { (w >> 20 & 7) as u8 } else { r.front.compare };
    }
    /// DB_DEPTH_BOUNDS_MIN and its twin: between which depths something is drawn, where that is on (`depth_control`). The engine keeps each of the sun's rounds to the stretch of the picture it is for,
    /// and lamps' shapes and what is painted on walls to where they reach. (Until 2026-12-30 this was passed over: each round's shadows were worked out for the whole picture, four times.)
    pub fn depth_bounds(&mut self, from: f32, to: f32) {
        self.same = false;
        self.bounds = [from, to];
    }
    /// DB_STENCIL_CONTROL.
    pub fn stencil_ops(&mut self, w: u32) {
        self.same = false;
        // Keep, zero, all ones, the reference, the operation's value, up and down to the end, invert, up and down around. (The
        // console can do more, and, or and the like, which no card of ours does: none is used.)
        let op = |v: u32| [0u8, 1, 2, 2, 2, 3, 4, 5, 6, 7][(v & 15).min(9) as usize];
        self.ops_value = (0..6).any(|i| w >> (4 * i) & 15 == 4);
        let face = |w: u32| [op(w), op(w >> 8), op(w >> 4)];
        self.raster.front.ops = face(w);
        self.raster.back.ops = face(w >> 12);
    }
    /// DB_STENCILREFMASK and its twin for back faces (the engine sets both alike).
    pub fn stencil_ref(&mut self, front: u32, _back: u32) {
        self.same = false;
        self.stencil_word = front;
    }
    /// The console compares with one value and may write another, ours has one for both: enough unless the same bits are compared
    /// and written.
    fn stencil_values(&self, r: &mut RasterState) {
        let [test, read, write, value] = self.stencil_word.to_le_bytes();
        (r.stencil_read, r.stencil_write) = (read, write);
        let compares = |f: &StencilFace| !matches!(f.compare, 0 | 7);
        r.stencil_ref = match (self.ops_value, compares(&r.front) || compares(&r.back)) {
            (false, _) => test,
            (true, false) => value,
            (true, true) => {
                if (test ^ value) & read & write != 0 && r.stencil {
                    static SAID: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
                    if !SAID.swap(true, std::sync::atomic::Ordering::Relaxed) {
                        gpu::say(1, &format!("stencil bits are compared with {test:#x} and written as {value:#x} at once (read {read:#x}, written {write:#x})"));
                    }
                }
                test & read | value & write & !read
            }
        };
    }
    /// PA_SU_SC_MODE_CNTL.
    pub fn raster(&mut self, w: u32) {
        self.same = false;
        let r = &mut self.raster;
        (r.cull_front, r.cull_back, r.front_ccw) = (w & 1 != 0, w & 2 != 0, w & 4 == 0);
        self.offset_on = w >> 11 & 3 != 0;
        let lines = w >> 3 & 3 != 0 && w >> 5 & 7 == 1;
        if lines != self.key.lines {
            self.key.lines = lines;
            self.key_changed = true;
        }
    }
    /// PA_CL_CLIP_CNTL: whether the first of the six planes that can cut triangles does (the only one the game uses: in the mirror image on wet
    /// ground, for what is below it), and whether depth is held at the near or far plane instead of cut there. (The console has that choice for each
    /// of the two, a PC's card one for both.)
    pub fn clip(&mut self, w: u32) {
        self.same = false;
        self.raster.clamp = w >> 26 & 3 != 0;
        self.cut = w & 1 != 0;
    }
    /// Where that plane's four numbers lie: a way inwards in the picture's space, and how far along.
    pub fn plane(&mut self, address: u64) {
        self.same = false;
        self.plane = address;
    }
    /// The user registers a vertex program is given: its own, and where the plane lies that cuts what it draws (`shaders::PLANE_REGISTER`).
    fn vertex_words(&self, own: &[u32; 16], n: usize, cut: bool) -> ([u32; 16], usize) {
        if let Some(f) = self.flat {
            let mut u = *own;
            u[crate::nearer::REGISTER..].copy_from_slice(&f.way);
            return (u, 16);
        }
        if !cut {
            return (*own, n);
        }
        let mut u = *own;
        let at = self.core.space.find(self.plane).map_or(0, |(b, at)| b.address + at);
        let r = shaders::PLANE_REGISTER as usize;
        (u[r], u[r + 1]) = (at as u32, (at >> 32) as u32);
        (u, r + 2)
    }
    /// The same of a pixel program: its own, and for flat particles what ours reads instead, where the address of the game's table stands else, and how high the picture is, in one left free (`nearer::HEIGHT`).
    fn pixel_words(&self, own: &[u32; 16], n: usize) -> ([u32; 16], usize) {
        let Some(f) = self.flat else { return (*own, n) };
        let mut u = *own;
        (u[12], u[13], u[crate::nearer::HEIGHT]) = (f.same as u32, (f.same >> 32) as u32, f.half);
        (u, n.max(crate::nearer::HEIGHT + 1))
    }
    /// Depth bias: by the slope (in sixteenths) and constant. (Both faces are set alike.)
    pub fn bias(&mut self, slope: f32, constant: f32) {
        self.same = false;
        self.offset = [constant, 0.0, slope / 16.0];
    }

    pub fn primitive(&mut self, kind: u32) {
        let t = match kind {
            1 => Topology::Points,
            2 => Topology::Lines,
            3 => Topology::LineStrip,
            5 => Topology::TriangleFan,
            6 => Topology::TriangleStrip,
            _ => Topology::Triangles,
        };
        self.same &= t == self.topology;
        self.topology = t;
        self.quads = kind == 0x13;
        let class = match t {
            Topology::Points => t,
            Topology::Lines | Topology::LineStrip => Topology::Lines,
            _ => Topology::Triangles,
        };
        if class != self.key.topology {
            self.key.topology = class;
            self.key_changed = true;
        }
    }
    pub fn index_size(&mut self, wide: bool) {
        self.wide = wide;
    }
    pub fn index_count(&mut self, n: u32) {
        self.index_count = n;
    }
    pub fn index_buffer(&mut self, address: u64) {
        self.index = address;
    }
    pub fn instances(&mut self, n: u32) {
        self.instances = n;
    }
    pub fn arguments(&mut self, address: u64) {
        self.arguments = address;
    }

    // --- Order ----------------------------------------------------------------------------------------------------------

    /// What comes after sees everything that came before.
    pub fn barrier(&mut self) {
        self.wait = true;
    }
    /// What comes after waits for a label (`function` 5: at least `value`, 3: equal).
    pub fn wait_for(&mut self, address: u64, function: u32, value: u32) {
        self.wait = true;
        self.step(None, |_| format!("wait for label {address:#x} {} {value}", if function == 3 { "==" } else { ">=" }));
    }
    /// What the list couldn't do, for the list of a frame's steps.
    fn lose(&mut self, what: &str) {
        self.counts.lost += 1;
        self.step(None, |s| format!("LEFT OUT: {what} with {} (indices at {:#x}, quads {}, target changes {}, in a pass {})", s.drawn_with(), s.index, s.quads, s.targets_changed, s.in_pass));
    }

    fn end_pass(&mut self) {
        if self.in_pass {
            self.in_pass = false;
            self.tape.end();
            self.tape.buffers(Access::Color, Access::Color);
            self.tape.buffers(Access::Depth, Access::Depth);
            self.look_at_drawn();
            self.time();
            self.mark(|s| format!("a pass that ended with {} and {}", s.stages[VERTEX].program.map_or("-", |p| &p.name), s.stages[PIXEL].program.map_or("-", |p| &p.name)));
        }
    }

    /// A mark for `trail`, where it is on.
    fn mark(&mut self, name: impl FnOnce(&Self) -> String) {
        if let Some(t) = crate::trail::on() {
            let n = format!("{}: {}", self.part.join(" / "), name(self));
            let n = t.number(n, &mut self.steps);
            self.tape.other_anywhere(move |c| t.mark(c, n));
        }
    }

    /// The card's clock here, after all that has been done since the last time it was asked; where times are taken.
    fn time(&mut self) {
        if !crate::trail::timing() {
            return;
        }
        let name = self.since.iter().map(|(n, k)| if *k > 1 { format!("{n} x {k}") } else { n.clone() }).collect::<Vec<_>>().join(", ");
        if let Some(q) = self.core.g.query(gpu::Query::Time) {
            self.since.clear();
            self.tape.other_anywhere(move |c| c.note_time(q));
            self.times.push((q, name));
        }
    }
    fn did(&mut self, what: impl FnOnce(&Self) -> String) {
        if crate::trail::timing() {
            let n = what(self);
            match self.since.iter_mut().find(|x| x.0 == n) {
                Some(x) => x.1 += 1,
                None => self.since.push((n, 1)),
            }
        }
    }

    /// A step for the list of what a frame does, where it is asked for.
    #[inline]
    fn step(&mut self, arguments: Option<(u64, u32)>, what: impl FnOnce(&Self) -> String) {
        if crate::trail::tracing() {
            let what = format!("{} | {}", self.part.join(" / "), what(self));
            self.trace.push(crate::trail::Step { what, arguments });
        }
    }
    fn dispatched(&self) -> String {
        format!("{} {}", self.part.join(" / "), self.stages[COMPUTE].program.map_or("-".into(), |p| p.name.replace("a program ", "")))
    }
    fn drawn_with(&self) -> String {
        let name = |s: usize| self.stages[s].program.map_or("-".into(), |p| p.name.replace("a program ", ""));
        let t: Vec<String> = self.colors.iter().flatten().map(|t| format!("{}{}", t.texture.name, if t.layer + t.mip > 0 { format!("[{} {}]", t.mip, t.layer) } else { String::new() })).collect();
        let d = self.depth.as_ref().map_or(String::new(), |t| format!(" depth {}[{}]", t.texture.name, t.layer));
        let r = &self.raster;
        let cull = ["", " cull front", " cull back", " cull all"][r.cull_front as usize | (r.cull_back as usize) << 1];
        let depth = if r.depth_test { format!(" depth {:?}{}", r.depth_compare, if r.depth_write { " written" } else { "" }) } else { String::new() };
        let mut offset = if self.offset_on { format!(" offset {:?}", self.offset) } else { String::new() };
        if self.cut {
            let four: Vec<String> = (0..4).map(|i| self.core.space.read(self.plane + 4 * i).map_or("-".into(), |w| f32::from_bits(w).to_string())).collect();
            offset += &format!(" cut by the plane {} at {:x}", four.join(" "), self.plane);
        }
        let mut now = *r;
        self.stencil_values(&mut now);
        let stencil = if r.stencil { format!(" stencil {} ops {:?} ref {:#x} read {:#x} written {:#x}", r.front.compare, r.front.ops, now.stencil_ref, now.stencil_read, now.stencil_write) } else { String::new() };
        let v = &self.viewport;
        // (CB_BLEND_CONTROL's factors: source, destination; for alpha where they are others.)
        let blend: Vec<String> = self.key.blend.iter().enumerate().filter(|(i, w)| *w >> 30 & 1 != 0 && self.colors[*i].is_some()).map(|(i, w)| format!("{i}: {} {} op {}{}", w & 31, w >> 8 & 31, w >> 5 & 7, if w >> 29 & 1 != 0 { format!(" alpha {} {} op {}", w >> 16 & 31, w >> 24 & 31, w >> 21 & 7) } else { String::new() })).collect();
        let blend = if blend.is_empty() { String::new() } else { format!(" blend {}", blend.join(", ")) };
        format!("{} {} to {}{d};{depth}{stencil}{cull} {}{offset}{blend} mask {:x} view {}x{} at {} {} depth {}..{}{}", name(VERTEX), name(PIXEL), t.join(" "), if r.front_ccw { "ccw" } else { "cw" }, self.mask, v.width, v.height, v.x, v.y, v.min, v.max, self.reading(&[VERTEX, PIXEL]))
    }
    /// The targets among the pictures the programs of these stages read or write, and how many others.
    fn reading(&self, stages: &[usize]) -> String {
        let (mut l, mut others) = (Vec::new(), 0);
        for &s in stages {
            let Some((p, x)) = self.stages[s].program.and_then(|p| Some((p, self.core.programs.shader(p)?))) else { continue };
            let mut touches = Vec::new();
            x.reach.look(&self.stages[s].user[..(p.registers as usize).clamp(1, 16)], &|a| self.core.space.read(a), &mut touches);
            for t in touches {
                let Touch::Image { number, how } = t else { continue };
                match self.core.textures.by_number(number) {
                    Some((t, _)) if t.name.contains("target") || how != How::Read || crate::trail::VALUES.load(std::sync::atomic::Ordering::Relaxed) => l.push(format!("{}{}{}", if how == How::Read { "" } else { "written: " }, t.name, if crate::trail::VALUES.load(std::sync::atomic::Ordering::Relaxed) { format!(" (number {number}, image {:x})", Arc::as_ptr(&t.image) as usize) } else { String::new() })),
                    None if crate::trail::VALUES.load(std::sync::atomic::Ordering::Relaxed) => l.push(format!("number {number} that is no picture's")),
                    _ => others += 1,
                }
            }
        }
        let memory: String = stages.iter().filter(|s| **s != COMPUTE).filter_map(|s| Some((&self.stages[*s], self.stages[*s].program?))).map(|(b, p)| crate::trail::memory(self.core, p, &b.user, true)).collect();
        if l.is_empty() && others == 0 { memory } else { format!(" reads {} and {others} others{memory}", l.join(", ")) }
    }

    /// For `trail::COUNTING`: what the draw just recorded reaches for.
    #[inline]
    fn count_touched(&self, indices: Option<(u32, u32)>) {
        if crate::trail::counting() {
            let of: Vec<_> = [VERTEX, PIXEL].iter().filter_map(|s| self.stages[*s].program.map(|p| (p, &self.stages[*s].user[..]))).collect();
            let size = if self.wide { 4 } else { 2 };
            let i = indices.filter(|_| self.index & TURNED == 0 && self.index != OF_QUADS).map(|(first, n)| (self.index + first as u64 * size, self.index + (first + n) as u64 * size));
            crate::trail::touched(self.core, &of, i);
        }
    }

    /// For `trail::PICK`: the card counts what the next draw leaves.
    fn count_from(&mut self) -> Option<u32> {
        crate::trail::picked().filter(|_| self.area.0 >= 1920)?;
        let q = self.core.g.query(gpu::Query::Samples)?;
        self.tape.other(move |c| c.count_samples(q, true));
        Some(q)
    }
    fn count_to(&mut self, q: Option<u32>, what: impl FnOnce(&Self) -> String) {
        let Some(q) = q else { return };
        let what = what(self);
        self.tape.other(move |c| c.count_samples(q, false));
        let programs = [VERTEX, PIXEL].iter().filter_map(|s| self.stages[*s].program.map(|p| (p.name.clone(), self.stages[*s].user))).collect();
        crate::trail::pick(crate::trail::Picked { question: q, what: format!("{} | {what} {}", self.part.join(" / "), self.drawn_with()), programs });
    }

    // --- Counts of points ----------------------------------------------------------------------------------------------
    //
    // The engine finds out so how much of a lamp is seen, and makes its glare as bright: a small shape in the lamp's place, drawn once with the depth
    // test and once without. The console's card has eight parts (the Pro's sixteen) that count for themselves: a count is two numbers of 64 bits for
    // each, before and after, and whoever wants it adds up the differences. Here the first is always 0 and the second what one of our questions says.

    /// DB_COUNT_CONTROL: from here on points are counted, or no longer.
    pub fn counting(&mut self, on: bool) {
        if self.counting != on {
            self.end_pass();
            self.counting = on;
            if !on {
                self.count_points(None);
                self.put_counts();
            }
        }
    }
    /// What is drawn from here on counts for this place in memory (none: for nothing).
    pub fn count_points(&mut self, to: Option<u64>) {
        self.counted.extend(self.count.take());
        self.count = to.map(|a| (a, Vec::new()));
    }
    /// Asks the card for the points of the draw that comes next.
    fn ask(&mut self) -> Option<u32> {
        let (_, asked) = self.count.as_mut().filter(|c| c.1.len() < COUNTERS && POINTS.load(Relaxed))?;
        let q = self.core.g.query(gpu::Query::Samples)?;
        asked.push(q);
        self.tape.other(move |c| c.count_samples(q, true));
        Some(q)
    }
    fn asked(&mut self, q: Option<u32>) {
        if let Some(q) = q {
            self.tape.other(move |c| c.count_samples(q, false));
        }
    }
    fn put_counts(&mut self) {
        let l = std::mem::take(&mut self.counted);
        let core = self.core;
        crate::trail::note_counts(core, &l);
        // (There are thousands of questions, taken in turns: the card is long done with these when they come up again.)
        l.iter().flat_map(|c| &c.1).for_each(|q| core.g.forget(gpu::Query::Samples, *q));
        let l: Vec<_> = l.into_iter().filter_map(|(a, asked)| core.space.find(a).map(|(b, at)| (b, at, asked))).collect();
        if l.is_empty() {
            return;
        }
        self.counts.points += l.len() as u32;
        let kind = self.kind;
        if core.keeping.load(Relaxed) {
            self.kind(false);
        }
        self.other_anywhere(move |c| {
            c.buffers(Access::All, Access::CopyTo);
            c.barriers();
            l.iter().for_each(|(b, at, _)| c.fill_buffer(b, *at, 32 * COUNTERS as u64, 0));
            c.buffers(Access::CopyTo, Access::CopyTo);
            c.barriers();
            for (b, at, asked) in &l {
                asked.iter().enumerate().for_each(|(i, q)| c.put_samples(*q, b, at + 16 * i as u64 + 8));
            }
            c.buffers(Access::CopyTo, Access::All);
        });
        if let Some(k) = kind {
            self.kind(k);
        }
    }

    /// Clears asked for and not yet part of a pass.
    fn settle_clears(&mut self) {
        if !self.in_pass && (self.clear_colors.iter().any(|c| c.is_some()) || self.clear_depth.is_some() || self.clear_stencil.is_some()) {
            self.begin_pass();
        }
        self.end_pass();
    }

    /// Outside any pass, with what was waited for asked for.
    fn ordered(&mut self) {
        self.settle_clears();
        if self.wait {
            self.wait = false;
            self.counts.barriers += 1;
            if !self.since.is_empty() {
                self.time();
            }
            self.tape.buffers(Access::All, Access::All);
            self.step(None, |_| "a full stop".into());
        }
    }
    /// Pictures of what the pass that has just ended drew to. (What is bound may be others by now: those are kept apart.)
    fn look_at_drawn(&mut self) {
        if crate::trail::looking() {
            let l = std::mem::take(&mut self.drawn_to);
            let with = self.drawn_with();
            let with = with.split(" to ").next().unwrap_or_default().to_string();
            l.into_iter().for_each(|(t, mip, layer)| self.look_at(&t, mip, layer, &with));
        }
    }
    /// A small picture of a texture as it is at this place of the list (`trail::LOOKING`).
    fn look_at(&mut self, t: &Arc<Texture>, mip: u32, layer: u32, with: &str) {
        self.looks += 1;
        let part = self.part.join(" ");
        let what = format!("{part}-{:03} {}[{mip} {layer}] {with}", self.looks, t.name);
        if let Some(f) = crate::trail::look(self.core.g, t, mip, layer, &part, what) {
            self.tape.other(f);
        }
    }
    /// The same of all that the compute step just recorded writes.
    fn look_at_written(&mut self, p: &Program, words: &[u32]) {
        let (core, mut l) = (self.core, Vec::new());
        let Some(s) = core.programs.shader(p) else { return };
        s.reach.look(words, &|a| core.space.read(a), &mut l);
        for t in l {
            if let Touch::Image { number, how: How::Written } = t
                && let Some((t, mip)) = core.textures.by_number(number)
            {
                self.look_at(&t, mip, 0, &p.name.replace("a program ", ""));
            }
        }
    }
    /// The same, and done.
    fn outside(&mut self) -> &mut Tape {
        self.ordered();
        self.tape.barriers();
        &mut self.tape
    }
    /// The targets the program of a stage writes, and those it reads.
    fn looked_at(&self, stage: usize) -> (Vec<Arc<Texture>>, Vec<Arc<Texture>>) {
        let (mut written, mut read) = (vec![], vec![]);
        let Some((p, x)) = self.stages[stage].program.and_then(|p| Some((p, self.core.programs.shader(p)?))) else { return (written, read) };
        let mut touches = Vec::new();
        x.reach.look(&self.stages[stage].user[..(p.registers as usize).clamp(1, 16)], &|a| self.core.space.read(a), &mut touches);
        let made = self.core.textures.made();
        for t in touches {
            let Touch::Image { number, how } = t else { continue };
            self.core.textures.known(number, &p.name);
            if let Some(t) = made.iter().find(|t| (t.slots.first..t.slots.first + t.slots.count).contains(&number)) {
                if how == How::Read { read.push(t.clone()) } else { written.push(t.clone()) }
            }
        }
        (written, read)
    }
    /// Whether a compute step writes something of the picture's shape.
    fn makes_picture(&self, p: &Program, user: &[u32; 16]) -> bool {
        let (Some(shape), Some(x)) = (self.core.again.get(), self.core.programs.shader(p)) else { return false };
        if !x.images.iter().any(|i| i.storage) {
            return false;
        }
        let mut touches = Vec::new();
        x.reach.look(&user[..(p.registers as usize).clamp(1, 16)], &|a| self.core.space.read(a), &mut touches);
        touches.iter().any(|t| match t {
            Touch::Image { number, how } if *how != How::Read => self.core.textures.by_number(*number).is_some_and(|(t, mip)| shape((t.image.desc.width >> mip).max(1), (t.image.desc.height >> mip).max(1))),
            _ => false,
        })
    }
    /// What follows is done again when the frame is drawn once more, or isn't.
    fn kind(&mut self, again: bool) {
        if self.kind != Some(again) {
            self.kind = Some(again);
            self.tape.kind(again);
            self.stands();
        }
    }
    /// Something given to the programs that has to be made anew for that.
    #[inline]
    pub fn note(&mut self, m: crate::tape::Mark) {
        if self.tape.marks.last() != Some(&m) {
            self.tape.marks.push(m);
        }
    }
    /// Something the tape has no entry for, after which the card knows nothing of what it was told.
    fn other(&mut self, f: impl Fn(&mut Commands) + Send + Sync + 'static) {
        (self.worked, self.turning) = (true, None);
        self.outside().other(f);
        (self.told, self.same) = (Told::default(), false);
    }
    /// The same, reading and writing buffers only.
    fn other_anywhere(&mut self, f: impl Fn(&mut Commands) + Send + Sync + 'static) {
        (self.worked, self.turning) = (true, None);
        self.outside().other_anywhere(f);
        (self.told, self.same) = (Told::default(), false);
    }

    /// Whether the next draw looks at depth or stencil, or changes them.
    fn uses_depth(&self) -> bool {
        self.raster.depth_test || self.raster.depth_write || self.raster.stencil || self.bounded
    }
    fn begin_pass(&mut self) -> bool {
        if self.in_pass {
            self.tape.end();
            self.tape.buffers(Access::Color, Access::Color);
            self.tape.buffers(Access::Depth, Access::Depth);
            self.in_pass = false;
            self.look_at_drawn();
        }
        if !self.since.is_empty() {
            self.time();
        }
        self.targets_changed = false;
        if self.wait {
            self.wait = false;
            self.counts.barriers += 1;
            self.tape.buffers(Access::All, Access::All);
            self.step(None, |_| "a full stop".into());
        }
        let mut p = Begun { colors: [None; 8], depth: None, size: (u32::MAX, u32::MAX, u32::MAX), keep: Vec::new(), counts: false, rate: self.rates.as_ref().map(|r| (&raw const r.view, self.core.g.caps.coarse)) };
        let mut formats = [Format::NONE; 8];
        for (i, t) in self.colors.iter().enumerate() {
            let Some(t) = t else { continue };
            match t.texture.target(t.mip, t.layer, t.layers, t.format) {
                Ok(v) => {
                    let load = self.clear_colors[i].take().map_or(Load::Keep, Load::Clear);
                    p.colors[i] = Some((v, load));
                    p.keep.push(t.texture.clone());
                    formats[i] = t.format;
                    let s = t.size();
                    p.size = (p.size.0.min(s.0), p.size.1.min(s.1), p.size.2.min(t.layers));
                }
                Err(e) => gpu::say(2, &format!("{}: {e}", t.texture.name)),
            }
        }
        let mut depth = Format::NONE;
        // (The game leaves old depth targets set. A pass only covers what all its targets have, so a smaller one that nothing uses
        // would cut the picture; the console takes no notice of it.)
        self.left_out = self.depth.as_ref().is_some_and(|t| {
            let s = t.size();
            p.size.0 != u32::MAX && (s.0 < p.size.0 || s.1 < p.size.1) && self.clear_depth.is_none() && self.clear_stencil.is_none() && !self.uses_depth()
        });
        if let Some(t) = self.depth.as_ref().filter(|_| !self.left_out) {
            match t.texture.target(t.mip, t.layer, t.layers, t.format) {
                Ok(v) => {
                    let d = self.clear_depth.take().map_or(Load::Keep, |d| Load::Clear([d, 0.0, 0.0, 0.0]));
                    let s = self.clear_stencil.take().map_or(Load::Keep, |s| Load::Clear([0.0, s as f32, 0.0, 0.0]));
                    p.depth = Some((v, d, s, false));
                    p.keep.push(t.texture.clone());
                    depth = t.format;
                    let s = t.size();
                    p.size = (p.size.0.min(s.0), p.size.1.min(s.1), p.size.2.min(t.layers));
                }
                Err(e) => gpu::say(2, &format!("{}: {e}", t.texture.name)),
            }
        }
        self.clear_colors = [None; 8];
        (self.clear_depth, self.clear_stencil) = (None, None);
        if (formats, depth) != (self.key.colors, self.key.depth) {
            (self.key.colors, self.key.depth) = (formats, depth);
            self.key_changed = true;
        }
        if p.size.0 == u32::MAX {
            return false;
        }
        self.area = p.size;
        if crate::trail::looking() {
            self.drawn_to = self.colors.iter().flatten().chain(&self.depth).map(|t| (t.texture.clone(), t.mip, t.layer)).collect();
        }
        self.counts.passes += 1;
        if self.core.keeping.load(std::sync::atomic::Ordering::Relaxed)
            && let Some(shape) = self.core.again.get()
        {
            self.kind((self.repeat || shape(p.size.0, p.size.1)) && !self.counting);
        }
        self.tape.begin(p, self.counting, self.repeat);
        self.in_pass = true;
        self.did(|s| {
            let t: Vec<&str> = s.colors.iter().flatten().chain(&s.depth).map(|t| t.texture.name.as_str()).collect();
            format!("pass {} to {}", s.part.join(" / "), t.join(" "))
        });
        true
    }

    // --- Work -----------------------------------------------------------------------------------------------------------

    /// Everything a draw needs. False: something is missing, the draw is left out.
    fn ready(&mut self) -> bool {
        if self.same && self.goes_on() {
            if *CHECKS {
                self.checks();
            }
            return true;
        }
        let ready = self.ready_for([NO_RECORD; 2]);
        self.same = ready && !crate::watch::on() && [VERTEX, PIXEL].iter().all(|s| self.stages[*s].slots == 0 && !self.light[*s] && self.stages[*s].program.is_none_or(|p| p.settled()));
        ready
    }
    /// Most draws need nothing but other registers than the one before them, and what those lead to is of the same kind: then only they are told. False: it has to be looked at whole.
    #[inline]
    fn goes_on(&mut self) -> bool {
        if self.wait || self.targets_changed || !self.in_pass || self.key_changed || self.left_out && self.uses_depth() {
            return false;
        }
        let of = |s: usize, now: u16| {
            let b = &self.stages[s];
            b.program.filter(|_| b.typed != Some(false)).map_or(now, |p| self.core.programs.formats(p, &b.user, &self.core.space))
        };
        if [of(VERTEX, self.key.formats[0]), of(PIXEL, self.key.formats[1])] != self.key.formats {
            return false;
        }
        let Some(vertex) = self.stages[VERTEX].program else { return false };
        let (u, n) = self.vertex_words(&self.stages[VERTEX].user, (vertex.registers as usize).max(1), self.key.cut);
        let of_pixel = self.stages[PIXEL].program.map(|p| self.pixel_words(&self.stages[PIXEL].user, (p.registers as usize).max(1)));
        let (c, told) = (&mut self.tape, &mut self.told);
        Self::words(c, told, 0, &u, n);
        if let Some(p) = self.stages[PIXEL].program {
            let (u, n) = of_pixel.unwrap_or((self.stages[PIXEL].user, (p.registers as usize).max(1)));
            Self::words(c, told, 1, &u, n);
        }
        true
    }
    /// (`ISS_SAME=1`, a test: the whole way has nothing to add to the short one.)
    #[cold]
    fn checks(&mut self) {
        let (before, passes) = (self.tape.entries_made(), self.counts.passes);
        let ready = self.ready_for([NO_RECORD; 2]);
        static SAID: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        static RIGHT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        if !ready || self.tape.entries_made() != before || self.counts.passes != passes {
            if SAID.fetch_add(1, Relaxed) < 20 {
                gpu::say(2, &format!("FAULT: a draw was told less than it needs ({} more, ready {ready})", self.tape.entries_made() - before));
            }
        } else if (RIGHT.fetch_add(1, Relaxed) + 1).is_multiple_of(1_000_000) {
            gpu::say(1, "a million draws more told the short way were right");
        }
    }
    fn ready_for(&mut self, record: [u8; 2]) -> bool {
        self.same = false;
        let Some(vertex) = self.stages[VERTEX].program else { return false };
        let cut = self.cut && self.plane != 0 && vertex.registers <= shaders::PLANE_REGISTER && PLANES.load(Relaxed);
        if self.cut != cut {
            static SAID: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
            if !SAID.swap(true, std::sync::atomic::Ordering::Relaxed) {
                gpu::say(1, &format!("{} is to be cut by a plane, but {}", vertex.name, if self.plane == 0 { "none was set" } else { "takes all registers itself" }));
            }
        }
        if cut != self.key.cut {
            self.key.cut = cut;
            self.key_changed = true;
        }
        if self.key.record != record {
            self.key.record = record;
            self.key_changed = true;
        }
        self.hand_over(VERTEX);
        self.hand_over(PIXEL);
        for (stage, bit) in [(VERTEX, 1u8), (PIXEL, 2)] {
            let Some(p) = self.stages[stage].program else {
                self.key.again &= !(bit * 5 | bit << 4);
                continue;
            };
            if !p.settled() {
                self.core.programs.settle(p, &self.stages[stage].user, &self.core.space);
            }
            if self.light[stage] {
                self.core.programs.light(p, &self.stages[stage].user, &self.core.space, &self.core.textures);
            }
            let now = if p.again() { bit } else { 0 } | if p.degamma() { bit << 2 } else { 0 } | if p.ours && (self.flat.is_none() || p.not_by_hand()) { bit << 4 } else { 0 };
            if now != self.key.again & (bit * 5 | bit << 4) {
                self.key.again = self.key.again & !(bit * 5 | bit << 4) | now;
                self.key_changed = true;
            }
        }
        let blocks = if self.rates.is_some() { crate::programs::BY_BLOCKS } else { 0 };
        if self.key.again & crate::programs::BY_BLOCKS != blocks {
            self.key.again ^= crate::programs::BY_BLOCKS;
            self.key_changed = true;
        }
        if (self.wait || self.targets_changed || !self.in_pass || self.left_out && self.uses_depth()) && !self.begin_pass() {
            return false;
        }
        // (The formats this draw's buffers have: its pipeline is made for them. Not where the card names the tables they stand in.)
        let formats = if record == [NO_RECORD; 2] {
            let mut of = |s: usize| {
                let b = &mut self.stages[s];
                let Some(p) = b.program.filter(|_| b.typed != Some(false)) else { return 0 };
                b.typed = p.goes_by_formats();
                self.core.programs.formats(p, &b.user, &self.core.space)
            };
            [of(VERTEX), of(PIXEL)]
        } else {
            [0; 2]
        };
        if self.key.formats != formats {
            self.key.formats = formats;
            self.key_changed = true;
        }
        if self.key_changed {
            self.key_changed = false;
            let written = self.stages[PIXEL].program.map_or(0, |p| p.source.registers.get(11).copied().unwrap_or(0));
            self.key.mask = if self.colors_off { 0 } else { self.mask & written };
            for i in 0..8 {
                // (What nothing is drawn to doesn't make another pipeline.)
                if self.key.colors[i] == Format::NONE {
                    self.key.mask &= !(15 << (4 * i));
                }
            }
            self.pipeline = Some(self.core.programs.graphics(&self.key));
        }
        let Some(pipeline) = self.pipeline else { return false };
        let has_depth = self.key.depth != Format::NONE;
        let mut raster = self.raster;
        raster.bias = if self.offset_on { self.offset } else { [0.0; 3] };
        self.stencil_values(&mut raster);
        raster.depth_test &= has_depth;
        raster.stencil &= self.key.depth.class() == gpu::FormatClass::DepthStencil;
        raster.bounds = (self.bounded && has_depth && BOUNDS.load(Relaxed)).then_some(self.bounds);
        self.raster.own = self.reads_own();
        raster.own = self.raster.own;
        self.place(pipeline, &raster);
        let (u, n) = self.vertex_words(&self.stages[VERTEX].user, (vertex.registers as usize).max(1), self.key.cut);
        let of_pixel = self.stages[PIXEL].program.map(|p| self.pixel_words(&self.stages[PIXEL].user, (p.registers as usize).max(1)));
        let (c, told) = (&mut self.tape, &mut self.told);
        Self::words(c, told, 0, &u, n);
        if let Some(p) = self.stages[PIXEL].program {
            let (u, n) = of_pixel.unwrap_or((self.stages[PIXEL].user, (p.registers as usize).max(1)));
            Self::words(c, told, 1, &u, n);
            if crate::watch::on() {
                crate::watch::say(self.core, "pixels", &p.name, &self.stages[PIXEL].user);
            }
        }
        if crate::watch::on() {
            crate::watch::say(self.core, "vertices", &vertex.name, &self.stages[VERTEX].user);
        }
        true
    }

    /// Which targets of its own pass the draw reads: 1 colours, 2 depth. A program does or doesn't: it is looked at as it comes first, and now and then again, as
    /// what it is handed may differ from pass to pass. (`ISS_OWN=1`: also where the card needn't know, to tell of targets that weren't made for it.)
    fn reads_own(&self) -> u8 {
        static LOOK: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| std::env::var("ISS_OWN").is_ok_and(|v| v == "1"));
        let Some(p) = self.stages[PIXEL].program.filter(|_| self.core.g.caps.loops_told || *LOOK || crate::tape::JOIN.load(Relaxed)) else { return 0 };
        // (Each thread counts by itself when it is time to look again: a count with the program, which all of them were at with every draw, held them up.)
        thread_local!(static ASKED: std::cell::Cell<u32> = const { std::cell::Cell::new(0) });
        let n = p.own.load(Relaxed);
        let mut own = n & 3;
        let asked = ASKED.get().wrapping_add(1);
        ASKED.set(asked);
        if n >> 2 < 8 || asked.is_multiple_of(65536) {
            own |= self.looks_at_own(p) as u32;
            if n >> 2 < 8 {
                p.own.fetch_add(4, Relaxed);
            }
            p.own.fetch_or(own, Relaxed);
        }
        own as u8
    }
    fn looks_at_own(&self, p: &Program) -> u8 {
        let Some(x) = self.core.programs.shader(p) else { return 0 };
        let mut touches = Vec::new();
        x.reach.look(&self.stages[PIXEL].user[..(p.registers as usize).clamp(1, 16)], &|a| self.core.space.read(a), &mut touches);
        let read: Vec<u32> = touches.iter().filter_map(|t| if let Touch::Image { number, how: How::Read } = t { Some(*number) } else { None }).collect();
        let mine = |t: &Target| {
            let yes = self.core.textures.shows(&t.texture, &read);
            if yes && t.texture.image.desc.usage & gpu::usage::OWN == 0 {
                self.core.textures.found_looped(&t.texture, &p.name);
            }
            yes
        };
        self.colors.iter().flatten().filter(|t| mine(t)).count().min(1) as u8 | (self.depth.as_ref().is_some_and(mine) as u8) << 1
    }
    /// Tells the card a draw's pipeline and state, as far as it doesn't know them.
    #[inline]
    fn place(&mut self, pipeline: &'static Planned, raster: &RasterState) {
        // The rectangle drawn to is cut to the targets: nothing may go beyond them.
        let v = self.viewport;
        let s = if self.scissor_on { self.scissor } else { [0, 0, 16384, 16384] };
        let (x0, y0) = (s[0].max(v.x as i32).max(0), s[1].max(v.y as i32).max(0));
        let (x1, y1) = (s[2].min((v.x + v.width) as i32).min(self.area.0 as i32), s[3].min((v.y + v.height) as i32).min(self.area.1 as i32));
        let mut rect = Rect { x: x0, y: y0, width: (x1 - x0).max(0) as u32, height: (y1 - y0).max(0) as u32 };
        if let Some((x, y)) = crate::trail::picked().filter(|_| self.area.0 >= 1920) {
            let there = (x0..x1).contains(&x) && (y0..y1).contains(&y);
            rect = Rect { x, y, width: there as u32, height: there as u32 };
        }
        let (c, told) = (&mut self.tape, &mut self.told);
        let a = pipeline as *const Planned as usize;
        if told.graphics != a {
            told.graphics = a;
            self.counts.pipelines += 1;
            c.pipeline(pipeline);
        }
        // (Few draws use it: told each time, wherever the list is cut.)
        if crate::programs::constant_color(self.key.blend[0]) {
            let k = self.constant;
            c.other(move |c| c.blend_constants(k));
        }
        if told.raster != Some(*raster) {
            c.raster(raster);
            told.raster = Some(*raster);
        }
        if told.view != Some((v, rect)) {
            told.view = Some((v, rect));
            c.view(v, rect);
        }
        if told.topology != Some(self.topology) {
            told.topology = Some(self.topology);
            c.topology(self.topology);
        }
    }

    /// Tells the card the user registers of a half that it doesn't know yet.
    #[inline]
    fn words(c: &mut Tape, told: &mut Told, half: usize, w: &[u32; 16], n: usize) {
        // (All sixteen at once, those that count: a comparison or a copy of so many as it happens to be is a call each time.)
        const COUNT: [[u32; 16]; 17] = {
            let mut l = [[0; 16]; 17];
            let mut n = 0;
            while n <= 16 {
                let mut i = 0;
                while i < n {
                    l[n][i] = !0;
                    i += 1;
                }
                n += 1;
            }
            l
        };
        let (n, at) = (n.min(16), half * 16);
        let count = &COUNT[n];
        let t: &mut [u32; 16] = (&mut told.words[at..at + 16]).try_into().unwrap();
        let mut others = 0;
        for i in 0..16 {
            others |= (t[i] ^ w[i]) & count[i];
        }
        let known = told.known[half] as usize;
        if n <= known && others == 0 {
            return;
        }
        for i in 0..16 {
            t[i] ^= (t[i] ^ w[i]) & count[i];
        }
        told.known[half] = known.max(n) as u32;
        c.some_words(at as u32, w, n);
    }

    /// Says on the tape how things stand, when it is time: it can be cut there.
    #[inline]
    fn stand(&mut self) {
        if self.tape.due() {
            self.stands();
        }
    }
    fn stands(&mut self) {
        let t = &self.told;
        // SAFETY: slots of draws' pipelines are never freed.
        let pipeline = unsafe { (t.graphics as *const Planned).as_ref() };
        let index = t.index.and_then(|(a, wide)| self.indices_at(a).map(|(b, at)| (b, at, wide)));
        let s = State { pass: self.in_pass.then(|| self.tape.pass()), pipeline, raster: t.raster, view: t.view, topology: t.topology, index, words: t.words, known: t.known };
        self.tape.state(s);
    }

    /// Where a draw's first instance stands in the registers (zero, unless the game sets it).
    fn first_instance(&self) -> u32 {
        let b = &self.stages[VERTEX];
        b.program.and_then(|p| p.instance_register).map_or(0, |r| b.user[r as usize])
    }

    fn indices_at(&self, address: u64) -> Option<(&'static gpu::Buffer, u64)> {
        match address {
            OF_QUADS => Some((&self.core.quads, 0)),
            a if a & TURNED != 0 => Some((&self.core.turned_lists.buffer, a & !TURNED)),
            a => self.core.space.find(a),
        }
    }
    /// Takes the indices set for those of quads, `count` of them, and puts triangles in their place. (What was set is given back.)
    fn turn_indices(&mut self, count: u32) -> Option<u64> {
        let frame = self.core.frame.load(std::sync::atomic::Ordering::Relaxed);
        let at = self.core.turned_lists.list(&self.core.space, self.index, count, self.wide, frame)?;
        Some(std::mem::replace(&mut self.index, at | TURNED))
    }
    fn indices(&mut self) -> bool {
        if self.told.index == Some((self.index, self.wide)) {
            return true;
        }
        let Some((b, at)) = self.indices_at(self.index) else { return false };
        self.told.index = Some((self.index, self.wide));
        self.tape.index_buffer(b, at, self.wide);
        true
    }

    pub fn draw(&mut self, count: u32) {
        if self.quads {
            let before = (self.index, self.wide);
            (self.index, self.wide) = (OF_QUADS, true);
            self.quads = false;
            self.draw_indexed(0, (count / 4).min(crate::QUADS) * 6);
            self.quads = true;
            (self.index, self.wide) = before;
            return;
        }
        if !self.ready() {
            self.lose("a draw");
            return;
        }
        let first = self.first_instance();
        self.counts.draws += 1;
        self.step(None, |s| format!("draw {count} x {} with {}", s.instances, s.drawn_with()));
        self.count_touched(None);
        if count <= 6 && self.core.learning.load(std::sync::atomic::Ordering::Relaxed) {
            let (_, read) = self.looked_at(PIXEL);
            if let Some(p) = self.tape.pictures.last_mut() {
                p.read.extend(read);
            }
        }
        let (q, asked) = (self.count_from(), self.ask());
        self.tape.draw(count, self.instances, 0, first);
        self.asked(asked);
        self.count_to(q, |_| format!("draw {count}"));
        self.stand();
    }

    /// The indexed draws to come take their arguments from there, whatever the game says: the card has had its word on them.
    pub fn drawn_by(&mut self, arguments: u64) {
        self.by = Some(arguments);
    }
    /// No longer. What those draws needed is given back, to draw them again without asking the game (`draw_again`); `true`: that
    /// holds as long as the circumstances do.
    pub fn drawn(&mut self) -> (Vec<Prepared>, bool) {
        self.by = None;
        let l = std::mem::take(&mut self.kept);
        let settled = l.iter().all(|x| x.1);
        (l.into_iter().map(|x| x.0).collect(), settled)
    }
    /// A draw as it was before, with arguments from memory.
    pub fn draw_again(&mut self, p: &Prepared, arguments: u64) {
        let Some((b, at)) = self.core.space.find(arguments) else { return self.lose("a draw") };
        if (self.wait || self.targets_changed || !self.in_pass || self.left_out && self.uses_depth()) && !self.begin_pass() {
            return self.lose("a draw");
        }
        self.place(p.pipeline, &p.raster);
        (self.index, self.wide) = p.indices;
        if !self.indices() {
            return self.lose("a draw");
        }
        let (u, n) = self.vertex_words(&p.user[0], p.registers[0], p.cut);
        let (c, told) = (&mut self.tape, &mut self.told);
        Self::words(c, told, 0, &u, n);
        Self::words(c, told, 1, &p.user[1], p.registers[1]);
        self.counts.draws += 1;
        c.draw_indirect(b, at, true);
        self.stand();
        self.step(Some((arguments, 5)), |s| format!("a draw again with {}", s.drawn_with()));
    }

    #[inline]
    fn left_out_by_test(&self) -> bool {
        let (without, only) = (WITHOUT.load(Relaxed), ONLY.load(Relaxed));
        (without | only) != 0 && self.stages[PIXEL].program.is_some_and(|p| p.code == without || only != 0 && p.code != only && self.colors[0].is_some())
    }

    pub fn draw_indexed(&mut self, first: u32, count: u32) {
        if let Some(a) = self.by {
            let before = std::mem::replace(&mut self.arguments, a);
            self.draw_indirect(0, true);
            self.arguments = before;
            if let Some(p) = self.prepared(NO_RECORD) {
                self.kept.push(p);
            }
            return;
        }
        if self.quads {
            match self.turn_indices(first + count) {
                Some(before) => {
                    self.quads = false;
                    self.draw_indexed(first / 4 * 6, count / 4 * 6);
                    (self.quads, self.index) = (true, before);
                }
                None => self.lose("a draw of quads"),
            }
            return;
        }
        if self.left_out_by_test() || !self.ready() || !self.indices() {
            self.lose("a draw");
            return;
        }
        let instance = self.first_instance();
        self.counts.draws += 1;
        if self.casting != 0 {
            crate::trail::cast(self.casting, self.index + ((first as u64) << 1 << self.wide as u32), count, self.instances, self.stages[VERTEX].program.map_or(0, |p| p.hash));
        }
        self.step(None, |s| format!("draw indexed {count} from {first} x {} with {}", s.instances, s.drawn_with()));
        self.count_touched(Some((first, count)));
        let (q, asked) = (self.count_from(), self.ask());
        self.tape.draw_indexed(count, self.instances, first, instance);
        self.asked(asked);
        self.count_to(q, |s| format!("draw indexed {count} from {first} at {:#x} x {}", s.index, s.instances));
        self.stand();
    }

    /// What of the state at this moment, apart from what a material sets, decides about a draw: if it is the same, so is what
    /// `prepare` gives. `more`: what the caller knows besides.
    pub fn circumstances(&self, more: &[u32]) -> u64 {
        let r = &self.raster;
        let mut h = 0xCBF2_9CE4_8422_2325u64;
        let mut add = |v: u32| h = (h ^ v as u64).wrapping_mul(0x100_0000_01B3).rotate_left(23);
        for t in &self.colors {
            add(t.as_ref().map_or(0, |t| t.format.0 as u32));
        }
        add(self.depth.as_ref().map_or(0, |t| t.format.0 as u32));
        let on = [self.colors_off, r.depth_test, r.depth_write, r.stencil, r.clamp, self.cut && self.plane != 0].iter().fold(0, |w, b| w << 1 | *b as u32);
        add(on << 8 | r.depth_compare as u32);
        for f in [&r.front, &r.back] {
            add(u32::from_le_bytes([f.ops[0], f.ops[1], f.ops[2], f.compare]));
        }
        more.iter().for_each(|v| add(*v));
        h
    }

    /// Works out what draws with the programs, tables and state set now need, for `draw_counted`: each takes a pointer of its
    /// own in place of the table of resources set last (which only has to be one of its kind). None: not now. `true`: it holds
    /// for as long as the circumstances do.
    pub fn prepare(&mut self) -> Option<(Prepared, bool)> {
        let register = |b: &Bound| {
            // SAFETY: Sony's table of the program's slots: where the pointer goes, how many words it has.
            let (first, n) = if b.slots == 0 { (0, 0) } else { unsafe { (rd::<u8>(b.slots + 0x10), rd::<u8>(b.slots + 0x11)) } };
            if b.program.is_some() && n == 2 && first < 15 { first } else { NO_RECORD }
        };
        let record = [register(&self.stages[VERTEX]), register(&self.stages[PIXEL])];
        if !self.ready_for(record) {
            return None;
        }
        self.prepared(record[0])
    }
    /// What the draw needs that was just made ready.
    fn prepared(&self, record: u8) -> Option<(Prepared, bool)> {
        let has_depth = self.key.depth != Format::NONE;
        let mut raster = self.raster;
        raster.bias = if self.offset_on { self.offset } else { [0.0; 3] };
        self.stencil_values(&mut raster);
        raster.depth_test &= has_depth;
        raster.stencil &= self.key.depth.class() == gpu::FormatClass::DepthStencil;
        raster.bounds = (self.bounded && has_depth && BOUNDS.load(Relaxed)).then_some(self.bounds);
        let count = |s: usize| self.stages[s].program.map_or(0, |p| (p.registers as usize).max(1));
        let settled = [VERTEX, PIXEL].iter().all(|s| self.stages[*s].program.is_none_or(|p| p.settled()));
        Some((Prepared { pipeline: self.pipeline?, raster, indices: (self.index, self.wide), record, cut: self.key.cut, registers: [count(VERTEX), count(PIXEL)], user: [self.stages[VERTEX].user, self.stages[PIXEL].user] }, settled))
    }

    /// As many indexed draws as the card has counted, with arguments it wrote.
    pub fn draw_counted(&mut self, p: &Prepared, d: &Counted) {
        let find = |a: u64| self.core.space.find(a);
        let (Some((b, at)), Some((n, n_at)), Some((r, r_at))) = (find(d.draws), find(d.count), find(d.records)) else { return self.lose("counted draws") };
        if (self.wait || self.targets_changed || !self.in_pass || self.left_out && self.uses_depth()) && !self.begin_pass() {
            return self.lose("counted draws");
        }
        self.place(p.pipeline, &p.raster);
        (self.index, self.wide) = (d.indices, d.wide);
        if !self.indices() {
            return self.lose("counted draws");
        }
        let (mut u, n_words) = self.vertex_words(&p.user[0], p.registers[0], p.cut);
        let (c, told) = (&mut self.tape, &mut self.told);
        if p.record != NO_RECORD {
            let a = r.address + r_at;
            (u[p.record as usize], u[p.record as usize + 1]) = (a as u32, (a >> 32) as u32);
        }
        Self::words(c, told, 0, &u, n_words);
        Self::words(c, told, 1, &p.user[1], p.registers[1]);
        self.counts.draws += 1;
        c.draw_counted(b, at, n, n_at, d.most);
        self.stand();
        self.step(Some((d.count, 1)), |s| format!("up to {} draws with {}", d.most, s.drawn_with()));
    }

    /// A draw whose arguments lie in memory, at an offset from where `arguments` says.
    pub fn draw_indirect(&mut self, offset: u32, indexed: bool) {
        if self.quads {
            return self.draw_quads(offset, indexed);
        }
        let a = self.core.space.find(self.arguments + offset as u64);
        if !self.ready() || indexed && !self.indices() || a.is_none() {
            self.lose("a draw");
            return;
        }
        let (b, at) = a.unwrap();
        self.counts.draws += 1;
        self.step(Some((self.arguments + offset as u64, if indexed { 5 } else { 4 })), |s| format!("draw {}indirect with {}", if indexed { "indexed " } else { "" }, s.drawn_with()));
        self.tape.draw_indirect(b, at, indexed);
        self.stand();
    }

    /// The same for quads: arguments made by the card are first made into ones for triangles. Those of draws that follow each other go in one step, in front of the first of them. (Each had
    /// its own until 2026-12-25, with a full stop before and after it: 24 a frame, a tenth of the card's time.)
    fn draw_quads(&mut self, offset: u32, indexed: bool) {
        if self.stages[PIXEL].program.is_some_and(|p| p.code == WITHOUT.load(Relaxed)) {
            return;
        }
        let (core, address) = (self.core, self.arguments + offset as u64);
        let (Some((b, at)), Some(p)) = (core.space.find(address), crate::own::QUADS.pipeline(core.g)) else { return self.lose("a draw of quads") };
        let f = b.address + at;
        let read = Touch::Memory { from: address, to: address + 20, how: How::Read };
        // (Words: where the first goes, how many and which have indices, where they come from.)
        let with = self.turning.filter(|(_, w)| w[2] & 255 < TURNS && w[3] == (f >> 32) as u32);
        let (step, mut w) = with.unwrap_or_else(|| {
            let mut first = 0;
            while first % crate::TURNED + TURNS > crate::TURNED || first == 0 {
                first = core.turned.1.fetch_add(TURNS, std::sync::atomic::Ordering::Relaxed) + TURNS;
            }
            let t = core.turned.0.address + (first % crate::TURNED) as u64 * 20;
            let mut w = [0; 16];
            (w[0], w[1], w[3]) = (t as u32, (t >> 32) as u32, (f >> 32) as u32);
            (None, w)
        });
        let n = (w[2] & 255) as usize;
        w[2] = (w[2] + 1) | (indexed as u32) << (8 + n);
        w[4 + n] = f as u32;
        let to = (w[0] as u64 | (w[1] as u64) << 32) - core.turned.0.address + 20 * n as u64;
        let step = match (with, step) {
            (Some(_), Some(step)) => {
                self.tape.amend(step, w, n, read);
                Some(step)
            }
            (Some(_), None) => {
                let l = self.turned.last_mut().unwrap();
                (l.0, l.1[n]) = (w, read);
                None
            }
            (None, _) if self.worked => {
                self.barrier();
                self.run("quads", p, &w, [1; 3], &[read; TURNS as usize]);
                self.barrier();
                self.tape.steps.len().checked_sub(1).map(|n| n as u32)
            }
            (None, _) => {
                self.turned.push((w, [read; TURNS as usize]));
                None
            }
        };
        self.turning = Some((step, w));
        let before = (self.index, self.wide);
        if indexed {
            if self.turn_indices(self.index_count).is_none() {
                return self.lose("a draw of quads");
            }
        } else {
            (self.index, self.wide) = (OF_QUADS, true);
        }
        // (Flat particles: the card tests a depth that throws away nothing but what has faded out, and the state is as the game has it again behind them. Cut by the program's own word, its depth held within its range: a
        // corner right before the camera has none.)
        self.flat = self.flats();
        let state = self.raster;
        if let Some(f) = self.flat {
            (self.raster.depth_test, self.raster.depth_write, self.raster.depth_compare, self.raster.clamp) = (true, false, Compare::GreaterEqual, true);
            self.same = false;
            self.by_blocks(f.way);
        }
        let mut ready = self.ready();
        if ready && self.rates.is_some() && !self.pipeline.is_some_and(|p| p.is_there()) {
            // (Another picture than the last time, another pipeline: point by point until that is made. Nobody waits for it.)
            self.rates = None;
            self.end_pass();
            self.targets_changed = true;
            ready = self.ready();
        }
        if ready && self.indices() {
            self.counts.draws += 1;
            self.step(Some((address, 4)), |s| format!("draw quads indirect with {}", s.drawn_with()));
            self.tape.draw_indirect(&core.turned.0, to, true);
            self.stand();
        } else {
            self.lose("a draw of quads");
        }
        if self.flat.take().is_some() {
            self.raster = state;
            self.same = false;
            if self.rates.take().is_some() {
                // (Nothing else is made for such a pass.)
                self.end_pass();
                self.key_changed = true;
            } else if self.core.g.caps.coarse > 0 {
                self.core.programs.wants_blocks(&self.key);
                *self.core.blocks.last.lock() = Some(self.key);
            }
        }
        (self.index, self.wide) = before;
    }
    /// In front of a draw of smoke: where outlines run is looked for, and the draw gets a pass of its own in which its large squares are worked out by blocks elsewhere (`blocks.rs`). Not before its pipeline is there.
    fn by_blocks(&mut self, way: [u32; 2]) {
        let core = self.core;
        let Some(scene) = self.depth.clone().filter(|t| (t.mip, t.layer, t.layers) == (0, 0, 1)) else { return };
        if core.g.caps.coarse == 0 || !crate::own::BLOCKS.load(Relaxed) || !core.blocks.last.lock().is_some_and(|k| core.programs.has_blocks(&k)) {
            return;
        }
        let Some(r) = core.blocks.rates(core, &scene.texture) else { return };
        self.end_pass();
        if std::mem::take(&mut self.wait) {
            self.counts.barriers += 1;
            self.tape.buffers(Access::All, Access::All);
        }
        let (from, to) = (scene.texture.clone(), r.clone());
        self.tape.other(move |c| core.blocks.look(core, c, &from, &to, way));
        self.did(|s| format!("{}: outlines for smoke", s.part.join(" / ")));
        self.time();
        self.rates = Some(r);
        self.targets_changed = true;
    }
    /// Whether the draw at hand is a frame's flat particles, with our programs and without a test of the game's own. What is the same for all of it is gathered out of the pixel program's table and the four buffers it leads
    /// to (`programs/flat.frag`, `Same`). None: another draw, or something of it can't be read here: the game's own programs draw it then.
    fn flats(&self) -> Option<Flat> {
        let programs = [VERTEX, PIXEL].map(|s| self.stages[s].program);
        let theirs = programs.iter().zip(crate::own::FLAT).all(|(p, code)| p.is_some_and(|p| p.code == code && !p.not_by_hand()));
        if !theirs || self.raster.depth_test || self.key.cut || self.depth.is_none() {
            return None;
        }
        let core = self.core;
        let u = &self.stages[PIXEL].user;
        let place = |lo: u32, hi: u32| lo as u64 | (hi as u64 & 0xFFF) << 32;
        let word = |from: u64, n: u64| core.space.read(from + 4 * n);
        let table = place(u[12], u[13]);
        let t = |n: u64| word(table, n);
        let buffer = |n: u64| Some(place(t(n)?, t(n + 1)?));
        // (As the translator has it: a picture's first level counts from where it begins in the table, and one that is to be read as light has its twin behind them all: a sampler's bit 20.)
        let last = core.g.table_size() - 1;
        let picture = |w3: u32, w7: u32, sampler: u32| (w7.wrapping_add(w3 >> 12 & 15)).min(last) + (sampler >> 20 & 1) * (last + 1);
        let sampler = |w3: u32| w3 >> 12 & 2047;
        let twins = gpu::SAMPLER_TWINS;
        let (materials, sun, end, eye) = (buffer(48)?, buffer(52)?, buffer(56)?, buffer(60)?);
        let (b, at) = core.space.find(materials)?;
        let (materials, each) = (b.address + at, t(49)? >> 16 & 0x3FFF);
        let way = [word(eye, 8)?, word(eye, 9)?];
        let [a, b] = way.map(f32::from_bits);
        if !(a.is_finite() && b.is_finite() && b > 0.0) || (materials | each as u64) & 3 != 0 {
            return None;
        }
        let sheet = |n: u64| Some(picture(t(n + 3)?, t(n + 7)?, u[8]));
        let same: [u32; 24] = [
            [way[0], way[1], word(end, 48)?, word(end, 49)?],
            [word(sun, 20)?, word(sun, 21)?, word(sun, 22)?, 0],
            [word(sun, 24)?, word(sun, 25)?, word(sun, 26)?, 0],
            [sheet(16)?, sheet(24)?, sheet(0)?, sheet(32)?],
            [picture(t(11)?, t(15)?, t(44)?), sampler(t(47)?) | twins, picture(u[3], u[7], 0), sampler(t(43)?)],
            [sampler(u[11]) | twins, materials as u32, (materials >> 32) as u32, each],
        ]
        .as_flattened()
        .try_into()
        .ok()?;
        // (The frame's memory goes to the card with it.)
        let to = core.room.get().map(|f| f(size_of_val(&same) as u64, 16)).filter(|at| *at != 0)?;
        // SAFETY: memory of this frame's, just taken, of that size.
        unsafe { std::ptr::copy_nonoverlapping(same.as_ptr(), to as *mut u32, same.len()) };
        let (b, at) = core.space.find(to)?;
        let same = b.address + at;
        let half = if core.g.caps.coarse > 0 { self.depth.as_ref().map_or(0.0, |d| (d.texture.image.desc.height >> d.mip) as f32 / 2.0) } else { 0.0 };
        Some(Flat { way, half: half.to_bits(), same })
    }
    /// What has to be done before the list: it goes in front of it.
    pub fn front(&mut self) -> Option<Tape> {
        let p = crate::own::QUADS.pipeline(self.core.g)?;
        if self.turned.is_empty() {
            return None;
        }
        let mut t = self.core.tape();
        t.buffers(Access::All, Access::All);
        for (words, touches) in self.turned.drain(..) {
            t.step(Step { pipeline: Some(p), program: None, what: What::Groups([1; 3]), words, count: 16, own: (0, 0), name: None, apart: Vec::new() }, &touches);
        }
        self.turning = None;
        t.buffers(Access::All, Access::All);
        Some(t)
    }

    /// The game's program that puts the particles of ribbons in order reads all others for each of them, one after the other. Thousands of them kept a few warps of the card at work for up to
    /// 0.7 ms, and every full stop of the frame drawn beside it waited for those: a third of a frame's time in some places (2026-12-25, `times`, `tools/cardline.py`). The port's own does the same
    /// in a few hundredths of a millisecond (`programs/strands.comp`). True: it is the one that runs.
    fn strands(&mut self, what: What) -> bool {
        const THEIRS: u64 = 0x7331_59e3_d588_d591;
        /// Bytes of a particle and of a pair, as both programs take them.
        const EACH: (u32, u32) = (96, 8);
        let core = self.core;
        let Some(p) = self.stages[COMPUTE].program.filter(|p| p.code == THEIRS && OWN_STRANDS.load(Relaxed)) else { return false };
        let Some(own) = crate::own::STRANDS.pipeline(core.g) else { return false };
        self.hand_over(COMPUTE);
        // (Its registers: the particles, the pairs, a setting; a table with two more sets of constants; which counter.)
        let u = self.stages[COMPUTE].user;
        let place = |lo: u32, hi: u32| lo as u64 | (hi as u64 & 0xFFF) << 32;
        let table = place(u[12], u[13]);
        let of_table = |o: u64| Some(place(core.space.read(table + o)?, core.space.read(table + o + 4)?));
        let (Some(range), Some(view)) = (of_table(0), of_table(0x10)) else { return false };
        let card = |a: u64| core.space.find(a).map(|(b, o)| b.address + o);
        let list = place(u[0], u[1]);
        let [Some(particles), Some(pairs), Some(range_at), Some(setting), Some(view)] = [list, place(u[4], u[5]), range, place(u[8], u[9]), view].map(card) else { return false };
        let mut touches = Vec::new();
        let known = core.programs.shader(p).is_some_and(|x| x.reach.look(&u[..(p.registers as usize).clamp(1, 16)], &|a| core.space.read(a), &mut touches));
        if !known || (u[1] >> 16 & 0x3FFF, u[5] >> 16 & 0x3FFF) != EACH {
            return false;
        }
        let counter = core.counters.address + ((u[14] >> 16) + 12) as u64 % (shaders::COUNTERS as u64 * 4);
        let notes = core.space.ways_of(core.space.is_second(list));
        let two = |a: u64| [a as u32, (a >> 32) as u32];
        let mut words = [0; 16];
        words.copy_from_slice([two(particles), two(pairs), two(counter), two(range_at), two(setting), two(view), two(notes), [u[2], u[6]]].as_flattened());
        self.add(Step { pipeline: Some(own), program: None, what, words, count: 16, own: (0, 0), name: None, apart: Vec::new() }, &touches);
        self.did(|s| format!("{} strands", s.part.join(" / ")));
        self.mark(|_| "strands put in order".to_string());
        self.step(None, |_| format!("strands put in order: {:?} of them", core.space.read(range + 12)));
        STRANDS[0].fetch_add(1, Relaxed);
        STRANDS_OF.lock().unwrap().push(range + 12);
        true
    }
    /// Compute work with the program and registers set. False: something is missing.
    fn compute(&mut self, what: What) -> bool {
        let Some(p) = self.stages[COMPUTE].program else { return false };
        self.hand_over(COMPUTE);
        if !p.settled() {
            self.core.programs.settle(p, &self.stages[COMPUTE].user, &self.core.space);
        }
        if self.light[COMPUTE] {
            self.core.programs.light(p, &self.stages[COMPUTE].user, &self.core.space, &self.core.textures);
        }
        let pipeline = match self.core.programs.compute_there(p) {
            Some(None) => return false,
            x => x.flatten(),
        };
        let probed = if crate::watch::PROBING.load(std::sync::atomic::Ordering::Relaxed) { crate::watch::probed(self.core, p) } else { None };
        if crate::watch::on() {
            crate::watch::say(self.core, "dispatch", &p.name, &self.stages[COMPUTE].user);
        }
        let words = self.stages[COMPUTE].user;
        self.add(Step { pipeline: probed.or(pipeline), program: Some(p), what, words, count: p.registers.clamp(1, 16) as u8, own: (0, 0), name: None, apart: Vec::new() }, &[]);
        if crate::trail::looking() {
            self.look_at_written(p, &words[..p.registers.clamp(1, 16) as usize]);
        }
        if crate::trail::counting() {
            crate::trail::touched(self.core, &[(p, &words[..])], None);
        }
        // (A test: everything after a compute step waits for it.)
        static AFTER: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| std::env::var("ISS_AFTER_COMPUTE").is_ok_and(|v| v == "1"));
        if *AFTER {
            self.wait = true;
        }
        true
    }
    /// Images a compute step writes that have a layout of their own (only where the card's images can't do everything in one).
    fn written_apart(&self, s: &Step, touches: &[Touch]) -> Vec<Arc<gpu::Image>> {
        if self.core.g.caps.one_layout || !self.core.g.caps.loops {
            return Vec::new();
        }
        let mut l = touches.to_vec();
        if let Some((p, x)) = s.program.and_then(|p| Some((p, self.core.programs.shader(p)?))).filter(|x| x.1.images.iter().any(|i| i.storage)) {
            x.reach.look(&s.words[..(p.registers as usize).clamp(1, 16)], &|a| self.core.space.read(a), &mut l);
        }
        let mut out: Vec<Arc<gpu::Image>> = Vec::new();
        for t in l {
            if let Touch::Image { number, how } = t
                && how != How::Read
                && let Some(i) = self.core.textures.apart(number)
                && !out.iter().any(|o| Arc::ptr_eq(o, &i))
            {
                out.push(i);
            }
        }
        out
    }
    fn add(&mut self, mut s: Step, touches: &[Touch]) {
        (self.worked, self.turning) = (true, None);
        self.ordered();
        if self.core.keeping.load(std::sync::atomic::Ordering::Relaxed) {
            // (Labels tell the processor of the frame's end: once. The port's own small steps go with what they are among.)
            match (&s.what, s.program) {
                (What::Write { shared: true, .. }, _) => self.kind(false),
                (_, Some(p)) => {
                    let picture = self.makes_picture(p, &s.words);
                    self.kind(picture || self.core.anew.get().is_some_and(|f| f(p.code)));
                    if picture && self.core.learning.load(std::sync::atomic::Ordering::Relaxed) {
                        let (written, read) = self.looked_at(COMPUTE);
                        self.tape.note_pictures(written, read);
                    }
                }
                _ => {}
            }
        }
        if crate::trail::naming() {
            s.name = Some(self.part.join(" / ").into());
        }
        s.apart = self.written_apart(&s, touches);
        self.tape.step(s, touches);
        self.counts.dispatches += 1;
        // (It may be moved into other lists of commands: draws that follow tell the card everything anew.)
        (self.told, self.same) = (Told::default(), false);
    }
    pub fn dispatch(&mut self, x: u32, y: u32, z: u32) {
        if self.strands(What::Groups([x, y, z])) {
            return;
        }
        if self.compute(What::Groups([x, y, z])) {
            if crate::trail::CASTERS.load(std::sync::atomic::Ordering::Relaxed)
                && let Some(p) = self.stages[COMPUTE].program.filter(|p| crate::trail::given_to(p))
            {
                crate::trail::give(self.core, p, &self.stages[COMPUTE].user);
            }
            self.did(|s| s.dispatched());
            self.mark(|s| format!("{x} x {y} x {z} of {}", s.stages[COMPUTE].program.map_or("-", |p| &p.name)));
            self.step(None, |s| {
                let c = &s.stages[COMPUTE];
                format!("dispatch {x} x {y} x {z} of {}{}{}", c.program.map_or("-", |p| &p.name), s.reading(&[COMPUTE]), c.program.map_or(String::new(), |p| crate::trail::memory(s.core, p, &c.user, true)))
            });
        } else {
            self.lose("a dispatch");
        }
    }
    /// Groups as the words say that lie at an offset from where `arguments` says.
    pub fn dispatch_arguments(&mut self, offset: u32) {
        self.dispatch_indirect(self.arguments + offset as u64);
    }
    pub fn dispatch_indirect(&mut self, address: u64) {
        let a = self.core.space.find(address);
        if a.is_some_and(|(b, at)| self.strands(What::Indirect { b, at, address })) {
            return;
        }
        if a.is_some_and(|(b, at)| self.compute(What::Indirect { b, at, address })) {
            self.did(|s| s.dispatched());
            self.mark(|s| format!("as many as {address:#x} says of {}", s.stages[COMPUTE].program.map_or("-", |p| &p.name)));
            self.step(Some((address, 3)), |s| format!("dispatch indirect of {}", s.stages[COMPUTE].program.map_or("-", |p| &p.name)));
        } else {
            self.lose("a dispatch");
        }
    }

    /// A program of the port's own, with the words it takes and what it touches.
    pub fn run(&mut self, name: &str, p: &'static Pipeline, words: &[u32], groups: [u32; 3], touches: &[Touch]) {
        let mut w = [0; 16];
        w[..words.len()].copy_from_slice(words);
        self.add(Step { pipeline: Some(p), program: None, what: What::Groups(groups), words: w, count: words.len() as u8, own: (0, 0), name: None, apart: Vec::new() }, touches);
        self.did(|s| format!("{} {name}", s.part.join(" / ")));
        self.mark(|_| format!("{groups:?} of {name}"));
        self.step(None, |_| format!("dispatch {groups:?} of {name}"));
    }

    // --- Clears, copies, labels -------------------------------------------------------------------------------------------

    /// Clears what is bound: all colour targets, depth, stencil.
    pub fn clear_bound(&mut self, color: Option<[f32; 4]>, depth: Option<f32>, stencil: Option<u8>) {
        let has_depth = self.depth.is_some();
        let has_stencil = self.depth.as_ref().is_some_and(|t| t.texture.format.class() == gpu::FormatClass::DepthStencil);
        let (depth, stencil) = (depth.filter(|_| has_depth), stencil.filter(|_| has_stencil));
        if self.in_pass && !self.targets_changed && !self.wait {
            let l: Vec<_> = (0..8).filter_map(|i| Some((i as u32, clear_value(color?, self.colors[i].as_ref()?.format)?))).collect();
            if !l.is_empty() || depth.is_some() || stencil.is_some() {
                let (area, layers) = (Rect { x: 0, y: 0, width: self.area.0, height: self.area.1 }, self.area.2);
                if let Some(p) = self.tape.pictures.last_mut() {
                    p.deep |= depth.is_some() || stencil.is_some();
                }
                self.tape.other(move |c| c.clear_targets(&l, depth, stencil, area, layers));
            }
            return;
        }
        if self.in_pass {
            self.end_pass();
        }
        for i in 0..8 {
            if let (Some(c), Some(t)) = (color, &self.colors[i]) {
                self.clear_colors[i] = clear_value(c, t.format).or(self.clear_colors[i]);
            }
        }
        self.clear_depth = depth.or(self.clear_depth);
        self.clear_stencil = stencil.or(self.clear_stencil);
    }

    /// Clears layers of one level of a texture.
    pub fn clear_color(&mut self, t: &Arc<Texture>, mip: u32, layer: u32, layers: u32, format: Format, color: [f32; 4]) {
        let Some(v) = clear_value(color, format) else { return };
        let t = t.clone();
        self.other(move |c| {
            c.buffers(Access::All, Access::CopyTo);
            c.barriers();
            c.clear_image(&t.image, mip, layer, layers, v, crate::programs::whole(format));
            c.buffers(Access::CopyTo, Access::All);
        });
    }

    /// Copies all of one texture's levels into layers of another.
    pub fn copy_into_layer(&mut self, to: &Arc<Texture>, layer: u32, from: &Arc<Texture>) {
        let (to, from) = (to.clone(), from.clone());
        self.other(move |c| {
            c.buffers(Access::All, Access::CopyFrom);
            c.buffers(Access::All, Access::CopyTo);
            c.barriers();
            copy_levels(c, &to, layer, &from);
            c.buffers(Access::CopyTo, Access::All);
        });
    }

    /// Copies one level and some layers of a texture into another's, texel by texel.
    pub fn copy_part(&mut self, to: &Arc<Texture>, (mip, layer): (u32, u32), from: &Arc<Texture>, (from_mip, from_layer): (u32, u32), layers: u32) {
        let (to, from) = (to.clone(), from.clone());
        self.step(None, |_| format!("copy {layers} layers to {}[{mip} {layer}] from {}[{from_mip} {from_layer}]", to.name, from.name));
        self.other(move |c| {
            let (a, b) = (&from.image.desc, &to.image.desc);
            let size = [(a.width >> from_mip).max(1).min((b.width >> mip).max(1)), (a.height >> from_mip).max(1).min((b.height >> mip).max(1)), 1];
            c.buffers(Access::All, Access::CopyFrom);
            c.buffers(Access::All, Access::CopyTo);
            c.barriers();
            c.copy_image(&from.image, &Region { mip: from_mip, layer: from_layer, layers, offset: [0; 3], size }, &to.image, &Region { mip, layer, layers, offset: [0; 3], size });
            c.buffers(Access::CopyTo, Access::All);
        });
    }

    /// Copies bytes, or fills with a word, once everything before is done. False: the card can't reach a place.
    pub fn copy(&mut self, to: Place, from: Place, bytes: u32) -> bool {
        let core = self.core;
        let find = |p: Place| match p {
            Place::Memory(a) => core.space.find(a),
            Place::Counter(at) => Some((&core.counters, at as u64)),
            Place::Word(_) => None,
        };
        let Some((b, at)) = find(to) else { return false };
        let n = bytes as u64;
        if let Place::Memory(a) = to {
            crate::trail::copied(a, n);
        }
        let source = match from {
            Place::Word(w) => Err(w),
            f => match find(f) {
                Some(x) => Ok(x),
                None => return false,
            },
        };
        self.step(None, |_| format!("copy {bytes} bytes to {to:x?} from {from:x?}"));
        match source {
            // (Those that follow each other go together: `Tape::copies`.)
            // (Behind the pass under way, like all that isn't drawing: the engine counts some effects' particles in the middle of one, as in the fight with Hank. Until the night of 2027-01-01 the pass stayed open.)
            Ok((from, at_from)) => {
                (self.worked, self.turning) = (true, None);
                self.outside().copy(gpu::Piece { from, at: at_from, to: b, offset: at, size: n });
                if at_from == Spots::COUNTER as u64 && std::ptr::eq(from, &core.counters) && n == 4 {
                    let (to, offset) = core.spots.place();
                    self.tape.copy(gpu::Piece { from, at: at_from, to, offset, size: n });
                }
                (self.told, self.same) = (Told::default(), false);
            }
            Err(w) => self.other_anywhere(move |c| {
                c.buffers(Access::All, Access::CopyTo);
                c.barriers();
                c.fill_buffer(b, at, n, w);
                c.buffers(Access::CopyTo, Access::All);
            }),
        }
        true
    }

    /// What programs wrote beside a depth texture becomes its depth.
    pub fn settle_depth(&mut self, t: &Arc<Texture>) {
        let (core, t) = (self.core, t.clone());
        self.other(move |c| {
            if let Err(e) = core.textures.settle_depth(c, &t, false) {
                gpu::say(2, &format!("{}: {e}", t.name));
            }
        });
    }

    /// What the card has at some addresses goes into a buffer the processor sees, after all that came before: from where, to which
    /// byte of it, how much.
    pub fn copy_out(&mut self, l: Vec<(u64, u64, u64)>, to: &Arc<gpu::Buffer>) {
        let core = self.core;
        let l: Vec<_> = l.into_iter().filter_map(|(from, at, n)| core.space.find(from).map(|(b, o)| (b, o, at, n))).collect();
        if l.is_empty() {
            return;
        }
        let to = to.clone();
        self.barrier();
        self.other_anywhere(move |c| {
            c.before_copies();
            let l: Vec<gpu::Piece> = l.iter().map(|&(b, o, at, n)| gpu::Piece { from: b, at: o, to: &to, offset: at, size: n }).collect();
            c.copy_all(&l);
            // (The processor reads it as well.)
            c.behind_copies(Access::Seen);
        });
    }
    /// Brings single points of the depth that is set to where the processor sees them, once everything before is done. `l`: of its size, the points and where each belongs, four bytes.
    pub fn copy_depth(&mut self, to: &Arc<gpu::Buffer>, l: impl FnOnce((u32, u32)) -> Vec<([i32; 2], u64)>) {
        let Some(from) = self.depth.as_ref().map(|d| d.texture.clone()) else { return };
        let l = l((from.image.desc.width, from.image.desc.height));
        if l.is_empty() {
            return;
        }
        let to = to.clone();
        self.barrier();
        self.other(move |c| {
            c.buffers(Access::All, Access::CopyFrom);
            c.barriers();
            l.iter().for_each(|&(p, at)| c.copy_from_image(&from.image, &Region { mip: 0, layer: 0, layers: 1, offset: [p[0], p[1], 0], size: [1; 3] }, &to, at, false));
            c.buffers(Access::CopyTo, Access::All);
        });
    }
    /// Writes words into the game's memory once everything before is done and can be seen. False: the card can't reach it.
    pub fn write(&mut self, address: u64, words: &[u32]) -> bool {
        let Some((b, at)) = self.core.space.find(address) else { return false };
        let mut w = [0; 16];
        let n = words.len().min(16);
        w[..n].copy_from_slice(&words[..n]);
        self.barrier();
        self.step(None, |_| format!("label {address:#x} = {:x?}", &words[..n]));
        let t = Touch::Memory { from: address, to: address + n as u64 * 4, how: How::Written };
        let shared = self.core.space.shared(address);
        self.add(Step { pipeline: None, program: None, what: What::Write { b, at, shared }, words: w, count: n as u8, own: (0, 0), name: None, apart: Vec::new() }, &[t]);
        self.barrier();
        true
    }

    /// Names what follows, for frame debuggers.
    pub fn label(&mut self, name: &str) {
        if crate::trail::naming() {
            self.part.push(name.to_string());
        }
        if self.core.g.validating() {
            self.settle_clears();
            let name = name.to_string();
            self.tape.other_anywhere(move |c| c.label(&name));
            self.labels += 1;
        }
    }
    pub fn label_end(&mut self) {
        self.part.pop();
        if self.labels > 0 {
            self.labels -= 1;
            self.settle_clears();
            self.tape.other_anywhere(|c| c.label_end());
        }
    }

    /// Nothing was recorded since the list was finished, and nothing waits to be.
    pub fn untouched(&self) -> bool {
        self.tape.entries_made() == 0 && !self.wait && !self.in_pass && self.turned.is_empty() && self.labels == 0 && self.clear_colors.iter().all(|c| c.is_none()) && self.clear_depth.is_none() && self.clear_stencil.is_none()
    }
    /// The list is whole.
    pub fn finish(&mut self) -> Tape {
        while self.labels > 0 {
            self.label_end();
        }
        self.settle_clears();
        if self.wait {
            // (What the next list does waits as well.)
            self.outside();
        }
        self.time();
        self.since.clear();
        if !self.times.is_empty() {
            crate::trail::timed(std::mem::take(&mut self.times));
        }
        if let Some(t) = crate::trail::on() {
            t.submitted(std::mem::take(&mut self.steps));
        }
        if !self.trace.is_empty() {
            crate::trail::traced(std::mem::take(&mut self.trace));
        }
        std::mem::take(&mut self.tape)
    }
}

/// Copies all levels of `from` into `to`, from layer `layer` on.
pub(crate) fn copy_levels(c: &mut Commands, to: &Texture, layer: u32, from: &Texture) {
    let (a, b) = (&from.image.desc, &to.image.desc);
    for mip in 0..a.mips.min(b.mips) {
        let size = [(a.width >> mip).max(1), (a.height >> mip).max(1), 1];
        let layers = a.layers.min(b.layers.saturating_sub(layer));
        if layers == 0 {
            return;
        }
        let r = |layer| Region { mip, layer, layers, offset: [0; 3], size };
        c.copy_image(&from.image, &r(0), &to.image, &r(layer));
    }
}

/// The value that leaves in a target what the console's clear would: its clears write the numbers as they are, ours go through
/// the target's curve. None: the console doesn't clear such a format.
fn clear_value(c: [f32; 4], f: Format) -> Option<[f32; 4]> {
    if matches!(f.0, 2 | 16 | 41) {
        return None;
    }
    if f.srgb_pair().is_some_and(|p| p.1 == f) {
        let linear = |v: f32| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
        return Some([linear(c[0]), linear(c[1]), linear(c[2]), c[3]]);
    }
    Some(c)
}
