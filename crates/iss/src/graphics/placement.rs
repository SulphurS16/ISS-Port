//! Where the game's data for the card lies. The game divides two blocks of memory: one for what the processor writes often, one for
//! what the card works with. On the PS4 both are the same memory. Here the card sits behind a bus, and what it reads all the time
//! must not come over that:
//!
//! - **The shared block** (the first) is the process's own memory, which the card sees where it lies: labels, effects, lamps, small
//!   tables, everything both sides write.
//! - **The card's block** (the second) is the card's own memory under the same addresses: meshes, and what the card makes for itself.
//!   The processor's side of it is ordinary memory, into which files are read; each piece is sent once, when it was read (`behind::told`).
//!   (Pictures have places in it too, but they live on the card as pictures: there the address is only a name. So the card has memory only behind
//!   what its programs read or write there: `behind`.)
//! - **The frame's block** holds the renderer's five rings, half of each for one frame: the card's own memory as well; what the
//!   processor wrote for a frame is sent in front of it (`send_rings`).
//! - **Both sides' block** (`both`) holds what the two work on in turns within a frame, a little here and a little there: the effects'
//!   ring, the compute queue's memory and the lamps' tables. The card has it in its own memory, the processor in its own, and what one
//!   wrote goes to the other where it is needed.
//!
//! Who takes a piece of the second block and writes to it with the processor, or reads there what the card wrote, gets a piece of
//! the first instead: the functions at the end of this file, all 88 places in the program that take pieces looked through. A test
//! run with `ISS_CENSUS=1` tells what else the processor wrote (`frame::census`).

use super::{behind, both, core};
use crate::say;
use gnm::gpu::Parts;
use gnm::space::Twin;
use host::{Call, for_game, ours, theirs};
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

/// How much of the frame's block is given out.
static FRAMES: AtomicU64 = AtomicU64::new(0);
/// The processor's side of it as the card sees it: the card fetches what was written for a frame itself, in front of it. (The engine writes a half again only once the
/// card has marked the frame it was for as done.) None: the card can't, or `ISS_FETCH=0`; then the main thread copies some 5 MB a frame to where it can.
static FRAMES_VIEW: std::sync::OnceLock<Option<std::sync::Arc<gnm::gpu::Buffer>>> = std::sync::OnceLock::new();
/// (Off, by `fetch off` in a script: to compare.)
pub static FETCHED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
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
    /// The lamps are taking their pieces.
    static LAMPS: Cell<bool> = const { Cell::new(false) };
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
            let _ = c.writes.set((at as u64, (at + size) as u64, behind::written));
            behind::start(at as u64, (at + size) as u64, Some(Parts::new(b)));
            return true;
        }
    }
    let there = on_the_card(at, size);
    if there {
        behind::start(at as u64, (at + size) as u64, None);
    }
    there
}

/// What the card has a copy of its own of: from, to.
pub fn twins() -> Vec<(u64, u64)> {
    let (a, b) = (frames_block(), both::block());
    let l = [behind::block(), (a.0 as u64, (a.0 + a.1) as u64), (b.0 as u64, (b.0 + b.1) as u64)];
    l.into_iter().filter(|b| b.1 > b.0).collect()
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
            behind::told(from, n);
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
/// A piece of the rings (or of what found no room there) goes to the card, in front of the next work handed over.
pub fn send_of_rings(from: u64, n: u64) {
    if n == 0 {
        return;
    }
    match FRAMES_VIEW.get().and_then(|v| v.as_ref()).filter(|_| FETCHED.load(Relaxed)) {
        Some(v) if in_rings(from) && in_rings(from + n - 1) => core().arena.share(v, from - FRAMES_AT as u64, from, n),
        // SAFETY: room handed out for this frame; whoever writes there is done.
        _ => behind::send(from, unsafe { std::slice::from_raw_parts(from as *const u8, n as usize) }),
    }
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
        send_of_rings(from, n);
        if late {
            // SAFETY: as there.
            SENT.lock().unwrap().push((from, unsafe { std::slice::from_raw_parts(from as *const u8, n as usize) }.to_vec()));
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
        if let Some(at) = super::shadows::place(size, align) {
            return at;
        }
        if pool == host::at(CARD) && let Some(at) = super::size::name(size, align) {
            return at;
        }
        // (Addresses for more than there is: memory comes behind what the card's programs write.)
        if LAMPS.get() && let Some(more) = super::tiles::piece(size) {
            return behind::names(|| own::take_piece()(pool, more, align.max(1)));
        }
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
        behind::taken(at, size);
        at
    }
    /// Places for packages of usual sizes, once at the start; and one for a segment, out of these or anew.
    fn slots(a: usize) {
        behind::names(|| own::slots()(a))
    }
    /// (`first`: how much it matters. Whoever finds no room for clothes tries again later by that, or gives the whole package up.)
    fn find_place(a: usize, package: usize, s: *mut u8, first: i32) -> u64 {
        let r = behind::names(|| own::find_place()(a, package, s, first));
        if r as u32 == 1 {
            // SAFETY: the engine's segment, which has its place now.
            unsafe { behind::segment(s) };
        }
        r
    }
    /// The engine goes through what a package holds, a bit each frame.
    fn register(package: usize) {
        // SAFETY: the engine's package and its state.
        /// A package's state once all it holds is registered.
        const REGISTERED: i32 = 0xd;
        let state = || unsafe { *((package + 0xc4) as *const i32) };
        let before = state();
        own::register()(package);
        if before != REGISTERED && state() == REGISTERED {
            // SAFETY: as above.
            unsafe { behind::registered(package) };
        }
    }
    /// Places go back, once the card is through with what lay there: one of usual size, one of the packages' own heap, one of the hero's clothes.
    fn slot_back(a: usize, what: usize) {
        // SAFETY: the engine's note of a place to give back: the package, the kind, the place.
        let (at, kind) = unsafe { (*((what + 0x10) as *const u64), *((what + 0xc) as *const i8)) };
        behind::gone(at);
        // (One in the PC's own memory waits there for another part, some time: until then it needs none. The first of the kinds are those, in three sizes.)
        if at != 0 && kind >> 4 == 0 && kind & 15 < 3 {
            use sys::memory::{PAGE, forget};
            let at = at as usize;
            let (from, to) = (at.next_multiple_of(PAGE), (at + theirs::place_size()(kind as u32 & 15).max(0) as usize) & !(PAGE - 1));
            if to > from {
                forget(from, to - from);
            }
        }
        own::slot_back()(a, what)
    }
    fn heap_back(heap: usize, at: u64) -> i32 {
        behind::gone(at);
        own::heap_back()(heap, at)
    }
    fn clothes_back(a: usize, what: usize) {
        // SAFETY: as above.
        behind::gone(unsafe { *((what + 0x10) as *const u64) });
        own::clothes_back()(a, what)
    }
    /// Room for the hero's other clothes: segments too.
    fn wardrobe(a: usize) {
        behind::names(|| own::wardrobe()(a))
    }
    /// Cubes of the surroundings: pictures. (So are the renderer's targets: `calls::make_targets`.)
    fn cubes(a: usize) {
        behind::gathers(|| own::cubes()(a))
    }
    /// (By where it lies: the engine names the pool it believes it in.)
    fn give_piece(pool: usize, at: u64) {
        let block = at >> 32;
        if block == FRAMES_AT as u64 >> 32 || both::holds(at) || super::size::is_name(at) {
            return;
        }
        behind::given(at);
        let shared = crate::memory::BLOCKS.lock().unwrap().first().map(|b| b.0 as u64 >> 32);
        own::give_piece()(if shared == Some(block) { host::at(SHARED) } else { pool }, at);
    }
    fn start_renderer(r: usize) {
        let there = memory::take(FRAMES_AT, FRAMES_SIZE).is_some_and(|at| memory::fill(at, FRAMES_SIZE, Access::Write));
        // SAFETY: memory taken just now, for good; nobody writes there yet.
        FRAMES_VIEW.get_or_init(|| (there && std::env::var("ISS_FETCH").as_deref() != Ok("0")).then(|| unsafe { core().g.import(FRAMES_AT as *mut u8, FRAMES_SIZE as u64) }.inspect_err(|e| say!("the frame's data is copied by the processor: {e}")).ok().map(std::sync::Arc::new)).flatten());
        let there = there && on_the_card(FRAMES_AT, FRAMES_SIZE);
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
    /// The table of what the effects' flat particles look like (52 bytes for each of some 2,300 materials: how they are cut out, whether they are streaks, where their
    /// picture lies), made anew by two jobs whenever materials come or go (0x3ea440 takes a piece for it, 0x3ea6b0 fills it, this one adds the pictures). It goes to the
    /// card once it is whole. (Until 2026-12-24 nobody sent it: the card read zeroes, and no flat particle was to be seen, neither rain nor smoke, steam or dust.)
    fn looks_of_effects(e: usize, c: usize) {
        own::looks_of_effects()(e, c);
        const TABLE: usize = 0x190;
        const MATERIALS: usize = 0x188;
        const LOOK: u64 = 0x34;
        // SAFETY: the engine's object of effects, and the table it has just finished, which it changes only by going through this again.
        unsafe {
            let (at, n) = (super::calls::rd::<u64>(e + TABLE), super::calls::rd::<i32>(e + MATERIALS).max(0) as u64);
            if at != 0 {
                behind::told(at, n * LOOK);
            }
        }
    }
    fn effects_curve(a: usize, b: usize) {
        together(u64::MAX, || own::effects_curve()(a, b))
    }
    /// (The large one only the card writes.)
    fn start_lamps(l: usize) {
        LAMPS.set(true);
        for_both(|| together(1 << 20, || own::start_lamps()(l)));
        LAMPS.set(false);
        super::tiles::started(l);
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
theirs! {
    /// How large a package's places of a kind are.
    place_size: 0x5ee5c0, fn(u32) -> i32;
}
ours! {
    take_piece(also): 0x59d50, fn(usize, u64, u64) -> u64, take_piece;
    give_piece(also): 0x5a5e0, fn(usize, u64), give_piece;
    slots(also): 0x3074d0, fn(usize), slots;
    find_place(also): 0x307d80, fn(usize, usize, *mut u8, i32) -> u64, find_place;
    slot_back(also): 0x308660, fn(usize, usize), slot_back;
    heap_back(also): 0x303d10, fn(usize, u64) -> i32, heap_back;
    clothes_back(also): 0x3d72b0, fn(usize, usize), clothes_back;
    register(also): 0x30ed80, fn(usize), register;
    wardrobe(also): 0x3d5a00, fn(usize), wardrobe;
    cubes(also): 0x5bab0, fn(usize), cubes;
    start_renderer(also): 0x1ef980, fn(usize), start_renderer;
    processors_room: 0x1f0870, fn(usize, u32, u32) -> u64, processors_room;
    cards_room: 0x1f08f0, fn(usize, u32, u32) -> u64, cards_room;

    piece_with_data(also): 0x59d10, fn(usize, u64, usize, u64, u32) -> u64, piece_with_data;
    start_effects(also): 0x3e9780, fn(usize), start_effects;
    looks_of_effects(also): 0x3ea820, fn(usize, usize), looks_of_effects;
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
