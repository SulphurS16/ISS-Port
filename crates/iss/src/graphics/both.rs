//! What the game and the card work on in turns within a frame, a little here and a little there: the effects' ring, the compute queue's
//! memory and the lamps' tables. On the PS4 both see one memory. Here the card has its own under the same addresses, so that its
//! programs don't read over the bus, and what one side wrote goes to the other right when it is needed:
//!
//! - **to the card**, in front of the next work handed over: what was taken of the effects' ring since the last (the game fills in what
//!   it takes at once), what it wrote into the queue's memory for this work, the lamps of the frame (at its end), and what its own
//!   collisions of particles came to (where those are now);
//! - **to the game**, behind the last work of the frame's effects: each effect's counts, and the particles the game lets collide itself.
//!
//! Which is which was read in the game's code (`docs/ENGINE.md`, "Effects between processor and card"). `ISS_LATE=1` tells what the game
//! wrote after it was sent.

use super::calls::{queue, rd};
use super::{calls, core, placement};
use crate::say;
use gnm::gpu::Buffer;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::*};
use std::sync::{Arc, Mutex, OnceLock};
use sys::{Access, memory};

/// In these 4 GiB it lies: at their beginning, unless something of the system's is there (`memory::take_within`).
const IN: usize = 0x22_0000_0000;
const SIZE: usize = 64 << 20;
static FROM: AtomicUsize = AtomicUsize::new(IN);
#[inline]
fn from() -> usize {
    FROM.load(Relaxed)
}
/// The block as the card sees the processor's side of it. None: there is none (the pieces lie in the shared block then).
static VIEW: OnceLock<Option<Arc<Buffer>>> = OnceLock::new();
/// How much of it is given out.
static GIVEN: AtomicU64 = AtomicU64::new(0);

/// (`ISS_BOTH=0`, to compare: such pieces lie in the shared block, where the card reads them over the bus.)
fn view() -> Option<&'static Arc<Buffer>> {
    VIEW.get_or_init(|| {
        if std::env::var("ISS_BOTH").is_ok_and(|v| v == "0") {
            return None;
        }
        let place = memory::take_within(IN, SIZE).filter(|at| memory::fill(*at, SIZE, Access::Write));
        if let Some(at) = place {
            FROM.store(at, Relaxed);
        }
        let there = place.is_some();
        // SAFETY: memory taken just now, for good.
        let view = there.then(|| unsafe { core().g.import(from() as *mut u8, SIZE as u64) });
        match view {
            Some(Ok(b)) if placement::on_the_card(from(), SIZE) => Some(Arc::new(b)),
            Some(Err(e)) => {
                say!("the effects and lamps are read over the bus: {e}");
                None
            }
            _ => {
                say!("the effects and lamps are read over the bus: no room");
                None
            }
        }
    })
    .as_ref()
}
/// Where it lies, for tests that look through memory.
pub fn block() -> (usize, usize) {
    (from(), if VIEW.get().is_some_and(|v| v.is_some()) { SIZE } else { 0 })
}
pub fn holds(at: u64) -> bool {
    at.wrapping_sub(from() as u64) < SIZE as u64
}
/// A piece of it; None: there is none, or it is full.
pub fn take(size: u64, align: u64) -> Option<u64> {
    view()?;
    let begin = |v: u64| v.next_multiple_of(align.max(256));
    let before = GIVEN.fetch_update(AcqRel, Relaxed, |v| (begin(v) + size <= SIZE as u64).then(|| begin(v) + size)).ok()?;
    Some(from() as u64 + begin(before))
}

/// What the game has at a place goes to the card before the next work handed over.
fn send(at: u64, n: u64) {
    let Some(v) = VIEW.get().and_then(|v| v.as_ref()) else { return };
    if n == 0 || !holds(at) || !holds(at + n - 1) {
        return;
    }
    core().arena.share(v, at - from() as u64, at, n);
    SENT.fetch_add(n, Relaxed);
    if *placement::LATE {
        // SAFETY: the block's memory, readable all the time.
        LOOKED.lock().unwrap().push((at, unsafe { std::slice::from_raw_parts(at as *const u8, n as usize) }.to_vec()));
    }
}
/// The game's jobs that look what particles hit, since this was last asked: how many, microseconds, bytes of particles gone through, the longest with its bytes. (Here those lie in the processor's own memory,
/// as the card brings them back. In the owner's First Light port the job read them out of the card's: 20 ms for 2 MB, found 2026-12-29.)
static LOOKED_THROUGH: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
pub fn looked_through() -> String {
    let [n, us, bytes, most] = LOOKED_THROUGH.each_ref().map(|x| x.swap(0, Relaxed));
    let ms = |us: u64| us as f64 / 1e3;
    if n == 0 { String::new() } else { format!("; {n} times what they hit was looked for, {:.3} ms and {:.1} KB each, at most {:.2} ms for {:.0} KB", ms(us) / n as f64, bytes as f64 / 1024.0 / n as f64, ms(most >> 32), (most & 0xffff_ffff) as f64 / 1024.0) }
}
/// Bytes sent and brought back since this was last asked.
pub static SENT: AtomicU64 = AtomicU64::new(0);
pub static BACK: AtomicU64 = AtomicU64::new(0);

// --- The effects ----------------------------------------------------------------------------------------------------------------------

/// The engine's object of effects: its ring (two halves), where that stands and where the half in use ends, and the table of what the
/// collisions the game works out itself came to (for so many particles).
const EFFECTS: u32 = 0x7d3eb10;
const HALF: u64 = 0x1e0_0000;
const COLLIDED: (usize, u64) = (0x30, 0x60 * 0x2_0000);

/// What was taken of the ring since the last time. (Whoever takes room there fills it in at once; but the collisions' table, the first
/// piece of every frame, which `collided` sends, and what only the card fills: `cards_own`.)
pub fn ring() {
    static UP_TO: AtomicU64 = AtomicU64::new(0);
    static TOLD: AtomicU64 = AtomicU64::new(0);
    // SAFETY: the engine's object.
    let ring = unsafe { rd::<u64>(host::at(EFFECTS)) };
    if holds(ring) && TOLD.swap(ring, Relaxed) != ring {
        core().space.second_records(ring + HALF);
    }
    // SAFETY: the engine's object.
    let (now, end, table) = unsafe { (rd::<u64>(host::at(EFFECTS) + 0x10), rd::<u64>(host::at(EFFECTS) + 0x18), rd::<u64>(host::at(EFFECTS) + COLLIDED.0)) };
    if !holds(now) || end < HALF {
        return;
    }
    let (first, now) = (end - HALF, now.min(end));
    let last = UP_TO.swap(now, Relaxed);
    let mut from = if last < first || last > now { first } else { last };
    if from < now {
        for (a, b) in cards_own((table, table + COLLIDED.1), from, now) {
            send(from, a.saturating_sub(from));
            from = from.max(b);
        }
        send(from, now.saturating_sub(from));
    }
}
/// The effects started in this frame, and how many of them there were when the ring was last sent. (Room taken since then belongs to those that came after. Until 2027-01-01 all of them were gone through at
/// each hand-over, hundreds at ten or more in neon's Karmic Attack.)
static STARTED: Mutex<(Vec<usize>, usize)> = Mutex::new((Vec::new(), 0));
/// Room taken in a part of the ring that the game never writes to: an effect's particles as they are after this frame, where they were before, its lights' two arrays, the lists the particles are
/// put in order by. The card's programs fill all of that. (Until 2026-12-25 it was sent along: 13 of the 18 MB that went over the bus in each frame on a rainy street.)
fn cards_own(table: (u64, u64), from: u64, to: u64) -> Vec<(u64, u64)> {
    let mut l = vec![table];
    // SAFETY: the engine's effects of this frame and its list of what is put in order (0x38 bytes each: how many particles at +4, the description of their list at +0x24), on its thread.
    unsafe {
        let mut started = STARTED.lock().unwrap();
        let (effects, sent) = &mut *started;
        for &e in &effects[std::mem::replace(sent, effects.len())..] {
            let n = rd::<i32>(rd::<usize>(e + CONSTANTS) + 4).max(0) as u64;
            let each = [(PARTICLES, rd::<u32>(rd::<usize>(e + DEFINITION) + BYTES) as u64), (BEFORE, 0x10), (LIGHTS[0], 0xb0), (LIGHTS[1], 0x50)];
            l.extend(each.map(|(at, bytes)| (rd::<u64>(e + at), bytes)).into_iter().filter(|x| x.0 != 0).map(|(at, bytes)| (at, at + n * bytes)));
        }
        let (lists, n) = (rd::<usize>(host::at(EFFECTS) + ORDERS), rd::<i32>(host::at(EFFECTS) + ORDERS + 8).clamp(0, 64) as usize);
        for i in 0..if lists == 0 { 0 } else { n } {
            let one = lists + i * 0x38;
            let w = rd::<[u32; 2]>(one + 0x24);
            let at = w[0] as u64 | (w[1] as u64 & 0xFFF) << 32;
            l.push((at, at + rd::<i32>(one + 4).max(0) as u64 * 8));
        }
    }
    /// Less than this is sent along: each piece of its own costs more than so many bytes.
    const LEAST: u64 = 0x4000;
    l.retain(|x| x.1 > from && x.0 < to && x.1 - x.0 >= LEAST);
    l.sort_unstable();
    l
}

/// The frame's records its particles are drawn from: where they lie, whether that is the second of the two halves, how many there can be, bytes of
/// each. (They are the first piece of a frame's half: the same table as above.)
pub fn records() -> Option<Records> {
    // SAFETY: the engine's object.
    let (ring, at) = unsafe { (rd::<u64>(host::at(EFFECTS)), rd::<u64>(host::at(EFFECTS) + COLLIDED.0)) };
    (holds(ring) && holds(at)).then_some(Records { at, second: at == ring + HALF, most: (COLLIDED.1 / RECORD_BYTES as u64) as u32, bytes: RECORD_BYTES })
}
#[derive(Clone, Copy)]
pub struct Records {
    pub at: u64,
    pub second: bool,
    pub most: u32,
    pub bytes: u32,
}
const RECORD_BYTES: u32 = 0x60;

/// The effects whose work was recorded in this frame: what the game reads of each (where, how much).
static WANTED: Mutex<Vec<(u64, u64)>> = Mutex::new(Vec::new());
/// Of an effect: its definition, its constants, its record (48 bytes: its counts, the box around it), its particles.
const DEFINITION: usize = 0x28;
const CONSTANTS: usize = 0xe8;
const RECORD: usize = 0xf0;
const PARTICLES: usize = 0xf8;
/// Where they were in the frame before (16 bytes each), its lights' two arrays; of the engine's object of effects: the lists particles are put in order by, and behind it how many.
const BEFORE: usize = 0x120;
const LIGHTS: [usize; 2] = [0x110, 0x118];
const ORDERS: usize = 0x70;
/// Of a definition: bytes of a particle; how its particles collide by the game's own hand (-1: they don't).
const BYTES: usize = 0x88;
const COLLIDES: usize = 0x12c;

/// An effect's work has been recorded.
unsafe fn started(effect: usize) {
    STARTED.lock().unwrap().0.push(effect);
    // SAFETY: the engine's effect.
    let (record, definition) = unsafe { (rd::<u64>(effect + RECORD), rd::<usize>(effect + DEFINITION)) };
    if !holds(record) {
        return;
    }
    let mut w = WANTED.lock().unwrap();
    w.push((record, 0x30));
    // SAFETY: as above; the constants' second word is how many particles there can be now.
    unsafe {
        if rd::<i32>(definition + COLLIDES) != -1 {
            let n = rd::<u32>(definition + BYTES) as u64 * rd::<i32>(rd::<usize>(effect + CONSTANTS) + 4).max(0) as u64;
            w.push((rd(effect + PARTICLES), n));
        }
    }
}

/// For tests (`lose on`): the first particle of every effect is drawn without a place, as RTX 50 cards made one in some thousand until 0.1.4. Nothing may take longer for it.
pub static LOSES: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
fn lose() {
    // SAFETY: the engine's object and its effects of this frame, on its thread: the table of what is drawn, and from which place on an effect's particles are in it.
    let l: Vec<u64> = unsafe {
        let table = rd::<u64>(host::at(EFFECTS) + COLLIDED.0);
        STARTED.lock().unwrap().0.iter().map(|e| rd::<u64>(e + RECORD)).filter(|r| holds(*r)).map(|r| table + rd::<u32>(r as usize + 8) as u64 * RECORD_BYTES as u64).collect()
    };
    calls::beside(move |c| {
        c.barrier();
        l.into_iter().for_each(|at| _ = c.write(at, &[f32::NAN.to_bits(); 3]));
        c.barrier();
    });
}

host::theirs! {
    hand_over: 0x1691e0, fn(usize) -> u32;
}
host::for_game! {
    fn start_effect(effect: usize) -> u8 {
        let r = own::start_effect()(effect);
        if r != 0 {
            unsafe { started(effect) };
        }
        r
    }
    /// The last work of the frame's effects is handed over: with it what the game reads of them comes back.
    fn last_of_effects(q: usize) -> u32 {
        let w = std::mem::take(&mut *WANTED.lock().unwrap());
        if let Some(v) = VIEW.get().and_then(|v| v.as_ref()) {
            let l: Vec<(u64, u64, u64)> = w.into_iter().filter(|x| x.1 > 0 && holds(x.0) && holds(x.0 + x.1 - 1)).map(|(at, n)| (at, at - from() as u64, n)).collect();
            BACK.fetch_add(l.iter().map(|x| x.2).sum(), Relaxed);
            if *placement::LATE {
                CAME.lock().unwrap().extend(l.iter().map(|x| (x.0, x.0 + x.2)));
            }
            calls::beside(move |c| c.copy_out(l, v));
        }
        if LOSES.load(Relaxed) {
            lose();
        }
        theirs::hand_over()(q)
    }
    /// A job of the game's that lets an effect's particles collide: it puts those that met something where they met it, with another speed. That is for the card: the next frame's work goes on from
    /// where they are. (Until 2026-12-24 only what is drawn was sent, so a leaf that fell on a roof was put back once and fell through it in the next frame.)
    ///
    /// It also writes the new places into the records this frame is drawn from. Those stay with the processor: the card has written them, they never come back from there, and all the processor has of one is that place, and the
    /// first particle's for all of them, as it reads which of them a record is of out of the record too. Sent whole until 2027-01-02 where the results came within the frame (one frame in ten to twenty on a quick card), they made
    /// each splinter a thing without size or colour for that frame. So what met something is always drawn for one frame as far beyond it as it goes in one (`particles`).
    fn collide(a: usize) {
        let from = std::time::Instant::now();
        own::collide()(a);
        let took = from.elapsed().as_micros() as u64;
        unsafe {
            let effect = rd::<usize>(a);
            let (record, definition) = (rd::<usize>(effect + RECORD), rd::<usize>(effect + DEFINITION));
            let bytes = rd::<u32>(definition + BYTES) as u64 * rd::<i32>(record + 4).max(0) as u64;
            send(rd(effect + PARTICLES), bytes);
            [1, took, bytes].into_iter().zip(&LOOKED_THROUGH).for_each(|(n, sum)| _ = sum.fetch_add(n, Relaxed));
            // (The longest, with how much it went through: both in one number.)
            LOOKED_THROUGH[3].fetch_max(took << 32 | bytes.min(u32::MAX as u64), Relaxed);
        }
    }
}

/// What effects are born on or cling to: the engine's list of them (the effect, the pose, 16 bytes) and how many, in its object of things drawn; in a pose the place of its
/// bones for this frame and how many (0x30 bytes each).
const ASKED: usize = 0x25790;
const BONES: (usize, usize) = (8, 0x54);
host::for_game! {
    /// The engine waits here until its jobs have put those bones in place. They lie in the frame's rings, and those go to the card with the frame itself, behind the
    /// effects' steps, which would find what stood there two frames ago: the first smoke of a dash was born where something else had been, and its ribbons reached from
    /// there to Delsin. So these go at once.
    fn bones_of_effects(o: usize) {
        // SAFETY: the engine's list, which only this thread changes; the poses in it live as long as the frame's effects are worked on.
        let mut l: Vec<(u64, u64)> = unsafe {
            let (at, n) = (rd::<usize>(o + ASKED), rd::<i32>(o + ASKED + 8).max(0) as usize);
            let poses = (0..n).map(|i| rd::<usize>(at + 16 * i + 8)).filter(|p| *p != 0);
            poses.map(|p| (rd::<u64>(p + BONES.0), rd::<u16>(p + BONES.1) as u64 * 0x30)).collect()
        };
        own::bones_of_effects()(o);
        l.sort_unstable();
        l.dedup();
        l.into_iter().filter(|b| b.0 != 0).for_each(|(at, n)| placement::send_of_rings(at, n));
    }
}

// --- The compute queue's memory ---------------------------------------------------------------------------------------------------------

/// What the game wrote into the queue's memory for the work it is about to hand over.
pub fn queue_memory(q: usize) {
    // SAFETY: the engine's queue: its memory, where this work's part of it begins (in words) and where it stands.
    unsafe {
        let from = rd::<u64>(q + queue::MEMORY) + rd::<u32>(q + queue::START) as u64 * 4;
        send(from, rd::<u64>(q + queue::COMMANDS + 0x10).saturating_sub(from));
    }
}

// --- The lamps --------------------------------------------------------------------------------------------------------------------------

/// The two tables of the engine's object of lamps: where it keeps them, and an entry's bytes.
const TABLES: [(usize, u64); 2] = [(0x330, 0xb0), (0x338, 0x50)];
/// Entries the card copied into them itself in this frame (an effect's particles that shine).
static COPIED: Mutex<Vec<(u64, u64)>> = Mutex::new(Vec::new());

/// The card copies something to a place.
pub fn copied(to: u64, n: u64) {
    if holds(to) && !holds_ring(to) {
        COPIED.lock().unwrap().push((to, to + n));
    }
}
fn holds_ring(at: u64) -> bool {
    // SAFETY: the engine's object of effects.
    at.wrapping_sub(unsafe { rd::<u64>(host::at(EFFECTS)) }) < 2 * HALF
}
/// The frame's tables as they were closed, and how many lamps are in them.
static CLOSED: Mutex<([u64; 2], u32)> = Mutex::new(([0; 2], 0));
pub fn lamps() -> ([u64; 2], u32) {
    *CLOSED.lock().unwrap()
}
/// Lamps a frame's half of the tables has room for.
const MOST: u64 = 2000;
/// What of the frame's tables says nothing when both sides are compared: what the card put there itself, and all behind the last lamp.
pub fn beyond_lamps() -> Vec<(u64, u64)> {
    let (tables, n) = lamps();
    let behind = tables.into_iter().zip(TABLES.map(|t| t.1)).filter(|t| t.0 != 0).map(|(first, bytes)| (first + (n as u64 + 1) * bytes, first + MOST * bytes));
    behind.chain(CARDS_OWN.lock().unwrap().iter().copied()).collect()
}
/// What the card put into the tables closed last.
static CARDS_OWN: Mutex<Vec<(u64, u64)>> = Mutex::new(Vec::new());
/// Sends them, but for what the card copied there itself: the lamps, and one more behind them.
fn send_lamps(tables: [u64; 2], n: u32) {
    let mut copied = std::mem::take(&mut *COPIED.lock().unwrap());
    copied.sort_unstable();
    CARDS_OWN.lock().unwrap().clone_from(&copied);
    for (first, bytes) in tables.into_iter().zip(TABLES.map(|t| t.1)) {
        let end = first + (n as u64 + 1) * bytes;
        let mut from = first;
        for &(a, b) in copied.iter().filter(|c| c.1 > first && c.0 < end) {
            send(from, a.saturating_sub(from));
            from = from.max(b);
        }
        send(from, end.saturating_sub(from));
    }
}

// --- For looking for faults ---------------------------------------------------------------------------------------------------------------

/// What was sent in this frame, and what came back from the card in it (from, to), for `ISS_LATE`.
static LOOKED: Mutex<Vec<(u64, Vec<u8>)>> = Mutex::new(Vec::new());
static CAME: Mutex<Vec<(u64, u64)>> = Mutex::new(Vec::new());
/// Says what of that the game has changed since.
fn late() {
    let came = std::mem::take(&mut *CAME.lock().unwrap());
    for (at, was) in std::mem::take(&mut *LOOKED.lock().unwrap()) {
        // SAFETY: as in `send`.
        let now = unsafe { std::slice::from_raw_parts(at as *const u8, was.len()) };
        let ours = |i: usize| !came.iter().any(|c| (c.0..c.1).contains(&(at + i as u64)));
        let l: Vec<usize> = was.iter().zip(now).enumerate().filter(|(i, (a, b))| a != b && ours(*i)).map(|x| x.0).collect();
        if let (Some(a), Some(b)) = (l.first(), l.last()) {
            say!("written after it was sent: {} bytes between {:#x} and {:#x} (sent {at:#x}+{:#x})", l.len(), at + *a as u64, at + *b as u64, was.len());
        }
    }
}

host::for_game! {
    /// The engine closes the frame's tables, right before the frame is handed over (all its jobs are through): behind the last lamp comes one that
    /// shines nowhere. It matters: each tile of the picture has 256 workers for the lamps, and all those beyond the last take that one. An old lamp
    /// there would fill a tile's list with copies of itself, and others would find no room. The engine forgets both tables then.
    fn close_lamps(l: usize) {
        // SAFETY: the engine's object of lamps.
        let tables = TABLES.map(|t| unsafe { rd::<u64>(l + t.0) });
        own::close_lamps()(l);
        if tables[0] != 0 {
            // SAFETY: as above. (It has seen to it that there is room for one more.)
            let n = unsafe { rd::<i32>(l + 0x154) }.max(0) as u32;
            *CLOSED.lock().unwrap() = (tables, n);
            send_lamps(tables, n);
        }
    }
}
host::ours! {
    close_lamps(also): 0x16df30, fn(usize), close_lamps;
    start_effect(also): 0x3efde0, fn(usize) -> u8, start_effect;
    collide(also): 0x3ee190, fn(usize), collide;
    bones_of_effects(also): 0x41b2d0, fn(usize), bones_of_effects;
}
/// The last hand-over in the engine's step that starts the frame's effects.
pub fn calls() -> Vec<host::Call> {
    vec![host::Call { at: 0x3ef10d, from: 0x1691e0, ours: last_of_effects as *const () as usize }]
}
/// Before a frame's lists are made into commands: what the game wrote for them.
pub fn frame() {
    if *placement::LATE {
        late();
    }
    ring();
    let mut s = STARTED.lock().unwrap();
    s.0.clear();
    s.1 = 0;
    super::particles::frame_over();
}
