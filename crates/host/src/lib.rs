//! Puts a PS4 program's code into memory so that it runs as it is: checked, at a place of its own, with its thread data where this
//! system has it, and with functions of ours in place of the system's and of some of its own. Which those are stands in tables; all
//! that writes x86 code is in `x86` (a translator for other processors can read the same tables).
//!
//! Nothing here knows a certain game.

#[cfg(target_arch = "x86_64")]
pub mod kin;
pub mod places;
mod table;
#[cfg(target_arch = "x86_64")]
pub mod x86;

pub use table::{Call, Frames, Number, Replace, Since, Swap, Watched, on_the_stack};

use sce_elf::{Module, reloc};
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::*};
use sys::{Access, memory};

/// The program this port was made after, and what has to be the same in another one.
pub struct Known {
    /// `Module::identity`: SHA-256 over what it loads, whatever its file is wrapped in.
    pub identity: &'static str,
    /// The functions something of the port's goes into, with a sum of each (`places`).
    pub places: &'static str,
    /// Places where it reads its thread's data, all `mov <register>, fs:[0]`.
    pub thread_reads: usize,
    /// Functions with instructions only AMD's processors have (SSE4a): where from, where to.
    pub sse4a: &'static [(u32, u32)],
    /// For programs that are almost this one: where everything lies in this one (`kin`). Empty, as in every release: another program is taken where all lies in it as in this one (`lies_alike`) and
    /// each of `places` is unchanged.
    pub kin: &'static [u8],
}

/// A function or a value of the system's that the program asks for, and ours.
#[derive(Clone, Copy)]
pub struct Import {
    pub name: &'static str,
    pub ours: usize,
}

pub struct Program {
    pub base: usize,
    /// Its own memory, from `base` on.
    pub size: usize,
    /// Its code, as offsets.
    pub code: (usize, usize),
    pub entry: usize,
    thread_data: Vec<u8>,
    thread_size: usize,
    /// What it asks for and nobody has (a call ends the program with a report).
    pub missing: Vec<String>,
}

static BASE: AtomicUsize = AtomicUsize::new(0);
/// The program isn't the known one, and parts of it lie elsewhere.
static MOVED: AtomicBool = AtomicBool::new(false);
#[cfg(target_arch = "x86_64")]
static MOVES: OnceLock<kin::Moves> = OnceLock::new();
/// How many of its functions run as copies without AMD's own instructions, on a processor that doesn't have them (Intel's). For the log.
pub static WITHOUT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
/// The program isn't the known one, but all lies in it where it does there.
static ALIKE: AtomicBool = AtomicBool::new(false);
/// `Module::identity`, for the log: with it a report says which program somebody has.
static SUM: OnceLock<String> = OnceLock::new();
/// Whether the functions the port stands for lie in this program where they do in the known one. Seven in ten of them begin as compilers begin a function that calls others (`push rbp`, `mov rbp, rsp`);
/// where anything before one of them is a byte longer or shorter, one in fifty does by chance. So nothing of the game has to be known here to tell. (Those at the end count by themselves: a
/// change right before them would hardly show among all. From the owner's First Light port, 1136dab.)
fn lies_alike(image: &[u8], table: &[Replace]) -> bool {
    let mut l: Vec<usize> = table.iter().map(|r| r.at as usize).collect();
    l.sort_unstable();
    l.dedup();
    let begin = |l: &[usize]| l.iter().filter(|&&a| image.get(a..a + 4) == Some(&[0x55, 0x48, 0x89, 0xe5])).count();
    let last = &l[l.len().saturating_sub(16)..];
    l.len() >= 100 && begin(&l) * 100 >= l.len() * 62 && begin(last) * 2 >= last.len()
}
static PROGRAM: OnceLock<Program> = OnceLock::new();

/// Where the program lies (0 before it is loaded).
#[inline]
pub fn base() -> usize {
    BASE.load(Relaxed)
}
/// The address of something of the program's, by its offset in the known program.
#[inline]
pub fn at(offset: u32) -> usize {
    if MOVED.load(Relaxed) {
        return base() + moved(offset, true) as usize;
    }
    base() + offset as usize
}
/// The way for ours to a function of the program's, by its offset in the known program: one behind which the upper halves of the wide registers are empty (`Writer::hop` says why; `words`:
/// `on_the_stack`). `known`: where that way is kept, once it was looked for.
#[inline]
pub fn way(known: &AtomicUsize, offset: u32, words: usize) -> usize {
    match known.load(Acquire) {
        0 => first_way(known, offset, words),
        w => w,
    }
}
#[cold]
fn first_way(known: &AtomicUsize, offset: u32, words: usize) -> usize {
    debug_assert!(base() != 0, "not loaded yet");
    let to = at(offset);
    #[cfg(target_arch = "x86_64")]
    let to = x86::way(to, words);
    let _ = words;
    // (Two threads that look for it at once find two, both right.)
    known.store(to, Release);
    to
}
/// Behind a function of the game's that ours called by its address alone: the same. (For the engine's jobs, and what stands in its objects' tables.)
#[inline]
pub fn rest_wide() {
    #[cfg(target_arch = "x86_64")]
    {
        #[target_feature(enable = "avx")]
        fn empty() {
            std::arch::x86_64::_mm256_zeroupper()
        }
        // SAFETY: the program that was loaded needs AVX itself.
        unsafe { empty() }
    }
}
/// The other way round: the offset an address has in the known program (whatever comes out where it lies outside).
#[inline]
pub fn known(address: usize) -> usize {
    let offset = address.wrapping_sub(base());
    if MOVED.load(Relaxed) && offset < 1 << 31 {
        return moved(offset as u32, false) as usize;
    }
    offset
}
#[cold]
fn moved(offset: u32, to: bool) -> u32 {
    #[cfg(target_arch = "x86_64")]
    if let Some(m) = MOVES.get() {
        return if to { m.to(offset) } else { m.back(offset) };
    }
    let _ = to;
    offset
}
/// Every place in the program's code that something of ours goes into, and what it is.
pub fn taken(table: &[Replace], calls: &[Call], swaps: &[Swap], sinces: &[Since]) -> Vec<(u32, &'static str)> {
    let l = table.iter().map(|r| (r.at, r.name)).chain(calls.iter().map(|c| (c.at, "a call")));
    l.chain(swaps.iter().map(|s| (s.at, "a swap"))).chain(sinces.iter().map(|s| (s.at, "ticks"))).collect()
}
pub fn program() -> &'static Program {
    PROGRAM.get().expect("no program loaded")
}
/// For the log: what is otherwise than with the known program on an AMD processor.
pub fn told() -> Vec<String> {
    let mut l: Vec<String> = SUM.get().map(|s| format!("its number is {}", &s[..16])).into_iter().collect();
    if ALIKE.load(Relaxed) {
        l.push("another program than the known one, in which all lies where it does there".into());
    } else if MOVED.load(Relaxed) {
        l.push("another program than the known one, looked at function by function".into());
    }
    let n = WITHOUT.load(Relaxed);
    if n > 0 {
        l.push(format!("{n} of its functions run as copies without AMD's own instructions"));
    }
    l
}
/// The hash a program knows one of the system's functions by.
pub fn hash(name: &str) -> String {
    sce_elf::nid::nid_for_name(name)
}

/// What may go wrong, in words a player can do something with.
#[derive(Debug)]
pub enum Error {
    /// Not a program file that can be read: still encrypted, or damaged.
    Unreadable(String),
    /// A program, but not one this port knows; its checksum.
    Unknown(String),
    /// Should not happen with the right file.
    Broken(String),
}
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Unreadable(e) => write!(f, "the program file can't be read: {e}"),
            Error::Unknown(h) => write!(f, "this is not the version of the program the port is made for (its checksum: {h})"),
            Error::Broken(e) => write!(f, "{e}"),
        }
    }
}
impl std::error::Error for Error {}
type Result<T> = std::result::Result<T, Error>;
fn broken<T>(e: impl Into<String>) -> Result<T> {
    Err(Error::Broken(e.into()))
}

/// Room behind the program, within reach of its jumps, for what `x86` writes.
const NEAR: usize = 1 << 20;

/// Loads the program: checks it, places it at the first of `places` that is free, gives it `imports` and puts `table` in.
/// `calls`: single calls that go to ours; `swaps`: instructions that become calls of ours; `sinces`: ticks that become the time as it was; `numbers`: numbers that become others. `missing` is called with the name of a
/// function nobody has, should the program call it.
pub fn load(file: Vec<u8>, known: &Known, places: &[usize], imports: &[Import], table: &[Replace], calls: &[Call], swaps: &[Swap], sinces: &[Since], numbers: &[Number], missing: fn(&str) -> !) -> Result<&'static Program> {
    let m = Module::parse(file).map_err(|e| Error::Unreadable(e.0))?;
    let sum = m.identity().ok_or_else(|| Error::Unreadable("a part of it is missing".into()))?;
    let other = sum != known.identity;
    let dynamic = m.dynamic().map_err(|e| Error::Broken(e.0))?;
    let size = m.image_span(memory::PAGE as u64) as usize;
    let Some(base) = places.iter().find_map(|p| memory::take(*p, size + NEAR)) else { return broken("no room for the program in memory") };
    if !memory::fill(base, size + NEAR, Access::Write) {
        return broken("not enough memory for the program");
    }
    // SAFETY: taken and filled just now, and nobody else knows of it.
    let (image, near) = unsafe { std::slice::from_raw_parts_mut(base as *mut u8, size + NEAR) }.split_at_mut(size);

    let (mut code, mut thread_data, mut thread_size) = ((0, 0), Vec::new(), 0);
    for (i, p) in m.phdrs.iter().enumerate() {
        let at = p.p_vaddr as usize;
        match p.p_type {
            sce_elf::PT_LOAD | sce_elf::PT_SCE_RELRO => {
                let Some(d) = m.segment_data(i) else { return Err(Error::Unreadable("a part of it is missing".into())) };
                image[at..at + d.len()].copy_from_slice(d);
                if p.p_flags & sce_elf::PF_X != 0 {
                    code = (at, at + p.p_memsz as usize);
                }
            }
            sce_elf::PT_TLS => {
                thread_data = m.segment_data(i).unwrap_or_default().to_vec();
                thread_size = sce_elf::align_up(p.p_memsz, p.p_align.max(16)) as usize;
            }
            _ => {}
        }
    }

    // Another one than the known: whether all lies in it as in that one and all that is changed is the same there, else whether all that the port takes hold of is in it, and where.
    let alike = other && known.kin.is_empty();
    if alike {
        if !lies_alike(image, table) {
            return Err(Error::Unknown(format!("{sum}; its functions lie elsewhere")));
        }
        let mut taken = taken(table, calls, swaps, sinces);
        taken.extend(known.sse4a.iter().map(|s| (s.0, "SSE4a")));
        let l = places::others(known.places, image, &taken);
        if let Some((at, name)) = l.first() {
            return Err(Error::Unknown(format!("{sum}; {} of {} places the port changes are others in it, {name} ({at:#x}) the first", l.len(), taken.len())));
        }
    }
    ALIKE.store(alike, SeqCst);
    let same = !other;
    let other = other && !alike;
    #[cfg(target_arch = "x86_64")]
    if other {
        let m = kin::Kin(known.kin).find(image, code).map_err(|e| Error::Unknown(format!("{sum}; {e}")))?;
        // (A function that was changed isn't what ours were written for.)
        let taken = taken(table, calls, swaps, sinces).into_iter().chain(numbers.iter().map(|n| (n.at, "a number"))).chain(known.sse4a.iter().map(|s| (s.0, "SSE4a")));
        if let Some((at, name)) = taken.into_iter().find(|t| !m.sure(t.0)) {
            return Err(Error::Unknown(format!("{sum}; {name} ({at:#x}) is another function in it")));
        }
        let _ = MOVES.set(m);
        MOVED.store(true, SeqCst);
    }
    #[cfg(not(target_arch = "x86_64"))]
    if other {
        return Err(Error::Unknown(sum));
    }
    let there = |at: u32| if other { moved(at, true) } else { at };

    // What it asks for.
    let ours: HashMap<String, &Import> = imports.iter().map(|i| (sce_elf::nid::nid_for_name(i.name), i)).collect();
    let mut x = Writer::new(base, image, near);
    x.ways()?;
    let (mut values, mut nobody) = (HashMap::new(), Vec::new());
    for r in dynamic.relas.iter().chain(&dynamic.plt_relas) {
        let value = match r.r_type() {
            reloc::NONE => continue,
            reloc::RELATIVE => base as u64 + r.addend as u64,
            reloc::R64 | reloc::GLOB_DAT | reloc::JUMP_SLOT => {
                let v = match values.get(&r.sym()) {
                    Some(v) => *v,
                    None => {
                        let Some(s) = dynamic.symbols.get(r.sym()) else { return broken("it asks for something without a name") };
                        let v = if s.is_defined() {
                            base as u64 + s.value
                        } else {
                            let parts = sce_elf::nid::split_symbol(&s.name);
                            let nid = parts.map_or(s.name.as_str(), |n| n.0);
                            match ours.get(nid) {
                                Some(i) if s.sym_type() == sce_elf::STT_FUNC => x.hop(i.ours, true)? as u64,
                                Some(i) => i.ours as u64,
                                None => {
                                    let lib = parts.and_then(|n| dynamic.import_lib_by_id(n.1)).map_or("?", |l| l.name.as_str());
                                    // (A function nobody has tells when it is called. Data nobody has would be read as something else,
                                    // and nobody would notice.)
                                    if s.sym_type() == sce_elf::STT_OBJECT {
                                        return broken(format!("it asks for data nobody has ({nid} of {lib})"));
                                    }
                                    nobody.push(format!("{nid} of {lib}"));
                                    x.nobody(nobody.len() - 1, called_nobody as *const () as usize)? as u64
                                }
                            }
                        };
                        values.insert(r.sym(), v);
                        v
                    }
                };
                if r.r_type() == reloc::R64 { v.wrapping_add(r.addend as u64) } else { v }
            }
            t => return broken(format!("a kind of reference nobody knows ({t})")),
        };
        let o = r.offset as usize;
        x.image[o..o + 8].copy_from_slice(&value.to_le_bytes());
    }

    let reads = x.thread_reads(code)?;
    if same && reads != known.thread_reads {
        return broken(format!("{reads} reads of the threads' data instead of {}", known.thread_reads));
    }
    x.sse4a(&known.sse4a.iter().map(|(from, to)| (there(*from), there(*from) + (to - from))).collect::<Vec<_>>())?;
    for r in table {
        x.replace(&Replace { at: there(r.at), name: r.name, ours: r.ours, own: r.own })?;
    }
    for c in calls {
        x.redirect(&Call { at: there(c.at), from: there(c.from), ours: c.ours })?;
    }
    for n in numbers {
        number(x.image, &Number { at: there(n.at), was: n.was, is: n.is })?;
    }
    for s in swaps {
        x.swap(&Swap { at: there(s.at), len: s.len, ours: s.ours })?;
    }
    for s in sinces {
        x.since(&Since { at: there(s.at), clocks: s.clocks, watched: s.watched })?;
    }

    for p in &m.phdrs {
        let access = match p.p_type {
            sce_elf::PT_LOAD if p.p_flags & sce_elf::PF_X != 0 => Access::Run,
            sce_elf::PT_SCE_RELRO => Access::Read,
            _ => continue,
        };
        if !memory::set_access(base + p.p_vaddr as usize, p.p_memsz as usize, access) {
            return broken("the program's memory can't be protected");
        }
    }
    if !memory::set_access(base + size, NEAR, Access::Run) {
        return broken("the program's memory can't be protected");
    }
    memory::code_written(base, size + NEAR);
    sys::fault::code(base as u64, (base + size + NEAR) as u64);
    MISSING.set(missing).ok();
    SUM.set(sum).ok();
    BASE.store(base, SeqCst);
    let p = Program { base, size, code, entry: m.ehdr.e_entry as usize, thread_data, thread_size, missing: nobody };
    if PROGRAM.set(p).is_err() {
        return broken("a program is loaded already");
    }
    Ok(program())
}

static MISSING: OnceLock<fn(&str) -> !> = OnceLock::new();
for_game! {
    fn called_nobody(i: u32) {
        MISSING.get().expect("set before the program runs")(&program().missing[i as usize])
    }
}

/// Gives the calling thread the data the program's code expects each thread to have (given back when the thread ends), and has the
/// processor calculate as it does on the PS4.
pub fn enter_thread() {
    sys::thread::calculate_as_the_ps4();
    thread_local!(static DATA: RefCell<Vec<u128>> = const { RefCell::new(Vec::new()) });
    let p = program();
    DATA.with(|d| {
        let mut d = d.borrow_mut();
        if d.is_empty() {
            // Its variables lie below the place its own system points at; there stands that place itself.
            let n = p.thread_size / 16;
            *d = vec![0; n + 16];
            let start = d.as_mut_ptr() as *mut u8;
            // SAFETY: within the block just made.
            unsafe {
                std::ptr::copy_nonoverlapping(p.thread_data.as_ptr(), start, p.thread_data.len());
                let word = start.add(n * 16) as usize;
                (word as *mut usize).write(word);
                sys::thread::set_word(word);
            }
        }
    });
}
/// Whether the calling thread has been given its data.
pub fn is_games_thread() -> bool {
    sys::thread::word() != 0
}

/// Writes another number in the place of one in the code. (On every processor alike: it is still the program's own code.)
fn number(image: &mut [u8], n: &Number) -> Result<()> {
    let at = n.at as usize;
    if image.get(at..at + 4).is_none_or(|b| b != n.was.to_le_bytes()) {
        return broken(format!("the number at {at:#x} isn't {:#x}", n.was));
    }
    image[at..at + 4].copy_from_slice(&n.is.to_le_bytes());
    Ok(())
}

#[cfg(target_arch = "x86_64")]
use x86::Writer;
/// Other processors: the program's code has to be translated first (the last step of the plan).
#[cfg(not(target_arch = "x86_64"))]
struct Writer<'a> {
    image: &'a mut [u8],
}
#[cfg(not(target_arch = "x86_64"))]
impl<'a> Writer<'a> {
    fn new(_: usize, image: &'a mut [u8], _: &'a mut [u8]) -> Writer<'a> {
        Writer { image }
    }
    fn nobody(&mut self, _: usize, _: usize) -> Result<usize> {
        Ok(0)
    }
    fn hop(&mut self, to: usize, _: bool) -> Result<usize> {
        Ok(to)
    }
    fn ways(&mut self) -> Result<()> {
        Ok(())
    }
    fn thread_reads(&mut self, _: (usize, usize)) -> Result<usize> {
        broken("the program's code isn't translated for this processor yet")
    }
    fn sse4a(&mut self, _: &[(u32, u32)]) -> Result<()> {
        Ok(())
    }
    fn replace(&mut self, _: &Replace) -> Result<()> {
        Ok(())
    }
    fn redirect(&mut self, _: &Call) -> Result<()> {
        Ok(())
    }
    fn swap(&mut self, _: &Swap) -> Result<()> {
        Ok(())
    }
    fn since(&mut self, _: &Since) -> Result<()> {
        Ok(())
    }
}
