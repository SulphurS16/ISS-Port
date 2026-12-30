//! The game's textures and targets as pictures of the card's. A description (T#) says where the console's pixels lie and how; ours
//! keeps the number of the native picture in its last word, where programs read it, and in the word before a check of the rest, so
//! that a description the engine changed is looked at again.
//!
//! Where they come from:
//! - the files: the engine registers each texture of a package once its pixels are there, and takes it out again (`arrived`, `left`);
//! - the engine's targets, all described in one function (`make_targets`); each becomes a picture when it is first drawn to or read;
//! - the rest is made while running (movies, arrays other textures are copied into, small ones): each gets its address through one
//!   function of the library (`placed`). It becomes a picture when it is first used, with the pixels of that moment if it is read,
//!   and again whenever it is given an address anew.

use super::{core, size};
use crate::say;
use gnm::gpu::Format;
use gnm::sharp;
use gnm::textures::{Texture, Use, layers_of, levels_of, slices_of};
use gnm::tiling::MipLevel;
use gnm::Context;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::{AcqRel, Acquire, Relaxed}};
use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};

struct Known {
    id: u32,
    t: sharp::Texture,
    levels: Vec<MipLevel>,
    /// Bytes from its address on.
    size: u64,
    use_: Use,
    /// Its pixels in the game's memory are others now.
    stale: bool,
    /// One of the engine's targets: its pixels never come from the game's memory.
    target: bool,
    /// The console keeps red and blue the other way round in it, and its description says so. Ours is as programs write it.
    exchanged: bool,
    /// Other ways of looking at it.
    looks: Vec<(sharp::Texture, u32)>,
}
impl Known {
    fn new(id: u32, t: sharp::Texture, use_: Use) -> Known {
        let levels = levels_of(&t);
        let size = end(&t, &levels);
        Known { id, t, levels, size, use_, stale: false, target: false, exchanged: false, looks: Vec::new() }
    }
    /// Which of its levels begins at this place, and at which layer.
    fn place(&self, off: u64) -> Option<(u32, u32)> {
        self.levels.iter().enumerate().find_map(|(i, m)| {
            let k = off.checked_sub(m.offset)?;
            (k % m.slice_bytes == 0 && k / m.slice_bytes < slices_of(&self.t, i as u32) as u64).then_some((i as u32, (k / m.slice_bytes) as u32))
        })
    }
    /// The slices that bytes from `first` to `last` of it belong to: level, layer.
    fn slices(&self, first: u64, last: u64) -> Vec<(u32, u32)> {
        let of = |(mip, m): (usize, &MipLevel)| {
            let (x, y) = (first.max(m.offset), last.min(m.offset + m.slice_bytes * slices_of(&self.t, mip as u32) as u64));
            let l = if x < y { (x - m.offset) / m.slice_bytes..(y - m.offset).div_ceil(m.slice_bytes) } else { 0..0 };
            l.map(move |s| (mip as u32, s as u32))
        };
        self.levels.iter().enumerate().flat_map(of).collect()
    }
    /// A description of it as ours has to be looked at.
    fn ours(&self, mut t: sharp::Texture) -> sharp::Texture {
        if self.exchanged {
            t.order = exchange(t.order);
        }
        t
    }
    fn size_of(&self, mip: u32) -> (u32, u32) {
        ((self.t.width >> mip).max(1), (self.t.height >> mip).max(1))
    }
    /// Programs write to it or it is drawn to: the console's memory knows nothing of what it shows.
    fn native(&self) -> bool {
        self.use_ != Use::File
    }
}
/// Red for blue and blue for red.
fn exchange(order: [u8; 4]) -> [u8; 4] {
    order.map(|o| match o {
        4 => 6,
        6 => 4,
        o => o,
    })
}
/// The bytes of all levels.
fn end(t: &sharp::Texture, l: &[MipLevel]) -> u64 {
    l.iter().enumerate().map(|(i, m)| m.offset + m.slice_bytes * slices_of(t, i as u32) as u64).max().unwrap_or(0)
}

/// A target the engine has described that nothing has drawn to or read yet: no picture so far. (It describes some it never uses, and all of them
/// again for another size.)
struct Described {
    /// What it will be known as. (No picture's number yet.)
    k: Known,
    stencil: Option<sharp::Texture>,
}

#[derive(Default)]
struct All {
    /// By address; the latest of a place last.
    known: BTreeMap<u64, Vec<Known>>,
    /// Where pictures begin, by how large they are (up to 2, 4, 8... bytes): whoever asks what reaches a place only looks as far back as each size can reach. (All of them had to go through
    /// what lies as far back as the largest is long, thousands of textures, several times for each new one: 40 ms of the main thread's for one part of the city, 2026-12-25.) One that is no
    /// more stays until somebody comes by.
    starts: Vec<BTreeSet<u64>>,
    described: BTreeMap<u64, Vec<Described>>,
    /// No picture is larger than this (bytes), which bounds how far back one can begin: in the game's memory, and among the targets' names.
    largest: [u64; 2],
    /// Descriptions seen before, by address: their first six words and the number programs need.
    seen: BTreeMap<u64, Vec<([u32; 6], u32)>>,
    /// Descriptions made while running, by address, whose pictures may not be there yet.
    placed: BTreeMap<u64, sharp::Texture>,
    /// Slices of pictures the engine copied others into, in the game's memory: they go to the card before the frame does.
    touched: BTreeMap<u32, BTreeSet<(u32, u32)>>,
    /// The same where nobody has looked at the picture yet: from, to (`behind::gathers`).
    early: Vec<(u64, u64)>,
    samplers: HashMap<[u32; 4], u32>,
}
static ALL: Mutex<Option<All>> = Mutex::new(None);
fn all() -> MutexGuard<'static, Option<All>> {
    let mut g = ALL.lock().unwrap_or_else(|e| e.into_inner());
    g.get_or_insert_default();
    g
}
/// Textures taken out of the game's memory, and those that couldn't be; bytes of pixels sent to the card.
pub static TAKEN: AtomicU32 = AtomicU32::new(0);

/// Textures of the files are unpacked by helpers, not by whoever names them first (the game's main thread, mostly): their
/// number is given at once, their pixels follow before the next lists that may use them (`unpacked`). `ISS_UNPACK_AHEAD=0`: on
/// the spot, to compare.
struct Unpacking {
    jobs: VecDeque<Job>,
    /// Handed over and not done yet.
    open: usize,
}
enum Job {
    /// (And how many bytes.)
    Pixels(u32, sharp::Texture, &'static str, u64),
    /// Something else of a package's that has to be on the card before it is used (`later`).
    Other(Box<dyn FnOnce() + Send>),
    /// What nobody waits for (`sometime`).
    Idle(Box<dyn FnOnce() + Send>),
}
/// Bytes of pixels that helpers still have to unpack.
static BACKLOG: AtomicU64 = AtomicU64::new(0);
pub fn backlog() -> u64 {
    BACKLOG.load(Relaxed)
}
static UNPACKING: Mutex<Unpacking> = Mutex::new(Unpacking { jobs: VecDeque::new(), open: 0 });
/// Wakes a helper for new work (one for each piece, and only if one sleeps: a part of the city brings a thousand textures), and those waiting for all of it to be done.
static MORE: Condvar = Condvar::new();
static UNPACKED: Condvar = Condvar::new();
const HELPERS: usize = 4;
/// Textures the helpers unpacked, and microseconds others waited for them, since this was last asked.
pub static UNPACK_COUNTS: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
/// The second since the start.
pub static UNPACK_WAITED: AtomicU64 = AtomicU64::new(0);
fn unpack_ahead() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| !std::env::var("ISS_UNPACK_AHEAD").is_ok_and(|v| v == "0"))
}
/// A texture's pixels to unpack and send.
///
/// # Safety
/// Its memory stays readable until `unpacked` returns (the game gives a package's memory back only after its textures left,
/// and `left` waits for that).
unsafe fn unpack_later(id: u32, t: sharp::Texture, why: &'static str) {
    if !unpack_ahead() {
        // SAFETY: the caller's word.
        unsafe { send(id, &t, why) };
        return;
    }
    let bytes = end(&t, &levels_of(&t));
    BACKLOG.fetch_add(bytes, Relaxed);
    hand_over(Job::Pixels(id, t, why, bytes));
}
fn hand_over(j: Job) {
    static START: std::sync::Once = std::sync::Once::new();
    START.call_once(|| {
        for i in 0..HELPERS {
            let _ = std::thread::Builder::new().name(format!("unpack{i}")).spawn(|| {
                sys::cores::mine(sys::cores::Side::Away);
                unpacking()
            });
        }
    });
    let mut u = UNPACKING.lock().unwrap_or_else(|e| e.into_inner());
    u.open += !matches!(j, Job::Idle(_)) as usize;
    // (What somebody waits for comes before what nobody does.)
    match j {
        Job::Idle(_) => u.jobs.push_back(j),
        _ => {
            let at = u.jobs.iter().position(|x| matches!(x, Job::Idle(_))).unwrap_or(u.jobs.len());
            u.jobs.insert(at, j);
        }
    }
    drop(u);
    MORE.notify_one();
}
/// Has a helper do something with a package's memory; no list goes to the card before it is done, and the memory stays until then (as for textures).
pub fn later(f: Box<dyn FnOnce() + Send>) {
    OTHERS.fetch_add(1, AcqRel);
    hand_over(Job::Other(f));
}
/// Has a helper do something nobody waits for, once there is nothing else to do. (What left the city gave its memory back this way as `later` until 2026-12-28, some hundred megabytes at once, and the next
/// frame waited until that was through: up to 38 ms.)
pub fn sometime(f: Box<dyn FnOnce() + Send>) {
    hand_over(Job::Idle(f));
}
static OTHERS: AtomicU32 = AtomicU32::new(0);
/// Whether some of that is still to be done.
pub fn more_to_come() -> bool {
    OTHERS.load(Acquire) > 0
}
fn unpacking() {
    loop {
        let job = {
            let mut u = UNPACKING.lock().unwrap_or_else(|e| e.into_inner());
            loop {
                if let Some(j) = u.jobs.pop_front() {
                    break j;
                }
                u = MORE.wait(u).unwrap_or_else(|e| e.into_inner());
            }
        };
        match job {
            Job::Pixels(id, t, why, bytes) => {
                let _s = sys::spans::span("unpacks", bytes >> 10);
                // SAFETY: `unpack_later`'s word.
                unsafe { send(id, &t, why) };
                UNPACK_COUNTS[0].fetch_add(1, Relaxed);
                BACKLOG.fetch_sub(bytes, Relaxed);
            }
            Job::Other(f) => {
                let _s = sys::spans::span("what a package brings", 0);
                f();
                OTHERS.fetch_sub(1, AcqRel);
            }
            Job::Idle(f) => {
                let _s = sys::spans::span("memory goes back", 0);
                f();
                continue;
            }
        }
        let mut u = UNPACKING.lock().unwrap_or_else(|e| e.into_inner());
        u.open -= 1;
        if u.open == 0 {
            UNPACKED.notify_all();
        }
    }
}
/// Waits until every texture handed to the helpers is unpacked and on its way to the card.
pub fn unpacked() {
    let mut u = UNPACKING.lock().unwrap_or_else(|e| e.into_inner());
    if u.open == 0 {
        return;
    }
    let t = std::time::Instant::now();
    while u.open > 0 {
        u = UNPACKED.wait(u).unwrap_or_else(|e| e.into_inner());
    }
    let us = t.elapsed().as_micros() as u64;
    UNPACK_COUNTS[1].fetch_add(us, Relaxed);
    UNPACK_WAITED.fetch_add(us, Relaxed);
}
pub static SENT: AtomicU64 = AtomicU64::new(0);
pub static LOST: AtomicU32 = AtomicU32::new(0);

/// Word 6 bit 24 is the library's own (it says the PS4 Pro's way of tiling is meant).
const THEIRS: u32 = 1 << 24;
/// How many targets' pictures were let go of so far. (A target of the same size may be made again at the same place: descriptions somewhere in the engine's memory
/// that are the same word for word would go on naming the picture that is no more. So a number given for a target counts until the next one goes.)
static GONE: AtomicU32 = AtomicU32::new(0);
fn check(w: &[u32; 8]) -> u32 {
    let target = w[0] >= (size::ALL_NAMES >> 8) as u32;
    let from = if target { 0x811c_9dc5u32 ^ GONE.load(Relaxed) } else { 0x811c_9dc5 };
    (w[..6].iter().fold(from, |h, v| (h ^ v).wrapping_mul(0x0100_0193).rotate_left(7)) | 1 << 31) & !THEIRS
}

fn lost(what: &str, t: &sharp::Texture, why: &str) {
    if LOST.fetch_add(1, Relaxed) < 40 {
        say!("{what} at {:#x} ({}x{}x{}, format {}/{}, tiling {}, {:?}) can't be had: {why}", t.address, t.width, t.height, t.depth, t.data, t.number, t.tiling, t.kind);
    }
}

/// Sends all pixels of a texture to the card.
///
/// # Safety
/// They lie in the game's memory where its description says.
unsafe fn send(id: u32, t: &sharp::Texture, why: &str) {
    crate::movies::taken(t.address, id);
    // (A second picture of a package's texture, made later: its pixels may have gone back.)
    let again = super::behind::again(t.address, t.address + end(t, &levels_of(t)));
    // SAFETY: the caller's word.
    let sent = unsafe { core().textures.upload(id, t.address as *const u8, 0..=t.last_mip) };
    super::behind::left_again(again);
    match sent {
        Ok(n) => {
            SENT.fetch_add(n, Relaxed);
            if n > 8 << 20 {
                static SAID: AtomicU32 = AtomicU32::new(0);
                if SAID.fetch_add(1, Relaxed) < 60 {
                    say!("{} MB of pixels, {why}: {}x{}x{} at {:#x}, format {}/{}, {} layers", n >> 20, t.width, t.height, t.depth, t.address, t.data, t.number, layers_of(t));
                }
            }
        }
        Err(e) => lost(why, t, &e),
    }
}

/// Texture formats of one family can stand for each other.
fn alike(a: &sharp::Texture, b: &sharp::Texture) -> bool {
    match (a.format(), b.format()) {
        (Some(x), Some(y)) => x == y || x.family() == y.family(),
        _ => false,
    }
}
/// Whether our idea of where a texture's levels lie is the library's.
fn verify(w: &[u32; 8], l: &[MipLevel], t: &sharp::Texture) {
    for (i, m) in l.iter().enumerate() {
        // (Of a deep one the library names all of a level at once.)
        let deep = t.kind == sharp::Kind::D3;
        let last = slices_of(t, i as u32) - 1;
        for k in [0, if deep { 0 } else { last }] {
            let (mut at, mut size) = (0u64, 0u64);
            let e = theirs::surface()(&mut at, &mut size, w, i as u32, k);
            let least = if deep { m.slice_bytes * (last + 1) as u64 } else { m.slice_bytes };
            if e != 0 || at != m.offset + m.slice_bytes * k as u64 || size != least {
                let l: Vec<(u64, u64)> = (0..l.len() as u32)
                    .map(|i| {
                        theirs::surface()(&mut at, &mut size, w, i, 0);
                        (at, size)
                    })
                    .collect();
                say!("level {i}, slice {k} of {t:?} doesn't lie at {:#x} ({:#x} bytes), {e}; the levels: {l:x?}", m.offset + m.slice_bytes * k as u64, m.slice_bytes);
                return;
            }
        }
    }
}
host::theirs! {
    surface: 0x7aadb0, fn(*mut u64, *mut u64, *const [u32; 8], u32, u32) -> i32;
}

impl All {
    /// The first place a picture can begin at that reaches as far as this one.
    fn least(&self, address: u64) -> u64 {
        address.saturating_sub(self.largest[size::is_name(address) as usize])
    }
    /// Where pictures begin that may reach into a part of the memory, from the last to the first.
    fn reaching(&mut self, from: u64, to: u64) -> Vec<u64> {
        let mut l = Vec::new();
        for (power, s) in self.starts.iter_mut().enumerate() {
            let first = from.saturating_sub((1 << power) - 1);
            let had = l.len();
            l.extend(s.range(first..to));
            for i in (had..l.len()).rev() {
                if !self.known.contains_key(&l[i]) {
                    s.remove(&l.swap_remove(i));
                }
            }
        }
        l.sort_unstable_by(|a, b| b.cmp(a));
        l.dedup();
        l
    }
    fn as_large_as(&mut self, k: &Known) {
        let l = &mut self.largest[size::is_name(k.t.address) as usize];
        *l = (*l).max(k.size);
    }
    /// Whatever the engine has described at an address without having used it yet becomes a picture now, if it fits.
    fn first_use(&mut self, address: u64, fits: impl Fn(&Known, u32, u32) -> bool) {
        let least = self.least(address);
        let found = self.described.range(least..=address).rev().find_map(|(base, l)| {
            let i = l.iter().rposition(|d| {
                let off = address - base;
                off < d.k.size && d.k.place(off).is_some_and(|p| fits(&d.k, p.0, p.1))
            })?;
            Some((*base, i))
        });
        // (Or its stencil, which lies at a place of its own.)
        let found = found.or_else(|| {
            let of = |s: &sharp::Texture| s.address == address && fits(&Known::new(0, *s, Use::Depth), 0, 0);
            self.described.iter().find_map(|(base, l)| Some((*base, l.iter().rposition(|d| d.stencil.as_ref().is_some_and(of))?)))
        });
        let Some((base, i)) = found else { return };
        let l = self.described.get_mut(&base).expect("found there");
        let d = l.remove(i);
        if l.is_empty() {
            self.described.remove(&base);
        }
        let (t, depth) = (d.k.t, d.k.use_ == Use::Depth);
        let Some(id) = self.make(if depth { "a depth target" } else { "a target" }, t, d.k.use_, d.stencil.is_some(), true) else { return };
        self.known.get_mut(&t.address).into_iter().flatten().filter(|k| k.id == id).for_each(|k| (k.target, k.exchanged) = (true, d.k.exchanged));
        if let Some(s) = d.stencil {
            // (Its stencil, seen as a texture of its own, is another look at the same picture, with a number of its own: the picture's own number
            // shows its depth.)
            match core().textures.view(&format!("a stencil {:x} {}x{}", s.address, s.width, s.height), id, s) {
                Ok(look) => self.keep(Known { target: true, ..Known::new(look, s, Use::Depth) }),
                Err(e) => lost("a stencil", &s, &e),
            }
        }
    }
    /// What lies at an address: the latest there that fits, and which of its levels and layers begins there.
    fn at(&mut self, address: u64, fits: impl Fn(&Known, u32, u32) -> bool) -> Option<(&mut Known, u32, u32)> {
        let of = |all: &Self, base: u64| {
            let off = address - base;
            all.known.get(&base)?.iter().enumerate().rev().find_map(|(i, k)| {
                if off >= k.size {
                    return None;
                }
                let (mip, layer) = k.place(off).filter(|p| fits(k, p.0, p.1))?;
                Some((base, i, mip, layer))
            })
        };
        // (Nearly always it begins there: a target of a pass, a texture as it is.)
        let found = of(self, address).or_else(|| self.reaching(address, address + 1).into_iter().find_map(|base| of(self, base)));
        let (base, i, mip, layer) = found?;
        Some((&mut self.known.get_mut(&base)?[i], mip, layer))
    }
    fn keep(&mut self, k: Known) {
        let power = k.size.max(1).next_power_of_two().trailing_zeros() as usize;
        if self.starts.len() <= power {
            self.starts.resize_with(power + 1, BTreeSet::new);
        }
        self.starts[power].insert(k.t.address);
        self.forget_seen(k.t.address, k.size);
        let l = self.known.entry(k.t.address).or_default();
        // (Another of the same kind at the same place takes the place of the one before.)
        l.retain(|o| {
            let same = (o.t.width, o.t.height) == (k.t.width, k.t.height) && alike(&o.t, &k.t) && (o.use_ == Use::Depth) == (k.use_ == Use::Depth) && o.id != k.id;
            if same {
                drop_picture(o);
            }
            !same
        });
        l.push(k);
    }
    /// Descriptions of a part of the memory are looked at anew.
    fn forget_seen(&mut self, from: u64, bytes: u64) {
        let gone: Vec<u64> = self.seen.range(from..from + bytes.max(1)).map(|x| *x.0).collect();
        gone.iter().for_each(|a| drop(self.seen.remove(a)));
    }
    /// What was made while running and lay in a part of the memory is no more: it has another description now.
    fn forget_placed(&mut self, from: u64, bytes: u64, but: &sharp::Texture) {
        self.forget_where(from, bytes, |a, k| !k.target && a + k.size > from && k.t != *but);
        let gone: Vec<u64> = self.placed.range(from..from + bytes).filter(|x| x.1 != but).map(|x| *x.0).collect();
        for a in gone {
            self.placed.remove(&a);
        }
        self.forget_seen(from, bytes);
    }
    /// Pictures of files' textures that began there are no more.
    fn forget_files(&mut self, from: u64, bytes: u64) {
        self.forget_where(from, bytes, |a, k| !k.native() && a + k.size > from);
        self.forget_seen(from, bytes);
    }
    /// Those that may reach into a part of the memory are no more, where `gone` says so of the place they begin at and them.
    fn forget_where(&mut self, from: u64, bytes: u64, gone: impl Fn(u64, &Known) -> bool) {
        for a in self.reaching(from, from + bytes) {
            let Some(l) = self.known.get_mut(&a) else { continue };
            l.retain(|k| {
                let gone = gone(a, k);
                if gone {
                    drop_picture(k);
                }
                !gone
            });
            if l.is_empty() {
                self.known.remove(&a);
            }
        }
    }

    /// Makes a picture of a description; `whole`: others are copied into it, or it is drawn.
    fn make(&mut self, name: &str, t: sharp::Texture, use_: Use, stencil: bool, whole: bool) -> Option<u32> {
        let name = format!("{name} {:x} {}x{}", t.address, t.width, t.height);
        match core().textures.make(&name, t, layers_of(&t), use_, stencil, false, whole) {
            Ok(id) => {
                self.keep(Known::new(id, t, use_));
                Some(id)
            }
            Err(e) => {
                lost(&name, &t, &e);
                None
            }
        }
    }

    /// The number programs need for a description; 0: nothing to be seen.
    fn number(&mut self, w: &[u32; 8], written: bool) -> u32 {
        let t = sharp::Texture::read(w);
        if w[3] >> 28 < 8 || t.address == 0 || t.data == 0 {
            return 0;
        }
        let c = core();
        let least = sharp::Texture::least_mip(w).min(t.last_mip);
        // A picture that is known: as it is, or a look at some of its levels, layers, or with another format.
        let fits = |k: &Known, mip: u32, _: u32| k.size_of(mip) == (t.width, t.height) && (alike(&k.t, &t) || k.use_ == Use::Depth);
        if self.at(t.address, fits).is_none() {
            self.first_use(t.address, fits);
        }
        if let Some((k, mip, layer)) = self.at(t.address, fits) {
            if k.stale {
                k.stale = false;
                // (What is on its way for it may not come after what is sent now.)
                unpacked();
                // (Of a package that is on the card whole nothing new can have come: it stays as it is.)
                if super::behind::went_back(k.t.address) {
                    return self.number(w, written);
                }
                // SAFETY: it was read from there before.
                unsafe { send(k.id, &k.t, "new ones of a texture") };
                let id = k.id;
                self.touched.remove(&id);
                return self.number(w, written);
            }
            let t = k.ours(t);
            if (mip, layer) == (0, 0) && k.t == t {
                return c.textures.number_for(k.id) + least;
            }
            let mut v = t;
            (v.first_mip, v.last_mip) = (v.first_mip + mip, (v.last_mip + mip).min(k.t.last_mip));
            (v.first_layer, v.last_layer) = (v.first_layer + layer, v.last_layer + layer);
            // (Programs add the description's own first level.)
            let n = match k.looks.iter().find(|x| x.0 == v) {
                Some(x) => c.textures.number_for(x.1),
                None => match c.textures.view("a look", k.id, v) {
                    Ok(id) => {
                        k.looks.push((v, id));
                        c.textures.number_for(id)
                    }
                    Err(e) => {
                        lost("a look", &t, &e);
                        return 0;
                    }
                },
            };
            return n + mip + least;
        }
        let l = levels_of(&t);
        let size = end(&t, &l);
        if l.is_empty() || size == 0 || c.space.find(t.address).is_none() || c.space.find(t.address + size - 1).is_none() {
            lost("a texture", &t, "its pixels lie where nothing is");
            return 0;
        }
        if cfg!(debug_assertions) {
            verify(w, &l, &t);
        }
        let made = self.placed.contains_key(&t.address);
        let use_ = if written { Use::Written } else if made { Self::for_copies(&t) } else { Use::File };
        let Some(id) = self.make("a texture", t, use_, false, made || written) else { return 0 };
        if super::behind::is_gathered(t.address) {
            // (Only what was copied together so far.)
            let k = self.known.get(&t.address).and_then(|l| l.iter().find(|k| k.id == id));
            let (its, others): (Vec<_>, Vec<_>) = std::mem::take(&mut self.early).into_iter().partition(|e| e.0 >= t.address && e.0 < t.address + size);
            self.early = others;
            self.touched.entry(id).or_default().extend(its.iter().flat_map(|e| k.map(|k| k.slices(e.0 - t.address, e.1 - t.address)).unwrap_or_default()));
        } else if !written {
            // SAFETY: within the game's memory, looked up above; it stays until the texture leaves (`left`).
            unsafe { unpack_later(id, t, if made { "of a texture made while running" } else { "of a texture" }) };
            TAKEN.fetch_add(1, Relaxed);
        }
        c.textures.number_for(id) + least
    }
    /// What a texture made while running is for: others are copied into it, and some are drawn into.
    fn for_copies(t: &sharp::Texture) -> Use {
        if t.format().is_some_and(|f| f.is_block()) { Use::File } else { Use::Color }
    }
    /// The picture at an address for a copy: if only its description is known, it is made now.
    fn for_copy(&mut self, address: u64) -> Option<(u32, Use, u32, u32, u64)> {
        if self.at(address, |_, _, _| true).is_none() {
            self.first_use(address, |_, _, _| true);
        }
        if self.at(address, |_, _, _| true).is_none() {
            let (_, t) = self.placed.range(..=address).next_back()?;
            let t = *t;
            if address >= t.address + end(&t, &levels_of(&t)) {
                return None;
            }
            self.make("a texture to copy into", t, Self::for_copies(&t), false, true)?;
        }
        let (k, mip, layer) = self.at(address, |_, _, _| true)?;
        Some((k.id, k.use_, mip, layer, k.levels[mip as usize].slice_bytes))
    }
}
/// Gives a picture back, with all looks at it. (Helpers may still be unpacking its pixels, and its number may be given to the
/// next picture made: what is on its way is waited for first.)
fn drop_picture(k: &Known) {
    if k.target {
        GONE.fetch_add(1, Relaxed);
    }
    unpacked();
    k.looks.iter().for_each(|x| core().textures.drop(x.1));
    core().textures.drop(k.id);
}

/// Sees to it that a description names its picture.
///
/// # Safety
/// `t` is a T# of the game's.
pub unsafe fn texture(t: *mut [u32; 8], written: bool) {
    // SAFETY: the caller's word. (Another thread may do the same at the same time: it writes the same.)
    let w = unsafe { t.read_unaligned() };
    let c = check(&w);
    if w[6] & !THEIRS == c {
        return;
    }
    let key: [u32; 6] = w[..6].try_into().expect("six of eight");
    let address = sharp::Texture::read(&w).address;
    let mut g = all();
    let a = g.as_mut().expect("made above");
    let n = match a.seen.get(&address).and_then(|l| l.iter().find(|x| x.0 == key)) {
        Some(x) => x.1,
        None => {
            let n = a.number(&w, written);
            a.seen.entry(address).or_default().push((key, n));
            n
        }
    };
    // SAFETY: as above.
    unsafe {
        (t as *mut u32).add(7).write_unaligned(n);
        (t as *mut u32).add(6).write_unaligned(c | w[6] & THEIRS);
    }
}
/// Sees to it that a sampler's description names ours.
///
/// # Safety
/// `s` is an S# of the game's.
pub unsafe fn sampler(s: *mut [u32; 4]) {
    use gnm::shaders::{SAMPLER_MASK, SAMPLER_SHIFT};
    // SAFETY: the caller's word.
    let mut w = unsafe { s.read_unaligned() };
    let old = w[3] >> SAMPLER_SHIFT & SAMPLER_MASK;
    w[3] &= !(SAMPLER_MASK << SAMPLER_SHIFT);
    // (Each thread remembers what it asked for: a sampler keeps its number for good.)
    thread_local!(static SEEN: std::cell::RefCell<gnm::quick::Map<[u32; 4], u32>> = std::cell::RefCell::default());
    let n = SEEN.with_borrow_mut(|m| {
        *m.entry(w).or_insert_with(|| {
            let mut g = all();
            let a = g.as_mut().expect("made above");
            *a.samplers.entry(w).or_insert_with(|| {
                core().g.sampler(&sharp::sampler(&w)).unwrap_or_else(|e| {
                    say!("a sampler can't be had: {e}");
                    0
                })
            })
        })
    });
    if n != old {
        // SAFETY: as above.
        unsafe { (s as *mut u32).add(3).write_unaligned(w[3] | n << SAMPLER_SHIFT) };
    }
}

/// All samplers so far, as the console describes them, for test runs.
pub fn samplers() -> Vec<[u32; 4]> {
    let g = all();
    let mut l: Vec<[u32; 4]> = g.iter().flat_map(|a| a.samplers.keys().copied()).collect();
    l.sort_unstable();
    l
}

// ---------------------------------------------------------------------------
// Where they come from

/// A description has been given its address, by whomever.
///
/// # Safety
/// `t` is a T# of the game's.
pub unsafe fn placed(t: *mut [u32; 8]) {
    // SAFETY: the caller's word.
    unsafe {
        let p = t as *mut u32;
        p.add(6).write_unaligned(p.add(6).read_unaligned() & THEIRS);
        p.add(7).write_unaligned(0);
        let d = sharp::Texture::read(&t.read_unaligned());
        if d.address == 0 || d.data == 0 {
            return;
        }
        let mut g = all();
        let a = g.as_mut().expect("made above");
        let known = a.known.get(&d.address).is_some_and(|l| l.iter().any(|k| k.target && k.t == d));
        if known || a.described.get(&d.address).is_some_and(|l| l.iter().any(|x| x.k.t == d)) {
            return;
        }
        // (A film's picture that is on the card already: nothing there is new.)
        if a.known.get(&d.address).is_some_and(|l| l.iter().any(|k| !k.stale && k.t == d && crate::movies::has_got(d.address, k.id))) {
            return;
        }
        a.forget_placed(d.address, end(&d, &levels_of(&d)).max(1), &d);
        a.known.get_mut(&d.address).into_iter().flatten().filter(|k| !k.target).for_each(|k| k.stale = true);
        a.placed.insert(d.address, d);
    }
}
/// A texture of the files is whole and registered. `object`: the engine's, its description at 0x18.
///
/// # Safety
/// The engine's object.
pub unsafe fn arrived(object: usize) {
    // SAFETY: the caller's word.
    let w: [u32; 8] = unsafe { ((object + 0x18) as *const [u32; 8]).read_unaligned() };
    let t = sharp::Texture::read(&w);
    if t.address != 0 && w[3] >> 28 >= 8 {
        let mut g = all();
        let a = g.as_mut().expect("made above");
        a.placed.remove(&t.address);
        let bytes = end(&t, &levels_of(&t));
        a.forget_files(t.address, bytes);
        super::behind::pixels(t.address, t.address + bytes);
    }
    // SAFETY: as above.
    unsafe { texture((object + 0x18) as *mut _, false) };
}
/// A texture of the files is taken away: nothing names it any more.
///
/// # Safety
/// The engine's object.
pub unsafe fn left(object: usize) {
    // SAFETY: the caller's word.
    let w: [u32; 8] = unsafe { ((object + 0x18) as *const [u32; 8]).read_unaligned() };
    let t = sharp::Texture::read(&w);
    if t.address == 0 {
        return;
    }
    // (Its pixels may still be read by a helper; the game gives the memory back after this.)
    unpacked();
    let mut g = all();
    let a = g.as_mut().expect("made above");
    let Some(l) = a.known.get_mut(&t.address) else { return };
    l.retain(|k| {
        let gone = !k.native() && (k.t.width, k.t.height, k.t.data) == (t.width, t.height, t.data);
        if gone {
            drop_picture(k);
        }
        !gone
    });
    a.forget_seen(t.address, 1);
}

/// A copy of bytes the engine wants of the card, if it goes into a texture (it fills its arrays of textures that way, by slices or
/// by single tiles of them). False: it goes elsewhere.
pub fn copied(c: &mut Context, to: u64, from: u64, bytes: u32) -> bool {
    let mut g = all();
    let a = g.as_mut().expect("made above");
    let t = &core().textures;
    // What was drawn lies only with the card, and goes in whole slices.
    if let Some((s, m, l)) = a.at(from, |k, _, _| k.target).map(|(k, m, l)| (k.id, m, l)) {
        let Some((id, _, mip, layer, slice)) = a.for_copy(to) else { return false };
        if let (Some(to), Some(s)) = (t.get(id), t.get(s)) {
            c.copy_part(&to, (mip, layer), &s, (m, l), (bytes as u64).div_ceil(slice) as u32);
        }
        return true;
    }
    let bases = a.reaching(to, to + 1);
    let known = bases.iter().filter_map(|at| Some((*at, a.known.get(at)?))).flat_map(|(at, l)| l.iter().rev().map(move |k| (at, k))).find(|(at, k)| !k.target && to - at < k.size);
    match known {
        Some((at, k)) => {
            a.touched.entry(k.id).or_default().extend(k.slices(to - at, to - at + bytes as u64));
        }
        None if super::behind::is_gathered(to) => a.early.push((to, to + bytes as u64)),
        // (Nobody has looked at it yet: it becomes a picture with all that lies there then.)
        None => {
            let there = a.placed.range(..=to).next_back().is_some_and(|(at, d)| to - at < end(d, &levels_of(d)));
            if !there {
                return false;
            }
        }
    }
    super::behind::copied(to, bytes as u64);
    // SAFETY: the game's memory on both sides, the files' pixels there again for this if they had been given back, in the console's layout, which both have.
    let again = super::behind::again(from, from + bytes as u64);
    unsafe { std::ptr::copy(from as *const u8, to as *mut u8, bytes as usize) };
    super::behind::left_again(again);
    true
}
/// Sends what was copied into textures since the last frame. Before the frame's lists.
pub fn flush() {
    let mut g = all();
    let a = g.as_mut().expect("made above");
    if a.touched.is_empty() {
        return;
    }
    let touched = std::mem::take(&mut a.touched);
    for (at, k) in a.known.iter().flat_map(|(at, l)| l.iter().map(move |k| (*at, k))) {
        let Some(l) = touched.get(&k.id).filter(|_| !k.target) else { continue };
        let parts: Vec<_> = l.iter().map(|(mip, s)| (*mip, *s, (at + k.levels[*mip as usize].offset + k.levels[*mip as usize].slice_bytes * *s as u64) as *const u8)).collect();
        // SAFETY: within the texture's own memory.
        match unsafe { core().textures.upload_slices(k.id, &parts) } {
            Ok(n) => drop(SENT.fetch_add(n, Relaxed)),
            Err(e) => lost("slices of a texture", &k.t, &e),
        }
    }
    if a.early.is_empty() {
        super::behind::copied_sent();
    }
}

// ---------------------------------------------------------------------------
// Targets

/// One entry of the engine's set of targets: 0xd0 bytes from 0x28 on.
const FIRST: usize = 0x28;
const EACH: usize = 0xd0;
const TEXTURE: usize = 0x8c;
const STENCIL: usize = 0xac;
/// A depth target's 13 words. The second one's lowest bit: it has a stencil.
const DEPTH: usize = 0x4c;
const FLAGS: usize = 0xcc;
const COUNT: usize = 0x778;

/// Notes a set of targets the engine has just described: each becomes a picture with its first use.
///
/// # Safety
/// `set` is one of the engine's.
pub unsafe fn make_targets(set: usize) {
    // SAFETY: the engine's object, whole.
    let rd = |at: usize| unsafe { ((set + at) as *const u32).read_unaligned() };
    let mut g = all();
    let a = g.as_mut().expect("made above");
    for i in 0..rd(COUNT).min(8) as usize {
        let e = FIRST + i * EACH;
        let depth = rd(e + FLAGS) & 2 != 0;
        // (Only then does the engine describe one: else that part of the entry holds whatever lay there before, by chance another target's stencil. Until 2026-12-24
        // it was believed: with the scene at any other size the main picture's stencil was let go of for one that doesn't exist, and rain, which leaves out what
        // is marked in it, read nothing there, or whatever picture had its number next.)
        let stencil = (depth && rd(e + DEPTH + 4) & 1 != 0).then(|| sharp::Texture::read(&std::array::from_fn(|k| rd(e + STENCIL + k * 4))));
        let w: [u32; 8] = std::array::from_fn(|k| rd(e + TEXTURE + k * 4));
        let mut t = sharp::Texture::read(&w);
        // (CB_COLOR_INFO's order of channels: 1, blue first.)
        let exchanged = !depth && rd(e + 16) >> 11 & 3 == 1;
        if exchanged {
            t.order = exchange(t.order);
        }
        if let Some(l) = ANEW.lock().unwrap().as_mut() {
            l.push((t.address, (t.width, t.height)));
            l.extend(stencil.map(|s| (s.address, (s.width, s.height))));
        }
        let same = |k: &Known, m: u32, _: u32| m == 0 && (k.t.width, k.t.height) == (t.width, t.height) && (k.use_ == Use::Depth) == depth && k.native() && (depth || alike(&k.t, &t));
        if a.at(t.address, same).is_some_and(|x| x.0.t.address == t.address) {
            continue;
        }
        a.placed.remove(&t.address);
        let k = Known { target: true, exchanged, ..Known::new(u32::MAX, t, if depth { Use::Depth } else { Use::Color }) };
        a.as_large_as(&k);
        let l = a.described.entry(t.address).or_default();
        l.retain(|d| !same(&d.k, 0, 0));
        l.push(Described { k, stencil });
        // (Programs' descriptions of what lies there are looked at anew.)
        a.forget_seen(t.address, 1);
        if let Some(s) = stencil {
            a.forget_seen(s.address, 1);
        }
    }
}

/// All targets there are now, for test runs: where they lie, and their pictures.
pub fn targets() -> Vec<(u64, Arc<Texture>)> {
    let g = all();
    let l = g.iter().flat_map(|a| a.known.iter()).flat_map(|(at, l)| l.iter().filter(|k| k.target).map(|k| (*at, k.id)));
    l.filter_map(|(at, id)| Some((at, core().textures.get(id)?))).collect()
}

/// Whatever targets were described or drawn at a part of the addresses are no more.
pub fn forget_targets(from: u64, bytes: u64) {
    let mut g = all();
    let a = g.as_mut().expect("made above");
    let l: Vec<u64> = a.known.range(from..from + bytes).map(|x| *x.0).collect();
    l.iter().filter_map(|at| a.known.remove(at)).flatten().for_each(|k| drop_picture(&k));
    let l: Vec<u64> = a.described.range(from..from + bytes).map(|x| *x.0).collect();
    l.iter().for_each(|at| drop(a.described.remove(at)));
    a.forget_seen(from, bytes);
}

/// While all sets are described anew for other sizes: where the targets lie, and how large they are.
static ANEW: Mutex<Option<Vec<(u64, (u32, u32))>>> = Mutex::new(None);
pub fn anew() {
    *ANEW.lock().unwrap() = Some(Vec::new());
}
/// Every set is described: what lay at the same places in one of these sizes, the frame's until now, is no more. (Others are the map's and the like, which
/// go by themselves.)
pub fn only_the_new(old: &[(u32, u32)]) {
    let Some(l) = ANEW.lock().unwrap().take() else { return };
    let mut g = all();
    let a = g.as_mut().expect("made above");
    let gone = |at: u64, k: &Known| k.target && old.contains(&(k.t.width, k.t.height)) && !l.contains(&(at, (k.t.width, k.t.height)));
    let mut places: Vec<u64> = l.iter().map(|x| x.0).collect();
    places.sort_unstable();
    places.dedup();
    for at in places {
        let mut old: Vec<Known> = Vec::new();
        if let Some(l) = a.known.get_mut(&at) {
            old.extend(l.extract_if(.., |k| gone(at, k)));
        }
        if let Some(l) = a.described.get_mut(&at) {
            l.retain(|d| !gone(at, &d.k));
        }
        old.iter().for_each(drop_picture);
        a.forget_seen(at, 1);
    }
}

/// A colour target's picture, level, layers and format, by the console's 16 words for it.
pub fn color(w: &[u32; 16]) -> Option<(Arc<Texture>, u32, u32, u32, Format)> {
    let address = (w[0] as u64) << 8;
    let (width, height) = (w[15] & 0xffff, w[15] >> 16);
    // (Kinds of numbers are counted otherwise than in textures: sRGB is 6.)
    let number = match w[4] >> 8 & 7 {
        6 => 9,
        n => n as u8,
    };
    let f = sharp::format((w[4] >> 2 & 31) as u8, number)?;
    let mut g = all();
    let a = g.as_mut()?;
    let fits = |k: &Known, m: u32, _: u32| k.use_ == Use::Color && k.size_of(m) == (width, height) && k.t.format().is_some_and(|x| x == f || x.family() == f.family());
    let there = |a: &mut All| a.at(address, fits).map(|(k, m, l)| (k.id, m, l));
    let (id, mip, layer) = match there(a) {
        Some(x) => x,
        None => {
            a.first_use(address, fits);
            match there(a) {
                Some(x) => x,
                None => {
                    // (A level of one made while running, drawn to before anything else.)
                    a.for_copy(address)?;
                    there(a)?
                }
            }
        }
    };
    let t = core().textures.get(id)?;
    let n = t.image.desc.layers;
    let (first, last) = ((layer + (w[3] & 0x7ff)).min(n - 1), (layer + (w[3] >> 13 & 0x7ff)).min(n - 1));
    Some((t, mip, first, last.max(first) + 1 - first, f))
}
/// A depth target's, by its 13 words. (Of the size they say: the engine lays depth targets of several sizes over the same memory,
/// such as the frame's and the map's.)
pub fn depth(w: &[u32; 13]) -> Option<(Arc<Texture>, u32, u32, u32)> {
    let address = (w[4] as u64) << 8;
    // (Those made from a texture's description may say none.)
    let (width, height) = (w[12] & 0xffff, w[12] >> 16);
    let mut g = all();
    let a = g.as_mut()?;
    let fits = |k: &Known, m: u32, _: u32| k.use_ == Use::Depth && (w[12] == 0 || k.size_of(m) == (width, height));
    let there = |a: &mut All| a.at(address, fits).map(|(k, m, l)| (k.id, m, l));
    let (id, mip, layer) = match there(a) {
        Some(x) => x,
        None => {
            a.first_use(address, fits);
            there(a)?
        }
    };
    let t = core().textures.get(id)?;
    let n = t.image.desc.layers;
    let (first, last) = ((layer + (w[8] & 0x7ff)).min(n - 1), (layer + (w[8] >> 13 & 0x7ff)).min(n - 1));
    Some((t, mip, first, last.max(first) + 1 - first))
}
