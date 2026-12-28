//! What of the card's block has memory behind it (`placement`).
//!
//! The block is 3,391 MB of addresses, and most of them are textures' pixels, which live on the card as pictures. Memory stands only behind what the
//! card's programs read or write there, a few hundred megabytes. Whoever uses a page of it claims it, each for itself: a piece the game took
//! (`taken`), a segment of a package (`Segment`), also for what programs write into it or into the room behind it, where they unpack meshes
//! (`written`). A page has memory as long as anybody claims it. A user's claims end when the game gives its place back (`given`, `gone`); the game
//! does that once the card is through with it.
//!
//! (Who only looked whether a page had memory, without claiming it, stood on what a package long gone had left there. When that one's place was
//! given to another, streets and stairs vanished from under the hero's feet.)

use super::core;
use crate::say;
use gnm::gpu::{Access as To, Parts};
use std::cell::Cell;
use std::collections::{BTreeMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering::*};
use std::sync::{Arc, Condvar, Mutex, OnceLock};

/// The card's block, where it is the card's: from, to.
static ON_CARD: (AtomicU64, AtomicU64) = (AtomicU64::new(0), AtomicU64::new(0));
/// The memory behind it. None: all of it has, and nobody counts who uses what (the card can't leave parts of a buffer empty).
static BEHIND: OnceLock<Option<Parts>> = OnceLock::new();

/// The card's block lies here.
pub fn start(from: u64, to: u64, parts: Option<Parts>) {
    let _ = BEHIND.set(parts);
    ON_CARD.0.store(from, Release);
    ON_CARD.1.store(to, Release);
}
/// Where it lies: from, to (the same: there is none).
pub fn block() -> (u64, u64) {
    (ON_CARD.0.load(Acquire), ON_CARD.1.load(Acquire))
}
fn behind() -> Option<(&'static Parts, u64)> {
    Some((BEHIND.get()?.as_ref()?, ON_CARD.0.load(Acquire)))
}
/// Whether only parts of it have memory.
pub fn in_parts() -> bool {
    behind().is_some()
}
/// Megabytes of memory behind it, for the log.
pub fn held() -> u64 {
    behind().map_or(ON_CARD.1.load(Relaxed) - ON_CARD.0.load(Relaxed), |(p, _)| p.held()) >> 20
}

/// Memory behind whole pages of the block, zeroes at first. `at_once`: for work that is on its way already; what is put on the card with the next
/// lists would come too late for it.
fn back(l: &[(u64, u64)], at_once: bool) -> Result<(), String> {
    let Some((p, base)) = behind() else { return Ok(()) };
    // (Another thread's piece may share a page with this one: the page's zeroes have to be asked for before anything is sent there.)
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    let _one = ONE_AT_A_TIME.lock().unwrap();
    // (Where the card has no more, what is on its way back may be enough.)
    let new = match p.back(l) {
        Err(_) if all_given_back() => p.back(l)?,
        x => x?,
    };
    if !at_once {
        new.iter().for_each(|r| core().arena.zero(base + r.0, r.1 - r.0));
    } else if !new.is_empty() {
        let zeroes = core().g.surely(gnm::gpu::For::Once, &|c| {
            for (a, b) in &new {
                if let Some((buffer, at)) = core().space.find(base + a) {
                    c.fill_buffer(buffer, at, b - a, 0);
                }
            }
            c.buffers(To::CopyTo, To::All);
        });
        core().submit(vec![zeroes.as_uploads()], &[], None);
    }
    Ok(())
}
fn kilobytes(l: &[(u64, u64)]) -> u64 {
    l.iter().map(|r| r.1 - r.0).sum::<u64>() >> 10
}
/// Nobody claims these any more; the card may still be at what it was given so far. So a thread of its own waits for that, then gives their memory back. (Until 2026-12-25 whoever gave something
/// back waited for the card itself: in play that was the main thread, for a frame or two each time.) Whoever claims one of them again meanwhile finds its memory still there: how many claim a page
/// is counted, and only this takes one off.
fn let_go(l: &[(u64, u64)]) {
    if behind().is_none() || l.is_empty() {
        return;
    }
    static START: std::sync::Once = std::sync::Once::new();
    START.call_once(|| {
        let _ = std::thread::Builder::new().name("gives back".into()).spawn(|| {
            sys::cores::mine(sys::cores::Side::Away);
            loop {
                let (frame, l) = {
                    let mut q = GIVES.lock().unwrap();
                    loop {
                        match q.0.pop_front() {
                            Some(x) => {
                                q.1 = true;
                                break x;
                            }
                            None => q = GIVES_COME.wait(q).unwrap(),
                        }
                    }
                };
                // (The frame under way when they were let go of may still name them.)
                super::frame::done_with(frame);
                if let Some((p, _)) = behind()
                    && let Err(e) = p.let_go(&l)
                {
                    say!("{} KB of the card's memory can't be given back: {e}", kilobytes(&l));
                }
                GIVES.lock().unwrap().1 = false;
                GIVES_DONE.notify_all();
            }
        });
    });
    GIVES.lock().unwrap().0.push_back((super::frame::handed_over() + 1, l.to_vec()));
    GIVES_COME.notify_one();
}
/// What that thread has to do, each with the frame the card has to be done with; whether it is at it.
#[allow(clippy::type_complexity)]
static GIVES: Mutex<(VecDeque<(u64, Vec<(u64, u64)>)>, bool)> = Mutex::new((VecDeque::new(), false));
static GIVES_COME: Condvar = Condvar::new();
static GIVES_DONE: Condvar = Condvar::new();
/// Waits, for a while at most, until all of that is given back. True: there was something.
fn all_given_back() -> bool {
    let mut q = GIVES.lock().unwrap();
    let any = q.1 || !q.0.is_empty();
    let until = std::time::Instant::now() + std::time::Duration::from_millis(200);
    while q.1 || !q.0.is_empty() {
        let left = until.saturating_duration_since(std::time::Instant::now());
        if left.is_zero() {
            break;
        }
        q = GIVES_DONE.wait_timeout(q, left).unwrap().0;
    }
    any
}

// --- Pieces the game takes ----------------------------------------------------------------------------------------------------------------

thread_local! {
    /// Pieces are being taken that are only names for the card: for pictures, or for packages, whose parts `segment` looks at.
    static NAMES: Cell<bool> = const { Cell::new(false) };
}
/// Pieces taken meanwhile are only names for the card.
pub fn names<T>(f: impl FnOnce() -> T) -> T {
    let before = NAMES.replace(true);
    let r = f();
    NAMES.set(before);
    r
}
thread_local!(static GATHERS: Cell<bool> = const { Cell::new(false) });
/// The same, for a piece whose pictures the engine copies together one by one, out of the packages: the cubes of the surroundings (256 of them, 174 MB). It has
/// memory on the processor's side only where something was copied, and until that is on the card.
pub fn gathers<T>(f: impl FnOnce() -> T) -> T {
    let before = GATHERS.replace(true);
    let r = names(f);
    GATHERS.set(before);
    r
}
static GATHERED: Mutex<BTreeMap<u64, u64>> = Mutex::new(BTreeMap::new());
/// Whether a place lies in such a piece.
pub fn is_gathered(at: u64) -> bool {
    GATHERED.lock().unwrap().range(..=at).next_back().is_some_and(|p| at < *p.1)
}
static COPIED: Mutex<Vec<(u64, u64)>> = Mutex::new(Vec::new());
/// Something is about to be copied there.
pub fn copied(to: u64, bytes: u64) {
    if is_gathered(to) {
        lies(to, to + bytes);
        COPIED.lock().unwrap().push((to, to + bytes));
    }
}
/// All of that was sent to the card.
pub fn copied_sent() {
    COPIED.lock().unwrap().drain(..).for_each(|(a, b)| left(a, b));
}

// --- The processor's side -----------------------------------------------------------------------------------------------------------------

/// How many pieces and segments lie on each page of the block, as the processor sees it. It has memory there too only as long as one does: the engine keeps
/// nothing of its own in what it hasn't given out. (Before, all 3,391 MB were asked of the system at the start: it promises what may be touched, used or not,
/// and a PC with several large programs ran out of promises with memory to spare.)
struct Side {
    from: u64,
    users: Vec<u16>,
}
static SIDE: Mutex<Option<Side>> = Mutex::new(None);
const SIDE_PAGE: u64 = 1 << 16;
/// From now on that way. False: not here, all of it needs memory at once. (`ISS_SIDE_WHOLE=1`, to compare.)
pub fn side(from: u64, size: u64) -> bool {
    if !sys::memory::PROMISES || std::env::var("ISS_SIDE_WHOLE").is_ok_and(|v| v == "1") || !sys::memory::net(from as usize, (from + size) as usize) {
        return false;
    }
    *SIDE.lock().unwrap() = Some(Side { from, users: vec![0; size.div_ceil(SIDE_PAGE) as usize] });
    true
}
impl Side {
    /// One more, or one less, lies there. The pages for which that is the first, or was the last, as runs.
    fn counted(&mut self, from: u64, to: u64, more: bool) -> Vec<(u64, u64)> {
        let mut l: Vec<(u64, u64)> = vec![];
        for i in from.saturating_sub(self.from) / SIDE_PAGE..(to.saturating_sub(self.from)).div_ceil(SIDE_PAGE) {
            let Some(n) = self.users.get_mut(i as usize) else { break };
            let turns = if more { *n == 0 } else { *n == 1 };
            *n = if more { n.saturating_add(1) } else { n.saturating_sub(1) };
            if turns {
                match l.last_mut() {
                    Some(r) if r.1 == i => r.1 += 1,
                    _ => l.push((i, i + 1)),
                }
            }
        }
        l.into_iter().map(|r| (self.from + r.0 * SIDE_PAGE, self.from + r.1 * SIDE_PAGE)).collect()
    }
}
/// Something of the game's lies there from now on. The answer: the pages that had no memory before.
fn lies(from: u64, to: u64) -> Vec<(u64, u64)> {
    let mut s = SIDE.lock().unwrap();
    let Some(s) = s.as_mut() else { return vec![] };
    let new = s.counted(from, to, true);
    for &(a, b) in &new {
        let (at, n) = (a as usize, (b - a) as usize);
        if !sys::memory::fill(at, n, sys::Access::Write) {
            // (The system may still be making room.)
            let there = (0..200).any(|_| {
                std::thread::sleep(std::time::Duration::from_millis(50));
                sys::memory::fill(at, n, sys::Access::Write)
            });
            if !there {
                crate::end(Err(&format!("the PC has no memory left ({} MB more were needed)", (n >> 20).max(1))));
            }
        }
    }
    new
}
/// What lies nowhere any more: from, to. Its memory goes once no helper can be reading pixels there (`tidy`).
static LEFT: Mutex<Vec<(u64, u64)>> = Mutex::new(Vec::new());
fn left(from: u64, to: u64) {
    if SIDE.lock().unwrap().is_some() {
        LEFT.lock().unwrap().push((from, to));
    }
}
/// Once a frame: waits for the helpers that unpack pixels; then what had left before that gives its memory back, by one of them.
pub fn tidy() {
    soon();
    let l = std::mem::take(&mut *LEFT.lock().unwrap());
    super::pictures::unpacked();
    if l.is_empty() {
        return;
    }
    super::pictures::sometime(Box::new(move || {
        // (A little at a time: whoever takes a piece meanwhile waits for it.)
        const STEP: u64 = 4 << 20;
        for (from, to) in l {
            let mut at = from;
            while at < to {
                let end = to.min((at / STEP + 1) * STEP);
                let mut s = SIDE.lock().unwrap();
                let Some(s) = s.as_mut() else { return };
                s.counted(at, end, false).into_iter().for_each(|(a, b)| _ = sys::memory::empty(a as usize, (b - a) as usize));
                at = end;
            }
        }
    }));
}
/// (`ISS_SIDE_TELL=1`: which pieces are only names, and who touched what where nothing lies.)
static TELL: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| std::env::var("ISS_SIDE_TELL").is_ok_and(|v| v == "1"));
/// How much the processor's side has, for the log; and what was touched where nothing lies.
pub fn side_holds() -> Option<String> {
    let mb = SIDE.lock().unwrap().as_ref().map(|s| s.users.iter().filter(|n| **n > 0).count() as u64 * SIDE_PAGE >> 20)?;
    let (n, first) = sys::memory::caught();
    static TOLD: std::sync::Once = std::sync::Once::new();
    if n > 0 && *TELL {
        let from = |a: u64| a.wrapping_sub(host::base() as u64);
        TOLD.call_once(|| first.iter().for_each(|[what, by, caller]| crate::say!("nothing lies at {what:#x}, but {:#x} (from {:#x}) touched it", from(*by), from(*caller))));
    }
    let again = AGAIN.swap(0, Relaxed) >> 10;
    let again = if again > 0 { format!(", {again} KB of pixels read again") } else { String::new() };
    Some(if n == 0 { format!("{mb} MB{again}") } else { format!("{mb} MB{again} ({n} touches where nothing lies)") })
}
/// The pieces given out there: from, to.
static LIES: Mutex<BTreeMap<u64, u64>> = Mutex::new(BTreeMap::new());

/// The pieces that were given out with memory behind them: from, to.
static PIECES: Mutex<BTreeMap<u64, u64>> = Mutex::new(BTreeMap::new());
/// A piece of the card's block was given out.
pub fn taken(at: u64, size: u64) {
    let (from, to) = block();
    if size == 0 || at < from || at >= to || NAMES.get() {
        if size > 0 && GATHERS.get() {
            GATHERED.lock().unwrap().insert(at, at + size);
        }
        if size > 0 && *TELL && at >= from && at < to {
            crate::say!("a name for the card: {at:#x} to {:#x}{}", at + size, if GATHERS.get() { ", copied together there" } else { "" });
        }
        return;
    }
    LIES.lock().unwrap().insert(at, at + size);
    lies(at, at + size);
    if !in_parts() {
        return;
    }
    PIECES.lock().unwrap().insert(at, at + size);
    if let Err(e) = back(&[(at - from, at + size - from)], false) {
        say!("the card has no memory for {} KB the game took: {e}", size >> 10);
    }
}
/// A piece, or a segment's place, was given back.
pub fn given(at: u64) {
    GATHERED.lock().unwrap().remove(&at);
    // (Not held while that waits for the sender, who asks for it, too.)
    let piece = PIECES.lock().unwrap().remove(&at);
    if let Some(to) = piece {
        let base = block().0;
        let_go(&[(at - base, to - base)]);
    }
    if let Some(to) = LIES.lock().unwrap().remove(&at) {
        left(at, to);
    }
    gone(at);
}

// --- Segments of packages -----------------------------------------------------------------------------------------------------------------

/// The pages one user has claimed, each once.
#[derive(Default)]
struct Claim {
    first: u64,
    pages: Vec<bool>,
}
impl Claim {
    /// Pages [from, to) are its own from now on; those that weren't, as runs.
    fn more(&mut self, from: u64, to: u64) -> Vec<(u64, u64)> {
        if self.pages.is_empty() {
            self.first = from;
        }
        if from < self.first {
            self.pages.splice(0..0, std::iter::repeat_n(false, (self.first - from) as usize));
            self.first = from;
        }
        self.pages.resize(self.pages.len().max((to - self.first) as usize), false);
        let mut l: Vec<(u64, u64)> = vec![];
        for i in from..to {
            if !std::mem::replace(&mut self.pages[(i - self.first) as usize], true) {
                match l.last_mut() {
                    Some(r) if r.1 == i => r.1 += 1,
                    _ => l.push((i, i + 1)),
                }
            }
        }
        l
    }
    fn has(&self, from: u64, to: u64) -> bool {
        from >= self.first && self.pages.get((from - self.first) as usize..(to - self.first) as usize).is_some_and(|p| p.iter().all(|x| *x))
    }
    /// All of them, as runs.
    fn all(&self) -> Vec<(u64, u64)> {
        let mut l: Vec<(u64, u64)> = vec![];
        for i in self.pages.iter().zip(self.first..).filter(|p| *p.0).map(|p| p.1) {
            match l.last_mut() {
                Some(r) if r.1 == i => r.1 += 1,
                _ => l.push((i, i + 1)),
            }
        }
        l
    }
}

/// A segment of a package in the card's block: what of it is for the card's programs.
struct Segment {
    at: u64,
    size: u64,
    /// Meshes and other data: all of it, as it is read.
    data: Vec<(u64, u64)>,
    /// Textures' pixels, which become pictures, with materials' constants in between: these go once all the package's textures are known (`registered`).
    mixed: Vec<(u64, u64)>,
    /// What it uses. None: its place has gone back.
    claim: Mutex<Option<Claim>>,
    /// Its data has memory behind it (when the first of it was read).
    ready: OnceLock<()>,
    /// Whole pages of nothing but pixels, whose memory on the processor's side has gone back: they are pictures now (`gives_back`).
    emptied: OnceLock<Vec<(u64, u64)>>,
}
static SEGMENTS: Mutex<BTreeMap<u64, Arc<Segment>>> = Mutex::new(BTreeMap::new());
/// Those whose places the game has given back, and in which frame. Their memory goes when something else is read, by the thread that read it (that has to
/// wait for the card), but not before every frame that may still show them has been handed over.
static GONE: Mutex<Vec<(u64, Arc<Segment>)>> = Mutex::new(Vec::new());
const FRAMES: u64 = 5;
/// Kinds of a segment's contents that hold textures' pixels.
const PIXELS: [u8; 3] = [0x11, 0x12, 0x16];
/// Where pixels of the packages' textures lie: from, to.
static PIXELS_AT: Mutex<BTreeMap<u64, u64>> = Mutex::new(BTreeMap::new());
/// A texture of a package has been registered.
pub fn pixels(from: u64, to: u64) {
    // (Small ones go to the card like data: something reads one of them by its address.)
    if in_parts() && to - from >= 1 << 16 {
        let mut p = PIXELS_AT.lock().unwrap();
        let e = p.entry(from).or_insert(to);
        *e = (*e).max(to);
    }
}
static TELL_SEGMENTS: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| std::env::var("ISS_SEGMENTS").is_ok_and(|v| v == "1"));

/// A segment has got its place. (Its directory says what it holds, and where: size, place in the file, kind.)
/// # Safety
/// `s` is one of the engine's.
pub unsafe fn segment(s: *const u8) {
    // SAFETY: the engine's segment, its contents' directory.
    let (size, begin, at, l) = unsafe {
        let word = |o: usize| (s.add(o) as *const u32).read_unaligned();
        let long = |o: usize| (s.add(o) as *const u64).read_unaligned();
        let (l, n) = (long(0x18) as *const [u32; 3], word(0x20) as usize);
        (word(4) as u64, word(8), long(0x10), if l.is_null() { vec![] } else { (0..n).map(|i| l.add(i).read_unaligned()).collect() })
    };
    let (from, to) = block();
    if size == 0 || at < from || at + size > to {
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
    // (None should be left here: the game gave their places back, or it couldn't give this one out.)
    let old: Vec<u64> = all.range(..at + size).rev().take_while(|x| *x.0 + (64 << 20) > at).filter(|x| x.0 + x.1.size > at).map(|x| *x.0).collect();
    for s in old.iter().filter_map(|a| Some((a, all.remove(a)?))) {
        say!("a segment at {:#x}+{:#x} was never given back, and another takes its place at {at:#x}+{size:#x}", s.0, s.1.size);
        GONE.lock().unwrap().push((core().frames_so_far(), s.1));
    }
    lies(at, at + size);
    forget_files(at, at + size);
    all.insert(at, Arc::new(Segment { at, size, data, mixed, claim: Mutex::new(Some(Claim::default())), ready: OnceLock::new(), emptied: OnceLock::new() }));
}
/// The game gives a segment's place back. (Before anybody else can have it.)
pub fn gone(at: u64) {
    let s = SEGMENTS.lock().unwrap().remove(&at);
    if let Some(s) = s {
        forget_files(s.at, s.at + s.size);
        GONE.lock().unwrap().push((core().frames_so_far(), s));
    }
}
/// All of a package is registered: what of its mixed parts isn't pixels goes to the card. (Its memory stays as it is until `pictures::unpacked` returns.)
/// # Safety
/// `package` is one of the engine's.
pub unsafe fn registered(package: usize) {
    if !in_parts() {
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
        super::pictures::later(Box::new(move || {
            for s in &l {
                let keep = s.rest();
                s.gives_back(keep);
            }
        }));
    }
}

// --- Pixels that are pictures by now ------------------------------------------------------------------------------------------------------

// Nine tenths of what the packages put into the card's block are textures' pixels: a gigabyte in the city that lay there twice, as pictures on the card and as
// it was read. So whole pages of nothing but pixels go back as soon as all of a package's textures are pictures. What lies between them (programs, materials'
// constants, small textures) and the meshes stay: the engine and the port read them later. The engine reads some pixels again, too: it copies textures out of
// packages into arrays of its own. Then those pages come out of the file once more (`again`). (After the owner's SOTC port, whose textures go the same way.
// `ISS_PIXELS_STAY=1`: they stay as long as the package does, to compare; `check`: before they go they are held against the file.)
static STAY: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| std::env::var("ISS_PIXELS_STAY").unwrap_or_default());
fn goes_back() -> bool {
    in_parts() && *STAY != "1" && SIDE.lock().unwrap().is_some()
}
/// A stretch without others of whole pages in it (in order, and none of them reaching out of it).
fn without(from: u64, to: u64, l: &[(u64, u64)]) -> Vec<(u64, u64)> {
    let mut at = from;
    let mut r = vec![];
    for &(a, b) in l.iter().chain([&(to, to)]) {
        if a > at {
            r.push((at, a));
        }
        at = b;
    }
    r
}
/// The whole pages in a stretch that nothing of these lies on, as runs.
fn free_pages(from: u64, to: u64, keep: &[(u64, u64)]) -> Vec<(u64, u64)> {
    let mut keep: Vec<(u64, u64)> = keep.iter().map(|r| (r.0 / SIDE_PAGE * SIDE_PAGE, r.1.next_multiple_of(SIDE_PAGE))).collect();
    keep.sort_unstable();
    let (mut at, end) = (from.next_multiple_of(SIDE_PAGE), to / SIDE_PAGE * SIDE_PAGE);
    let mut r = vec![];
    for (a, b) in keep.into_iter().chain([(end, end)]) {
        let a = a.min(end);
        if a > at {
            r.push((at, a));
        }
        at = at.max(b);
    }
    r
}
/// What reads a stretch of a file: where to, from where in it.
type Source = Arc<dyn Fn(&mut [u8], u64) -> bool + Send + Sync>;
/// Which files the packages' stretches came from: by address how long, where in the file, the file.
static CAME: Mutex<BTreeMap<u64, (u64, u64, Source)>> = Mutex::new(BTreeMap::new());
/// The engine reads its files in pieces of a megabyte.
const PIECE: u64 = 1 << 20;
/// A piece of a file was read to a place.
pub fn came(at: u64, n: u64, from: u64, read: impl Fn(&mut [u8], u64) -> bool + Send + Sync + 'static) {
    let (a, b) = block();
    if n > 0 && at >= a && at < b && goes_back() {
        CAME.lock().unwrap().insert(at, (n, from, Arc::new(read)));
    }
}
fn came_there(from: u64, to: u64) -> Vec<(u64, u64, u64, Source)> {
    let c = CAME.lock().unwrap();
    c.range(from.saturating_sub(PIECE)..to).filter(|x| x.0 + x.1.0 > from).map(|(a, x)| (*a, x.0, x.1, x.2.clone())).collect()
}
/// Nothing that came from files lies there any more.
fn forget_files(from: u64, to: u64) {
    let l = came_there(from, to);
    let mut c = CAME.lock().unwrap();
    l.iter().for_each(|x| _ = c.remove(&x.0));
}
/// Reads what the files have for a stretch of the block into `to`. False: not all of it came from files that can still be read.
fn from_files(at: u64, to: &mut [u8]) -> bool {
    let end = at + to.len() as u64;
    let mut have = 0;
    for (a, n, from, read) in came_there(at, end) {
        let (b, e) = (a.max(at), (a + n).min(end));
        have += if read(&mut to[(b - at) as usize..(e - at) as usize], from + b - a) { e - b } else { 0 };
    }
    have == end - at
}
/// Pages that are to go: since when, of which segment. (The engine copies out of a package what it wants of it right after it came; until then they stay.)
static SOON: Mutex<VecDeque<(std::time::Instant, Arc<Segment>, Vec<(u64, u64)>)>> = Mutex::new(VecDeque::new());
const STAYS: std::time::Duration = std::time::Duration::from_millis(1500);
fn soon() {
    loop {
        let (s, l) = {
            let mut q = SOON.lock().unwrap();
            let Some(x) = q.pop_front_if(|x| x.0.elapsed() >= STAYS) else { return };
            (x.1, x.2)
        };
        // (While the segment is in its place: what has left it gives all of it back at once, `make_ready`.)
        let all = SEGMENTS.lock().unwrap();
        if all.get(&s.at).is_some_and(|x| Arc::ptr_eq(x, &s)) && s.emptied.set(l.clone()).is_ok() {
            l.into_iter().for_each(|(a, b)| left(a, b));
        }
    }
}
/// Bytes read again since this was last asked.
static AGAIN: AtomicU64 = AtomicU64::new(0);
/// Sees to it that a package's pixels lie there again, wherever they had gone back. The answer: the pages that came again; `left_again` once they were read, or
/// once somebody was asked to.
#[must_use]
pub fn again(from: u64, to: u64) -> Vec<(u64, u64)> {
    let s = SEGMENTS.lock().unwrap().range(..=from).next_back().filter(|s| from < s.0 + s.1.size).map(|s| s.1.clone());
    let Some(l) = s.as_ref().and_then(|s| s.emptied.get()) else { return vec![] };
    let l: Vec<(u64, u64)> = l.iter().filter(|r| r.0 < to && r.1 > from).map(|r| (r.0.max(from / SIDE_PAGE * SIDE_PAGE), r.1.min(to.next_multiple_of(SIDE_PAGE)))).collect();
    // (Pages that haven't gone yet are whole. Whoever finds one that is just coming waits until it is.)
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    let _one = ONE_AT_A_TIME.lock().unwrap();
    for (a, b) in l.iter().flat_map(|r| lies(r.0, r.1)) {
        // SAFETY: memory that is there now, and nobody else's yet.
        if !from_files(a, unsafe { std::slice::from_raw_parts_mut(a as *mut u8, (b - a) as usize) }) {
            say!("{} KB of a package's pixels at {a:#x} can't be read again", (b - a) >> 10);
        }
        AGAIN.fetch_add(b - a, Relaxed);
    }
    l
}
/// They may go again, once no helper can be at them any more (`tidy`).
pub fn left_again(l: Vec<(u64, u64)>) {
    l.into_iter().for_each(|(a, b)| left(a, b));
}
/// Whether pixels there have gone back, their package still in its place. (Nothing new can have come there then.)
pub fn went_back(at: u64) -> bool {
    let s = SEGMENTS.lock().unwrap();
    s.range(..=at).next_back().is_some_and(|s| s.1.emptied.get().is_some_and(|l| l.iter().any(|r| r.0 <= at && at < r.1 || r.0 >= at && r.0 - at < SIDE_PAGE)))
}
impl Segment {
    /// Sees to it that these stretches have memory as long as the segment is there. False: it is gone, or there is no memory.
    fn claims(&self, l: &[(u64, u64)], at_once: bool) -> bool {
        let Some((p, base)) = behind() else { return true };
        let mut c = self.claim.lock().unwrap();
        let Some(c) = c.as_mut() else { return false };
        let page = p.page();
        let new: Vec<(u64, u64)> = l.iter().filter(|r| r.1 > r.0).flat_map(|r| c.more((r.0 - base) / page, (r.1 - base).div_ceil(page))).map(|r| (r.0 * page, r.1 * page)).collect();
        if new.is_empty() {
            return true;
        }
        back(&new, at_once).inspect_err(|e| say!("the card has no memory for {} KB of the game's data: {e}", kilobytes(&new))).is_ok()
    }
    fn has(&self, from: u64, to: u64) -> bool {
        let Some((p, base)) = behind() else { return true };
        self.claim.lock().unwrap().as_ref().is_some_and(|c| c.has((from - base) / p.page(), (to - base).div_ceil(p.page())))
    }
    fn make_ready(&self) {
        self.ready.get_or_init(|| {
            // (First what went makes room.)
            let now = core().frames_so_far();
            let old: Vec<_> = GONE.lock().unwrap().extract_if(.., |g| g.0 + FRAMES <= now).collect();
            let page = behind().map_or(1, |b| b.0.page());
            let l: Vec<(u64, u64)> = old.iter().filter_map(|s| s.1.claim.lock().unwrap().take()).flat_map(|c| c.all()).map(|r| (r.0 * page, r.1 * page)).collect();
            let_go(&l);
            for (_, s) in &old {
                without(s.at, s.at + s.size, s.emptied.get().map_or(&[], |l| l)).into_iter().for_each(|(a, b)| left(a, b));
            }
            self.claims(&self.data, false);
        });
    }
    /// Whole pages of its textures' pixels give their memory on the processor's side back. `keep`: what lies between the textures.
    fn gives_back(self: &Arc<Self>, keep: Vec<(u64, u64)>) {
        if !goes_back() {
            return;
        }
        let keep: Vec<(u64, u64)> = keep.into_iter().chain(self.data.iter().copied()).collect();
        let l = free_pages(self.at, self.at + self.size, &keep);
        if *STAY == "check" {
            static SAID: AtomicU64 = AtomicU64::new(0);
            for &(a, b) in &l {
                // SAFETY: the segment's memory, still there.
                let is = unsafe { std::slice::from_raw_parts(a as *const u8, (b - a) as usize) };
                let mut has = vec![0; is.len()];
                let all = from_files(a, &mut has);
                if let Some(first) = is.iter().zip(&has).position(|(x, y)| x != y).or((!all).then_some(0))
                    && SAID.fetch_add(1, Relaxed) < 20
                {
                    say!("pixels at {a:#x}+{:#x} aren't the file's: from +{first:#x} on{}", b - a, if all { "" } else { ", and not all of them can be read again" });
                }
            }
        }
        SOON.lock().unwrap().push_back((std::time::Instant::now(), self.clone(), l));
    }
    /// Between its textures' pixels: whatever isn't empty.
    fn rest(&self) -> Vec<(u64, u64)> {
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
        if self.claims(&l, false) {
            // SAFETY: as above.
            l.iter().for_each(|r| send(r.0, unsafe { std::slice::from_raw_parts(r.0 as *const u8, (r.1 - r.0) as usize) }));
        }
        l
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

// --- What is written there ----------------------------------------------------------------------------------------------------------------

/// The card is about to write there: into what the game took for that, into a package, or into the room behind one in its slot, where it unpacks
/// meshes. (Asked by all threads that make commands, for every such step of every frame.)
pub fn written(from: u64, to: u64) {
    if !in_parts() || to <= from || PIECES.lock().unwrap().range(..=from).next_back().is_some_and(|p| to <= *p.1) {
        return;
    }
    let owner = SEGMENTS.lock().unwrap().range(..=from).next_back().map(|s| (*s.0, s.1.clone()));
    static SAID: AtomicU64 = AtomicU64::new(0);
    let Some((at, s)) = owner else {
        if SAID.fetch_add(1, Relaxed) < 5 {
            say!("a program writes {} KB at {from:#x}, where nothing lies", (to - from) >> 10);
        }
        return;
    };
    if s.has(from, to) {
        return;
    }
    if to - from > 64 << 20 || from > at + s.size + (64 << 20) {
        if SAID.fetch_add(1, Relaxed) < 5 {
            say!("a program may write {} KB from {from:#x} on, {} KB behind a segment at {at:#x}+{:#x}: that isn't meant", (to - from) >> 10, (from - at) >> 10, s.size);
        }
        return;
    }
    s.claims(&[(from, to)], true);
}

/// The processor has written there: what of it belongs to the card's block is sent before the next work.
///
/// # Safety
/// That memory is readable, and nobody writes to it meanwhile.
pub unsafe fn told(at: u64, n: u64) {
    let (from, to) = block();
    if n == 0 || at < from || at + n > to {
        return;
    }
    // SAFETY: the caller's word.
    let go = |a: u64, b: u64| send(a, unsafe { std::slice::from_raw_parts(a as *const u8, (b - a) as usize) });
    if !in_parts() {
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
pub fn send(at: u64, data: &[u8]) {
    if let Err(e) = core().arena.put(at, data) {
        say!("{} KB can't be sent to the card: {e}", data.len() >> 10);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn memory_where_something_lies() {
        let p = SIDE_PAGE;
        let mut s = Side { from: 10 * p, users: vec![0; 8] };
        assert_eq!(s.counted(10 * p + 5, 12 * p + 1, true), [(10 * p, 13 * p)]);
        // (Its neighbour shares a page with it.)
        assert_eq!(s.counted(12 * p + 1, 14 * p, true), [(13 * p, 14 * p)]);
        assert_eq!(s.counted(10 * p + 5, 12 * p + 1, false), [(10 * p, 12 * p)]);
        assert_eq!(s.counted(12 * p + 1, 14 * p, false), [(12 * p, 14 * p)]);
        assert_eq!(s.counted(16 * p, 30 * p, true), [(16 * p, 18 * p)]);
    }

    #[test]
    fn pages_of_nothing_but_pixels() {
        let p = SIDE_PAGE;
        // From the middle of page 1 to the middle of page 20; constants at the end of page 4 and in 9 to 11, one of them over a border.
        let keep = [(9 * p + 5, 11 * p + 1), (5 * p - 1, 5 * p)];
        let l = free_pages(p + 7, 20 * p + 9, &keep);
        assert_eq!(l, [(2 * p, 4 * p), (5 * p, 9 * p), (12 * p, 20 * p)]);
        assert_eq!(without(p + 7, 20 * p + 9, &l), [(p + 7, 2 * p), (4 * p, 5 * p), (9 * p, 12 * p), (20 * p, 20 * p + 9)]);
        assert_eq!(without(p, 3 * p, &[]), [(p, 3 * p)]);
        assert_eq!(free_pages(p + 1, 2 * p - 1, &[]), []);
        // Every page is counted once, whatever goes first.
        let mut s = Side { from: 0, users: vec![0; 32] };
        s.counted(p + 7, 20 * p + 9, true);
        let gone: Vec<_> = l.iter().chain(&without(p + 7, 20 * p + 9, &l)).flat_map(|r| s.counted(r.0, r.1, false)).collect();
        assert!(s.users.iter().all(|n| *n == 0));
        assert_eq!(gone.iter().map(|r| r.1 - r.0).sum::<u64>(), 20 * p);
    }

    #[test]
    fn each_page_is_claimed_once() {
        let mut c = Claim::default();
        assert!(!c.has(5, 6));
        assert_eq!(c.more(10, 14), [(10, 14)]);
        assert_eq!(c.more(12, 20), [(14, 20)]);
        assert_eq!(c.more(12, 20), []);
        // In front of all it had, and with a hole.
        assert_eq!(c.more(4, 6), [(4, 6)]);
        assert_eq!(c.more(3, 22), [(3, 4), (6, 10), (20, 22)]);
        assert!(c.has(3, 22) && !c.has(3, 23) && !c.has(2, 5));
        assert_eq!(c.more(30, 31), [(30, 31)]);
        assert_eq!(c.all(), [(3, 22), (30, 31)]);
    }

    #[test]
    fn what_isnt_empty_goes_together() {
        let mut b = vec![0u8; 0x8000];
        b[0x100] = 1;
        b[0x1000] = 1;
        b[0x7f00] = 1;
        let mut l = vec![];
        filled(0x10000, &b, &mut l);
        assert_eq!(l, [(0x10100, 0x11100), (0x17f00, 0x18000)]);
    }
}
