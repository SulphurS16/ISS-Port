//! For test runs: what the game's own scripts do. Every script thread with what it waits for, and which of the game's functions the
//! scripts call, by the names the game itself has for them. Only hooked in when a test drives the game.
//!
//! A script thread (made at 0x1adcf0, run by 0x1aeae0): at 0x20 its next operation, at 0x70 the number of the function it is in, at
//! 0x78 its variables (whose object stands at 0x20 in them), at 0x88 the call it is in (the one before at 0x28), at 0xc0 what it
//! does: 2 goes on with the next frame, 3 sleeps until the time at 0xd8, 4 asks the condition at 0xc8 every frame, 5 waits for the
//! event at 0xd0. Its number is at 0xdc.

use crate::{places, say};
use clib::string;
use host::{for_game, game_fn, ours};
use std::collections::HashMap;
use std::fmt::Write;
use std::sync::Mutex;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};

const CLASSES: u32 = 0xd057a0;
const CLASS_NAMES: u32 = 0xdae140;
const THREADS: u32 = 0xe876a0;
const NOW: u32 = 0xe16294;
/// The functions that belong to no class: four words each, the number of the name second, the function third.
const GLOBALS: (u32, u32) = (0xda0000, 0xda8000);

static COUNTING: AtomicBool = AtomicBool::new(false);
/// By thread, function of the script and function of the game: how often, and which came first.
type Calls = HashMap<(u32, u64, u64), (u32, u32)>;
static CALLS: Mutex<Option<Calls>> = Mutex::new(None);
static ASKED: Mutex<Option<String>> = Mutex::new(None);
/// Every how many frames the hero's place goes into the log.
pub static FOLLOW: AtomicU32 = AtomicU32::new(0);
/// For test runs: the characters whose every move goes into the log (`moves`), a line each: how it went by `moves::last` (1 kept whole
/// after its sweep, 2 a sweep something stopped, ...) and the move, x, y and height.
pub static MOVES_OF: Mutex<Vec<u64>> = Mutex::new(Vec::new());

/// A piece of the two blocks of memory was taken: for `frame::census`, by whom.
pub fn note_piece(at: u64, size: u64, pool: usize) {
    if crate::files::KEEP.load(Relaxed) {
        let here = 0u64;
        PIECES.lock().unwrap().push((at, size, pool as u64, crate::report::callers(&raw const here as u64, 5)));
    }
}
/// Pieces of the blocks: where, how long, out of which pool, for whom (the callers).
pub static PIECES: Mutex<Vec<(u64, u64, u64, Vec<u64>)>> = Mutex::new(Vec::new());

/// Reads a word of the game's. (Only used on the game's main thread, between its scripts, on what its own code follows there too.)
unsafe fn word(a: u64) -> u64 {
    // SAFETY: the caller's word for it.
    unsafe { (a as *const u64).read_unaligned() }
}
unsafe fn half(a: u64) -> u32 {
    // SAFETY: the caller's word for it.
    unsafe { (a as *const u32).read_unaligned() }
}
fn own(a: u64) -> bool {
    let b = host::base() as u64;
    (b..b + 0x900_0000).contains(&a)
}

/// The names of the functions scripts can call, by address.
fn names() -> &'static HashMap<u64, String> {
    static NAMES: OnceLock<HashMap<u64, String>> = OnceLock::new();
    NAMES.get_or_init(|| {
        let mut l = HashMap::new();
        // SAFETY: the program's own table: for each class how many entries, and where they are named; its size was read from its users.
        unsafe {
            for class in 0..0x402u32 {
                let at = host::at(CLASSES + class * 16) as u64;
                let (n, list) = (half(at) as i32, word(at + 8));
                if n <= 0 || n > 4096 || !own(list) {
                    continue;
                }
                for i in 0..n as u64 {
                    let e = word(list + i * 8);
                    if own(e) && word(e + 0x10) != 0 && own(word(e + 0x50)) {
                        l.entry(word(e + 0x10)).or_insert_with(|| string(word(e + 0x50) as *const u8));
                    }
                }
            }
            for at in (GLOBALS.0..GLOBALS.1).step_by(8) {
                let at = host::at(at) as u64;
                let (args, number, f, flags) = (word(at), word(at + 8), word(at + 16), word(at + 24));
                if own(args) && number > 0xffff && !own(number) && own(f) && flags as u32 == 0 {
                    l.entry(f).or_insert_with(|| format!("#{number:016x}"));
                }
            }
        }
        l
    })
}
/// The name of one of the functions scripts call, if it is one.
pub fn known(f: u64) -> Option<&'static str> {
    names().get(&f).map(|s| s.as_str())
}
fn name(f: u64) -> String {
    names().get(&f).cloned().unwrap_or_else(|| format!("{:x}", f.wrapping_sub(host::base() as u64)))
}

/// An object in a few words: its class, its name's number.
unsafe fn object(o: u64) -> String {
    if o == 0 {
        return "nothing".into();
    }
    // SAFETY: an object of the game: its class table first, whose sixth function tells its class's number, as the interpreter asks it.
    unsafe {
        let table = word(o);
        if !own(table) {
            return format!("{o:x}");
        }
        let class = class_of(o);
        // (Not all have one; the place holds an address in those that do.)
        let a = word(o + 0x30);
        let b = if a & 7 == 0 && a >> 36 != 0 && a >> 47 == 0 { word(a + 0x28) } else { 0 };
        let number = if b & 7 == 0 && b >> 36 != 0 && b >> 47 == 0 { format!(" {:016x}", word(b + 0x18)) } else { String::new() };
        format!("{class}{number}")
    }
}

/// A class by name, from its number.
pub fn kind(number: u32) -> String {
    // SAFETY: the program's own list of names, 0x402 long.
    if number < 0x402 { unsafe { string(word(host::at(CLASS_NAMES + number * 8) as u64) as *const u8) } } else { format!("class {number:x}") }
}
/// An object's class by name.
///
/// # Safety
/// `o` is an object of the game's whose class table is the program's own.
unsafe fn class_of(o: u64) -> String {
    // SAFETY: as the caller says; the sixth function of the class table tells its class's number, as the interpreter asks it.
    unsafe {
        let class = std::mem::transmute::<usize, game_fn!(fn(u64) -> u32)>(word(word(o) + 0x28) as usize)(o);
        kind(class)
    }
}

/// Whose moves went without the game's sweep (`moves.rs`), since the last report: by class, how they were asked (0x4f1ac0's second
/// argument), whether the count at 0x5a0 of the object held the sweep back, and who asked (0x4f1ac0's caller and its caller); how often,
/// and by how many objects.
type Unswept = HashMap<(String, u64, bool, [u64; 2]), (u64, std::collections::HashSet<u64>, u64, f32)>;
static UNSWEPT: Mutex<Option<Unswept>> = Mutex::new(None);
/// For the log's lines every five seconds (test runs only): the most frequent of them.
pub fn unswept_report() -> Option<String> {
    let l = UNSWEPT.lock().unwrap().take()?;
    let mut l: Vec<_> = l.into_iter().collect();
    l.sort_by_key(|(_, (n, ..))| std::cmp::Reverse(*n));
    let lines: Vec<_> = l
        .iter()
        .take(8)
        .map(|((class, how, held, by), (n, objects, moving, most))| {
            format!(
                "    {n} by {} {class} (asked {how:x}{}), from {:x}: {moving} of them moved, at most {most:.4} cm a frame",
                objects.len(),
                if *held { ", held back at 5a0" } else { "" },
                by[0]
            )
        })
        .collect();
    (!lines.is_empty()).then(|| format!("  moves without a sweep, by whom:\n{}", lines.join("\n")))
}

/// A wait the game holds still (`ticks.rs`): for how many frames and how many of the clock's ticks so far, how far ahead of the game's
/// time its time was in the first frame and in the last, and what the object was doing then.
struct Hold {
    frames: u32,
    ticks: i64,
    first: i32,
    last: i32,
    what: String,
}
/// Those being held now, by place, object and field; and how many lines each place has written.
static HOLDS: Mutex<Option<(HashMap<(&'static str, u64, u64), Hold>, HashMap<&'static str, u32>)>> = Mutex::new(None);
/// A time on the game's clock that is no time.
const NO_TIME: i32 = -14400;
/// A field of an object holding a time on the game's clock, after the game's function that holds it still while `holding` (the game's own
/// test, made before): a line in the log once it no longer is (at most 200 for each place).
fn held(place: &'static str, object: u64, field: u64, holding: bool, after: i32, what: impl FnOnce() -> String) {
    // SAFETY: the game's clock, read on its own thread.
    let now = unsafe { half(host::at(NOW) as u64) } as i32;
    let mut g = HOLDS.lock().unwrap();
    let (holds, lines) = g.get_or_insert_with(Default::default);
    let key = (place, object, field);
    if holding && after != NO_TIME {
        let h = holds.entry(key).or_insert_with(|| Hold { frames: 0, ticks: 0, first: after - now, last: 0, what: what() });
        h.frames += 1;
        h.ticks += crate::ticks::added() as i64;
        h.last = after - now;
    } else if let Some(h) = holds.remove(&key) {
        let n = lines.entry(place).or_default();
        *n += 1;
        if *n <= 200 {
            say!(
                "{place}: {object:x}+{field:x} held for {} frames, {:.3} s of the game's ({}): {} ticks ahead of the game's time at first, {} at last",
                h.frames,
                h.ticks as f64 / 1440.0,
                h.what,
                h.first,
                h.last
            );
        }
    }
}
/// The object of the hero's states, as the game hands it to his recovery (0x20ab30): `player` in test scripts' places.
pub static PLAYER: AtomicU64 = AtomicU64::new(0);
host::theirs! {
    /// Whether the hero is in play (0x266d90 holds its deadline while he isn't).
    in_play: 0x211420, fn(u64) -> u8;
    /// Which of a character's clips has a name: the clips it has, the name's number.
    clip_of: 0x61f40, fn(u64, u64) -> i32;
}

/// A tandem (0x521160...: several objects play one scene together): what it does, and how far each is.
unsafe fn tandem(o: u64) -> String {
    let mut s = String::new();
    // SAFETY: an object of that class, as its own functions read it (0x525360, 0x520760).
    unsafe {
        let play = word(o + 0x1c8);
        let _ = writeln!(s, "tandem {}: state {} ({}), bytes at 20c {:016x}, its play {play:x}", object(o), half(o + 0x204), ["idle", "waits for all", "plays"].get(half(o + 0x204) as usize).unwrap_or(&"?"), word(o + 0x20c));
        let list = word(o + 0x1d0);
        for i in 0..(half(o + 0x1d8) as u64).min(16) {
            let a = list + i * 0xc0;
            let _ = writeln!(s, "  {i}: {} of {}, with {}, flags {:04x}, words {}", object(word(a + 0x50)), object(word(a + 0x60)), object(word(a + 0x68)), half(a + 0x90) & 0xffff, (0..24).map(|k| format!("{:x}", word(a + k * 8))).collect::<Vec<_>>().join(" "));
        }
        if play != 0 {
            let list = word(play + 0x30);
            let _ = writeln!(s, "  the play: state {}, words {}", half(play + 0x28), (0..9).map(|k| format!("{:x}", word(play + k * 8))).collect::<Vec<_>>().join(" "));
            for i in 0..(half(play + 0x38) as u64).min(16) {
                let p = list + i * 0x58;
                let clip = word(p + 8);
                let words = |a: u64, n: u64| if a == 0 { "none".into() } else { (0..n).map(|k| format!("{:x}", word(a + k * 8))).collect::<Vec<_>>().join(" ") };
                let _ = writeln!(s, "  part {i}: {}, finished {}, begun {}, clip {clip:x} {}", object(word(p)), half(p + 0x50) & 0xff, half(p + 0x50) >> 8 & 0xff, words(clip, 80));
                if word(p) != 0 && word(word(p) + 0x3f0) != 0 {
                    // (The animation of an object; 0x78a50 moves its tracks on.)
                    let c = word(word(p) + 0x3f0);
                    let _ = writeln!(s, "    its update: place {:x} in list {}, wanted {}, kept off by {:x} {}, words at 280 {}", half(c + 8), half(c + 12), half(c + 0x660) & 0xff, word(c + 0x2b8), object(word(c + 0x2b8)), words(c + 0x280, 16));
                    let _ = writeln!(s, "    animation {c:x}: how {}, frame's length {} / {}, words {}", half(c + 0x80), f32::from_bits(half(host::at(0xe16298) as u64)), f32::from_bits(half(host::at(0xe162b8) as u64)), words(c, 26));
                    let mut t = word(c + 0x20);
                    for _ in 0..8 {
                        if t == 0 {
                            break;
                        }
                        let f = |o: u64| f32::from_bits(half(t + o));
                        let _ = writeln!(s, "      track of clip {:x}: {:.4} of {:.4} s, speed {}, weight {}, flags {:08x}, words {}", word(t + 0x70), f(0x4c), f(0x50), f(0x88), f(0x48), half(t + 0x34), words(t, 20));
                        t = word(t + 0x10);
                    }
                }
                if clip != 0 {
                    // (Up to eight sounds go with a clip; 0x482950, 0x482c00 and 0x482df0 move them on.)
                    for k in 0..8 {
                        let h = word(clip + 0x178 + k * 16);
                        if h != 0 {
                            let v = word(h + 0x28);
                            let state = ["not begun", "plays", "is being stopped", "ended", "was cut off", "failed"].get(half(v + 0x6c) as usize).unwrap_or(&"gone");
                            let _ = writeln!(s, "    sound {k}: {state}, playing {:x} {:x}, {:.3} s in, event {:x}, name {:016x}, wait until {}, bytes at 60 {:016x}, words {}", half(v + 0x50), half(v + 0x54), f32::from_bits(half(v + 0x58)), half(v + 0x5c), word(v + 0x30), half(v + 0x24) as i32, word(v + 0x60), words(v, 18));
                        }
                    }
                    for k in 0..(half(clip + 0xf8) as u64).min(6) {
                        let g = word(word(clip + 0xf0) + k * 8);
                        let _ = writeln!(s, "    segment {k}{}: {}\n      made of {}", if half(clip + 0x10c) as u64 == k { " (now)" } else { "" }, words(g, 24), if g == 0 { String::new() } else { words(word(g + 0x28), 34) });
                    }
                }
            }
        }
    }
    s
}

/// All script threads as text.
unsafe fn threads() -> String {
    let mut s = String::new();
    // SAFETY: as the game's own functions go through them (0x1ae230, 0x1ae980), between two frames' runs.
    unsafe {
        let now = half(host::at(NOW) as u64) as i32;
        let table = host::at(THREADS) as u64;
        let (n, lists) = (half(table + 8), word(table + 0x10));
        let mut all = Vec::new();
        for i in 0..n as u64 {
            let mut e = word(lists + i * 8);
            while e != 0 {
                all.push(word(e + 8));
                e = word(e + 0x18);
            }
        }
        all.sort_by_key(|t| half(t + 0xdc));
        let _ = writeln!(s, "{} script threads; the time is {now}", all.len());
        let mut tandems = Vec::new();
        for t in all {
            let state = half(t + 0xc0);
            let why = match state {
                1 => "runs".into(),
                2 => "goes on next frame".into(),
                3 => format!("sleeps for {}", half(t + 0xd8) as i32 - now),
                4 | 5 => {
                    let c = word(t + if state == 4 { 0xc8 } else { 0xd0 });
                    let words: Vec<_> = if c == 0 { vec![] } else { (1..12).map(|i| format!("{:x}", word(c + i * 8))).collect() };
                    let class = if c == 0 { 0 } else { word(c).wrapping_sub(host::base() as u64) };
                    // (Made at 0x93040: waits for events of some kinds, from some objects.)
                    if class == 0xccb2d8 {
                        let kinds: Vec<_> = (0..(half(c + 0xc8) as u64).min(24)).map(|i| format!("{:x}", half(c + 0x68 + i * 4))).collect();
                        let list = word(c + 0xd0);
                        let from: Vec<_> = (0..(half(c + 0xd8) as u64).min(8)).map(|i| word(list + i * 8)).collect();
                        tandems.extend(from.iter().filter(|o| object(**o).starts_with("CTandemUsable")));
                        let from: Vec<_> = from.into_iter().map(|o| object(o)).collect();
                        format!("waits for events {} of {}", kinds.join(" "), from.join(", "))
                    } else {
                        format!("{} {class:x} [{}]", if state == 4 { "asks" } else { "waits for" }, words.join(" "))
                    }
                }
                8 => "is done".into(),
                n => format!("state {n}"),
            };
            let vars = word(t + 0x78);
            let me = if vars == 0 { "no variables".into() } else { object(word(vars + 0x20)) };
            let mut calls = vec![format!("{:016x} at {:x}", word(t + 0x70), word(t + 0x20))];
            let mut c = word(t + 0x88);
            while c != 0 && calls.len() < 12 {
                calls.push(format!("{:016x} at {:x}", word(c), word(c + 0x20)));
                c = word(c + 0x28);
            }
            let _ = writeln!(s, "{} of {me}: {why}\n    in {}", half(t + 0xdc), calls.join(" < "));
        }
        // (And those under way that no thread waits for.)
        tandems.extend(crate::menus::of_class(0x97).map(|o| o as u64).filter(|o| half(o + 0x204) == 2));
        tandems.sort_unstable();
        tandems.dedup();
        for t in tandems {
            s.push_str(&tandem(t));
        }
    }
    s
}

/// Writes all script threads into a file of that name, at the beginning of the next frame's scripts.
pub fn list(name: &str) {
    *ASKED.lock().unwrap() = Some(name.into());
}
/// Counts what the scripts call from now on; `told` ends it.
pub fn count() {
    *CALLS.lock().unwrap() = Some(HashMap::new());
    COUNTING.store(true, Relaxed);
}
pub fn told(file: &str) {
    COUNTING.store(false, Relaxed);
    let mut l: Vec<_> = CALLS.lock().unwrap().take().unwrap_or_default().into_iter().collect();
    l.sort_by_key(|(_, (_, first))| *first);
    let text: String = l.iter().map(|((t, f, g), (n, _))| format!("{t} in {f:016x}: {} {n} times\n", name(*g))).collect();
    write(file, &text);
}
fn write(name: &str, text: &str) {
    match std::fs::write(places::get().own.join(format!("{name}.txt")), text) {
        Ok(()) => say!("scripts in {name}"),
        Err(e) => say!("{name} can't be written: {e}"),
    }
}

/// The script thread that calls one of the game's functions right now, or did so last.
pub static THREAD: AtomicU64 = AtomicU64::new(0);
/// Counts the game's function the operation at hand calls: its address is the second word behind the operation.
fn called(thread: u64) {
    THREAD.store(thread, Relaxed);
    if COUNTING.load(Relaxed) {
        // SAFETY: the thread that calls, at such an operation.
        let (id, f, g) = unsafe { (half(thread + 0xdc), word(thread + 0x70), word(((word(thread + 0x20) + 7) & !7) + 8)) };
        if let Some(l) = CALLS.lock().unwrap().as_mut() {
            let n = l.len() as u32;
            l.entry((id, f, g)).or_insert((0, n)).0 += 1;
        }
    }
}
/// For tests (`asks <how many>`): so many of the calls of the thread that asked `pointer` last go into the log, with what they were given and gave back.
pub static TELL: AtomicU32 = AtomicU32::new(0);
pub static TELLS: AtomicU64 = AtomicU64::new(0);
type Told = Option<(u64, usize, Vec<f32>)>;
fn to_tell(thread: u64, op: usize) -> Told {
    if TELL.load(Relaxed) == 0 || TELLS.load(Relaxed) != thread {
        return None;
    }
    TELL.fetch_sub(1, Relaxed);
    // SAFETY: the operation: which function, how many bytes it is given (the top of the thread's stack).
    unsafe {
        let n = *((op + 1) as *const u8) as usize;
        let at = word(thread + 0x40) as usize - n;
        Some((word(((word(thread + 0x20) + 7) & !7) + 8), at, (0..n / 4).map(|i| ((at + i * 4) as *const f32).read_unaligned()).collect()))
    }
}
fn tell(t: Told) {
    if let Some((f, at, given)) = t {
        // SAFETY: what it gives back stands where what it was given began.
        let back: Vec<f32> = (0..given.len().min(4)).map(|i| unsafe { ((at + i * 4) as *const f32).read_unaligned() }).collect();
        say!("asks {} {given:?} -> {back:?}", name(f));
    }
}
/// For finding out who spoils the place the physics has for the hero: every write to it until it's a wild one.
pub static CATCH: AtomicBool = AtomicBool::new(false);
static PLACE: AtomicU64 = AtomicU64::new(0);
static EVENT: AtomicU64 = AtomicU64::new(0);
static WHO: AtomicU64 = AtomicU64::new(0);
/// The hero's object as the scripts know it (0 before it enters the world and once it has gone, as a jump to another place has it): for test places.
pub fn hero() -> u64 {
    let known = WHO.load(Relaxed);
    // SAFETY: the engine's own pointer to him, set when he is made, cleared when he goes.
    if known != 0 && known == unsafe { *(host::at(0x1d0cfd8) as *const u64) } { known } else { 0 }
}
pub static WATCHING: AtomicBool = AtomicBool::new(false);
/// `catch speed`: who writes the hero's speed in the physics, each writer once.
pub static WATCH_SPEED: AtomicBool = AtomicBool::new(false);
static SPEED_AT: AtomicU64 = AtomicU64::new(0);
/// The hero's body's number in the physics (while followed).
static HERO_BODY: AtomicU32 = AtomicU32::new(u32::MAX);
/// `catch nudge`: while the hero slows down (50 to 880 cm/s), the speed his object keeps (0x210, copied to 0x1f0) is 5 cm/s less each frame:
/// does the next frame start from it?
pub static NUDGE: AtomicBool = AtomicBool::new(false);
/// `catch reads <offset>`: who reads or writes eight bytes of the hero's object there (0x250: the speed it gives its body), each place once.
pub static WATCH_READS: AtomicU64 = AtomicU64::new(0);
fn read_by(f: &sys::fault::Fault) -> bool {
    static SEEN: Mutex<Vec<u64>> = Mutex::new(Vec::new());
    let mut seen = SEEN.lock().unwrap();
    if !seen.contains(&f.at) {
        seen.push(f.at);
        say!("the hero's object's watched place is used before {}; called from {}", crate::report::place(f.at), crate::report::callers(f.registers[4], 16).iter().map(|a| format!("{a:x}")).collect::<Vec<_>>().join(" "));
    }
    seen.len() < 24
}
fn sped(f: &sys::fault::Fault) -> bool {
    static SEEN: Mutex<Vec<u64>> = Mutex::new(Vec::new());
    let mut seen = SEEN.lock().unwrap();
    if !seen.contains(&f.at) {
        seen.push(f.at);
        let at = SPEED_AT.load(Relaxed);
        // SAFETY: the hero's speed, just written.
        let v: [f32; 3] = std::array::from_fn(|i| f32::from_bits(unsafe { half(at + i as u64 * 4) }));
        say!("the hero's speed is written {v:?} before {}; called from {}", crate::report::place(f.at), crate::report::callers(f.registers[4], 24).iter().map(|a| format!("{a:x}")).collect::<Vec<_>>().join(" "));
    }
    seen.len() < 16
}
fn moved(f: &sys::fault::Fault) -> bool {
    static N: AtomicU32 = AtomicU32::new(0);
    let (at, n) = (PLACE.load(Relaxed), N.fetch_add(1, Relaxed));
    // SAFETY: the hero's place.
    let v: [f32; 3] = std::array::from_fn(|i| f32::from_bits(unsafe { half(at + i as u64 * 4) }));
    let bad = v.iter().any(|v| !v.is_finite() || v.abs() > 1e6);
    if n < 12 || n % 500 == 0 || bad {
        say!("the hero's body is put at {v:?} before {}; registers {:x?}; called from {}", crate::report::place(f.at), f.registers, crate::report::callers(f.registers[4], 20).iter().map(|a| format!("{a:x}")).collect::<Vec<_>>().join(" "));
    }
    !bad
}
/// Into the log, with the game's functions that led there: the hero is what every scene waits for.
fn tell_hero(o: u64, what: &str) {
    // (Every thing in the world comes by here, hundreds in the frame in which a part of the city comes: a look at its class first, and words only for him.)
    // SAFETY: an object of the game, whose class table tells its class's number, as in `object`.
    let hero = o != 0 && unsafe { own(word(o)) && class_of(o) == "CHero" };
    if hero {
        // SAFETY: as above.
        let s = unsafe { object(o) };
        let here = 0u64;
        let e = EVENT.load(Relaxed);
        if e != 0 {
            // SAFETY: the event the physics hands out right now.
            let w: [u64; 8] = std::array::from_fn(|i| unsafe { word(e + i as u64 * 8) });
            say!("  (the physics tells of kind {:x}: {w:x?})", w[0] >> 32 & 0xffff);
        }
        // SAFETY: as above.
        let f = |k: u64| f32::from_bits(unsafe { half(o + k) });
        say!("{s} {what} at {:.1} {:.1} {:.1}; called from {}", f(0x120), f(0x124), f(0x128), crate::report::callers(&raw const here as u64, 24).iter().map(|a| format!("{a:x}")).collect::<Vec<_>>().join(" "));
    }
}
for_game! {
    fn call_native(thread: u64, op: usize, on: usize) {
        called(thread);
        let t = to_tell(thread, op);
        own::call_native()(thread, op, on);
        tell(t);
    }
    fn call_native_checked(thread: u64, op: usize, on: usize) {
        called(thread);
        let t = to_tell(thread, op);
        own::call_native_checked()(thread, op, on);
        tell(t);
    }
    /// An object leaves the world.
    fn leave(o: u64) {
        tell_hero(o, "leaves the world");
        own::leave()(o);
    }
    fn enter(o: u64) {
        tell_hero(o, "enters the world");
        own::enter()(o);
        tell_hero(o, "has entered the world");
        // SAFETY: as above.
        if unsafe { object(o) }.starts_with("CHero ") {
            WHO.store(o, Relaxed);
        }
    }
    /// The physics' step of a frame; its world stands at 0x401b8.
    fn physics(p: u64) {
        // SAFETY: the world's bodies, as the game reads them behind the step.
        let found = unsafe {
            let (who, world) = (if CATCH.load(Relaxed) || FOLLOW.load(Relaxed) != 0 { WHO.load(Relaxed) } else { 0 }, word(p + 0x401b8));
            let body = if who == 0 || world == 0 { None } else { (0..0x1000u64).map(|i| word(world + 0x20) + i * 0x90).find(|b| word(b + 0x88) == who) };
            body.map(|b| (b, world))
        };
        let Some((b, world)) = found else { return own::physics()(p) };
        // (The motion a body belongs to: 0x80 bytes each at 0xe0 in the world, its number in the body.)
        let m = unsafe { word(world + 0xe0) + half(b + 0x68) as u64 * 0x80 };
        HERO_BODY.store(((b - unsafe { word(world + 0x20) }) / 0x90) as u32, Relaxed);
        if WATCH_SPEED.load(Relaxed) && SPEED_AT.swap(m + 0x40, Relaxed) != m + 0x40 {
            say!("the hero's speed in the physics is at {:x}; watched: {}", m + 0x40, sys::fault::watch_writes((m + 0x40) as usize, sped));
        }
        if PLACE.swap(b + 0x30, Relaxed) != b + 0x30 {
            say!("the hero's motion is at {m:x}, his body at {b:x}; watched: {}", WATCHING.load(Relaxed) && sys::fault::watch_writes((b + 0x30) as usize, moved));
        }
        static LAST: Mutex<Vec<(&'static str, Vec<u32>, Vec<u32>)>> = Mutex::new(Vec::new());
        static TOLD: AtomicBool = AtomicBool::new(false);
        let keep = |when| {
            let get = |a: u64, n: u64| (0..n).map(|i| unsafe { half(a + i * 4) }).collect::<Vec<_>>();
            let mut l = LAST.lock().unwrap();
            l.push((when, get(b, 36), get(m, 32)));
            if l.len() > 6 {
                l.remove(0);
            }
            if (0..3).any(|i| !(f32::from_bits(l.last().unwrap().1[12 + i]).abs() < 1e6)) && !TOLD.swap(true, Relaxed) {
                let show = |v: &[u32]| v.iter().map(|x| { let f = f32::from_bits(*x); if *x == 0 { "0".into() } else if f.is_finite() && f.abs() > 1e-6 && f.abs() < 1e7 { format!("{f:.5}") } else { format!("#{x:08x}") } }).collect::<Vec<String>>().join(" ");
                for (w, b, m) in l.iter() {
                    say!("the hero {w} a step: body {}", show(b));
                    say!("   motion {}", show(m));
                }
            }
        };
        // (A motion's speed in metres a second at 0x40, the step before's at 0x60.)
        let speed = |at: u64| -> [f32; 3] { std::array::from_fn(|i| f32::from_bits(unsafe { half(at + i as u64 * 4) })) };
        let (given, last) = (speed(m + 0x40), speed(m + 0x60));
        keep("before");
        own::physics()(p);
        keep("after");
        if FOLLOW.load(Relaxed) != 0 {
            // SAFETY: the clock's step, a float the game keeps in its data.
            let step = f32::from_bits(unsafe { half(host::at(0xe16298) as u64) });
            let (now, prior) = (speed(m + 0x40), speed(m + 0x60));
            say!(
                "the physics' step of {step:.6} s: the hero's speed given {:.4} {:.4} {:.4}, left {:.4} {:.4} {:.4} (the step before's {:.4} {:.4} {:.4}, then {:.4} {:.4} {:.4})",
                given[0], given[1], given[2], now[0], now[1], now[2], last[0], last[1], last[2], prior[0], prior[1], prior[2]
            );
        }
    }
    /// An object's body brought up to date before the physics' step: the object's function at 0x178 says the speed it wants (at 0x250,
    /// its turning at 0x260), which goes to the physics; its body's number at 0x294.
    fn body_sync(o: u64) {
        own::body_sync()(o);
        // SAFETY: the game's object, just brought up to date on this thread.
        unsafe {
            if FOLLOW.load(Relaxed) != 0 && half(o + 0x294) == HERO_BODY.load(Relaxed) {
                static TOLD: AtomicBool = AtomicBool::new(false);
                let vt = word(o);
                if !TOLD.swap(true, Relaxed) {
                    say!("the hero's body is brought up to date for {o:x}: its functions at {}, the one at 0x178 {}", crate::report::place(vt), crate::report::place(word(vt + 0x178)));
                    let at = WATCH_READS.load(Relaxed);
                    if at != 0 {
                        say!("its {at:x} watched: {}", sys::fault::watch_access((o + at) as usize, read_by));
                    }
                }
                let f = |k: u64| f32::from_bits(half(o + k));
                if NUDGE.load(Relaxed) {
                    let (x, y) = (f(0x210), f(0x214));
                    let v = x.hypot(y);
                    if v > 50.0 && v < 880.0 {
                        let k = (v - 5.0) / v;
                        for at in [0x210, 0x1f0] {
                            *((o + at) as *mut f32) = x * k;
                            *((o + at + 4) as *mut f32) = y * k;
                        }
                    }
                }
                say!(
                    "the hero's object wants {:.4} {:.4} {:.4} cm/s (state {}), given beside {:.4} {:.4} {:.4}, at {:.5} {:.5} {:.5}",
                    f(0x250), f(0x254), f(0x258), half(o + 0x270), f(0x1f0), f(0x1f4), f(0x1f8), f(0x120), f(0x124), f(0x128)
                );
            }
        }
    }
    /// A character's move for the frame (its object first in the block it is given); for the hero, what the block holds afterwards,
    /// and what its animation handed over (0x620 of the object at 0x3f0: the move in the character's own frame, 0x630 to 0x650 after it).
    fn movement(block: u64, how: u32) {
        // SAFETY: the block on the caller's stack and its object, about to be used.
        let o = unsafe { word(block) };
        let follow = FOLLOW.load(Relaxed) != 0 && o == WHO.load(Relaxed) && o != 0;
        let f = |a: u64| f32::from_bits(unsafe { half(a) });
        let v = |a: u64| format!("{:.6} {:.6} {:.6} {:.6}", f(a), f(a + 4), f(a + 8), f(a + 12));
        let handed = if follow {
            // SAFETY: as above; the animation's object stands at 0x3f0.
            let a = unsafe { word(o + 0x3f0) };
            Some(format!(
                "the hero's animation hands over {} (flags {:x}), then {}, {}, {}; kept speed {}, given {}",
                v(a + 0x620), unsafe { half(a + 0x610) } & 0xffff, v(a + 0x630), v(a + 0x640), v(a + 0x650), v(o + 0x210), v(o + 0x1f0)
            ))
        } else {
            None
        };
        let watched = o != 0 && MOVES_OF.lock().unwrap().contains(&o);
        // (For those: how far its body in the physics stands from its place as the frame begins, both as the last frame left them: the
        // body's place in metres at 0x30 of its transform (bodies of 0x90 bytes at 0x20 of the physics' world, its number at 0x294 of the
        // object), in centimetres as 0x5b4f80 compares it, which makes it the place when they are more than 1 mm apart.)
        let drift = watched.then(|| {
            // SAFETY: the physics' world and the object's body in it, as 0x5b4f80 reads them, on the thread that moves the object.
            unsafe {
                let world = word(host::at(0x7f76e70) as u64);
                let bodies = if world != 0 { word(world + 0x20) } else { 0 };
                let n = half(o + 0x294) as i32;
                if bodies == 0 || n < 0 {
                    return [f32::NAN; 3];
                }
                let b = bodies + n as u64 * 0x90 + 0x30;
                [f(b) * 100.0 - f(o + 0x120), f(b + 4) * 100.0 - f(o + 0x124), f(b + 8) * 100.0 - f(o + 0x128)]
            }
        });
        let _ = crate::moves::last();
        // SAFETY: as above: the count 0x4f1ac0 itself reads before it sweeps.
        let held = o != 0 && unsafe { half(o + 0x5a0) } as i32 > 0;
        own::movement()(block, how);
        let came = if o != 0 { crate::moves::last() } else { 0 };
        if let Some(d) = drift {
            // (What `moves::last` says of it, and the move: the place to go to, 0x230, minus the place, 0x120, which is made the place
            // to go to later in the frame.)
            say!(
                "moved {o:x}: {came} {:.5} {:.5} {:.5} body off by {:.5} {:.5} {:.5}",
                f(o + 0x230) - f(o + 0x120), f(o + 0x234) - f(o + 0x124), f(o + 0x238) - f(o + 0x128), d[0], d[1], d[2]
            );
        }
        if o != 0 && matches!(came, 4 | 6) {
            // (Who called 0x4f1ac0: the last return into the game's code between here and the block, which lies in the caller's frame;
            // below its frame only what was left by calls before can lie.)
            let here = 0u64;
            let (base, code) = (host::base() as u64, host::program().code.1 as u64);
            let mut by = 0;
            let mut at = (&raw const here as u64 + 7) & !7;
            while at < block && at < &raw const here as u64 + 0x4000 {
                // SAFETY: this thread's stack, between this frame and the caller's.
                let v = unsafe { word(at) };
                // SAFETY: the game's code, when it is there.
                if v > base + 8 && v < base + code && unsafe { *((v - 5) as *const u8) } == 0xE8 {
                    by = v - base;
                }
                at += 8;
            }
            // SAFETY: the object just moved; what 0x4f1ac0 left in it (the place to go to at 0x230, the place at 0x120, the speed kept at 0x210).
            let class = unsafe { class_of(o) };
            // (How far it went this frame, sideways.)
            let moved = (f(o + 0x230) - f(o + 0x120)).abs().max((f(o + 0x234) - f(o + 0x124)).abs());
            static SEEN: Mutex<Vec<u64>> = Mutex::new(Vec::new());
            let mut seen = SEEN.lock().unwrap();
            if moved > 0.0 && seen.len() < 40 && !seen.contains(&o) {
                seen.push(o);
                let h = WHO.load(Relaxed);
                // SAFETY: as above, and the hero's object as the scripts know it.
                let hero = if h != 0 { unsafe { class_of(h) } } else { "not there".into() };
                say!(
                    "a move without a sweep: {o:x} ({class}; the hero {hero}), asked {how:x} by {by:x}{}, at {}, to go {}, speed kept {}",
                    if held { ", held back at 5a0" } else { "" },
                    v(o + 0x120),
                    v(o + 0x230),
                    v(o + 0x210)
                );
            }
            drop(seen);
            let mut l = UNSWEPT.lock().unwrap();
            let e = l.get_or_insert_with(HashMap::new).entry((class, how as u64, held, [by, 0])).or_default();
            e.0 += 1;
            e.1.insert(o);
            if moved > 0.0 {
                e.2 += 1;
                e.3 = e.3.max(moved);
            }
        }
        if let Some(h) = handed {
            say!("{h}");
            say!(
                "the hero's move: block 20 {}, 40 {}, 70 {}; to go {}, standing at {}, speed kept {}",
                v(block + 0x20), v(block + 0x40), v(block + 0x70), v(o + 0x230), v(o + 0x120), v(o + 0x210)
            );
        }
    }
    /// A character's hit points go back to full (0x4f4650, from the hero's handling of message 0x11): who asked, for finding what
    /// times it.
    fn full_health(character: u64) {
        let here = 0u64;
        let by: Vec<_> = crate::report::callers(&raw const here as u64, 10).iter().map(|a| format!("{a:x}")).collect();
        // SAFETY: the character about to be healed; its hit points at 0xc04, the game's time at the last damage at 0xc18.
        let (hp, hit) = unsafe { (f32::from_bits(half(character + 0xc04)), half(character + 0xc18) as i32) };
        // SAFETY: the game's clock, read on its own thread.
        let now = unsafe { half(host::at(NOW) as u64) } as i32;
        say!("{character:x} back to full health from {hp} ({:.3} s of the game's after its last damage), called from {}", (now - hit) as f32 / 1440.0, by.join(" "));
        own::full_health()(character);
    }
    /// The hero's recovery after a hit (0x20ab30): whether it held his deadline (`ticks.rs`), and in which state and action. The first
    /// time each of these is seen goes into the log as well (at most 150), to tell them apart.
    fn recovery(hero: u64) {
        // SAFETY: the hero, as the game hands him over: his state at 0x17b8, his actions at 0x18e8 and 0x18f0 (their kind at 0x18), the
        // deadline at 0x1ee94.
        let (state, kind, before) = unsafe {
            let action = [word(hero + 0x18e8), word(hero + 0x18f0)].into_iter().find(|&a| a != 0);
            (half(hero + 0x17b8), action.map_or(u32::MAX, |a| half(a + 0x18)), half(hero + 0x1ee94) as i32)
        };
        static SEEN: Mutex<Vec<(u32, u32)>> = Mutex::new(Vec::new());
        let mut seen = SEEN.lock().unwrap();
        if !seen.contains(&(state, kind)) && seen.len() < 150 {
            seen.push((state, kind));
            // SAFETY: the game's clock, read on its own thread.
            let now = unsafe { half(host::at(NOW) as u64) } as i32;
            say!("the hero first in state {state:x} with an action of kind {kind:x} at {:.3} s of the game's", now as f64 / 1440.0);
        }
        drop(seen);
        PLAYER.store(hero, Relaxed);
        // (As 0x20ab30 decides: by his action's kind, or his state.)
        let holding = before != NO_TIME && ([0x25, 0x55, 0x99, 0xc6].contains(&kind) || state == 0x12);
        own::recovery()(hero);
        // SAFETY: as above.
        let after = unsafe { half(hero + 0x1ee94) } as i32;
        held("the hero's recovery", hero, 0x1ee94, holding, after, || format!("state {state:x}, action of kind {kind:x}"));
    }
    /// 0x266d90's deadline at 0x38, which it holds while the hero (at 0x18) isn't in play (`ticks.rs`).
    fn expiry(o: u64) {
        // SAFETY: its object, as the game hands it over; the hero's state at 0x17b8 of him.
        let (before, hero) = unsafe { (half(o + 0x38) as i32, word(o + 0x18)) };
        // SAFETY: as above.
        let state = unsafe { half(hero + 0x17b8) };
        let holding = before != NO_TIME && before != i32::MAX && theirs::in_play()(hero) == 0;
        own::expiry()(o);
        // SAFETY: as above.
        let after = unsafe { half(o + 0x38) } as i32;
        held("0x266d90's deadline", o, 0x38, holding, after, || format!("the hero in state {state:x}"));
    }
    /// 0x51cf0's two times at 0xe8 and 0xec, which it holds while its 0xf0 is set (`ticks.rs`).
    fn timer(o: u64) {
        let here = 0u64;
        // SAFETY: its object, as the game hands it over: its state at 0x40 (3: nothing done), the flag at 0xf0.
        let (before, holding) = unsafe { ([half(o + 0xe8) as i32, half(o + 0xec) as i32], half(o + 0x40) != 3 && *((o + 0xf0) as *const u8) != 0) };
        own::timer()(o);
        // SAFETY: as above.
        let after = unsafe { [half(o + 0xe8) as i32, half(o + 0xec) as i32] };
        for (i, field) in [0xe8, 0xec].into_iter().enumerate() {
            held("0x51cf0's times", o, field, holding && before[i] != NO_TIME, after[i], || {
                // SAFETY: as above.
                let state = unsafe { half(o + 0x40) } as i32;
                let by: Vec<_> = crate::report::callers(&raw const here as u64, 4).iter().map(|a| format!("{a:x}")).collect();
                format!("its state {state}, called from {}", by.join(" "))
            });
        }
    }
    /// The physics tells of something: its kind is the second half of the event's first word.
    fn event(to: usize, e: u64) {
        let before = EVENT.swap(e, Relaxed);
        // SAFETY: the event; the world stands at 0x10 in what hands it out, its bodies (0x90 bytes each) at 0x20 in that.
        unsafe {
            if word(e) >> 32 & 0xffff == 0xd {
                let (world, n) = (word(to as u64 + 0x10), half(e + 8) as u64);
                let b = word(world + 0x20) + n * 0x90;
                let f: Vec<_> = (0..24).map(|i| format!("{:.4}", f32::from_bits(half(b + i * 4)))).collect();
                let user = word(b + 0x88);
                say!("body {n:x} left the physics' space: {}; words {:x?}; user {user:x}", f.join(" "), (8..18).map(|i| word(b + i * 8)).collect::<Vec<_>>());
            }
        }
        own::event()(to, e);
        EVENT.store(before, Relaxed);
    }
    fn run_all() {
        crate::probe::frame();
        if let Some(n) = ASKED.lock().unwrap().take() {
            // SAFETY: on the game's main thread, before its scripts run.
            write(&n, &unsafe { threads() });
        }
        static FRAME: AtomicU32 = AtomicU32::new(0);
        let (every, n) = (FOLLOW.load(Relaxed), FRAME.fetch_add(1, Relaxed));
        if every != 0 && n % every == 0 {
            // SAFETY: the game's hero, read between its own steps.
            unsafe {
                let h = WHO.load(Relaxed);
                if h != 0 {
                    let f = |o: u64| f32::from_bits(half(h + o));
                    say!("the hero is at {:.3} {:.3} {:.3} (in the world: {}, on something: {:x})", f(0x120), f(0x124), f(0x128), half(h + 0xe4) >> 8 & 0xff, word(h + 0x38));
                }
            }
        }
        own::run_all()();
    }
}
ours! {
    call_native(also): 0x1b25c0, fn(u64, usize, usize), call_native;
    call_native_checked(also): 0x1b23b0, fn(u64, usize, usize), call_native_checked;
    run_all(also): 0x1ae980, fn(), run_all;
    leave(also): 0x476050, fn(u64), leave;
    event(also): 0x796010, fn(usize, u64), event;
    physics(also): 0x3a9770, fn(u64), physics;
    body_sync(also): 0x5b30b0, fn(u64), body_sync;
    movement(also): 0x4f1ac0, fn(u64, u32), movement;
    full_health(also): 0x4f4650, fn(u64), full_health;
    recovery(also): 0x20ab30, fn(u64), recovery;
    expiry(also): 0x266d90, fn(u64), expiry;
    timer(also): 0x51cf0, fn(u64), timer;
    enter(also): 0x475e10, fn(u64), enter;
    contact_damage(also): 0x1158d0, fn(u64, u64), contact_damage;
    from_hero(also): 0x185580, fn(u64) -> u8, from_hero;
    bullet_update(also): 0x117370, fn(u64) -> i32, bullet_update;
    to_clip(also): 0x522d80, fn(u64, u64), to_clip;
}
for_game! {
    /// For test runs: a scene (`CTandemUsable`) is sent to one of its clips by name (a door that was opened): into the log, with what it is doing then and
    /// which of each player's clips has that name.
    fn to_clip(tandem: u64, name: u64) {
        // SAFETY: the scene as the script hands it over; its players as the function itself goes through them.
        let (state, play, clips) = unsafe {
            let list = word(tandem + 0x1d0);
            let clips: Vec<String> = (0..(half(tandem + 0x1d8) as u64).min(8)).map(|i| format!("{} {}", object(word(list + i * 0xc0 + 0x50)), theirs::clip_of()(word(list + i * 0xc0 + 0x78), name))).collect();
            (half(tandem + 0x204), word(tandem + 0x1c8), clips)
        };
        say!("the scene {tandem:x} is sent to {name:016x}: state {state}, its play {play:x}, clips {}", clips.join(", "));
        own::to_clip()(tandem, name)
    }
}

/// For test runs: whether each hit that a script asks about goes into the log (`hits on`/`hits off`).
pub static HITS: AtomicBool = AtomicBool::new(false);
for_game! {
    /// A script that hears of a hit asks whether the hero did it (`IS_DAMAGE_FROM_HERO`). The hit: its kind +0x58, points +0x68, marks +0xb0.
    fn from_hero(hit: u64) -> u8 {
        let r = own::from_hero()(hit);
        if HITS.load(Relaxed) && hit != 0 {
            // SAFETY: the hit as the script hands it over.
            let (kind, points, marks) = unsafe { (word(hit + 0x58), f32::from_bits(half(hit + 0x68)), half(hit + 0xb0)) };
            // (Which one asks: its number as `scripts` lists them, and where it stands in its package.)
            let t = THREAD.load(Relaxed);
            // SAFETY: the script's thread that calls this very function.
            let (id, at) = if t == 0 { (0, 0) } else { unsafe { (half(t + 0xdc), word(t + 0x20)) } };
            say!("script {id} at {at:x} asks about a hit: kind {kind:x}, {points} points, marks {marks:x}, by the hero: {}", r & 1);
        }
        r
    }
}
/// For test runs: whether each bullet's place goes into the log after its update each frame (`bullets on`/`bullets off`).
pub static BULLETS: AtomicBool = AtomicBool::new(false);
for_game! {
    /// For test runs: a bullet's update each frame (+0x168 of `CBullet`'s table, from 0x476c40); with `bullets on`, its place after it, the
    /// first 40,000 such lines of a run: `bullet <object> at <x> <y> <height>`.
    fn bullet_update(o: u64) -> i32 {
        // (What it gives back counts for its caller.)
        let r = own::bullet_update()(o);
        static N: AtomicU32 = AtomicU32::new(0);
        if o != 0 && BULLETS.load(Relaxed) && N.fetch_add(1, Relaxed) < 40_000 {
            // SAFETY: the bullet the game just updated.
            let p = unsafe { [f32::from_bits(half(o + 0x120)), f32::from_bits(half(o + 0x124)), f32::from_bits(half(o + 0x128))] };
            say!("bullet {o:x} at {} {} {}", p[0], p[1], p[2]);
        }
        r
    }
}
for_game! {
    /// For test runs: a contact of an object that hurts what it touches (0x1158d0, +0x270 of `CBomb`'s and `CGrenade`'s tables; reached from
    /// a bullet's contact after the physics' step): which object, its damage (+0x4c0) and the contact's own factor (+0xe4), when (the game's
    /// clock, ticks), and two words of the contact (+0xa0, +0xb0). The first 400 of a run into the log.
    fn contact_damage(object: u64, contact: u64) {
        static N: AtomicU32 = AtomicU32::new(0);
        if object != 0 && contact != 0 && N.fetch_add(1, Relaxed) < 400 {
            // SAFETY: the object and its contact as the game hands them over, about to be used; the game's clock.
            let (class, damage, factor, a, b, now) = unsafe {
                (class_of(object), f32::from_bits(half(object + 0x4c0)), f32::from_bits(half(contact + 0xe4)), word(contact + 0xa0), word(contact + 0xb0), half(host::at(0xe16294) as u64) as i32)
            };
            say!("contact damage: {object:x} ({class}) {damage} x {factor} at tick {now}; {a:x} {b:x}");
        }
        own::contact_damage()(object, contact)
    }
}
