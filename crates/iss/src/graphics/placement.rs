//! Where the game's data for the card lies. The game divides two blocks of memory: one for what the processor writes often, one for
//! what the card works with. On the PS4 both are the same memory. Here the card sits behind a bus, and what it reads all the time
//! must not come over that:
//!
//! - **The shared block** (the first) is the process's own memory, which the card sees where it lies: labels, effects, lamps, small
//!   tables, everything both sides write.
//! - **The card's block** (the second) is the card's own memory under the same addresses: meshes, and what the card makes for itself.
//!   The processor's side of it is ordinary memory, into which files are read; each piece is sent once, when it was read (`told`).
//!   (Pictures have places in it too, but they live on the card as pictures: there the address is only a name. So the card has memory only behind
//!   what its programs read or write there, `behind`: a few hundred megabytes of 3,391.)
//! - **The frame's block** holds the renderer's five rings, half of each for one frame: the card's own memory as well; what the
//!   processor wrote for a frame is sent in front of it (`send_rings`).
//! - **Both sides' block** (`both`) holds what the two work on in turns within a frame, a little here and a little there: the effects'
//!   ring, the compute queue's memory and the lamps' tables. The card has it in its own memory, the processor in its own, and what one
//!   wrote goes to the other where it is needed.
//!
//! Who takes a piece of the second block and writes to it with the processor, or reads there what the card wrote, gets a piece of
//! the first instead: the functions at the end of this file, all 88 places in the program that take pieces looked through. A test
//! run with `ISS_CENSUS=1` tells what else the processor wrote (`frame::census`).

use super::{both, core};
use crate::say;
use gnm::gpu::{Access as To, Parts};
use gnm::space::Twin;
use host::{Call, for_game, ours};
use std::cell::Cell;
use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, OnceLock};
use std::sync::atomic::{AtomicU64, Ordering::*};
use sys::{Access, memory};

/// The pools the engine keeps for its two blocks.
const SHARED: u32 = 0xe0ca70;
const CARD: u32 = 0xe0cb30;
/// The renderer's object, its rings: where the halves begin (two), where it stands, where this half ends, how large a half is,
/// which half it is.
const RENDERER: u32 = 0xf1bcd0;
const RINGS: [usize; 5] = [0x28, 0x58, 0x88, 0xb8, 0xe8];
/// The first is for what the processor writes, the second for what the card writes.
const PROCESSORS: usize = 0;
const CARDS: usize = 1;
const FRAMES_AT: usize = 0x21_0000_0000;
const FRAMES_SIZE: usize = 160 << 20;
/// Where the frame's block lies, which the game fills for the card anew each frame (for tests that look through memory).
pub fn frames_block() -> (usize, usize) {
    (FRAMES_AT, FRAMES_SIZE)
}

/// Whether an address lies in the renderer's rings: made for one frame, and that frame's alone until the one after the next begins.
#[inline]
pub fn in_rings(at: u64) -> bool {
    at.wrapping_sub(FRAMES_AT as u64) < FRAMES_SIZE as u64
}

/// Whether the processor wrote what lies there for the frame handed over last: not what lies in the card's own ring (corners of faces and cloth, things
/// that are left after a look at what is seen), of which the processor's side knows nothing.
pub fn processors(at: u64) -> bool {
    if !in_rings(at) {
        return false;
    }
    // SAFETY: the renderer's object: where the ring's halves begin, where the one in use ends, which that is.
    let (halves, end) = unsafe {
        let r = ring(CARDS);
        let which = (*(r.add(5) as *const u32)) as usize & 1;
        let halves = [0, 1].map(|k| (*r.add(k)).load(Relaxed));
        (halves, (*r.add(3)).load(Relaxed).saturating_sub(halves[which]))
    };
    !halves.iter().any(|h| at.wrapping_sub(*h) < end) || SPILLED.lock().unwrap().iter().any(|(from, n)| at.wrapping_sub(*from) < *n)
}
/// What the processor put into the card's ring for the frame handed over last.
static SPILLED: Mutex<Vec<(u64, u64)>> = Mutex::new(Vec::new());

/// The card's block, where it is the card's: from, to.
static ON_CARD: (AtomicU64, AtomicU64) = (AtomicU64::new(0), AtomicU64::new(0));
/// How much of the frame's block is given out.
static FRAMES: AtomicU64 = AtomicU64::new(0);
/// What the processor put into the card's ring because its own was full.
static OVER: Mutex<Vec<(u64, u64)>> = Mutex::new(Vec::new());

/// The pieces of both sides' block, by their sizes: the effects' ring, their sorting list and the compute queue's memory, the lamps' tables.
/// (Taken while effects and lamps start; what else those take, a block of constants for one, stays where it is.)
const BOTHS: [u64; 4] = [0x3c0_0000, 0x10_0000, 2000 * 0xb0, 2000 * 0x50];

thread_local! {
    /// Pieces that belong to both sides' block are being taken.
    static FOR_BOTH: Cell<bool> = const { Cell::new(false) };
    /// Pieces of the card's block up to this size come from the shared one now.
    static TOGETHER: Cell<u64> = const { Cell::new(0) };
    /// The renderer is taking its rings.
    static TAKES_RINGS: Cell<bool> = const { Cell::new(false) };
    /// Pieces are being taken that are only names for the card: for pictures, or for packages, whose parts `segment` looks at.
    static NAMES: Cell<bool> = const { Cell::new(false) };
}

// --- What of the card's block has memory behind it ----------------------------------------------------------------------------------------

/// The memory behind the card's block. None: all of it has (`ISS_SPREAD=0`, to compare, or the card can't leave parts of a buffer empty).
static BEHIND: OnceLock<Option<Parts>> = OnceLock::new();
fn behind() -> Option<&'static Parts> {
    BEHIND.get()?.as_ref()
}
/// Megabytes of memory behind it, for the log.
pub fn held() -> u64 {
    behind().map_or(ON_CARD.1.load(Relaxed) - ON_CARD.0.load(Relaxed), |p| p.held()) >> 20
}
/// The pieces of the card's block that were given out with memory behind them: how large.
static BACKED: Mutex<Option<HashMap<u64, u64>>> = Mutex::new(None);

/// Memory behind a part of the card's block, zeroes at first.
fn back(l: &[(u64, u64)]) {
    let (Some(p), base) = (behind(), ON_CARD.0.load(Acquire)) else { return };
    let l: Vec<(u64, u64)> = l.iter().map(|r| (r.0 - base, r.1 - base)).collect();
    // (Another thread's piece may share a page with this one: the page's zeroes have to be asked for before anything is sent there.)
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    let _one = ONE_AT_A_TIME.lock().unwrap();
    match p.back(&l) {
        Ok(new) => new.iter().for_each(|r| core().arena.zero(base + r.0, r.1 - r.0)),
        Err(e) => say!("the card has no memory for {} KB of the game's data: {e}", l.iter().map(|r| r.1 - r.0).sum::<u64>() >> 10),
    }
}
/// The card is about to write there: into what the game took for that, or into the room behind a package in its slot, where it unpacks meshes.
fn written(from: u64, to: u64) {
    let (Some(p), base) = (behind(), ON_CARD.0.load(Acquire)) else { return };
    if p.has(from - base, to - base) {
        return;
    }
    if to - from > 64 << 20 {
        static SAID: AtomicU64 = AtomicU64::new(0);
        if SAID.fetch_add(1, Relaxed) < 5 {
            say!("a program may write {} MB from {from:#x} on: that much isn't meant", (to - from) >> 20);
        }
        return;
    }
    // (At once: the work at hand is on its way, and what is put on the card with the next lists comes too late.)
    let zeroes = |l: Vec<(u64, u64)>| -> Result<(), String> {
        let mut c = core().g.commands()?;
        for (a, b) in l {
            if let Some((buffer, at)) = core().space.find(base + a) {
                c.fill_buffer(buffer, at, b - a, 0);
            }
        }
        c.buffers(To::CopyTo, To::All);
        core().submit(vec![c.finish().as_uploads()], &[], None);
        Ok(())
    };
    if let Err(e) = p.back(&[(from - base, to - base)]).and_then(|l| if l.is_empty() { Ok(()) } else { zeroes(l) }) {
        return say!("the card has no memory for {} KB it is to write: {e}", (to - from) >> 10);
    }
    if let Some(s) = SEGMENTS.lock().unwrap().range(..=from).next_back() {
        s.1.more.lock().unwrap().push((from, to));
    }
}
/// The game has no more use for it: neither has the card, once it has done what it was given so far.
fn let_go(l: &[(u64, u64)]) {
    let (Some(p), base) = (behind(), ON_CARD.0.load(Acquire)) else { return };
    if l.is_empty() {
        return;
    }
    super::frame::done_so_far();
    let l: Vec<(u64, u64)> = l.iter().map(|r| (r.0 - base, r.1 - base)).collect();
    if let Err(e) = p.let_go(&l) {
        say!("memory of the card's can't be given back: {e}");
    }
}
/// A piece of the card's block was given out.
fn taken(at: u64, size: u64) {
    if size == 0 || at < ON_CARD.0.load(Acquire) || at >= ON_CARD.1.load(Acquire) || behind().is_none() || NAMES.get() {
        return;
    }
    BACKED.lock().unwrap().get_or_insert_default().insert(at, size);
    back(&[(at, at + size)]);
}
fn given(at: u64) {
    let size = BACKED.lock().unwrap().as_mut().and_then(|b| b.remove(&at));
    if let Some(n) = size {
        let_go(&[(at, at + n)]);
    }
}
/// Pieces taken meanwhile are only names for the card.
pub fn names<T>(f: impl FnOnce() -> T) -> T {
    let before = NAMES.replace(true);
    let r = f();
    NAMES.set(before);
    r
}

/// A segment of a package in the card's block: what of it is for the card's programs.
struct Segment {
    size: u64,
    /// Meshes and other data: all of it, as it is read.
    data: Vec<(u64, u64)>,
    /// Textures' pixels, which become pictures, with materials' constants in between: these go once all the package's textures are known (`registered`).
    mixed: Vec<(u64, u64)>,
    /// What got memory behind it of those.
    more: Mutex<Vec<(u64, u64)>>,
    /// Those that lay there before: their memory goes back first.
    before: Mutex<Vec<Arc<Segment>>>,
    /// Memory was put behind it (when the first of it was read).
    ready: OnceLock<()>,
}
static SEGMENTS: Mutex<BTreeMap<u64, Arc<Segment>>> = Mutex::new(BTreeMap::new());
/// Kinds of a segment's contents that hold textures' pixels.
const PIXELS: [u8; 3] = [0x11, 0x12, 0x16];
/// Where pixels of the packages' textures lie: from, to.
static PIXELS_AT: Mutex<BTreeMap<u64, u64>> = Mutex::new(BTreeMap::new());
/// A texture of a package has been registered.
pub fn pixels(from: u64, to: u64) {
    // (Small ones go to the card like data: something reads one of them by its address.)
    if behind().is_some() && to - from >= 1 << 16 {
        let mut p = PIXELS_AT.lock().unwrap();
        let e = p.entry(from).or_insert(to);
        *e = (*e).max(to);
    }
}

/// A package's state once all it holds is registered.
const REGISTERED: i32 = 0xd;
static TELL_SEGMENTS: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| std::env::var("ISS_SEGMENTS").is_ok_and(|v| v == "1"));

/// A segment has got its place. (Its directory says what it holds, and where: size, place in the file, kind.)
unsafe fn segment(s: *const u8) {
    // SAFETY: the engine's segment, its contents' directory.
    let (size, begin, at, l) = unsafe {
        let word = |o: usize| (s.add(o) as *const u32).read_unaligned();
        let long = |o: usize| (s.add(o) as *const u64).read_unaligned();
        let (l, n) = (long(0x18) as *const [u32; 3], word(0x20) as usize);
        (word(4) as u64, word(8), long(0x10), if l.is_null() { vec![] } else { (0..n).map(|i| l.add(i).read_unaligned()).collect() })
    };
    if size == 0 || at < ON_CARD.0.load(Acquire) || at + size > ON_CARD.1.load(Acquire) {
        return;
    }
    // (`ISS_SEGMENTS=1`: each with what its directory says it holds, for the log.)
    if *TELL_SEGMENTS {
        say!("a segment at {at:#x}+{size:#x}: {}", l.iter().map(|c| format!("{:x}:{:#x}+{:#x}", c[2] >> 16, c[1].wrapping_sub(begin), c[0])).collect::<Vec<_>>().join(" "));
    }
    let (mut data, mut mixed): (Vec<(u64, u64)>, Vec<(u64, u64)>) = (vec![], vec![]);
    for [n, place, kind] in l {
        let from = at + place.wrapping_sub(begin) as u64;
        if n == 0 || from + n as u64 > at + size {
            continue;
        }
        let to = if PIXELS.contains(&((kind >> 16) as u8)) { &mut mixed } else { &mut data };
        match to.last_mut() {
            Some(r) if r.1 + 0x1_0000 >= from => r.1 = r.1.max(from + n as u64),
            _ => to.push((from, from + n as u64)),
        }
    }
    {
        let mut p = PIXELS_AT.lock().unwrap();
        let old: Vec<u64> = p.range(at..at + size).map(|x| *x.0).collect();
        for a in old {
            p.remove(&a);
        }
    }
    let mut all = SEGMENTS.lock().unwrap();
    // (All that began before this one ends and ended after it begins.)
    let gone: Vec<u64> = all.range(..at + size).rev().take_while(|x| *x.0 + (64 << 20) > at).filter(|x| x.0 + x.1.size > at).map(|x| *x.0).collect();
    let before: Vec<_> = gone.iter().filter_map(|a| all.remove(a)).collect();
    all.insert(at, Arc::new(Segment { size, data, mixed, more: Mutex::default(), before: Mutex::new(before), ready: OnceLock::new() }));
}
/// All of a package is registered: what of its mixed parts isn't pixels goes to the card. (Its memory stays as it is until `pictures::unpacked` returns.)
unsafe fn registered(package: usize) {
    if behind().is_none() {
        return;
    }
    // SAFETY: the engine's package: its directory's list of segments, 0x28 bytes each, their places.
    let l: Vec<u64> = unsafe {
        let long = |a: usize| (a as *const u64).read_unaligned();
        let file = long(package + 0x80) as usize;
        let directory = if file == 0 { 0 } else { long(file + 0xb8) as usize };
        if directory == 0 {
            return;
        }
        (0..(long(directory + 0x38) as u32) as usize).map(|i| long(long(directory + 0x30) as usize + i * 0x28 + 0x10)).collect()
    };
    let all = SEGMENTS.lock().unwrap();
    let l: Vec<Arc<Segment>> = l.iter().filter_map(|a| all.get(a)).filter(|s| !s.mixed.is_empty()).cloned().collect();
    drop(all);
    if !l.is_empty() {
        super::pictures::later(Box::new(move || l.iter().for_each(|s| s.rest())));
    }
}
impl Segment {
    fn make_ready(&self) {
        self.ready.get_or_init(|| {
            let mut old = vec![];
            let mut l = std::mem::take(&mut *self.before.lock().unwrap());
            while let Some(s) = l.pop() {
                // (One nothing was read of never got any; what it took the place of may have.)
                if s.ready.get().is_some() {
                    old.extend_from_slice(&s.data);
                    old.append(&mut s.more.lock().unwrap());
                }
                l.append(&mut s.before.lock().unwrap());
            }
            let_go(&old);
            back(&self.data);
        });
    }
    /// Between its textures' pixels: whatever isn't empty.
    fn rest(&self) {
        self.make_ready();
        let mut l: Vec<(u64, u64)> = vec![];
        for &(from, to) in &self.mixed {
            let pixels: Vec<(u64, u64)> = PIXELS_AT.lock().unwrap().range(..to).filter(|p| *p.1 > from).map(|p| (*p.0, *p.1)).collect();
            let mut at = from;
            for (a, b) in pixels.into_iter().chain([(to, to)]) {
                if a > at {
                    // SAFETY: the segment's memory, which nobody writes any more.
                    filled(at, unsafe { std::slice::from_raw_parts(at as *const u8, (a - at) as usize) }, &mut l);
                }
                at = at.max(b);
            }
        }
        back(&l);
        // SAFETY: as above.
        l.iter().for_each(|r| send(r.0, unsafe { std::slice::from_raw_parts(r.0 as *const u8, (r.1 - r.0) as usize) }));
        self.more.lock().unwrap().extend(l);
    }
}
/// The stretches of something that aren't all zeroes, those less than a page of memory apart together.
fn filled(at: u64, b: &[u8], to: &mut Vec<(u64, u64)>) {
    for (i, c) in b.chunks(256).enumerate() {
        if c.iter().all(|x| *x == 0) {
            continue;
        }
        let (from, end) = (at + i as u64 * 256, at + i as u64 * 256 + c.len() as u64);
        match to.last_mut() {
            Some(l) if l.1 + 4096 >= from && l.0 <= from => l.1 = end,
            _ => to.push((from, end)),
        }
    }
}

/// Puts a block of the game's memory on the card, under the same addresses; the processor keeps its side. False: it has no room for it
/// (then the card has to see the processor's).
/// (`ISS_ON_CARD=0`, to compare: everything stays in the process's memory.)
pub fn on_the_card(at: usize, size: usize) -> bool {
    if std::env::var("ISS_ON_CARD").is_ok_and(|v| v == "0") {
        return false;
    }
    let c = core();
    match c.g.buffer(size as u64) {
        Ok(b) => {
            c.space.add(at as u64, b, Twin::Same);
            c.arena.zero(at as u64, size as u64);
            true
        }
        Err(e) => {
            say!("{} MB of the game's data have no room on the card: {e}", size >> 20);
            false
        }
    }
}
/// The same for the second of the game's blocks.
pub fn card_block(at: usize, size: usize) -> bool {
    let c = core();
    let empty = if std::env::var("ISS_SPREAD").is_ok_and(|v| v == "0") || std::env::var("ISS_ON_CARD").is_ok_and(|v| v == "0") { None } else { c.g.spread(size as u64).inspect_err(|e| say!("all of the game's block lies on the card: {e}")).ok() };
    if let Some(b) = empty {
        c.space.add(at as u64, b, Twin::Same);
        if let Some((b, _)) = c.space.find(at as u64) {
            let _ = BEHIND.set(Some(Parts::new(b)));
            let _ = c.writes.set((at as u64, (at + size) as u64, written));
            ON_CARD.0.store(at as u64, Release);
            ON_CARD.1.store((at + size) as u64, Release);
            return true;
        }
    }
    let there = on_the_card(at, size);
    if there {
        ON_CARD.0.store(at as u64, Release);
        ON_CARD.1.store((at + size) as u64, Release);
    }
    there
}

/// What the card has a copy of its own of: from, to.
pub fn twins() -> Vec<(u64, u64)> {
    let (a, b) = (frames_block(), both::block());
    let l = [(ON_CARD.0.load(Acquire), ON_CARD.1.load(Acquire)), (a.0 as u64, (a.0 + a.1) as u64), (b.0 as u64, (b.0 + b.1) as u64)];
    l.into_iter().filter(|b| b.1 > b.0).collect()
}

/// The processor has written there: what of it belongs to the card's block is sent before the next work.
///
/// # Safety
/// That memory is readable, and nobody writes to it meanwhile.
pub unsafe fn told(at: u64, n: u64) {
    if n == 0 || at < ON_CARD.0.load(Acquire) || at + n > ON_CARD.1.load(Acquire) {
        return;
    }
    // SAFETY: the caller's word.
    let go = |a: u64, b: u64| send(a, unsafe { std::slice::from_raw_parts(a as *const u8, (b - a) as usize) });
    if behind().is_none() {
        return go(at, at + n);
    }
    // Of a package only what the card's programs read; its textures' pixels become pictures.
    let segment = SEGMENTS.lock().unwrap().range(..=at).next_back().filter(|s| at < s.0 + s.1.size).map(|s| s.1.clone());
    let Some(s) = segment else { return go(at, at + n) };
    s.make_ready();
    for r in s.data.iter().filter(|r| r.1 > at && r.0 < at + n) {
        go(r.0.max(at), r.1.min(at + n));
    }
}
fn send(at: u64, data: &[u8]) {
    if let Err(e) = core().arena.put(at, data) {
        say!("{} KB can't be sent to the card: {e}", data.len() >> 10);
    }
}

/// The table of all standing things, after the engine's job has filled what changed of it: that goes to the card. (Two tables take turns
/// whenever blocks of the city come or go; else only blocks' light is written anew, in place.)
fn send_standing() {
    // SAFETY: the engine's object of standing things: the table in use, whether it was made anew, the blocks that changed. Only the job
    // that just ended writes there, and the main thread waits for it.
    unsafe {
        let o = host::at(STANDING);
        let word = |a: usize| *(a as *const u64);
        let count = |a: usize| *(a as *const i32) as i64 as u64;
        let t = word(o + 0x408) as usize;
        if t == 0 {
            return;
        }
        let tell = |from: u64, n: u64| {
            told(from, n);
            if *LATE {
                stood(from, n, from == word(t));
            }
        };
        if *((o + 0x410) as *const u8) != 0 {
            let (from, to) = (word(t), word(t + 0x50) + count(t + 0x58) * 0xc);
            return tell(from, to.saturating_sub(from));
        }
        for i in 0..count(o + 0x470) as usize {
            let b = word(o + 0x418 + 8 * i) as usize;
            if word(b + 0x198) != 0 {
                tell(word(t + 0x30) + count(b + 0x1a4) * 0x38, count(word(b + 0x28) as usize + 0x98) * 0x38);
            }
        }
    }
}
/// The table of standing things as it was sent last (where, what), for `ISS_LATE`.
static STOOD: Mutex<(u64, Vec<u8>)> = Mutex::new((0, Vec::new()));
fn stood(from: u64, n: u64, whole: bool) {
    // SAFETY: the table, which nobody writes now.
    let now = unsafe { std::slice::from_raw_parts(from as *const u8, n as usize) };
    let mut s = STOOD.lock().unwrap();
    if whole {
        say!("the table of standing things made anew: {} KB at {from:#x}", n >> 10);
        *s = (from, now.to_vec());
    } else if let Some(part) = from.checked_sub(s.0).and_then(|a| s.1.get_mut(a as usize..(a + n) as usize)) {
        part.copy_from_slice(now);
    }
}
/// Says what of it was changed without being sent.
fn stands_as_sent() {
    let mut s = STOOD.lock().unwrap();
    // SAFETY: as above.
    let now = unsafe { std::slice::from_raw_parts(s.0 as *const u8, s.1.len()) };
    if !s.1.is_empty() && now != &s.1[..] {
        let l: Vec<usize> = s.1.iter().zip(now).enumerate().filter(|(_, (a, b))| a != b).map(|x| x.0).collect();
        say!("the table of standing things was changed without being sent: {} bytes from {:#x} to {:#x} of it", l.len(), l[0], l[l.len() - 1]);
        s.1.copy_from_slice(now);
    }
}
/// The engine's object of standing things.
const STANDING: u32 = 0x7dff1e0;

fn ring(i: usize) -> *const AtomicU64 {
    (host::at(RENDERER) + RINGS[i]) as *const AtomicU64
}
/// A few words of ours among what the processor writes for this frame: where they lie (0: there was no room).
pub fn for_frame(words: &[u32]) -> u64 {
    let Some(at) = room(PROCESSORS, words.len() as u64 * 4, 16) else { return 0 };
    // SAFETY: room just taken.
    unsafe { std::ptr::copy_nonoverlapping(words.as_ptr(), at as *mut u32, words.len()) };
    at
}
/// What the processor wrote into the rings for this frame. (All of it, once the engine hands the frame over: whoever took room earlier
/// may have written until then.)
pub fn send_rings() -> u64 {
    if FRAMES.load(Relaxed) == 0 {
        return 0;
    }
    let mut sent = 0;
    let late = *LATE;
    if late {
        written_late();
        stands_as_sent();
    }
    let mut sent_now = vec![];
    let mut go = |from: u64, n: u64| {
        sent_now.push((from, n));
        // SAFETY: room in the rings, handed out for this frame; whoever writes there is done.
        let data = unsafe { std::slice::from_raw_parts(from as *const u8, n as usize) };
        send(from, data);
        if late {
            SENT.lock().unwrap().push((from, data.to_vec()));
        }
        sent += n;
    };
    for i in (0..RINGS.len()).filter(|i| *i != CARDS) {
        // SAFETY: the renderer's object: its ring, as above.
        let (half, now, end) = unsafe {
            let r = ring(i);
            let which = (*(r.add(5) as *const u32)) as usize & 1;
            ((*r.add(which)).load(Relaxed), (*r.add(2)).load(Acquire), (*r.add(3)).load(Relaxed))
        };
        if half != 0 && now > half {
            go(half, now.min(end) - half);
        }
    }
    let over = std::mem::take(&mut *OVER.lock().unwrap());
    over.iter().for_each(|(at, n)| go(*at, *n));
    *SPILLED.lock().unwrap() = over;
    *RINGS_SENT.lock().unwrap() = sent_now;
    sent
}
/// The parts of the rings sent with the frame handed over last: from where, how much.
pub static RINGS_SENT: Mutex<Vec<(u64, u64)>> = Mutex::new(Vec::new());
/// `ISS_LATE=1`: each frame, what was sent of the last is held against the memory again, to find who writes there after.
pub(super) static LATE: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| std::env::var("ISS_LATE").is_ok_and(|v| v == "1"));
/// What was sent with the last frame, for `ISS_LATE`.
static SENT: Mutex<Vec<(u64, Vec<u8>)>> = Mutex::new(Vec::new());
/// Says which stretches of what was sent with the last frame have been written since.
fn written_late() {
    let sent = std::mem::take(&mut *SENT.lock().unwrap());
    let mut stretches: Vec<(u64, u64)> = vec![];
    for (at, was) in &sent {
        // SAFETY: the rings' memory, readable all the time.
        let now = unsafe { std::slice::from_raw_parts(*at as *const u8, was.len()) };
        for (i, _) in was.iter().zip(now).enumerate().filter(|(_, (a, b))| a != b) {
            let a = at + i as u64;
            match stretches.last_mut() {
                Some(s) if a <= s.1 + 64 => s.1 = a + 1,
                _ => stretches.push((a, a + 1)),
            }
        }
    }
    if !stretches.is_empty() {
        let bytes: u64 = stretches.iter().map(|s| s.1 - s.0).sum();
        let list = stretches.iter().take(12).map(|s| format!("{:#x}+{:#x}", s.0, s.1 - s.0)).collect::<Vec<_>>().join(" ");
        say!("written after it was sent: {bytes} bytes in {} stretches: {list}", stretches.len());
    }
}

/// Takes room in a ring; None: it is full.
fn room(i: usize, size: u64, align: u64) -> Option<u64> {
    // SAFETY: the renderer's object: where the ring stands and where it ends, used by all its threads at once.
    let (now, end) = unsafe { (&*ring(i).add(2), (*ring(i).add(3)).load(Relaxed)) };
    let begin = |v: u64| (v + align - 1) & !(align - 1);
    let before = now.fetch_update(AcqRel, Relaxed, |v| (begin(v) + size <= end).then(|| begin(v) + size)).ok()?;
    Some(begin(before))
}

/// Runs something that takes pieces of both sides' block, where there is one.
fn for_both<T>(f: impl FnOnce() -> T) -> T {
    let before = FOR_BOTH.replace(true);
    let r = f();
    FOR_BOTH.set(before);
    r
}
/// Runs something whose pieces (up to a size) belong to both.
fn together<T>(most: u64, f: impl FnOnce() -> T) -> T {
    let before = TOGETHER.replace(most);
    let r = f();
    TOGETHER.set(before);
    r
}

for_game! {
    fn take_piece(pool: usize, size: u64, align: u64) -> u64 {
        let align = align.max(1);
        let at = if TAKES_RINGS.get() && FRAMES.load(Relaxed) + size <= FRAMES_SIZE as u64 {
            FRAMES_AT as u64 + FRAMES.fetch_add(size.next_multiple_of(0x1_0000), Relaxed)
        } else if FOR_BOTH.get() && BOTHS.contains(&size) && let Some(at) = both::take(size, align) {
            at
        } else if pool == host::at(CARD) && size <= TOGETHER.get() {
            match own::take_piece()(host::at(SHARED), size, align) {
                0 => {
                    say!("the shared block is full: {size} bytes go to the card's, where what the processor writes isn't seen");
                    own::take_piece()(pool, size, align)
                }
                at => at,
            }
        } else {
            own::take_piece()(pool, size, align)
        };
        crate::scripts::note_piece(at, size, pool);
        taken(at, size);
        at
    }
    /// Places for packages of usual sizes, once at the start; and one for a segment, out of these or anew.
    fn slots(a: usize) {
        names(|| own::slots()(a))
    }
    /// (`first`: how much it matters. Whoever finds no room for clothes tries again later by that, or gives the whole package up.)
    fn find_place(a: usize, package: usize, s: *mut u8, first: i32) -> u64 {
        let r = names(|| own::find_place()(a, package, s, first));
        if r as u32 == 1 {
            // SAFETY: the engine's segment, which has its place now.
            unsafe { segment(s) };
        }
        r
    }
    /// The engine goes through what a package holds, a bit each frame.
    fn register(package: usize) {
        // SAFETY: the engine's package and its state.
        let state = || unsafe { *((package + 0xc4) as *const i32) };
        let before = state();
        own::register()(package);
        if before != REGISTERED && state() == REGISTERED {
            // SAFETY: as above.
            unsafe { registered(package) };
        }
    }
    /// Room for the hero's other clothes: segments too.
    fn wardrobe(a: usize) {
        names(|| own::wardrobe()(a))
    }
    /// Cubes of the surroundings: pictures. (So are the renderer's targets: `calls::make_targets`.)
    fn cubes(a: usize) {
        names(|| own::cubes()(a))
    }
    /// (By where it lies: the engine names the pool it believes it in.)
    fn give_piece(pool: usize, at: u64) {
        let block = at >> 32;
        if block == FRAMES_AT as u64 >> 32 || both::holds(at) {
            return;
        }
        given(at);
        let shared = crate::memory::BLOCKS.lock().unwrap().first().map(|b| b.0 as u64 >> 32);
        own::give_piece()(if shared == Some(block) { host::at(SHARED) } else { pool }, at);
    }
    fn start_renderer(r: usize) {
        let there = memory::take(FRAMES_AT, FRAMES_SIZE).is_some_and(|at| memory::fill(at, FRAMES_SIZE, Access::Write) && on_the_card(at, FRAMES_SIZE));
        if !there {
            say!("the renderer's rings stay in the game's own blocks");
        }
        TAKES_RINGS.set(there);
        own::start_renderer()(r);
        TAKES_RINGS.set(false);
    }
    /// Room for what the processor writes for this frame.
    fn processors_room(_r: usize, size: u32, align: u32) -> u64 {
        let (n, a) = (size as u64, align.max(1) as u64);
        if n == 0 {
            return 0;
        }
        room(PROCESSORS, n, a).or_else(|| room(CARDS, n, a).inspect(|at| OVER.lock().unwrap().push((*at, n)))).unwrap_or(0)
    }
    /// Room for what the card writes in this frame.
    fn cards_room(_r: usize, size: u32, align: u32) -> u64 {
        let (n, a) = (size as u64, align.max(1) as u64);
        if n == 0 { 0 } else { room(CARDS, n, a).or_else(|| room(PROCESSORS, n, a)).unwrap_or(0) }
    }

    // Who works on its pieces with both.
    fn piece_with_data(pool: usize, size: u64, data: usize, align: u64, kind: u32) -> u64 {
        together(u64::MAX, || own::piece_with_data()(pool, size, data, align, kind))
    }
    fn start_effects(e: usize) {
        for_both(|| together(u64::MAX, || own::start_effects()(e)))
    }
    fn effects_curve(a: usize, b: usize) {
        together(u64::MAX, || own::effects_curve()(a, b))
    }
    /// (The large one only the card writes.)
    fn start_lamps(l: usize) {
        for_both(|| together(1 << 20, || own::start_lamps()(l)))
    }
    fn random_points() -> usize {
        together(u64::MAX, || own::random_points()())
    }
    fn random_numbers() -> usize {
        together(u64::MAX, || own::random_numbers()())
    }
    fn start_shapes(s: usize) {
        together(u64::MAX, || own::start_shapes()(s))
    }
    fn counts_of_parts(p: usize) {
        together(u64::MAX, || own::counts_of_parts()(p))
    }
    fn start_textures(t: usize) -> u64 {
        together(0x100, || own::start_textures()(t))
    }
    fn box_indices(t: usize) {
        together(u64::MAX, || own::box_indices()(t))
    }
    /// The job that fills the table of all standing things in the loaded blocks of the city, made anew when some come or go.
    fn fill_standing(a: usize, b: usize, c: usize) {
        own::fill_standing()(a, b, c);
        send_standing();
    }
}
ours! {
    take_piece(also): 0x59d50, fn(usize, u64, u64) -> u64, take_piece;
    give_piece(also): 0x5a5e0, fn(usize, u64), give_piece;
    slots(also): 0x3074d0, fn(usize), slots;
    find_place(also): 0x307d80, fn(usize, usize, *mut u8, i32) -> u64, find_place;
    register(also): 0x30ed80, fn(usize), register;
    wardrobe(also): 0x3d5a00, fn(usize), wardrobe;
    cubes(also): 0x5bab0, fn(usize), cubes;
    start_renderer(also): 0x1ef980, fn(usize), start_renderer;
    processors_room: 0x1f0870, fn(usize, u32, u32) -> u64, processors_room;
    cards_room: 0x1f08f0, fn(usize, u32, u32) -> u64, cards_room;

    piece_with_data(also): 0x59d10, fn(usize, u64, usize, u64, u32) -> u64, piece_with_data;
    start_effects(also): 0x3e9780, fn(usize), start_effects;
    effects_curve(also): 0x3e8ae0, fn(usize, usize), effects_curve;
    start_lamps(also): 0x16bd10, fn(usize), start_lamps;
    random_points(also): 0x16a110, fn() -> usize, random_points;
    random_numbers(also): 0x16a2c0, fn() -> usize, random_numbers;
    start_shapes(also): 0x1edb60, fn(usize), start_shapes;
    counts_of_parts(also): 0x26a900, fn(usize), counts_of_parts;
    start_textures(also): 0x44ad30, fn(usize) -> u64, start_textures;
    box_indices(also): 0x44f0e0, fn(usize), box_indices;
    fill_standing(also): 0x45e5f0, fn(usize, usize, usize), fill_standing;
}
/// Lists the processor makes for a step of the card's, for which the engine asks in the card's ring.
pub fn calls() -> Vec<Call> {
    vec![Call { at: 0x16ba3a, from: 0x1f08f0, ours: processors_room as *const () as usize }]
}
