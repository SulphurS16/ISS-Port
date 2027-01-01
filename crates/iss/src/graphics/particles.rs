//! What the card finds out about the particles, taken in without the game waiting for it.
//!
//! In each frame the game hands the card the work of its particles, effect by effect (0x3ee7d0), then its main thread waited for that twice: before it takes in what
//! the card counted (0x3edef0, for each effect 0x3f3ed0), and at the end of that (0x3ee470), so that the frame's own lists are drawn after it. On the PS4 the waits
//! were short; here they were up to half of the main thread's time beside other programs that draw. What it takes in is three things:
//! - how many particles of an effect live: needed as the next frame's particles begin;
//! - what particles hit, for the few effects whose particles the game itself lets collide (leaves, splinters): jobs of its go through them and put those that met
//!   something where they met it, for the next frame's work and for what this frame draws of them;
//! - how many lights they give off (+0x28 of an effect's record): places for those are kept among the frame's lamps (0x16dd50), and the card copies them there.
//!
//! So it is done in two (`How::Never`). Where it was, places are kept for the lights of all effects together, as many as there were lately and some more, and one step
//! on the card brings them there by its own counts and puts a lamp that shines nowhere into what is left (`programs/gather.comp`). The rest is taken in once the frame
//! is handed over, before the next one begins (`settle`): by then the work is long done. Where something can collide it is taken in as the game has it if the card is
//! through already, else with the rest: then what met something in this frame is drawn as far beyond it as it goes in one frame, and is where it belongs in the next.
//!
//! `How::Late` is one wait at the end of the frame's effects instead of the first: nothing in between looks at the counts (0x4873f0, 0x1f2e30, 0x41b790 and 0x41b3f0
//! don't reach any of the functions that do, and the passes' jobs have been running since before). The second wait is the card's to keep: it does its work in order.
//!
//! (The two halves, the step on the card and its check after the owner's First Light port, `crates/ifl/src/compute.rs`, 8ba1c97.)

use super::calls::{queue, rd};
use super::{both, calls, core, frame};
use crate::say;
use gnm::shaders::{How as Does, Touch};
use host::{for_game, ours, theirs};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Instant;

/// When the main thread waits for the particles' work: where the game has it; at the end of the frame's effects; not at all in the frame.
#[derive(Clone, Copy, PartialEq, Debug)]
#[repr(u8)]
pub enum How {
    Early,
    Late,
    Never,
}
/// (`ISS_COUNTS=early` or `late`, or a script's `counts early|late|never|check`, to compare.)
static HOW: LazyLock<AtomicU8> = LazyLock::new(|| AtomicU8::new(parse(&std::env::var("ISS_COUNTS").unwrap_or_default()) as u8));
fn parse(name: &str) -> How {
    match name {
        "early" => How::Early,
        "late" => How::Late,
        _ => How::Never,
    }
}
fn how() -> How {
    [How::Early, How::Late, How::Never][HOW.load(Relaxed) as usize]
}
pub fn set(name: &str) {
    CHECKED.store(name == "check", Relaxed);
    HOW.store(parse(name) as u8, Relaxed);
}
/// For development: every light the particles give off is looked up among the frame's lamps.
static CHECKED: AtomicBool = AtomicBool::new(false);

/// The wait at hand is for the card's own order alone, or already behind us.
static NO_WAIT: AtomicBool = AtomicBool::new(false);
pub fn needs_no_wait() -> bool {
    NO_WAIT.load(Relaxed)
}
/// The frame is handed over: what its lists draw is settled.
static HANDED_OVER: AtomicBool = AtomicBool::new(false);
pub fn handed_over() -> bool {
    HANDED_OVER.load(Relaxed)
}
fn without_waits(f: impl FnOnce()) {
    NO_WAIT.store(true, Relaxed);
    f();
    NO_WAIT.store(false, Relaxed);
}

/// The engine's object of lamps; how its empty one is described there; a lamp's bytes in each of its two tables.
const LAMPS: u32 = 0xe17f90;
const NOWHERE: usize = 0x1c0;
const LAMP: [u64; 2] = [0xb0, 0x50];
/// Of an effect: its definition, its constants (the second word: how many particles there can be, the third: how many live), its record, its lights' two arrays.
/// Of a definition: nought where its particles shine; how they collide by the game's own hand (-1: they don't).
mod effect {
    pub const DEFINITION: usize = 0x28;
    pub const CONSTANTS: usize = 0xe8;
    pub const RECORD: usize = 0xf0;
    pub const LIGHTS: [usize; 2] = [0x110, 0x118];
    pub const DARK: usize = 0x8c;
    pub const COLLIDES: usize = 0x12c;
}

/// What the main thread is at.
#[derive(Clone, Copy, PartialEq)]
enum At {
    /// All of it, as the game has it.
    All,
    /// Where the game takes it in: the lights only.
    Lights,
    /// The frame is handed over: the rest.
    Rest,
}
/// The lights of one effect, by the game's addresses: the two arrays, where the card counts them, how many there can be.
#[derive(Clone, Copy)]
struct Lot {
    arrays: [u64; 2],
    count: u64,
    most: u32,
    /// For tests: its definition's name, a hash.
    name: u64,
}
struct Taking {
    at: At,
    lots: Vec<Lot>,
    /// Something the game itself lets collide.
    collides: bool,
    /// The engine's object of effects, while the rest is to be taken in, and the queue's number to be reached before.
    left: usize,
    until: u32,
    /// Places kept for lights in this frame, where they are, and how many lights there were; the most lately, which goes down slowly.
    places: u32,
    to: [u64; 2],
    lights: u32,
    lately: f32,
    check: Option<Check>,
}
static TAKING: Mutex<Taking> = Mutex::new(Taking { at: At::All, lots: Vec::new(), collides: false, left: 0, until: 0, places: 0, to: [0; 2], lights: 0, lately: 0.0, check: None });
/// Since the last line in the log: frames whose results were taken in after them, frames where they were in the frame; microseconds waited in it and before the next
/// frame; lights, and those that had no place; frames in which something could collide.
static COUNTS: [AtomicU64; 7] = [const { AtomicU64::new(0) }; 7];
fn count(i: usize, n: u64) {
    COUNTS[i].fetch_add(n, Relaxed);
}
/// For the log.
pub fn told() -> Option<String> {
    let [none, some, counts, next, lights, lost, collide] = COUNTS.each_ref().map(|c| c.swap(0, Relaxed));
    let n = (none + some).max(1) as f64;
    (none + some > 0).then(|| {
        format!(
            "  the particles' counts: taken in after {none} frames and in {some} frames, {:.2} ms waited for the last frame's in each, {:.2} ms within one; something could collide in {collide}; {:.0} lights a frame, {lost} without a place{}",
            next as f64 / 1e3 / n,
            counts as f64 / 1e3 / some.max(1) as f64,
            lights as f64 / n,
            both::looked_through()
        )
    })
}

/// # Safety
/// `e` is one of the engine's effects.
unsafe fn lights_of(e: usize) -> Option<Lot> {
    // SAFETY: the caller's promise.
    unsafe {
        let (record, most) = (rd::<u64>(e + effect::RECORD), rd::<i32>(rd::<usize>(e + effect::CONSTANTS) + 4));
        let arrays = effect::LIGHTS.map(|l| rd::<u64>(e + l));
        let shines = record != 0 && most > 0 && rd::<i32>(rd::<usize>(e + effect::DEFINITION) + effect::DARK) == 0 && arrays.iter().all(|a| *a != 0);
        shines.then(|| Lot { arrays, count: record + 0x28, most: most as u32, name: rd::<u64>(rd::<usize>(e + effect::DEFINITION) + 0x18) })
    }
}
/// Whether the game itself lets this one's particles collide.
///
/// # Safety
/// As above.
unsafe fn collides(e: usize) -> bool {
    // SAFETY: the caller's promise.
    unsafe { rd::<u64>(e + effect::RECORD) != 0 && rd::<i32>(rd::<usize>(e + effect::DEFINITION) + effect::COLLIDES) != -1 }
}
/// Places for the lights of all effects, and the step that brings them there.
fn keep_places(q: usize) {
    let mut t = TAKING.lock().unwrap();
    let t = &mut *t;
    // SAFETY: the engine's queue.
    t.until = unsafe { rd::<u32>(q + queue::NUMBER) };
    (t.places, t.lights) = (0, 0);
    if t.lots.is_empty() {
        return;
    }
    let (lamps, mut to) = (host::at(LAMPS), [0u64; 2]);
    let [first, second] = &mut to;
    let places = theirs::keep_lamps()(lamps, (t.lately * 1.5) as i32 + 32, first, second).max(0) as u32;
    (t.places, t.to) = (places, to);
    if places == 0 {
        return;
    }
    let c = core();
    let card = |a: u64| c.space.find(a).map(|(b, at)| b.address + at);
    let two = |a: u64| [a as u32, (a >> 32) as u32];
    // The step's table: a lamp that shines nowhere, all round, very far off, as 0x16df30 has it; then each effect's lights.
    let words = LAMP.map(|b| b as usize / 4);
    let mut table = vec![0u32; (words[0] + words[1]).next_multiple_of(4)];
    table[11] = 1;
    // SAFETY: the engine's object of lamps.
    table[words[0]..words[0] + 3].copy_from_slice(&unsafe { rd::<[u32; 3]>(lamps + NOWHERE) });
    let lots_at = table.len() as u64 * 4;
    let mut touches = Vec::new();
    let reads = |l: &mut Vec<Touch>, from: u64, n: u64| l.push(Touch::Memory { from, to: from + n, how: Does::Read });
    let mut n = 0;
    for l in &t.lots {
        let ([Some(a), Some(b)], Some(k)) = (l.arrays.map(card), card(l.count)) else { continue };
        table.extend([two(a), two(b), two(k), [l.most, 0]].as_flattened());
        (0..2).for_each(|i| reads(&mut touches, l.arrays[i], l.most as u64 * LAMP[i]));
        reads(&mut touches, l.count, 4);
        n += 1;
    }
    let at = calls::room(q, table.len() as u64 * 4);
    let (Some(at), Some(p), [Some(a), Some(b)]) = (at, gnm::own::GATHER.pipeline(c.g), to.map(card)) else { return say!("the particles' lights: no room for them") };
    // SAFETY: memory of the queue's, just taken, of that size.
    unsafe { std::ptr::copy_nonoverlapping(table.as_ptr(), at as *mut u32, table.len()) };
    let Some(l) = card(at) else { return };
    reads(&mut touches, at, table.len() as u64 * 4);
    (0..2).for_each(|i| touches.push(Touch::Memory { from: to[i], to: to[i] + places as u64 * LAMP[i], how: Does::Written }));
    let given: Vec<u32> = [two(l + lots_at), two(l), two(a), two(b), words.map(|w| w as u32), [n, places]].concat();
    calls::beside(move |c| {
        c.barrier();
        c.run("the particles' lights", p, &given, [1; 3], &touches);
        c.barrier();
    });
    // (What the card has put there itself isn't sent with the frame's other lamps.)
    (0..2).for_each(|i| both::copied(to[i], places as u64 * LAMP[i]));
    t.check = CHECKED.load(Relaxed).then(|| Check::of(&t.lots, to, places)).flatten();
    theirs::hand_over()(q);
    // (The step's table lies in the queue's memory, which the engine writes from its beginning again as the next frame's particles begin: so this step has to be done by
    // then as well. Until 2026-12-24 only what comes before it was waited for. Where the thread that sends the work stood still meanwhile, for programs that were made
    // for the first time, the card read a table already written over, followed what stood there, and was lost: `local/run/fm1`, `mn1`, `sm1`.)
    // SAFETY: the engine's queue.
    t.until = unsafe { rd::<u32>(q + queue::NUMBER) };
}
/// The end of the frame's effects, where the game waited a second time.
fn over(effects: usize) {
    if how() == How::Early {
        return theirs::effects_over()(effects);
    }
    if how() == How::Never {
        settle(true);
        {
            let mut t = TAKING.lock().unwrap();
            t.lots.clear();
            (t.at, t.collides) = (At::Lights, false);
        }
        without_waits(|| own::counted()(effects));
        let collides = {
            let mut t = TAKING.lock().unwrap();
            t.at = At::All;
            t.collides
        };
        count(6, collides as u64);
        // SAFETY: the engine's queue.
        if !collides || !frame::done(unsafe { rd::<u32>(calls::the_queue() + queue::NUMBER) }) {
            keep_places(calls::the_queue());
            TAKING.lock().unwrap().left = effects;
            count(0, 1);
            return without_waits(|| theirs::effects_over()(effects));
        }
    }
    let from = Instant::now();
    own::counted()(effects);
    count(2, from.elapsed().as_micros() as u64);
    count(1, 1);
    without_waits(|| theirs::effects_over()(effects));
}
/// The engine's jobs that go through what an effect's particles hit are done, and their list is gone.
fn looked_through(effects: usize) {
    const HITS: usize = 0x2f8;
    // SAFETY: the engine's object of effects and its list of jobs, as 0x3ee470 leaves them.
    unsafe {
        let list = rd::<usize>(effects + HITS);
        if list != 0 {
            theirs::wait_for_jobs()(host::at(0x1d1bfe0), list);
            *(list as *mut u64) = 0;
            *((effects + HITS) as *mut usize) = 0;
        }
    }
}
/// A frame was handed over: what the card found out about its particles is taken in, once the next one comes to its own lists (`late`, `begins::lists_begin`: these lists reach the card with
/// the frame, so whoever waits for them right behind it waits for the card), or before the next one begins. The next frame's work for the effects' looks has begun by `late` (0x3ea440), so only
/// what belongs to the frame before is ended there. What the next frame's own work sees of it, whether an effect still has particles, is a frame older then than on the console.
pub fn settle(late: bool) {
    // (What the engine wrote for its queue in the frame before lies in memory that it writes from the beginning again now, without waiting. The sender reads it and the card copies it from there, so both
    // have to be through with all of it, also where the results were taken in within the frame. Nobody waited then until 2027-01-01: a sender held up for some milliseconds would have read what the next
    // frame had put there, and the card followed it. Seen by the ribbons' numbers in the log, read just as late: a thousand million of them.)
    let last = LAST.swap(0, Relaxed);
    if last != 0 {
        let from = Instant::now();
        frame::wait_for(last);
        count(3, from.elapsed().as_micros() as u64);
        crate::slowed::waited(crate::slowed::At::Effects, from);
        ribbons();
    }
    let (effects, until) = {
        let mut t = TAKING.lock().unwrap();
        (std::mem::take(&mut t.left), t.until)
    };
    if effects == 0 {
        return;
    }
    let _s = sys::spans::span("takes in the particles", 0);
    let check = TAKING.lock().unwrap().check.take();
    let from = Instant::now();
    frame::wait_for(until);
    crate::slowed::waited(crate::slowed::At::Effects, from);
    TAKING.lock().unwrap().at = At::Rest;
    HANDED_OVER.store(true, Relaxed);
    without_waits(|| {
        own::counted()(effects);
        // (Its jobs that let particles collide are waited for there.)
        if late {
            looked_through(effects);
        } else {
            theirs::effects_over()(effects);
        }
    });
    HANDED_OVER.store(false, Relaxed);
    let mut t = TAKING.lock().unwrap();
    t.at = At::All;
    if let Some(c) = check {
        c.look();
    }
    count(4, t.lights as u64);
    count(5, t.lights.saturating_sub(t.places) as u64);
    t.lately = (t.lights as f32).max(t.lately * 0.97);
}

/// The queue's number of the last work of a frame that is over, for the next one to wait for (`settle`).
static LAST: AtomicU32 = AtomicU32::new(0);
/// A frame is whole. (On the main thread, before the engine's memory begins anew.)
pub fn frame_over() {
    // SAFETY: the engine's queue.
    LAST.store(unsafe { rd::<u32>(calls::the_queue() + queue::NUMBER) }, Relaxed);
}
/// How many particles each step that puts ribbons in order had, for the log: the effects' records are back from the card.
fn ribbons() {
    for at in std::mem::take(&mut *gnm::context::STRANDS_OF.lock().unwrap()) {
        if both::holds(at) {
            // SAFETY: the effects' memory, readable all the time.
            gnm::context::STRANDS[1].fetch_max(unsafe { rd::<u32>(at as usize) }, Relaxed);
        }
    }
}

/// For development: what the step for the lights read and wrote, copied right behind it to where the processor sees it.
struct Check {
    kept: Arc<gnm::gpu::Buffer>,
    /// Of each effect: how many lights at most, where its count and its two arrays lie in it; then where the two tables' places lie, and how many.
    lots: Vec<(u32, [u64; 3])>,
    to: [u64; 2],
    places: u32,
    /// Their effects' definitions, by name.
    names: Vec<u64>,
}
impl Check {
    fn of(lots: &[Lot], to: [u64; 2], places: u32) -> Option<Check> {
        let (mut at, mut l) = (0u64, Vec::new());
        let mut keep = |from: u64, n: u64| {
            l.push((from, at, n));
            at += n.next_multiple_of(16);
            at - n.next_multiple_of(16)
        };
        let kept: Vec<_> = lots.iter().map(|x| (x.most.min(256), [keep(x.count, 4), keep(x.arrays[0], x.most.min(256) as u64 * LAMP[0]), keep(x.arrays[1], x.most.min(256) as u64 * LAMP[1])])).collect();
        let to = [keep(to[0], places as u64 * LAMP[0]), keep(to[1], places as u64 * LAMP[1])];
        let b = Arc::new(core().g.readback_buffer(at).ok()?);
        let back = b.clone();
        calls::beside(move |c| c.copy_out(l, &back));
        Some(Check { kept: b, lots: kept, to, places, names: lots.iter().map(|l| l.name).collect() })
    }
    /// Each light of each effect against what stands among the frame's lamps, by the processor.
    fn look(&self) {
        static TOLD: Mutex<[u64; 3]> = Mutex::new([0; 3]);
        // SAFETY, for all of these: the buffer's memory, of that many bytes, which the card has filled.
        let of = |at: u64, first: usize, n: usize, bytes: u64| unsafe { std::slice::from_raw_parts(self.kept.ptr().add(at as usize + first * bytes as usize), n * bytes as usize) };
        let (mut at, mut wrong) = (0usize, 0);
        for (most, [count, a, b]) in &self.lots {
            let n = u32::from_le_bytes(of(*count, 0, 1, 4).try_into().unwrap()).min(*most) as usize;
            let n = n.min(self.places as usize - at);
            for (k, from) in [*a, *b].into_iter().enumerate() {
                let bytes = LAMP[k] as usize;
                wrong += of(self.to[k], at, n, LAMP[k]).chunks_exact(bytes).zip(of(from, 0, n, LAMP[k]).chunks_exact(bytes)).filter(|(a, b)| a != b).count();
            }
            at += n;
        }
        if gnm::trail::CASTERS.load(Relaxed) {
            // (For tests: the brightest of them, with the effects they are of.)
            let mut l: Vec<(f32, usize, usize, Vec<f32>)> = Vec::new();
            let mut first = 0usize;
            for (e, (most, [count, a, _])) in self.lots.iter().enumerate() {
                let n = u32::from_le_bytes(of(*count, 0, 1, 4).try_into().unwrap()).min(*most) as usize;
                for i in 0..n {
                    let w: Vec<f32> = of(*a, i, 1, LAMP[0]).as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b)).collect();
                    l.push((w[4..7].iter().sum(), e, i, w));
                }
                first += n;
            }
            l.sort_by(|a, b| b.0.total_cmp(&a.0));
            let some: Vec<String> = l.iter().take(3).map(|(_, e, i, w)| format!("{:x} {i} [{}]", self.names.get(*e).copied().unwrap_or(0), w.iter().take(20).map(|x| format!("{x:.2}")).collect::<Vec<_>>().join(" "))).collect();
            say!("particles' lights in frame {}: {first}, brightest {}", core().frames_so_far(), some.join(" | "));
        }
        // (And the places left: they shine nowhere.)
        wrong += of(self.to[0], at, self.places as usize - at, LAMP[0]).chunks_exact(LAMP[0] as usize).filter(|e| !e.iter().enumerate().all(|(i, b)| *b == (i == 44) as u8)).count();
        let mut told = TOLD.lock().unwrap();
        (told[0], told[1], told[2]) = (told[0] + 1, told[1] + at as u64, told[2] + wrong as u64);
        if wrong > 0 && told[2] == wrong as u64 || told[0] == 240 {
            say!("the particles' lights: {} in {} frames, {} of them (or of the empty places) not as they should be", told[1], told[0], told[2]);
            if told[0] == 240 {
                *told = [0; 3];
            }
        }
    }
}

theirs! {
    effects_over: 0x3ee470, fn(usize);
    /// So many places in both tables of lamps: where they are, how many there were.
    keep_lamps: 0x16dd50, fn(usize, i32, *mut u64, *mut u64) -> i32;
    hand_over: 0x1691e0, fn(usize) -> u32;
    wait_for_jobs: 0x243c50, fn(usize, usize);
}
for_game! {
    /// The frame's particles begin.
    fn begin(effects: usize, x: usize) {
        let _s = sys::spans::span("the particles' lists", 0);
        settle(true);
        own::begin()(effects, x);
    }
    /// Where the game takes the counts in: here only with `How::Early`.
    fn counted(effects: usize) {
        if how() == How::Early {
            own::counted()(effects);
        }
    }
    /// One effect's.
    fn take_in(e: usize) {
        let mut t = TAKING.lock().unwrap();
        // SAFETY: the engine's effect, on its main thread; what is written is its count of the living, as 0x3f3ed0 does, and its count of lights for as long as that is
        // called: they have their places already.
        unsafe {
            match t.at {
                At::All => {
                    drop(t);
                    own::take_in()(e);
                }
                At::Lights => {
                    t.collides |= collides(e) && rd::<i32>(rd::<usize>(e + effect::CONSTANTS) + 4) > 0;
                    t.lots.extend(lights_of(e));
                }
                At::Rest => {
                    t.lights += lights_of(e).map_or(0, |l| rd::<u32>(l.count as usize).min(l.most));
                    let record = rd::<usize>(e + effect::RECORD);
                    if collides(e) {
                        drop(t);
                        let lights = (record + 0x28) as *mut u32;
                        let n = lights.replace(0);
                        own::take_in()(e);
                        lights.write(n);
                    } else {
                        let live = if record == 0 { 0 } else { rd::<i32>(record + 4) };
                        ((rd::<usize>(e + effect::CONSTANTS) + 8) as *mut i32).write_unaligned(live);
                    }
                }
            }
        }
    }
    fn over_(effects: usize) {
        over(effects)
    }
}
ours! {
    begin(also): 0x3ee7d0, fn(usize, usize), begin;
    counted(also): 0x3edef0, fn(usize), counted;
    take_in(also): 0x3f3ed0, fn(usize), take_in;
}
/// The call at the end of the main loop's step for the effects.
pub fn calls() -> Vec<host::Call> {
    vec![host::Call { at: 0x29cd56, from: 0x3ee470, ours: over_ as *const () as usize }]
}
