//! Sony's graphics library as the engine calls it, answered by `gnm`: every function that would write commands for the console's
//! card. Those that only work out words (formats, descriptions, sizes) stay the game's own code; so does, for now, the layer that
//! binds by slots: it ends in user registers, which are taken here.
//!
//! The engine's render contexts (`docs/ENGINE.md`) carry ours: its pointer lies in the scratch table of the geometry stage, which
//! no program of this game uses. What a context begins with stands in the engine's own cache of its state.

use super::{both, core, frame, pictures, resolve};
use crate::say;
use gnm::context::{COMPUTE, PIXEL, VERTEX};
use gnm::programs::Program;
use gnm::{Context, Place};
use host::{Replace, for_game, ours, theirs};
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU32, Ordering::*};
use std::sync::Mutex;

pub mod each;

/// Sony's command buffer: the game takes memory for labels and constants from it, and takes one that holds nothing for empty.
#[repr(C)]
pub struct CommandBuffer {
    begin: u64,
    end: u64,
    at: u64,
}
pub type Commands = *mut CommandBuffer;
/// Pixel programs of the engine's, by the hashes of their code: its plain copy, its smoothing of edges in a single picture (FXAA).
const COPIES: u64 = 0x7e8a_4295_de44_46b8;
const SMOOTHS: u64 = 0x422e_5dba_7827_a488;

/// The engine's render context, from its beginning on.
mod context {
    pub const COMMANDS: usize = 8;
    /// The library's layer that binds by slots.
    pub const BINDING: usize = 0x128;
    /// The geometry stage's scratch table (0x1800 bytes for each stage), where ours is kept.
    pub const OURS: usize = BINDING + 0x90 + 3 * 0x1800;
    /// Ours too: where the plane lies that cuts its triangles (0: none).
    pub const PLANE: usize = OURS + 8;
    /// The state the engine last set, and which of it is known (a bit each).
    pub const RASTER: usize = 0xde48;
    pub const CLIP: usize = 0xde4c;
    pub const DEPTH_CONTROL: usize = 0xde50;
    pub const DEPTH: usize = 0xde58;
    pub const STENCIL: usize = 0xde5c;
    pub const KNOWN: usize = 0xde60;
    pub const REFERENCE: usize = 0xde64;
    pub const TARGETS: usize = 0xde68;
    pub const RECTANGLE: usize = 0xde70;
    /// Which of the frame's passes it records (-1: none of them).
    pub const PASS: usize = 0xde90;
}
/// The engine's set of targets.
mod targets {
    pub const MASK: usize = 0x24;
    pub const COLOR: usize = 0x28;
    pub const DEPTH: usize = 0x74;
    pub const EACH: usize = 0xd0;
    pub const COLORS: usize = 0x77c;
    pub const DEPTH_AT: usize = 0x784;
}
/// The engine's compute queue: a context whose memory is used round and round.
pub(super) mod queue {
    pub const AT: u32 = 0x7d3cf10;
    pub const COMMANDS: usize = 0x10;
    /// The memory, how much of it there is (in words), where what isn't handed over yet begins (in words).
    pub const MEMORY: usize = 0x1b70;
    pub const SIZE: usize = 0x1b78;
    pub const START: usize = 0x1b7c;
    /// Whether the next work has to wait for what was there before the memory began anew.
    pub const BEGAN_ANEW: usize = 0x1b84;
    /// The number of the last work handed over, and which of the engine's labels says what is done.
    pub const NUMBER: usize = 0x1b88;
    pub const LABEL: usize = 0x1b8c;
}
/// The engine's list of labels: its address stands there; so many of 8 bytes.
const LABELS: u32 = 0xe17e80;
const LABELS_BYTES: u64 = 0x400 * 8;

theirs! {
    memory_in_commands: 0x626150, fn(Commands, u32, u32) -> u64;
}

/// # Safety
/// `a` is memory of the game's for a `T`.
#[inline]
pub unsafe fn rd<T: Copy>(a: usize) -> T {
    unsafe { (a as *const T).read_unaligned() }
}
/// # Safety
/// As `rd`.
#[inline]
unsafe fn wr<T>(a: usize, v: T) {
    unsafe { (a as *mut T).write_unaligned(v) }
}

// ---------------------------------------------------------------------------
// Our side of a context

const EVERYWHERE: [i32; 4] = [0, 0, 16384, 16384];

pub struct Recording {
    c: Context,
    /// Its list goes to a frame, and whoever makes that frame's commands hasn't taken it yet (`take_over`): until then nobody else may touch it.
    waits: AtomicBool,
    /// Its list, where the job that wrote it down has finished it (`written`).
    done: [Option<Box<gnm::tape::Tape>>; 2],
    /// Something was recorded since it was emptied.
    used: bool,
    /// It is to be emptied before that: by whoever uses it next, not by the main thread for all of them in front of a frame (a quarter of a millisecond where 250 are in use).
    full: bool,
    screen: [i32; 4],
    window: [i32; 4],
    generic: [i32; 4],
    /// DB_RENDER_CONTROL; the mode colours are written in; what depth and stencil are cleared to.
    depth_control: u32,
    color_mode: u32,
    clear: (f32, u8),
    arguments: u64,
    /// The vertex program, if it has its inputs fetched, and the address of what did so for the last draw.
    vertices: Option<&'static Fetching>,
    fetch: u64,
    /// By stage the slots that hold samplers which turn display values into light.
    light: [u32; 3],
}
impl Recording {
    fn light(&mut self, stage: usize, first: u32, words: impl Iterator<Item = u32>) {
        let l = &mut self.light[stage];
        for (i, w) in words.enumerate() {
            let bit = 1u32.checked_shl(first + i as u32).unwrap_or(0);
            *l = if w & gnm::shaders::DEGAMMA != 0 { *l | bit } else { *l & !bit };
        }
        self.c.light(stage, *l != 0);
    }
    fn new() -> Recording {
        Recording { c: Context::new(core()), waits: AtomicBool::new(false), done: [None, None], used: false, full: false, screen: EVERYWHERE, window: EVERYWHERE, generic: EVERYWHERE, depth_control: 0, color_mode: 1, clear: (0.0, 0), arguments: 0, vertices: None, fetch: 0, light: [0; 3] }
    }
    fn empty(&mut self) {
        self.c.reset((0, 0));
        (self.used, self.full, self.screen, self.window, self.generic) = (false, false, EVERYWHERE, EVERYWHERE, EVERYWHERE);
        (self.depth_control, self.color_mode, self.clear, self.arguments) = (0, 1, (0.0, 0), 0);
        (self.vertices, self.fetch, self.light) = (None, 0, [0; 3]);
        // (One that never went to a frame.)
        self.done = [None, None];
    }
    fn scissor(&mut self) {
        let l = [self.screen, self.window, self.generic];
        let (a, b) = (|i: usize| l.iter().map(|r| r[i]).max().unwrap_or(0), |i: usize| l.iter().map(|r| r[i]).min().unwrap_or(0));
        self.c.scissor(a(0), a(1), b(2), b(3));
    }
    /// What `targets` of the engine's are: colours, depth, mask, the rectangle drawn to.
    unsafe fn targets(&mut self, set: usize, r: [i32; 4]) {
        // SAFETY: the engine's set of targets.
        unsafe {
            let n = rd::<i32>(set + targets::COLORS).clamp(0, 8) as usize;
            for i in 0..8 {
                let t = (i < n).then(|| pictures::color(&rd(set + targets::COLOR + i * targets::EACH))).flatten();
                self.c.color(i, t);
            }
            let d = rd::<i32>(set + targets::DEPTH_AT);
            let t = (d >= 0).then(|| pictures::depth(&rd(set + targets::DEPTH + d as usize * targets::EACH))).flatten();
            self.c.depth(t);
            self.c.target_mask(rd(set + targets::MASK));
        }
        self.c.viewport(r[0], r[1], r[2], r[3], 1.0, 0.0);
        self.screen = r;
        self.scissor();
    }
    #[inline]
    fn vertex_program(&mut self, registers: usize) {
        let is = known(registers, gnm::shaders::Stage::Vertex);
        // (The same once more, as with every other thing in a map of shadows: how it fetches its inputs is held against what it did as it draws.)
        if let (Some(Known::Fetching(f)), Some(v)) = (is, self.vertices)
            && std::ptr::eq(f, v)
            && self.fetch != 0
        {
            return;
        }
        (self.vertices, self.fetch) = (None, 0);
        let p = match is {
            Some(Known::Whole(p)) => Some(*p),
            Some(Known::Fetching(f)) => {
                self.vertices = Some(f);
                None
            }
            None => None,
        };
        self.c.program(VERTEX, p, 0);
    }
    #[inline]
    fn pixel_program(&mut self, registers: usize) {
        let mut p = program(registers, gnm::shaders::Stage::Pixel);
        // While an upscaler smooths the edges, the game's smoothing in a single picture is a plain copy: the game's own, which looks at the same
        // picture by the same registers.
        static COPY: AtomicPtr<Program> = AtomicPtr::new(std::ptr::null_mut());
        match p.map_or(0, |p| p.code) {
            COPIES => COPY.store(p.map_or(std::ptr::null_mut(), |p| std::ptr::from_ref(p).cast_mut()), Relaxed),
            // SAFETY: programs are never freed.
            SMOOTHS if resolve::on() => p = unsafe { COPY.load(Relaxed).as_ref() }.or(p),
            _ => {}
        }
        self.c.program(PIXEL, p, 0);
    }
    #[inline]
    fn draw_indexed(&mut self, count: u32, indices: u64) {
        if !self.cleared() {
            self.fetch();
            self.c.index_buffer(indices);
            self.c.draw_indexed(0, count);
        }
    }
    /// Before a draw: the vertex program together with what fetches for it, as the registers name it now.
    #[inline]
    fn fetch(&mut self) {
        let Some(v) = self.vertices else { return };
        let w = self.c.registers(VERTEX);
        let at = (w[v.register] as u64 | (w[v.register + 1] as u64) << 32) & ((1 << 44) - 1);
        if at != self.fetch {
            self.fetch = at;
            self.c.program(VERTEX, v.with(at), 0);
        }
    }
    /// A draw that clears: what is bound of depth, where the engine has said so. Others of the console's own housekeeping
    /// (its compression of colours and depth) have nothing to do here. True: it was one of these.
    fn cleared(&mut self) -> bool {
        if self.depth_control & 3 != 0 {
            self.c.clear_bound(None, (self.depth_control & 1 != 0).then_some(self.clear.0), (self.depth_control & 2 != 0).then_some(self.clear.1));
            return true;
        }
        self.color_mode > 1 || self.depth_control & 0x60 != 0
    }
}

/// While frames are kept to be drawn again: notes the constants and buffers in the frame's own memory that programs are given (`between`).
/// What they are: `1 << 31` for constants, `1 << 30` for vertices, the stage from bit 24 on, the slot from bit 16 on, an element's size
/// in bytes.
#[inline]
fn noted(binding: usize, what: u32, first: u32, n: u32, b: *const [u32; 4]) {
    if !core().keeping.load(Relaxed) {
        return;
    }
    let Some(r) = of((binding - context::BINDING + context::COMMANDS) as Commands) else { return };
    for i in 0..n {
        // SAFETY: the descriptions the engine binds.
        let w = unsafe { *b.add(i as usize) };
        let at = w[0] as u64 | (w[1] as u64 & 0xFFF) << 32;
        if super::placement::in_rings(at) {
            let size = w[1] >> 16 & 0x3FFF;
            r.c.note(gnm::tape::Mark { what: what | (first + i) << 16 | size, bytes: size.max(1).wrapping_mul(w[2]), at });
        }
    }
}
/// What a context draws from here on is done again when the frame is, whatever its shape; or not any more.
pub fn repeat(context: usize, again: bool) {
    if let Some(r) = of((context + context::COMMANDS) as Commands) {
        r.c.repeat = again;
    }
}
/// For tests: what a context draws from here on goes into this map of shadows (0: into none).
pub fn casting(context: usize, map: u32) {
    if let Some(r) = of((context + context::COMMANDS) as Commands) {
        r.c.casting = map;
    }
}
/// The recording of the engine's context that has this command buffer.
#[inline]
fn of(c: Commands) -> Option<&'static mut Recording> {
    // (A thread is at one of them for a hundred draws, and asks for it a dozen times for each: the last one is known.)
    let (last, p) = LAST.get();
    if last == c as usize {
        // SAFETY: as in `look_up`; one that was made stays.
        let r = unsafe { &mut *p };
        if r.used {
            return Some(r);
        }
    }
    look_up(c)
}
thread_local! {
    /// The context this thread was at last, and what is recorded for it.
    static LAST: std::cell::Cell<(usize, *mut Recording)> = const { std::cell::Cell::new((0, std::ptr::null_mut())) };
}
#[inline(never)]
fn look_up(c: Commands) -> Option<&'static mut Recording> {
    let rc = c as usize - context::COMMANDS;
    // (All of them are objects of the program's own: the frame's and those of the compute jobs.)
    let at = host::known(rc);
    if !((0xf1bcd0..0x1d0d000).contains(&at) || (0xe18350..0xe5e700).contains(&at) || super::contexts::ours_at(rc).is_some()) {
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Relaxed) {
            say!("commands for a context nobody knows ({at:#x})");
        }
        return None;
    }
    // SAFETY: one of the engine's contexts, recorded by one thread at a time.
    unsafe {
        let place = &*((rc + context::OURS) as *const AtomicPtr<Recording>);
        let mut p = place.load(Acquire);
        if p.is_null() {
            p = Box::into_raw(Box::new(Recording::new()));
            place.store(p, Release);
        }
        let r = &mut *p;
        if !r.used {
            // (The last frame's commands may be made only now, where the processor has too much to do.)
            let mut looks = 0u32;
            while r.waits.load(Acquire) {
                looks += 1;
                if looks.is_multiple_of(256) { std::thread::yield_now() } else { std::hint::spin_loop() }
            }
            if r.full {
                r.empty();
            }
            r.used = true;
            if gnm::trail::naming() {
                r.c.label(&format!("pass {}", rd::<i32>(rc + context::PASS)));
            }
            begin(r, rc);
            // (A list that holds work isn't empty: the engine looks at its memory for that.)
            if (*c).at == (*c).begin {
                theirs::memory_in_commands()(c, 8, 2);
            }
        }
        LAST.set((c as usize, p));
        Some(r)
    }
}
/// A context goes on from where the one before it will have left the card: the engine keeps what that is.
unsafe fn begin(r: &mut Recording, rc: usize) {
    crate::display::hold_up();
    // SAFETY: the engine's context.
    unsafe {
        let known: u32 = rd(rc + context::KNOWN);
        if known & 1 != 0 {
            r.c.raster(rd(rc + context::RASTER));
        }
        if known & 2 != 0 {
            r.c.clip(rd(rc + context::CLIP));
        }
        r.c.plane(rd(rc + context::PLANE));
        if known & 4 != 0 {
            r.depth_control = rd(rc + context::DEPTH_CONTROL);
        }
        if known & 0x10 != 0 {
            r.c.depth_control(rd(rc + context::DEPTH));
        }
        if known & 0x20 != 0 {
            r.c.stencil_ops(rd(rc + context::STENCIL));
        }
        let s: u32 = rd(rc + context::REFERENCE);
        r.c.stencil_ref(s, s);
        let set: usize = rd(rc + context::TARGETS);
        if set != 0 {
            r.targets(set, rd(rc + context::RECTANGLE));
        }
    }
}

/// For those who stand in single calls of the engine's (`looks`): a description is given its address (`look`: and what lies there is looked at anew); slices of a texture are copied into another.
pub fn based(t: *mut [u32; 8], address: u32, look: bool) {
    if look { placed(t, address) } else { own::placed()(t, address) }
}
pub fn copies(c: Commands, to: u64, from: u64, bytes: u32) {
    copy_data(c, to, from, bytes)
}

/// How many contexts may be in use for passes to be cut into small pieces, and for them to be cut at all, of all there are (`contexts::ALL`). (As many cuts as there are threads can be
/// under way at that moment; what isn't cut from a pass takes a few more.)
const SPLIT_UNTIL: i32 = 400;
const CUT_UNTIL: i32 = 460;
/// A context's list goes to the frame.
pub fn goes_over(rc: usize) {
    // SAFETY: one of the renderer's contexts, whose jobs are through.
    unsafe {
        if let Some(r) = rd::<*mut Recording>(rc + context::OURS).as_mut()
            && r.used
        {
            let part = rd(rc + context::PASS);
            // (Those of the passes' pieces, 280 of them, are finished by the jobs that wrote them down. What is there besides is taken by the thread that makes the frame's commands. Both were the
            // main thread's work, 0.1 ms. A context's next use is in the next frame's lists, long after that.)
            if super::contexts::is_one(host::at(0xf1bcd0), rc) {
                r.done.iter_mut().filter_map(Option::take).for_each(|mut t| {
                    t.part = part;
                    frame::add_whole(t);
                });
                if !r.c.untouched() {
                    r.waits.store(true, Release);
                    frame::add_later(std::ptr::from_mut(r) as usize, part);
                }
                return;
            }
            frame::add(&mut r.c, part);
            r.c.let_go();
        }
    }
}
/// A job has written its draws down in a context: it finishes the list while it still has all of it at hand.
fn written(rc: usize) {
    // SAFETY: the renderer's context, whose job this thread is just through with: nobody else is at it until that is said.
    unsafe {
        if let Some(r) = rd::<*mut Recording>(rc + context::OURS).as_mut()
            && r.used
            && r.done[1].is_none()
            && !gnm::trail::naming()
        {
            let mut l = frame::lists_of(&mut r.c, 0);
            // (What comes in front of it, if there is anything, and the list itself.)
            let (first, last) = (l.next(), l.next());
            r.done = if last.is_some() { [first.map(Box::new), last.map(Box::new)] } else { [None, first.map(Box::new)] };
            r.c.let_go();
        }
    }
}
/// The list of one that was put off, for the frame it goes to; what comes in front of it first.
pub fn take_over(recording: usize, part: i32) -> impl Iterator<Item = gnm::tape::Tape> {
    // SAFETY: a recording of ours, which stays for good and is left alone until it says so (`waits`).
    let r = unsafe { &mut *(recording as *mut Recording) };
    let l = frame::lists_of(&mut r.c, part);
    r.c.let_go();
    r.waits.store(false, Release);
    l
}
/// For the notes of who does what: how many draws one of the engine's contexts holds.
pub fn draws_of(context: usize) -> u32 {
    // SAFETY: one of the engine's contexts, whose list the calling thread has just written; ours stands in it.
    unsafe { rd::<*const Recording>(context + context::OURS).as_ref() }.map_or(0, |r| r.c.counts.draws as u32)
}

/// Whether runs of one material are cut, too (`cuts on|off` in a script, to compare).
pub static CUTS_RUNS: AtomicBool = AtomicBool::new(true);
/// How many of them this frame has used so far.
pub fn contexts_used() -> i32 {
    super::contexts::used()
}

/// Whether one of the renderer's contexts begins at a place: the one for a frame's beginning, the one for its end, those for the passes' pieces.
fn is_context(renderer: usize, at: usize) -> bool {
    super::contexts::is_one(renderer, at) || [0x1f80, 0xfe10].iter().any(|o| at == renderer.wrapping_add(*o))
}

/// What the engine has its compute queue do, as it says it.
///
/// It writes down a step for every effect there, hundreds a frame in a fight, all on its main thread. Until 2027-01-01 each was worked out for the card right away: with that the effects' beginning took a sixth of the
/// frames of neon's Karmic Attack. Now what it asks is only noted, and the thread that sends the lists works it out (`frame::send_noted`), a quarter of that part less. That may be later and elsewhere: these programs
/// are given all they get in registers, by value, and what those lead to is read by the card, later still, so the engine leaves it alone until then.
///
/// Each list still goes to the card by itself, the moment the engine hands it over. Several together lost the card twice that day: lists that follow each other need the break between them (now and then one begins
/// with the step that puts a ribbon's particles in order, which the one before has just moved, and the engine has no wait there), and even with one they hung.
enum Note {
    Program(Option<&'static Program>),
    /// So many of `Notes::words` go to the registers from this one on.
    Words(u8, u8),
    Sampler(u32, u32),
    Groups([u32; 3]),
    Wait,
    /// To where, what, how many words of it.
    Mark(u64, u64, u8),
    /// To where, from where, how many bytes; the kinds of both places.
    Copy(u64, u64, u32, [u8; 2]),
    /// Something of the port's own.
    Ours(Box<dyn FnOnce(&mut Context) + Send>),
}
/// A list, as it was noted.
pub struct Notes {
    all: Vec<Note>,
    words: Vec<u32>,
}
/// The one the engine is at.
static NOTES: Mutex<Notes> = Mutex::new(Notes { all: Vec::new(), words: Vec::new() });
/// Empty ones, which keep their room.
static SPARE: Mutex<Vec<Notes>> = Mutex::new(Vec::new());
fn note(f: impl FnOnce(&mut Notes)) {
    f(&mut NOTES.lock().unwrap_or_else(|e| e.into_inner()))
}
impl Notes {
    fn words(&mut self, register: u32, w: &[u32]) {
        if register < 16 && !w.is_empty() {
            let w = &w[..w.len().min(16)];
            self.all.push(Note::Words(register as u8, w.len() as u8));
            self.words.extend_from_slice(w);
        }
    }
    /// What was noted so far; the next list begins.
    fn taken() -> Notes {
        let mut next = SPARE.lock().unwrap().pop().unwrap_or_else(|| Notes { all: Vec::with_capacity(1024), words: Vec::with_capacity(4096) });
        note(|n| std::mem::swap(n, &mut next));
        next
    }
    /// The same as a list for the card. (Nobody else does that at the same time: the sender, or the main thread in its place.)
    pub fn written(mut self) -> Vec<gnm::tape::Tape> {
        static QUEUE: Mutex<Option<Box<Recording>>> = Mutex::new(None);
        let mut q = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
        let r = q.get_or_insert_with(|| Box::new(Recording::new()));
        let mut at = 0;
        for x in self.all.drain(..) {
            match x {
                Note::Program(p) => r.c.program(COMPUTE, p, 0),
                Note::Words(register, k) => {
                    r.c.user(COMPUTE, register as usize, &self.words[at..at + k as usize]);
                    at += k as usize;
                }
                Note::Sampler(slot, w) => r.light(COMPUTE, slot, [w].into_iter()),
                Note::Groups([x, y, z]) => r.c.dispatch(x, y, z),
                Note::Wait => r.c.barrier(),
                Note::Mark(to, value, k) => _ = r.c.write(to, &[value as u32, (value >> 32) as u32][..k as usize]),
                Note::Copy(to, from, bytes, [a, b]) => moved(&mut r.c, a as u32, to, b as u32, from, bytes),
                Note::Ours(f) => f(&mut r.c),
            }
        }
        let l = r.c.front().into_iter().chain([frame::whole(&mut r.c)]).collect();
        r.empty();
        self.words.clear();
        let mut s = SPARE.lock().unwrap();
        if s.len() < 16 {
            s.push(self);
        }
        l
    }
}
/// So many bytes of the queue's memory for work that is to be handed over next, as the engine takes it. None: it hasn't as much in all.
pub(super) fn room(q: usize, bytes: u64) -> Option<u64> {
    let c = (q + queue::COMMANDS) as Commands;
    // SAFETY: the engine's queue, on its main thread.
    unsafe {
        let mut at = (*c).at.next_multiple_of(16);
        if at + bytes > (*c).end {
            if !queue_full(c, bytes.div_ceil(4) as u32, q) {
                return None;
            }
            at = (*c).at.next_multiple_of(16);
        }
        (*c).at = at + bytes;
        Some(at)
    }
}
/// Something of the port's own among what one of the engine's contexts is given.
pub(super) fn aside(context: usize, f: impl FnOnce(&mut Context)) {
    if let Some(r) = of((context + context::COMMANDS) as Commands) {
        f(&mut r.c)
    }
}
/// Something of the port's own among the compute queue's work.
pub(super) fn beside(f: impl FnOnce(&mut Context) + Send + 'static) {
    note(|n| n.all.push(Note::Ours(Box::new(f))))
}

// ---------------------------------------------------------------------------
// Programs

/// The programs met so far, by the numbers their headers get. (Only ever more of them, found without a lock: ten threads ask several times for each draw.)
struct Numbered {
    pieces: [AtomicPtr<[AtomicPtr<Known>; Numbered::PIECE]>; 1024],
    many: Mutex<usize>,
}
impl Numbered {
    const PIECE: usize = 4096;
    fn get(&self, i: usize) -> Option<&'static Known> {
        // SAFETY: pieces and programs are kept for good.
        unsafe { self.pieces.get(i / Self::PIECE)?.load(Acquire).as_ref()?[i % Self::PIECE].load(Acquire).as_ref() }
    }
    /// One more; how many there are now.
    fn add(&self, k: &'static Known) -> usize {
        let mut n = self.many.lock().unwrap_or_else(|e| e.into_inner());
        let piece = &self.pieces[*n / Self::PIECE];
        if piece.load(Acquire).is_null() {
            piece.store(Box::into_raw(Box::new([const { AtomicPtr::new(std::ptr::null_mut()) }; Self::PIECE])), Release);
        }
        // SAFETY: as above.
        let piece = unsafe { &*piece.load(Acquire) };
        piece[*n % Self::PIECE].store(std::ptr::from_ref(k).cast_mut(), Release);
        *n += 1;
        *n
    }
}
static PROGRAMS: Numbered = Numbered { pieces: [const { AtomicPtr::new(std::ptr::null_mut()) }; 1024], many: Mutex::new(0) };
/// A program of the game's as far as its header tells.
enum Known {
    Whole(&'static Program),
    /// A vertex program that has its inputs fetched by a small one, whose address comes with each draw (`docs/ENGINE.md`).
    Fetching(Fetching),
}
struct Fetching {
    source: gnm::shaders::Program,
    /// The first of the two registers with the small one's address.
    register: usize,
    /// What was made of both, by what the small one does: meshes of several kinds may share a vertex program.
    made: Mutex<Vec<(Vec<Fetched>, Option<&'static Program>)>>,
}
/// One input: the first register it fills, its place in the table of buffers, the register it is counted through with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Fetched {
    to: u8,
    place: u8,
    by: u8,
}
/// Reads such a program: loads of descriptions out of the table in registers 2 and 3, then loads through them, until it returns.
fn fetches(code: &[u32]) -> Vec<Fetched> {
    let (mut l, mut held, mut i) = (Vec::new(), [None::<u8>; 32], 0);
    while i < code.len() {
        let w = code[i];
        match w >> 26 {
            // s_load_dwordx4: to a group of four registers, from a constant number of words on.
            0x30 | 0x31 if w >> 22 & 31 == 2 && w >> 8 & 1 == 1 => held[(w >> 15 & 127) as usize / 4] = Some((w & 255) as u8 / 4),
            // buffer_load_format
            0x38 if w >> 18 & 127 < 4 => {
                let x = code.get(i + 1).copied().unwrap_or(0);
                if let Some(place) = held[(x >> 16 & 31) as usize] {
                    l.push(Fetched { to: (x >> 8) as u8, place, by: x as u8 });
                }
                i += 1;
            }
            // s_setpc_b64: back.
            _ if w & 0xFF80_FF00 == 0xBE80_2000 => break,
            _ => {}
        }
        i += 1;
    }
    l
}
pub static REFUSED: AtomicU32 = AtomicU32::new(0);

/// The program whose registers these are. Its number is kept in the header, in the upper half of the code's address, which is
/// nothing on the console; a header read anew from a file is looked at anew.
fn known(registers: usize, stage: gnm::shaders::Stage) -> Option<&'static Known> {
    use gnm::shaders::{Stage, program::usage};
    if registers == 0 {
        return None;
    }
    let head = registers - 8;
    // SAFETY: a header of the game's, and the code it names.
    unsafe {
        let n: u32 = rd(head + 0xc);
        if n != 0 {
            return PROGRAMS.get(n as usize - 1);
        }
        let (w0, w1): (u32, u32) = (rd(head), rd(head + 4));
        let (slots, size) = ((w0 >> 24) as usize, (w0 & 0x7f_ffff) as usize + (w1 & 0xffff) as usize * 16);
        let length = match stage {
            Stage::Vertex => 0x28 + slots * 4 + rd::<u8>(head + 0x24) as usize * 4 + rd::<u8>(head + 0x25) as usize * 2,
            Stage::Pixel => 0x3c + slots * 4 + rd::<u8>(head + 0x38) as usize * 2,
            Stage::Compute => 0x28 + slots * 4,
        };
        let code = (rd::<u32>(head + 8) as usize) << 8;
        let made = gnm::shaders::Program::new(stage, std::slice::from_raw_parts(head as *const u8, length), std::slice::from_raw_parts(code as *const u8, size));
        let k = match made {
            Ok(p) if p.vertex_inputs.is_empty() => p.with_fetch(&[]).map(|p| Known::Whole(add(stage, p))),
            Ok(p) => match p.usage.iter().find(|u| u.kind == usage::FETCH_SHADER) {
                Some(u) => Ok(Known::Fetching(Fetching { register: u.register as usize, source: p, made: Mutex::default() })),
                None => Err("it has inputs, and nothing that fetches them".into()),
            },
            Err(e) => Err(e),
        };
        match k {
            Ok(k) => {
                let k: &'static Known = Box::leak(Box::new(k));
                wr(head + 0xc, PROGRAMS.add(k) as u32);
                Some(k)
            }
            Err(e) => {
                refused(code, &e);
                None
            }
        }
    }
}
fn refused(code: usize, why: &str) {
    if REFUSED.fetch_add(1, Relaxed) < 20 {
        say!("a program at {code:#x} can't be used: {why}");
    }
}
fn add(stage: gnm::shaders::Stage, p: gnm::shaders::Program) -> &'static Program {
    use gnm::shaders::Stage;
    core().programs.add(match stage { Stage::Vertex => "vs", Stage::Pixel => "ps", Stage::Compute => "cs" }, p)
}
fn program(registers: usize, stage: gnm::shaders::Stage) -> Option<&'static Program> {
    match known(registers, stage)? {
        Known::Whole(p) => Some(p),
        Known::Fetching(_) => None,
    }
}
/// The name of a compute program by its header, for the log: one that has been used before (its number is kept there, `known`).
pub fn name_of_compute(head: usize) -> Option<String> {
    let mut n = [0; 4];
    match PROGRAMS.get((sys::memory::peek(head + 0xc, &mut n) && u32::from_le_bytes(n) != 0).then(|| u32::from_le_bytes(n) as usize - 1)?)? {
        Known::Whole(p) => Some(p.name.clone()),
        Known::Fetching(_) => None,
    }
}
impl Fetching {
    /// The program with its vertices fetched the way the small one at an address does it. (Asked for with every other draw of a map of shadows, and nearly always the same as shortly before: each
    /// thread remembers what it was, with the small one's own words, which are held against what lies there now.)
    fn with(&self, address: u64) -> Option<&'static Program> {
        const WORDS: usize = 72;
        struct Seen {
            of: usize,
            at: u64,
            n: usize,
            words: [u32; WORDS],
            is: Option<&'static Program>,
        }
        thread_local!(static SEEN: std::cell::RefCell<Vec<Seen>> = const { std::cell::RefCell::new(Vec::new()) });
        const PLACES: usize = 128;
        let me = std::ptr::from_ref(self) as usize;
        let place = ((address >> 4) as usize ^ (me >> 5)).wrapping_mul(0x9E37_79B9) >> 12 & (PLACES - 1);
        // SAFETY, for both: the game's memory, looked up just now.
        let there = |n: usize| core().space.find(address).is_some_and(|(b, at)| at + n as u64 * 4 <= b.size).then(|| unsafe { std::slice::from_raw_parts(address as *const u32, n) });
        let known = SEEN.with_borrow(|l| {
            let s = l.get(place).filter(|s| s.at == address && s.of == me && s.n > 0)?;
            let now = there(s.n)?;
            now.iter().zip(&s.words).fold(0, |d, (a, b)| d | (a ^ b)).eq(&0).then_some(s.is)
        });
        if let Some(p) = known {
            return p;
        }
        let p = self.made_with(address);
        // (Until it goes back.)
        let n = there(WORDS).and_then(|w| w.iter().position(|w| w & 0xFF80_FF00 == 0xBE80_2000)).map_or(0, |i| i + 1);
        SEEN.with_borrow_mut(|l| {
            if l.is_empty() {
                l.extend((0..PLACES).map(|_| Seen { of: 0, at: 0, n: 0, words: [0; WORDS], is: None }));
            }
            let s = &mut l[place];
            (s.of, s.at, s.n, s.is) = (me, address, n, p);
            if let Some(w) = there(n) {
                s.words[..n].copy_from_slice(w);
            }
        });
        p
    }
    fn made_with(&self, address: u64) -> Option<&'static Program> {
        // (At most 32 inputs, four words for each and a few to wait and return.)
        const MOST: u64 = 160;
        let space = &core().space;
        let code = if space.find(address).is_some() && space.find(address + MOST * 4 - 1).is_some() {
            // SAFETY: the game's memory, looked up just now.
            unsafe { std::slice::from_raw_parts(address as *const u32, MOST as usize) }
        } else {
            &[]
        };
        let l = fetches(code);
        let mut made = self.made.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(m) = made.iter().find(|m| m.0 == l) {
            return m.1;
        }
        let from: Option<Vec<(u8, u8)>> = self.source.vertex_inputs.iter().map(|v| l.iter().find(|f| f.to == v.vgpr).map(|f| (f.place, f.by))).collect();
        if let Some(f) = &from {
            super::ahead::fetched(super::ahead::key(&self.source), f);
        }
        let p = from.ok_or_else(|| format!("what fetches its {} inputs, at {address:#x}, gives it {l:?}", self.source.vertex_inputs.len())).and_then(|f| self.source.with_fetch(&f));
        let p = p.map_err(|e| refused(address as usize, &e)).ok().map(|p| add(gnm::shaders::Stage::Vertex, p));
        made.push((l, p));
        p
    }
}

// ---------------------------------------------------------------------------
// Labels, times, copies

/// The card's clock, in the unit the library names (800 million a second).
fn card_time() -> u64 {
    (clib::time::running().as_nanos() as u64).wrapping_mul(4) / 5
}
/// What the card writes when work is done: a number of 32 or 64 bits, or its time. Only the engine's list of labels is looked at
/// by the processor; all others tell one step of the card's to wait for another, which the order of the lists does here.
fn label(c: &mut Context, to: u64, kind: u32, value: u64) {
    if to == 0 {
        return;
    }
    if the_cards(to, kind, value) {
        c.write(to, &[value as u32, (value >> 32) as u32][..kind as usize]);
    }
    c.barrier();
}
/// Whether the card writes it, in its order; else it is written now.
fn the_cards(to: u64, kind: u32, value: u64) -> bool {
    // SAFETY: the place the game names for it.
    unsafe {
        let list: u64 = rd(host::at(LABELS));
        match kind {
            1 | 2 if (list..list + LABELS_BYTES).contains(&to) && core().space.find(to).is_some() => return true,
            1 => wr(to as usize, value as u32),
            2 => wr(to as usize, value),
            _ => wr(to as usize, card_time()),
        }
    }
    false
}
/// Kinds of places: 0 memory, 1 the shared memory, 2 a word given with it.
fn copy(c: &mut Context, to_kind: u32, to: u64, from_kind: u32, from: u64, bytes: u32) {
    if to_kind != 1 {
        both::copied(to, bytes as u64);
    }
    moved(c, to_kind, to, from_kind, from, bytes)
}
fn moved(c: &mut Context, to_kind: u32, to: u64, from_kind: u32, from: u64, bytes: u32) {
    let place = |kind: u32, at: u64| match kind {
        1 => Place::Counter(at as u32),
        2 => Place::Word(at as u32),
        _ => Place::Memory(at),
    };
    if !c.copy(place(to_kind, to), place(from_kind, from), bytes) {
        static SAID: AtomicU32 = AtomicU32::new(0);
        if SAID.fetch_add(1, Relaxed) < 5 {
            say!("a copy of {bytes} bytes to {to:#x} from {from:#x} can't be done");
        }
    }
}

// ---------------------------------------------------------------------------
// The functions

// SAFETY, for all of these: the game's own objects.
for_game! {
    fn nothing() {}

    /// The job of a context's draws: what it is given to call, then one more is done. (The engine's, but for our part of it.)
    fn job(rc: usize) {
        const CALLS: usize = 0xde98;
        const DONE: u32 = 0x1d0cbc4;
        // SAFETY: the renderer's context; the count its jobs count up together.
        unsafe {
            let f = rd::<usize>(rc + CALLS);
            if f != 0 {
                std::mem::transmute::<usize, host::game_fn!(fn(usize))>(f)(rc);
                written(rc);
            }
            (*(host::at(DONE) as *const AtomicU32)).fetch_add(1, AcqRel);
        }
    }

    // Contexts.
    fn emptied(rc: usize) {
        own::emptied()(rc);
        unsafe {
            let p = rd::<*mut Recording>(rc + context::OURS);
            if let Some(r) = p.as_mut()
                && r.used
            {
                (r.used, r.full) = (false, true);
            }
        }
    }
    /// The parts a context consists of, as the frame is handed over, in order: ours are no memory but a list.
    fn parts(rc: usize, _most: u64, _lists: usize, _sizes: usize) -> u64 {
        super::contexts::parts_of(host::at(0xf1bcd0), rc);
        goes_over(rc);
        0
    }

    // Programs and their registers.
    fn vertex_program(c: Commands, registers: usize) {
        if let Some(r) = of(c) {
            r.vertex_program(registers);
        }
    }
    fn pixel_program(c: Commands, registers: usize) {
        if let Some(r) = of(c) {
            r.pixel_program(registers);
        }
    }
    fn compute_program(c: Commands, registers: usize) {
        if let Some(r) = of(c) {
            let p = program(registers, gnm::shaders::Stage::Compute);
            // (A test: who sets a compute program, `ISS_WHO=<part of its name>`.)
            static WHO: std::sync::LazyLock<Option<String>> = std::sync::LazyLock::new(|| std::env::var("ISS_WHO").ok());
            static SAID: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
            if let (Some(w), Some(p)) = (WHO.as_deref(), p)
                && p.name.contains(w)
                && SAID.fetch_add(1, Relaxed) < 4
            {
                let here = 0u64;
                let by = crate::report::callers(&raw const here as u64, 12);
                say!("{} set in context {:#x}, by {}", p.name, c as usize - host::base(), by.iter().map(|a| format!("{a:x}")).collect::<Vec<_>>().join(" "));
            }
            r.c.program(COMPUTE, p, 0);
        }
    }
    fn word(c: Commands, stage: u32, register: u32, v: u32) {
        if let (Some(r), true) = (of(c), stage <= 2) {
            r.c.user(stage as usize, register as usize, &[v]);
        }
    }
    fn words(c: Commands, stage: u32, register: u32, from: *const u32, n: u32) {
        if let (Some(r), true) = (of(c), stage <= 2 && n <= 16) {
            r.c.user(stage as usize, register as usize, unsafe { std::slice::from_raw_parts(from, n as usize) });
        }
    }
    fn pointer(c: Commands, stage: u32, register: u32, v: u64) {
        if let (Some(r), true) = (of(c), stage <= 2) {
            r.c.user(stage as usize, register as usize, &[v as u32, (v >> 32) as u32]);
        }
    }
    // (Descriptions, as they are bound, each of which names its picture or sampler from then on: `each`.)
    fn queue_texture(q: usize, slot: u64, t: *mut [u32; 8]) {
        unsafe { pictures::texture(t, false) };
        own::queue_texture()(q, slot, t);
    }
    fn queue_sampler(q: usize, slot: u64, s: *mut [u32; 4]) {
        unsafe { pictures::sampler(s) };
        own::queue_sampler()(q, slot, s);
        let w = unsafe { (*s)[0] };
        note(|n| n.all.push(Note::Sampler(slot as u32, w)));
    }

    /// A description is given its address.
    fn placed(t: *mut [u32; 8], address: u32) {
        own::placed()(t, address);
        unsafe {
            pictures::placed(t);
            if crate::movies::has((address as u64) << 8) {
                pictures::texture(t, false);
                // (Not left to a helper for later either.)
                pictures::unpacked();
                crate::movies::put_forward(t, (address as u64) << 8);
            }
        }
    }
    /// A package's texture is registered with the engine, or taken out. (A place that holds a place that holds the object.)
    fn texture_arrived(list: usize, at: *const *const usize) {
        unsafe {
            if let Some(o) = (*at).as_ref().filter(|o| **o != 0) {
                pictures::arrived(*o);
            }
        }
        own::texture_arrived()(list, at);
    }
    fn texture_left(list: usize, at: *const *const usize) {
        own::texture_left()(list, at);
        unsafe {
            if let Some(o) = (*at).as_ref().filter(|o| **o != 0) {
                pictures::left(*o);
            }
        }
    }

    // Targets and state.
    fn make_targets(set: usize, w: u32, h: u32, n: i32, kinds: *const u32, memory: u32, colors: usize, depth: usize, layers: u32, depth_layers: u32) {
        super::size::named(|| own::make_targets()(set, w, h, n, kinds, memory, colors, depth, layers, depth_layers));
        unsafe { pictures::make_targets(set) };
    }
    fn color_target(c: Commands, slot: u32, t: *const [u32; 16]) {
        if let Some(r) = of(c) {
            let t = unsafe { if t.is_null() { None } else { pictures::color(&t.read_unaligned()) } };
            r.c.color(slot as usize & 7, t);
        }
    }
    fn depth_target(c: Commands, t: *const [u32; 13]) {
        if let Some(r) = of(c) {
            let t = unsafe { if t.is_null() { None } else { pictures::depth(&t.read_unaligned()) } };
            r.c.depth(t);
        }
    }
    fn viewport(_near: f32, _far: f32, c: Commands, _n: u32, scale: *const [f32; 3], offset: *const [f32; 3]) {
        if let Some(r) = of(c) {
            let (s, o) = unsafe { (*scale, *offset) };
            let (w, h) = (s[0].abs(), s[1].abs());
            let i = |v: f32| v.round() as i32;
            r.c.viewport(i(o[0] - w), i(o[1] - h), i(o[0] + w), i(o[1] + h), s[2], o[2]);
        }
    }
    fn screen_scissor(c: Commands, l: i32, t: i32, right: i32, b: i32) {
        if let Some(r) = of(c) {
            r.screen = [l, t, right, b];
            r.scissor();
        }
    }
    fn window_scissor(c: Commands, l: i32, t: i32, right: i32, b: i32) {
        if let Some(r) = of(c) {
            r.window = [l, t, right, b];
            r.scissor();
        }
    }
    fn generic_scissor(c: Commands, l: i32, t: i32, right: i32, b: i32) {
        if let Some(r) = of(c) {
            r.generic = [l, t, right, b];
            r.scissor();
        }
    }
    fn target_mask(c: Commands, m: u32) {
        if let Some(r) = of(c) {
            r.c.target_mask(m);
        }
    }
    fn blend(c: Commands, target: u32, w: u32) {
        if let Some(r) = of(c) {
            r.c.blend(target as usize, w);
        }
    }
    fn blend_constant(red: f32, green: f32, blue: f32, alpha: f32, c: Commands) {
        if let Some(r) = of(c) {
            r.c.blend_constant([red, green, blue, alpha]);
        }
    }
    fn color_mode(c: Commands, mode: u32, _operation: u32) {
        if let Some(r) = of(c) {
            r.color_mode = mode;
            r.c.colors_on(mode == 1);
        }
    }
    fn depth_state(c: Commands, w: u32) {
        if let Some(r) = of(c) {
            r.c.depth_control(w);
        }
    }
    fn stencil_ops(c: Commands, w: u32) {
        if let Some(r) = of(c) {
            r.c.stencil_ops(w);
        }
    }
    fn stencil(c: Commands, w: u32) {
        if let Some(r) = of(c) {
            r.c.stencil_ref(w, w);
        }
    }
    fn depth_render_control(c: Commands, w: u32) {
        if let Some(r) = of(c) {
            r.depth_control = w;
        }
    }
    fn depth_clear(v: f32, c: Commands) {
        if let Some(r) = of(c) {
            r.clear.0 = v;
        }
    }
    fn stencil_clear(c: Commands, v: u32) {
        if let Some(r) = of(c) {
            r.clear.1 = v as u8;
        }
    }
    fn raster(c: Commands, w: u32) {
        if let Some(r) = of(c) {
            r.c.raster(w);
        }
    }
    /// The card is to count points exactly, or doesn't have to any more (each group of lamps begins and ends so).
    fn count_control(c: Commands, exact: u32, _each: u32) {
        if let Some(r) = of(c) {
            r.c.counting(exact & 1 != 0);
        }
    }
    fn count_points(c: Commands, end: u32, at: u64) {
        if let Some(r) = of(c) {
            r.c.count_points((end == 0).then_some(at));
        }
    }
    fn clip_control(c: Commands, w: u32) {
        if let Some(r) = of(c) {
            r.c.clip(w);
        }
    }
    /// A plane that cuts triangles, in the picture's space (the console has six, the game uses the first). It lies with what else the processor writes
    /// for the frame, where the pictures between find it.
    fn clip_plane(x: f32, y: f32, z: f32, w: f32, c: Commands, n: u32) {
        if let Some(r) = of(c).filter(|_| n == 0) {
            let at = super::placement::for_frame(&[x, y, z, w].map(f32::to_bits));
            // SAFETY: the engine's context, whose commands these are; the place is ours.
            unsafe { *((c as usize - context::COMMANDS + context::PLANE) as *mut u64) = at };
            r.c.plane(at);
            if gnm::trail::looking() {
                say!("the plane that cuts: {x} {y} {z} {w} at {at:x}");
            }
            if at != 0 && core().keeping.load(Relaxed) {
                r.c.note(gnm::tape::Mark { what: super::camera::CUT, bytes: 16, at });
            }
        }
    }
    /// A context more, for a part of a pass: it goes on with the state of the one it comes from. The engine hands on only what it notes itself (how corners, depth and
    /// stencil are treated, the targets): all else, blending for one, the console's card still had from the commands before. (Seen by First Light in its decals, 61753aa.)
    /// `state` is the engine's note of how things stand: where it lies in another context than `from`, which then only gives the order, that one is meant. (The mirror
    /// image does so for each view after the first, 0x3bfb90. From First Light's 1a49186.)
    fn another(pool: usize, from: usize, state: usize) -> usize {
        let new = super::contexts::goes_on(pool, from, state);
        let from = if is_context(pool, state.wrapping_sub(context::RASTER)) { state.wrapping_sub(context::RASTER) } else { from };
        // SAFETY: two of the engine's contexts; the places in them are ours, and the old one's list is being written by the thread that asks for the new one.
        unsafe {
            *((new + context::PLANE) as *mut u64) = rd(from + context::PLANE);
            if let Some(f) = rd::<*const Recording>(from + context::OURS).as_ref()
                && f.used
                && let Some(r) = of((new + context::COMMANDS) as Commands)
            {
                r.c.go_on_from(&f.c);
                (r.color_mode, r.clear, r.generic) = (f.color_mode, f.clear, f.generic);
                begin(r, new);
            }
        }
        new
    }
    /// How many draws one of the engine's jobs writes down at most. It says 1,000 for nearly every pass, for a console's six processors: the largest pass was one or two
    /// long jobs, which the main thread waited for while other threads had nothing to do.
    fn draws_a_job(pass: u32) -> i32 {
        let (its, most) = (own::draws_a_job()(pass), super::frame::SPLIT.load(Relaxed));
        if most == 0 || contexts_used() > SPLIT_UNTIL { its } else { its.min(most as i32) }
    }
    /// Where a piece of a pass (its first and last draw at +0x18) is cut, between two materials. The engine doesn't look whether it has a context left for the next piece,
    /// and past the 254th it writes over other memory: once few are left the cut comes at the very end, as the engine has it where all that is left is of one material.
    ///
    /// In some passes (the depth of what is solid, the pictures' own for motion) nearly all is of one, and all of it stayed one job, which everybody waited for: such a run is cut in the
    /// middle. Each piece sets its material up anew before it draws, so nothing is lost but that. (Not in the seventh pass, which puts what is of one material in order by how near it is.
    /// From the owner's First Light port, `display.rs`, 1b0bcb1.)
    fn cut_at(piece: usize, pass: u32, most: i32, at: *mut i32) {
        // SAFETY: the engine's piece, and its place for the answer.
        unsafe {
            let [from, to] = rd::<[i32; 2]>(piece + 0x18);
            if contexts_used() >= CUT_UNTIL {
                *at = to;
                return;
            }
            own::cut_at()(piece, pass, most, at);
            let its = *at - from;
            if pass != 7 && most < own::draws_a_job()(pass) && its > most + most / 2 && CUTS_RUNS.load(Relaxed) {
                *at = from + most;
            }
        }
    }
    fn bias(slope: f32, constant: f32, c: Commands) {
        if let Some(r) = of(c) {
            r.c.bias(slope, constant);
        }
    }
    fn depth_bounds(from: f32, to: f32, c: Commands) {
        if let Some(r) = of(c) {
            r.c.depth_bounds(from, to);
        }
    }
    fn primitive(c: Commands, kind: u32) {
        if let Some(r) = of(c) {
            r.c.primitive(kind);
        }
    }

    // Draws and dispatches.
    fn index_size(c: Commands, size: u32) {
        if let Some(r) = of(c) {
            r.c.index_size(size == 1);
        }
    }
    fn index_buffer(c: Commands, at: u64) {
        if let Some(r) = of(c) {
            r.c.index_buffer(at);
        }
    }
    fn index_count(c: Commands, n: u32) {
        if let Some(r) = of(c) {
            r.c.index_count(n);
        }
    }
    fn instances(c: Commands, n: u32) {
        if let Some(r) = of(c) {
            r.c.instances(n);
        }
    }
    fn draw(c: Commands, count: u32) {
        if let Some(r) = of(c)
            && !r.cleared()
        {
            r.fetch();
            r.c.draw(count);
        }
    }
    fn draw_indexed(c: Commands, count: u32, indices: u64) {
        if let Some(r) = of(c) {
            r.draw_indexed(count, indices);
        }
    }
    fn arguments(c: Commands, _compute: u32, at: u64) {
        if let Some(r) = of(c) {
            r.arguments = at & !7;
            r.c.arguments(r.arguments);
        }
    }
    fn draw_indirect(c: Commands, offset: u32) {
        if let Some(r) = of(c) {
            r.fetch();
            r.c.draw_indirect(offset, false);
        }
    }
    fn draw_indexed_indirect(c: Commands, offset: u32) {
        if let Some(r) = of(c) {
            r.fetch();
            r.c.draw_indirect(offset, true);
        }
    }
    fn dispatch(c: Commands, x: u32, y: u32, z: u32) {
        if let Some(r) = of(c) {
            r.c.dispatch(x, y, z);
        }
    }

    // Order.
    fn wait(c: Commands) {
        if let Some(r) = of(c) {
            r.c.barrier();
        }
    }
    fn at_end_of_pipe(c: Commands, _event: u32, _to: u32, address: u64, kind: u32, value: u64) {
        if let Some(r) = of(c) {
            label(&mut r.c, address, kind, value);
        }
    }
    fn at_end_of_shader(c: Commands, _event: u32, address: u64, value: u32) {
        if let Some(r) = of(c) {
            label(&mut r.c, address, 1, value as u64);
        }
    }
    fn dma(c: Commands, to_kind: u32, to: u64, from_kind: u32, from: u64, bytes: u32) {
        if let Some(r) = of(c) {
            copy(&mut r.c, to_kind, to, from_kind, from, bytes);
        }
    }

    /// The engine's way of filling its arrays of textures: each call copies slices of one into another.
    fn copy_data(c: Commands, to: u64, from: u64, bytes: u32) {
        if let Some(r) = of(c)
            && !pictures::copied(&mut r.c, to, from, bytes)
        {
            copy(&mut r.c, 0, to, 0, from, bytes);
        }
    }

    // The compute queue.
    fn queue_program(_c: usize, registers: usize) {
        let p = program(registers, gnm::shaders::Stage::Compute);
        note(|n| n.all.push(Note::Program(p)));
    }
    fn queue_word(_c: usize, register: u32, v: u32) {
        note(|n| n.words(register, &[v]));
    }
    fn queue_words(_c: usize, register: u32, from: *const u32, n: u32) {
        if n <= 16 {
            note(|l| l.words(register, unsafe { std::slice::from_raw_parts(from, n as usize) }));
        }
    }
    fn queue_pointer(_c: usize, register: u32, v: u64) {
        note(|n| n.words(register, &[v as u32, (v >> 32) as u32]));
    }
    fn queue_four(_c: usize, register: u32, w: *const [u32; 4]) {
        note(|n| n.words(register, unsafe { &*w }));
    }
    fn queue_eight(_c: usize, register: u32, w: *const [u32; 8]) {
        note(|n| n.words(register, unsafe { &*w }));
    }
    fn queue_dispatch(_c: usize, x: u32, y: u32, z: u32) {
        note(|n| n.all.push(Note::Groups([x, y, z])));
    }
    fn queue_wait() {
        note(|n| n.all.push(Note::Wait));
    }
    fn queue_label(_c: usize, _event: u32, _to: u32, address: u64, kind: u32, value: u64) {
        if address == 0 {
            return;
        }
        let card = the_cards(address, kind, value);
        note(|n| {
            if card {
                n.all.push(Note::Mark(address, value, kind as u8));
            }
            n.all.push(Note::Wait);
        });
    }
    fn queue_dma(_c: usize, to_kind: u32, to: u64, from_kind: u32, from: u64, bytes: u32) {
        if to_kind != 1 {
            both::copied(to, bytes as u64);
        }
        note(|n| n.all.push(Note::Copy(to, from, bytes, [to_kind.min(3) as u8, from_kind.min(3) as u8])));
    }
    /// Hands over what was noted; its number, by which the engine waits for it.
    fn queue_submit(q: usize) -> u32 {
        frame::submitted_by(&raw const q as u64);
        both::queue_memory(q);
        both::ring();
        unsafe {
            wr(q + queue::BEGAN_ANEW, 0u8);
            let n = rd::<u32>(q + queue::NUMBER) + 1;
            wr(q + queue::NUMBER, n);
            frame::send_noted(Notes::taken(), n);
            let c = (q + queue::COMMANDS) as Commands;
            (*c).at = ((*c).at + 0x3f) & !0x3f;
            wr(q + queue::START, (((*c).at - rd::<u64>(q + queue::MEMORY)) >> 2) as u32);
            n
        }
    }
    /// Waits until the last work handed over is done, and says so where the engine looks.
    fn queue_done(q: usize) {
        unsafe {
            let n: u32 = rd(q + queue::NUMBER);
            if !super::particles::needs_no_wait() {
                frame::wait_for(n);
            }
            wr(rd::<usize>(host::at(LABELS)) + rd::<i32>(q + queue::LABEL) as usize * 8, n as u64);
        }
    }
    /// Its memory is at its end: from the beginning again, once the card has read what is there.
    fn queue_full(c: Commands, words: u32, q: usize) -> bool {
        unsafe {
            let (memory, size) = (rd::<u64>(q + queue::MEMORY), rd::<u32>(q + queue::SIZE));
            if words > size {
                return false;
            }
            // (What lies at the end for a list that isn't whole yet goes along with its rest.)
            both::queue_memory(q);
            frame::wait_for(rd(q + queue::NUMBER));
            (*c).at = memory;
            (*c).end = memory + size as u64 * 4;
            wr(q + queue::START, 0u32);
            wr(q + queue::BEGAN_ANEW, 1u8);
            true
        }
    }
    fn queue_made() -> u32 {
        1
    }

    // A frame.
    fn submit(_n: u32, _lists: usize, _sizes: usize) -> i32 {
        frame::submit(None);
        0
    }
    fn submit_and_flip(_n: u32, _lists: usize, _sizes: usize, _c: usize, _d: usize, _handle: i32, buffer: i32, _mode: i32, _number: i64) -> i32 {
        super::ahead::attacks();
        frame::submit(Some(buffer as u32 & 1));
        0
    }
}
/// Where the compute queue's object lies.
pub fn the_queue() -> usize {
    host::at(queue::AT)
}

ours! {
    emptied(also): 0x11f050, fn(usize), emptied;
    parts: 0x11f2c0, fn(usize, u64, usize, usize) -> u64, parts;
    job: 0x1ef5c0, fn(usize), job;

    vertex_program: 0x625220, fn(Commands, usize), vertex_program;
    vertex_program_again: 0x625300, fn(Commands, usize), vertex_program;
    pixel_program: 0x625100, fn(Commands, usize), pixel_program;
    pixel_program_again: 0x6251c0, fn(Commands, usize), pixel_program;
    compute_program: 0x625710, fn(Commands, usize), compute_program;
    word: 0x626490, fn(Commands, u32, u32, u32), word;
    words: 0x626520, fn(Commands, u32, u32, *const u32, u32), words;
    pointer: 0x626400, fn(Commands, u32, u32, u64), pointer;
    constants: 0x169d0, fn(usize, u32, u32, u32, *const [u32; 4]), each::constants;
    buffers: 0x16b70, fn(usize, u32, u32, u32, *const [u32; 4]), each::buffers;
    vertex_buffers: 0x16aa0, fn(usize, u32, u32, u32, *const [u32; 4]), each::vertex_buffers;
    textures: 0x16d10, fn(usize, u32, u32, u32, *mut [u32; 8]), each::textures;
    written_textures: 0x16de0, fn(usize, u32, u32, u32, *mut [u32; 8]), each::written_textures;
    samplers: 0x16eb0, fn(usize, u32, u32, u32, *mut [u32; 4]), each::samplers;
    queue_texture(also): 0x169730, fn(usize, u64, *mut [u32; 8]), queue_texture;
    queue_sampler(also): 0x1697b0, fn(usize, u64, *mut [u32; 4]), queue_sampler;

    before_draw(also): 0x14ad0, fn(usize), each::before_draw;
    casters(also): 0x43d590, fn(usize, *const usize), each::casters;

    placed(also): 0x63ab20, fn(*mut [u32; 8], u32), placed;
    texture_arrived(also): 0x44f5b0, fn(usize, *const *const usize), texture_arrived;
    texture_left(also): 0x44fc40, fn(usize, *const *const usize), texture_left;

    make_targets(also): 0x2ffeb0, fn(usize, u32, u32, i32, *const u32, u32, usize, usize, u32, u32), make_targets;
    color_target: 0x622ff0, fn(Commands, u32, *const [u32; 16]), color_target;
    depth_target: 0x6230e0, fn(Commands, *const [u32; 13]), depth_target;
    viewport: 0x6266f0, fn(f32, f32, Commands, u32, *const [f32; 3], *const [f32; 3]), viewport;
    screen_scissor: 0x626890, fn(Commands, i32, i32, i32, i32), screen_scissor;
    window_scissor: 0x626920, fn(Commands, i32, i32, i32, i32), window_scissor;
    generic_scissor: 0x6269d0, fn(Commands, i32, i32, i32, i32), generic_scissor;
    target_mask: 0x6227e0, fn(Commands, u32), target_mask;
    blend: 0x6228a0, fn(Commands, u32, u32), blend;
    blend_constant: 0x622910, fn(f32, f32, f32, f32, Commands), blend_constant;
    color_mode: 0x622b30, fn(Commands, u32, u32), color_mode;
    depth_state: 0x622bb0, fn(Commands, u32), depth_state;
    stencil_ops: 0x622c10, fn(Commands, u32), stencil_ops;
    stencil: 0x6229a0, fn(Commands, u32), stencil;
    depth_render_control: 0x626c60, fn(Commands, u32), depth_render_control;
    depth_clear: 0x622da0, fn(f32, Commands), depth_clear;
    stencil_clear: 0x622e00, fn(Commands, u32), stencil_clear;
    raster: 0x6270e0, fn(Commands, u32), raster;
    another: 0x1f2d00, fn(usize, usize, usize) -> usize, another;
    draws_a_job(also): 0x197050, fn(u32) -> i32, draws_a_job;
    cut_at(also): 0x197070, fn(usize, u32, i32, *mut i32), cut_at;
    count_control: 0x626d90, fn(Commands, u32, u32), count_control;
    count_points: 0x6277a0, fn(Commands, u32, u64), count_points;
    clip_control: 0x626e10, fn(Commands, u32), clip_control;
    clip_plane: 0x626e70, fn(f32, f32, f32, f32, Commands, u32), clip_plane;
    bias_front: 0x627350, fn(f32, f32, Commands), bias;
    depth_bounds: 0x622d30, fn(f32, f32, Commands), depth_bounds;
    primitive: 0x623740, fn(Commands, u32), primitive;

    index_size: 0x624f80, fn(Commands, u32), index_size;
    index_buffer: 0x625000, fn(Commands, u64), index_buffer;
    index_count: 0x625060, fn(Commands, u32), index_count;
    instances: 0x6250b0, fn(Commands, u32), instances;
    draw: 0x623a40, fn(Commands, u32), draw;
    draw_indexed: 0x623c60, fn(Commands, u32, u64), draw_indexed;
    arguments: 0x623b70, fn(Commands, u32, u64), arguments;
    draw_indirect: 0x623f80, fn(Commands, u32), draw_indirect;
    draw_indexed_indirect: 0x624340, fn(Commands, u32), draw_indexed_indirect;
    dispatch: 0x624a90, fn(Commands, u32, u32, u32), dispatch;

    wait_for_writes: 0x625e80, fn(Commands), wait;
    wait_on_address: 0x627d00, fn(Commands), wait;
    flush: 0x628110, fn(Commands), wait;
    write_at_end_of_pipe: 0x627aa0, fn(Commands, u32, u32, u64, u32, u64), at_end_of_pipe;
    write_at_end_of_shader: 0x628520, fn(Commands, u32, u64, u32), at_end_of_shader;
    dma: 0x623540, fn(Commands, u32, u64, u32, u64, u32), dma;
    copy_data: 0x11860, fn(Commands, u64, u64, u32), copy_data;

    queue_program: 0x63cae0, fn(usize, usize), queue_program;
    queue_word: 0x63cfe0, fn(usize, u32, u32), queue_word;
    queue_words: 0x63cec0, fn(usize, u32, *const u32, u32), queue_words;
    queue_pointer: 0x63ce50, fn(usize, u32, u64), queue_pointer;
    queue_buffer_words: 0x63ccd0, fn(usize, u32, *const [u32; 4]), queue_four;
    queue_sampler_words: 0x63cdd0, fn(usize, u32, *const [u32; 4]), queue_four;
    queue_texture_words: 0x63cd50, fn(usize, u32, *const [u32; 8]), queue_eight;
    queue_dispatch: 0x63c4f0, fn(usize, u32, u32, u32), queue_dispatch;
    queue_wait_on_address: 0x63d9c0, fn(), queue_wait;
    queue_flush: 0x63db30, fn(), queue_wait;
    queue_label: 0x63d370, fn(usize, u32, u32, u64, u32, u64), queue_label;
    queue_dma: 0x63c2c0, fn(usize, u32, u64, u32, u64, u32), queue_dma;
    queue_submit: 0x1691e0, fn(usize) -> u32, queue_submit;
    queue_done: 0x1695e0, fn(usize), queue_done;
    queue_full: 0x168cc0, fn(Commands, u32, usize) -> bool, queue_full;
    queue_made: 0x63b830, fn() -> u32, queue_made;

    submit: 0x63b7b0, fn(u32, usize, usize) -> i32, submit;
    submit_and_flip: 0x63b7d0, fn(u32, usize, usize, usize, usize, i32, i32, i32, i64) -> i32, submit_and_flip;
}

/// Functions whose commands have nothing to say to our card, by their addresses.
const NOTHING: &[(u32, &str)] = &[
    (0x6220e0, "DCB::initializeDefaultHardwareState"),
    (0x6221a0, "DCB::setContextRegister"),
    (0x622480, "DCB::setComputeResourceManagement"),
    (0x622c70, "DCB::setDepthEqaaControl"),
    (0x622e60, "DCB::setHardwareScreenOffset"),
    (0x622ee0, "DCB::setGuardBands"),
    (0x623630, "DCB::prefetchIntoL2"),
    (0x624c40, "DCB::setInstanceStepRate"),
    (0x624cb0, "DCB::setPsShaderUsage"),
    (0x624e10, "DCB::setWaveGroups"),
    (0x625370, "DCB::setEsShader"),
    (0x6253e0, "DCB::setHsShader"),
    (0x625510, "DCB::updateHsShader"),
    (0x625580, "DCB::setGsMode"),
    (0x6256a0, "DCB::setLsShader"),
    (0x625a40, "DCB::setGsShader"),
    (0x625aa0, "DCB::updateGsShader"),
    (0x625e10, "DCB::triggerEvent"),
    (0x6260a0, "DCB::setActiveShaderStages"),
    (0x626670, "DCB::setVertexQuantization"),
    (0x626a80, "DCB::setViewportTransformControl"),
    (0x626cc0, "DCB::setScanModeControl1"),
    (0x626d30, "DCB::setSampleMask"),
    (0x626fc0, "DCB::setClipRectangleRule"),
    (0x627140, "DCB::setLineWidth"),
    (0x6272e0, "DCB::setPolygonOffsetZFormat"),
    (0x6273c0, "DCB::setPolygonOffsetBack"),
    (0x627430, "DCB::setScanModeControl"),
    (0x6274a0, "DCB::setAaSampleCount"),
    (0x627520, "DCB::setAaSampleLocations"),
    (0x628640, "DCB::waitUntilSafeForRendering"),
    (0x6286a0, "DCB::prepareFlip"),
    (0x628a80, "DCB::setProControl"),
    (0x628ae0, "DCB::setProDrawControl"),
    (0x628ba0, "DCB::setProTargets"),
    (0x63bd70, "ACB::initializeDefaultHardwareState"),
    (0x63c3b0, "ACB::prefetchIntoL2"),
    (0x63d8c0, "ACB::chainCommandBuffer"),
    (0x63dd10, "CCB::waitOnDeCounterDiff"),
    (0x63ded0, "ACB::insertNop"),
    (0x63b8c0, "Gnm::unmapComputeQueue"),
    (0x63b8d0, "Gnm::dingDong"),
    (0x63b970, "Gnm::submitDone"),
];

/// All of the library's functions that ours stand in for.
pub fn all() -> Vec<Replace> {
    let mut l = table();
    l.extend(super::particles::table());
    l.extend(NOTHING.iter().map(|(at, name)| Replace { at: *at, name, ours: nothing as *const () as usize, own: None }));
    l
}
crate::system! {
    sceGnmSubmitDone = nothing as *const () as usize,
}
const _: () = assert!(std::mem::size_of::<CommandBuffer>() == 0x18);

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reads_where_vertices_come_from() {
        // Five inputs into v4, v8, v12, v16, v20: the first five places, by the vertex (v0).
        let code = [
            0xc0840300, 0xc0860304, 0xbf8c007f, 0xe0082000, 0x80020400, 0xe0002000, 0x80030800, 0xc0840308, 0xc086030c, 0xbf8c007f, 0xe0082000, 0x80020c00, 0xe0082000, 0x80031000, 0xc0840310, 0xbf8c007f, 0xe0042000, 0x80021400,
            0xbf8c0000, 0xbe802000, 6, 0xc0840300,
        ];
        assert_eq!(fetches(&code), [4, 8, 12, 16, 20].into_iter().enumerate().map(|(i, to)| Fetched { to, place: i as u8, by: 0 }).collect::<Vec<_>>());
    }
}
