//! Where the game's data for the card lies. The game divides two blocks of memory: one for what the processor writes often, one for
//! what the card works with. On the PS4 both are the same memory. Here the card sits behind a bus, and what it reads all the time
//! must not come over that:
//!
//! - **The shared block** (the first) is the process's own memory, which the card sees where it lies: labels, effects, lamps, small
//!   tables, everything both sides write.
//! - **The card's block** (the second) is the card's own memory under the same addresses: meshes, and what the card makes for itself.
//!   The processor's side of it is ordinary memory, into which files are read; each piece is sent once, when it was read (`told`).
//!   (Pictures have places in it too, but they live on the card as pictures: there the address is only a name.)
//! - **The frame's block** holds the renderer's five rings, half of each for one frame: the card's own memory as well; what the
//!   processor wrote for a frame is sent in front of it (`send_rings`).
//!
//! Who takes a piece of the second block and writes to it with the processor, or reads there what the card wrote, gets a piece of
//! the first instead: the functions at the end of this file, all 88 places in the program that take pieces looked through. A test
//! run with `ISS_CENSUS=1` tells what else the processor wrote (`frame::census`).

use super::core;
use crate::say;
use gnm::space::Twin;
use host::{Call, for_game, ours};
use std::cell::Cell;
use std::sync::Mutex;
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

/// The card's block, where it is the card's: from, to.
static ON_CARD: (AtomicU64, AtomicU64) = (AtomicU64::new(0), AtomicU64::new(0));
/// How much of the frame's block is given out.
static FRAMES: AtomicU64 = AtomicU64::new(0);
/// What the processor put into the card's ring because its own was full.
static OVER: Mutex<Vec<(u64, u64)>> = Mutex::new(Vec::new());

thread_local! {
    /// Pieces of the card's block up to this size come from the shared one now.
    static TOGETHER: Cell<u64> = const { Cell::new(0) };
    /// The renderer is taking its rings.
    static TAKES_RINGS: Cell<bool> = const { Cell::new(false) };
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
    let there = on_the_card(at, size);
    if there {
        ON_CARD.0.store(at as u64, Release);
        ON_CARD.1.store((at + size) as u64, Release);
    }
    there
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
    send(at, unsafe { std::slice::from_raw_parts(at as *const u8, n as usize) });
}
fn send(at: u64, data: &[u8]) {
    if let Err(e) = core().arena.put(at, data) {
        say!("{} KB can't be sent to the card: {e}", data.len() >> 10);
    }
}

fn ring(i: usize) -> *const AtomicU64 {
    (host::at(RENDERER) + RINGS[i]) as *const AtomicU64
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
    }
    let mut go = |from: u64, n: u64| {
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
    std::mem::take(&mut *OVER.lock().unwrap()).into_iter().for_each(|(at, n)| go(at, n));
    sent
}
/// `ISS_LATE=1`: each frame, what was sent of the last is held against the memory again, to find who writes there after.
static LATE: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| std::env::var("ISS_LATE").is_ok_and(|v| v == "1"));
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
        at
    }
    /// (By where it lies: the engine names the pool it believes it in.)
    fn give_piece(pool: usize, at: u64) {
        let block = at >> 32;
        if block == FRAMES_AT as u64 >> 32 {
            return;
        }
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
        together(u64::MAX, || own::start_effects()(e))
    }
    fn effects_curve(a: usize, b: usize) {
        together(u64::MAX, || own::effects_curve()(a, b))
    }
    /// (The large one only the card writes.)
    fn start_lamps(l: usize) {
        together(1 << 20, || own::start_lamps()(l))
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
    /// The table of all standing things in the loaded blocks of the city, made anew when some come or go.
    fn standing_things(t: usize) {
        together(u64::MAX, || own::standing_things()(t))
    }
}
ours! {
    take_piece(also): 0x59d50, fn(usize, u64, u64) -> u64, take_piece;
    give_piece(also): 0x5a5e0, fn(usize, u64), give_piece;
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
    standing_things(also): 0x45dba0, fn(usize), standing_things;
}
/// Lists the processor makes for a step of the card's, for which the engine asks in the card's ring.
pub fn calls() -> Vec<Call> {
    vec![Call { at: 0x16ba3a, from: 0x1f08f0, ours: processors_room as *const () as usize }]
}
