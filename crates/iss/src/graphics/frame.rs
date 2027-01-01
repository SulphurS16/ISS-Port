//! A frame's end: its lists handed to the card in the engine's order, the picture taken where a test run asks for it.

use super::{calls, core, pictures, screen};
use crate::{display, places, say};
use gnm::gpu::{Access, Buffer, Format, Image, ImageDesc, ImageKind, Mark, Region, Submission, usage};
use gnm::tape::{Frame, Tape};
use gnm::{Context, Counts};
use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::{Condvar, Mutex};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::{Acquire, Relaxed, Release}};
use std::time::Instant;

static LISTS: Mutex<Vec<List>> = Mutex::new(Vec::new());
/// One of the frame's lists: as it is, or still with the context it was written down in, to be taken from there by whoever makes the frame's commands (`calls::take_over`); then also which pass it is of.
enum List {
    Whole(Box<Tape>),
    Later(usize, i32),
}
fn taken_over(l: Vec<List>) -> Vec<Tape> {
    let mut out = Vec::with_capacity(l.len() + 32);
    for l in l {
        match l {
            List::Whole(t) => out.push(*t),
            List::Later(recording, part) => out.extend(calls::take_over(recording, part)),
        }
    }
    out
}
static COUNTS: Mutex<Counts> = Mutex::new(Counts { draws: 0, dispatches: 0, passes: 0, barriers: 0, pipelines: 0, lost: 0, points: 0 });
/// The submissions of the compute queue's latest work, by its number.
static QUEUE: [AtomicU64; 16] = [const { AtomicU64::new(0) }; 16];
/// Names of pictures asked for of the next frame.
static WANTED: Mutex<Vec<String>> = Mutex::new(Vec::new());
/// A list of what frames do, asked for, and how many frames it still takes.
static TRACED: Mutex<Option<(String, u32)>> = Mutex::new(None);

/// Asks for the next frame as a file: `<own folder>/<name>.png`.
pub fn shoot(name: &str) {
    WANTED.lock().unwrap().push(name.into());
}

/// Asks for the next frames as files, every one of them: `<own folder>/<name>/<number>.png`, at most `width` wide, with `times.txt`
/// (when each was handed to the display, in milliseconds from the first, and which are pictures between the game's). For looking at motion and pacing.
/// `also`: addresses of targets, kept with each as they are at its end (`<number>-<address>.png`); then `times.txt` says too how much each of a
/// frame's passes does. `pass<number>` among them: all that this pass of each frame does, as `trace` writes it (`<number>.txt`). `every<n>`: only so many a second of the
/// game's time, whatever the frame rate is; `times.txt` says how much of it had gone.
pub fn film(name: &str, frames: u32, width: u32, also: &[&str]) {
    if FILM.lock().unwrap().is_some() {
        return say!("the film {name} waits for none: one is still under way");
    }
    film_done();
    let dir = places::get().own.join(name);
    if let Err(e) = std::fs::create_dir_all(&dir) {
        return say!("the film {name} can't be made: {e}");
    }
    let (tx, rx) = std::sync::mpsc::channel::<Still>();
    let n = name.to_string();
    let go = move || {
        let mut times = String::new();
        let mut written = 0;
        for s in rx {
            if s.submission == 0 || !core().g.wait(s.submission) {
                say!("a frame of the film {n} isn't there: the card didn't finish");
                continue;
            }
            // SAFETY: the card is done with the buffer, which holds four bytes for each pixel.
            let px = unsafe { std::slice::from_raw_parts(s.buffer.ptr(), (s.width * s.height * 4) as usize) };
            if let Err(e) = std::fs::write(dir.join(format!("{:05}.png", s.number)), png(s.width, s.height, px)) {
                say!("a frame of the film {n} can't be written: {e}");
            }
            for (at, b, w, h) in &s.also {
                // SAFETY: as above.
                let px = unsafe { std::slice::from_raw_parts(b.ptr(), (w * h * 4) as usize) };
                let _ = std::fs::write(dir.join(format!("{:05}-{at:x}.png", s.number)), png(*w, *h, px));
            }
            if !s.steps.is_empty() {
                let _ = std::fs::write(dir.join(format!("{:05}.txt", s.number)), s.steps.join("\n"));
            }
            times.push_str(&format!("{} {:.3}{}{}\n", s.number, s.time, if s.between { " between" } else { "" }, s.note));
            written += 1;
        }
        if let Err(e) = std::fs::write(dir.join("times.txt"), times) {
            say!("the film's times can't be written: {e}");
        }
        say!("film {n}: {written} frames");
    };
    match std::thread::Builder::new().name("film".into()).spawn(go) {
        Ok(h) => *WRITER.lock().unwrap() = Some(h),
        Err(e) => return say!("the film {name} can't be made: {e}"),
    }
    let pass = also.iter().find_map(|a| a.strip_prefix("pass")).map(|n| format!("pass {n}"));
    if pass.is_some() {
        gnm::trail::take_trace(&core().space);
        gnm::trail::VALUES.store(true, Relaxed);
        gnm::trail::TRACING.store(true, Relaxed);
    }
    let every = also.iter().find_map(|a| a.strip_prefix("every")?.parse::<f32>().ok()).map_or(0.0, |n| 1.0 / n.max(0.1));
    let also = also.iter().filter_map(|a| u64::from_str_radix(a, 16).ok()).collect();
    *FILM.lock().unwrap() = Some(Film { left: frames, number: 0, width: width.max(64), start: None, to: tx, also, pass, every, since: every, game: 0.0 });
}
/// A film under way: how many frames it still takes, the next one's number, how wide, since when, and where its frames go.
struct Film {
    left: u32,
    number: u32,
    width: u32,
    start: Option<Instant>,
    to: std::sync::mpsc::Sender<Still>,
    also: Vec<u64>,
    pass: Option<String>,
    /// So much of the game's time from one picture to the next (0: every frame), how much has gone since the last, and in all.
    every: f32,
    since: f32,
    game: f32,
}
/// One of a film's frames on its way to the disk.
struct Still {
    also: Vec<(u64, Buffer, u32, u32)>,
    note: String,
    steps: Vec<String>,
    buffer: Buffer,
    width: u32,
    height: u32,
    submission: u64,
    number: u32,
    time: f64,
    between: bool,
}
static FILM: Mutex<Option<Film>> = Mutex::new(None);
/// The thread writing the latest film.
static WRITER: Mutex<Option<std::thread::JoinHandle<()>>> = Mutex::new(None);
/// Waits until the film under way has all its pictures, so long at most, and until they are on the disk.
pub fn filmed_all(most: std::time::Duration) {
    let since = std::time::Instant::now();
    while FILM.lock().unwrap().is_some() && since.elapsed() < most {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    film_done();
}
/// Ends a film under way where it is and waits until all of it is on the disk.
pub fn film_done() {
    FILM.lock().unwrap().take();
    if let Some(h) = WRITER.lock().unwrap().take() {
        let _ = h.join();
    }
}

/// Asks for all of the engine's targets as they are at the end of the next frame: a folder of small pictures.
/// With addresses: only those there, in full size and with the bits they really hold.
pub fn shoot_targets(name: &str, only: &[&str]) {
    *TARGETS.lock().unwrap() = Some((name.into(), only.iter().filter_map(|a| u64::from_str_radix(a, 16).ok()).collect()));
}
static TARGETS: Mutex<Option<(String, Vec<u64>)>> = Mutex::new(None);

/// The same of the next pictures between frames, so many of them: a folder each, `<name>-0` and on.
pub fn shoot_between(name: &str, many: u32, only: &[&str]) {
    *BETWEEN.lock().unwrap() = Some((name.into(), only.iter().filter_map(|a| u64::from_str_radix(a, 16).ok()).collect(), 0, many));
}
static BETWEEN: Mutex<Option<(String, Vec<u64>, u32, u32)>> = Mutex::new(None);
/// For one of them, behind its commands: whoever sends those calls what this gives back.
pub fn between_shot(l: &mut Vec<Submission>) -> Option<impl FnOnce(u64) + Send + use<>> {
    let mut b = BETWEEN.lock().unwrap();
    let (name, only, k, many) = b.as_mut()?;
    let (name, all) = (format!("{name}-{k}"), take_targets(l, only));
    *k += 1;
    if k >= many {
        *b = None;
    }
    Some(move |sent| save_targets(&name, all, sent))
}

/// Asks for small pictures of what every step of the next frame leaves, in order: a folder of them. With passes named: only of
/// those, in full size.
pub fn look(name: &str, passes: &[&str]) {
    *gnm::trail::ONLY.lock() = passes.iter().map(|p| format!("pass {p}")).collect();
    *LOOKED.lock().unwrap() = Some((name.into(), 3));
}
/// What is asked for, and how many frames it still takes.
static LOOKED: Mutex<Option<(String, u32)>> = Mutex::new(None);
fn looked(submission: u64) {
    use gnm::trail::{LOOKING, take_looks};
    let mut l = LOOKED.lock().unwrap();
    let Some((name, left)) = l.as_mut() else { return };
    *left -= 1;
    // (Some lists of the next frame are recorded before this one is handed over: the one after it is the first to be whole.)
    LOOKING.store(*left > 0, Relaxed);
    let all = take_looks();
    if *left == 0 {
        let all = all.into_iter().map(|x| (x.what, x.buffer, x.size.0, x.size.1, x.depth)).collect();
        save_targets(name, all, submission);
        *l = None;
    }
}

/// Asks for a list of everything the next two frames do: `<own folder>/<name>.txt`.
pub fn trace(name: &str, frames: u32) {
    *TRACED.lock().unwrap() = Some((name.into(), frames.max(1) + 1));
    TRACED_NEW.store(true, Relaxed);
}
/// The frame at hand is recorded in part already: it isn't one of those.
static TRACED_NEW: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
fn traced() {
    use gnm::trail::{TRACING, take_trace};
    let mut t = TRACED.lock().unwrap();
    let Some((name, left)) = t.as_mut() else { return };
    *left -= 1;
    match left {
        // (From here on: what is recorded of the frame already isn't of it.)
        _ if TRACED_NEW.swap(false, Relaxed) => {
            TRACING.store(true, Relaxed);
            take_trace(&core().space);
        }
        1.. => gnm::trail::traced(vec![gnm::trail::Step { what: "--- the next frame".into(), arguments: None }]),
        _ => {
            TRACING.store(false, Relaxed);
            let l = take_trace(&core().space);
            match std::fs::write(places::get().own.join(format!("{name}.txt")), l.join("\n")) {
                Ok(()) => say!("{} steps in {name}", l.len()),
                Err(e) => say!("the list {name} can't be written: {e}"),
            }
            *t = None;
        }
    }
}

/// Asks which draws of a frame leave something at a pixel, and what they are given: `<own folder>/<name>.txt`.
pub fn pick(name: &str, x: u32, y: u32) {
    *PICKED.lock().unwrap() = Some((name.into(), 3));
    gnm::trail::PICK.store(1 << 31 | y << 16 | x, Relaxed);
}
static PICKED: Mutex<Option<(String, u32)>> = Mutex::new(None);
fn picked(submission: u64) {
    use gnm::trail::{PICK, take_picked};
    let mut p = PICKED.lock().unwrap();
    let Some((name, left)) = p.as_mut() else { return };
    *left -= 1;
    let (c, l) = (core(), take_picked());
    c.g.wait(submission);
    let mut out = String::new();
    for x in &l {
        let n = c.g.answer(gnm::gpu::Query::Samples, x.question).unwrap_or(0);
        if n > 0 && *left == 0 {
            out += &format!("=== {n} of the pixel: {}\n", x.what);
            for (name, user) in &x.programs {
                out += &format!("--- {name}: registers {user:x?}\n");
                // (Still as it was: the engine turns its rings only after this.)
                gnm::watch::tables(c, user, 96).iter().for_each(|t| out += &format!("{t}\n"));
            }
        }
    }
    if *left > 0 {
        return;
    }
    PICK.store(0, Relaxed);
    let _ = std::fs::write(places::get().own.join(format!("{name}.txt")), out);
    say!("{} draws looked at for {name}", l.len());
    *p = None;
}

/// Asks for what memory a frame's steps reach for: `<own folder>/<name>.txt`: a line for each stretch, with how many of its 4 KB are
/// still as they came out of a file (`files::KEEP`), changed since, or never came from one.
pub fn census(name: &str) {
    *COUNTED.lock().unwrap() = Some((name.into(), 3));
}
static COUNTED: Mutex<Option<(String, u32)>> = Mutex::new(None);
/// Asks for what the steps of two frames, one after the other, are given in small pieces of memory (constants, tables, a few vertices):
/// `<own folder>/<name>-0.txt` and `-1.txt`, a line for each piece read (what reads it, where, how long, where in the `.bin` beside it).
pub fn constants(name: &str) {
    *GIVEN.lock().unwrap() = Some((name.into(), 4));
}
static GIVEN: Mutex<Option<(String, u32)>> = Mutex::new(None);
/// Pieces up to this size.
const SMALL: u64 = 64 << 10;
fn given() {
    use gnm::trail::{COUNTING, take_touched};
    let mut g = GIVEN.lock().unwrap();
    let Some((name, left)) = g.as_mut() else { return };
    *left -= 1;
    COUNTING.store(*left > 0, Relaxed);
    let l = take_touched();
    if *left > 1 {
        return;
    }
    let (mut text, mut bytes) = (String::new(), Vec::new());
    let mut at = std::collections::HashMap::new();
    let blocks: Vec<(u64, u64)> = crate::memory::BLOCKS.lock().unwrap().iter().map(|b| (b.0 as u64, (b.0 + b.1) as u64)).chain([super::placement::frames_block(), super::both::block()].map(|b| (b.0 as u64, (b.0 + b.1) as u64))).collect();
    for (what, from, to, how) in &l {
        let n = to.saturating_sub(*from);
        if *how != 'r' || n == 0 || n > SMALL || !blocks.iter().any(|b| *from >= b.0 && *to <= b.1) {
            continue;
        }
        let o = *at.entry((*from, *to)).or_insert_with(|| {
            let o = bytes.len();
            // SAFETY: the processor's side of the game's memory, still as it was for this frame.
            bytes.extend_from_slice(unsafe { std::slice::from_raw_parts(*from as *const u8, n as usize) });
            o
        });
        text += &format!("{what} {from:x} {n:x} {o:x}\n");
    }
    let k = 1 - *left;
    let own = &places::get().own;
    let _ = std::fs::write(own.join(format!("{name}-{k}.txt")), text);
    let _ = std::fs::write(own.join(format!("{name}-{k}.bin")), bytes);
    if *left == 0 {
        say!("the constants of two frames in {name}");
        *g = None;
    }
}
/// Asks whether the card has what the game's side has, wherever the programs of a frame read and the card itself didn't write in the sixty
/// before: `<own folder>/<name>.txt`, a line for each stretch that differs. (What the game wrote and nobody sent shows up here, and nowhere else.)
pub fn compare(name: &str) {
    *COMPARED.lock().unwrap() = Some(Compared { name: name.into(), left: 60, wrote: Vec::new() });
}
struct Compared {
    name: String,
    left: u32,
    wrote: Vec<(u64, u64)>,
}
static COMPARED: Mutex<Option<Compared>> = Mutex::new(None);
/// Both sides of what a frame reads: the stretches (where, how much, by whom), the game's side as it was handed over, the card's.
type Sides = (String, Vec<(u64, u64, String)>, Vec<u8>, Arc<gnm::gpu::Buffer>);
/// Stretches in order, those that touch as one.
fn joined(mut l: Vec<(u64, u64)>) -> Vec<(u64, u64)> {
    l.sort_unstable();
    let mut out: Vec<(u64, u64)> = vec![];
    for (a, b) in l {
        match out.last_mut() {
            Some(o) if a <= o.1 => o.1 = o.1.max(b),
            _ => out.push((a, b)),
        }
    }
    out
}
/// In front of a frame's lists, behind what is sent for them.
fn both_sides(lists: &mut Vec<gnm::tape::Tape>) -> Option<Sides> {
    use gnm::trail::{COUNTING, take_touched};
    /// Stretches longer than this are looked at from their beginning only.
    const LONG: u64 = 4 << 20;
    let mut c = COMPARED.lock().unwrap();
    let x = c.as_mut()?;
    COUNTING.store(x.left > 0, Relaxed);
    let l = take_touched();
    // (A step may be given a whole block to write to and use a little of it, as those that unpack meshes: that says nothing. The effects' table of looks was missed so.)
    const WHOLE: u64 = 64 << 20;
    x.wrote.extend(l.iter().filter(|t| t.3 == 'w' && t.2 > t.1 && t.2 - t.1 < WHOLE).map(|t| (t.1, t.2)));
    if x.left > 0 {
        x.left -= 1;
        return None;
    }
    let Compared { name, mut wrote, .. } = c.take()?;
    wrote.extend(super::both::beyond_lamps());
    let (wrote, twins) = (joined(wrote), super::placement::twins());
    let mut read: Vec<(u64, u64, String)> = l.into_iter().filter(|t| t.3 != 'w' && t.2 > t.1).map(|(who, a, b, _)| (a, b.min(a + LONG), who)).collect();
    read.retain(|r| twins.iter().any(|b| r.0 >= b.0 && r.1 <= b.1));
    read.sort();
    let (mut parts, mut end) = (vec![], 0);
    for (a, b, who) in read {
        // (Each byte once, without those the card wrote.)
        let first = a.max(end);
        let mut from = first;
        end = end.max(b);
        for w in wrote.iter().filter(|w| w.1 > first && w.0 < b) {
            if w.0 > from {
                parts.push((from, w.0 - from, who.clone()));
            }
            from = from.max(w.1);
        }
        if b > from {
            parts.push((from, b - from, who));
        }
    }
    let mut game = Vec::new();
    parts.retain(|p| {
        let at = game.len();
        game.resize(at + p.1 as usize, 0);
        let there = sys::memory::peek(p.0 as usize, &mut game[at..]);
        if !there {
            game.truncate(at);
        }
        there
    });
    let card = Arc::new(core().g.readback_buffer(game.len().max(4) as u64).inspect_err(|e| say!("no room to compare: {e}")).ok()?);
    let (mut at, mut copies) = (0, vec![]);
    for p in &parts {
        copies.extend(core().space.find(p.0).map(|(b, o)| (b, o, at, p.1)));
        at += p.1;
    }
    let to = card.clone();
    let list = core().list(move |c| {
        c.buffers(gnm::gpu::Access::All, gnm::gpu::Access::CopyFrom);
        c.barriers();
        copies.iter().for_each(|&(b, o, at, n)| c.copy_buffer(b, o, &to, at, n));
        c.buffers(gnm::gpu::Access::CopyTo, gnm::gpu::Access::All);
    });
    lists.insert(0, list);
    Some((name, parts, game, card))
}
/// Asks what of all a frame's steps read the game has changed by the time it hands the next one over: `<own folder>/<name>.txt`, a line for each
/// stretch. (Whoever draws a frame once more after that time, `between`, must have kept it.)
pub fn fleeting(name: &str) {
    *FLEETING.lock().unwrap() = Some((name.into(), 3, Vec::new()));
}
/// What it is called, frames to go, and the last frame's: where, by whom it is read, what was there.
type Fleeting = (String, u32, Vec<(u64, String, Vec<u8>)>);
static FLEETING: Mutex<Option<Fleeting>> = Mutex::new(None);
fn flown() {
    use gnm::trail::{COUNTING, take_touched};
    /// Stretches longer than this are looked at from their beginning only.
    const LONG: u64 = 1 << 20;
    let mut f = FLEETING.lock().unwrap();
    let Some((name, left, was)) = f.as_mut() else { return };
    *left -= 1;
    COUNTING.store(*left > 1, Relaxed);
    let l = take_touched();
    if *left == 1 {
        let mut seen = std::collections::HashSet::new();
        for (who, a, b, how) in l {
            if how == 'w' || b <= a || !seen.insert((a, b)) {
                continue;
            }
            let mut v = vec![0; (b - a).min(LONG) as usize];
            if sys::memory::peek(a as usize, &mut v) {
                was.push((a, format!("{how} {who}"), v));
            }
        }
    }
    if *left > 0 {
        return;
    }
    let (mut out, mut n) = (String::new(), 0);
    for (a, who, v) in was.iter() {
        let mut now = vec![0; v.len()];
        if sys::memory::peek(*a as usize, &mut now) && now != *v {
            let first = v.iter().zip(&now).position(|(x, y)| x != y).unwrap_or(0);
            let count = v.iter().zip(&now).filter(|(x, y)| x != y).count();
            n += 1;
            out += &format!("{a:x}+{:x} {who}: {count} bytes changed, the first at +{first:x}\n", v.len());
        }
    }
    say!("{n} of {} stretches a frame reads were changed before the next was handed over: {name}", was.len());
    let _ = std::fs::write(places::get().own.join(format!("{name}.txt")), out);
    *f = None;
}
/// The frame it was asked for went out as submission `n`.
fn compared((name, parts, game, card): Sides, n: u64) {
    std::thread::spawn(move || {
        core().g.wait(n);
        // SAFETY: the buffer's own memory, as long as asked for, which the card is done with.
        let card = unsafe { std::slice::from_raw_parts(card.ptr(), game.len()) };
        let (mut at, mut out, mut n) = (0, String::new(), 0);
        for (from, size, who) in &parts {
            let (a, b) = (&game[at..at + *size as usize], &card[at..at + *size as usize]);
            at += *size as usize;
            // Differing pieces of 16 bytes, those close to each other as one.
            let mut l: Vec<(usize, usize)> = vec![];
            for (i, _) in a.chunks(16).zip(b.chunks(16)).enumerate().filter(|(_, (x, y))| x != y) {
                match l.last_mut() {
                    Some(o) if i <= o.1 + 16 => o.1 = i + 1,
                    _ => l.push((i, i + 1)),
                }
            }
            for (x, y) in l {
                n += 1;
                let words = |s: &[u8]| s[x * 16..].chunks_exact(4).take(8).map(|w| format!("{:08x}", u32::from_le_bytes(w.try_into().unwrap()))).collect::<Vec<_>>().join(" ");
                out += &format!("{:x} {:x} of {from:x}+{size:x} read by {who}: the game has {}, the card {}\n", from + x as u64 * 16, (y - x) * 16, words(a), words(b));
            }
        }
        say!("{} MB in {} stretches compared in {name}: {n} differ", game.len() >> 20, parts.len());
        let _ = std::fs::write(places::get().own.join(format!("{name}.txt")), out);
    });
}
fn counted() {
    use gnm::trail::{COUNTING, take_touched};
    let mut c = COUNTED.lock().unwrap();
    let Some((name, left)) = c.as_mut() else { return };
    *left -= 1;
    COUNTING.store(*left > 0, Relaxed);
    let l = take_touched();
    if *left == 1 {
        // (All that was written since the start and didn't come from a file, or was changed after; what is noted next is from here on.)
        let mut out = String::new();
        for (at, size) in crate::memory::BLOCKS.lock().unwrap().iter() {
            for a in sys::memory::written(*at, *size) {
                match crate::files::as_read(a as u64) {
                    Some(true) => {}
                    s => out += &format!("{a:x} {}\n", if s.is_some() { "changed" } else { "new" }),
                }
            }
        }
        let _ = std::fs::write(places::get().own.join(format!("{name}-ever.txt")), out);
    }
    if *left > 0 {
        return;
    }
    let mut out = String::new();
    for (at, size, pool, by) in crate::scripts::PIECES.lock().unwrap().iter() {
        out += &format!("piece {at:x} {size:x} {:x} 0 0 {}\n", pool - host::base() as u64, by.iter().map(|a| format!("{a:x}")).collect::<Vec<_>>().join(","));
    }
    // (And what the processor wrote to since the last frame's end, where that is noted.)
    for (at, size) in crate::memory::BLOCKS.lock().unwrap().iter() {
        let mut l = sys::memory::written(*at, *size).into_iter().peekable();
        while let Some(a) = l.next() {
            let mut b = a + 4096;
            while l.next_if(|x| *x == b).is_some() {
                b += 4096;
            }
            let new = (a as u64 >> 12..b as u64 >> 12).filter(|p| crate::files::as_read(p << 12).is_some()).count();
            out += &format!("cpu {a:x} {b:x} {new} 0 0 -\n");
        }
    }
    for (what, from, to, how) in &l {
        let (mut same, mut changed, mut other) = (0, 0, 0);
        for p in from >> 12..to.saturating_sub(1).max(*from).min(from + (64 << 20)) >> 12 {
            match crate::files::as_read(p << 12) {
                Some(true) => same += 1,
                Some(false) => changed += 1,
                None => other += 1,
            }
        }
        out += &format!("{how} {from:x} {to:x} {same} {changed} {other} {what}\n");
    }
    let _ = std::fs::write(places::get().own.join(format!("{name}.txt")), out);
    say!("{} stretches in {name}", l.len());
    *c = None;
}

/// Asks for how long the card takes for each part of the next frames: `<own folder>/<name>.txt`.
pub fn times(name: &str, frames: u32) {
    // (Every submission counts as one there, the compute queue's small ones too: frames are counted here.)
    *TIMED.lock().unwrap() = Some((name.into(), frames, Vec::new()));
    gnm::trail::WHOLE.store(u32::MAX, Relaxed);
}
/// What every pass of a frame has to do: how many triangles, runs of vertex programs, triangles left, and pixels worked out, in pictures' worth of the scene's size
/// (the mean of ten frames; nothing else on the card changes it).
pub fn work(name: &str) {
    *WORK.lock().unwrap() = Some((name.into(), 0));
}
static WORK: Mutex<Option<(String, u32)>> = Mutex::new(None);
fn worked(submission: u64) {
    const FRAMES: u32 = 10;
    let mut w = WORK.lock().unwrap();
    let Some((name, n)) = w.as_mut() else { return };
    gnm::trail::WORK.store(*n < FRAMES, Relaxed);
    *n += 1;
    // (A few frames later nothing recorded with it is left.)
    if *n < FRAMES + 4 {
        return;
    }
    core().g.wait(submission);
    let mut l: std::collections::HashMap<String, (u32, [f64; 4])> = Default::default();
    for (what, k) in gnm::trail::take_work(core().g) {
        let e = l.entry(what).or_default();
        e.0 += 1;
        e.1.iter_mut().zip(k).for_each(|(a, b)| *a += b as f64);
    }
    let picture = { let s = super::size::wished().1; s.0 as f64 * s.1 as f64 };
    let f = FRAMES as f64;
    let mut l: Vec<_> = l.into_iter().collect();
    l.sort_by(|a, b| b.1.1[3].total_cmp(&a.1.1[3]));
    let line = |n: f64, w: [f64; 4], what: &str| format!("{:6.1} {:9.1} {:9.1} {:9.1} {:8.3}  {what}", n / f, w[0] / f / 1e3, w[1] / f / 1e3, w[2] / f / 1e3, w[3] / f / picture);
    let all = l.iter().fold((0.0, [0.0; 4]), |s, x| (s.0 + x.1.0 as f64, std::array::from_fn(|i| s.1[i] + x.1.1[i])));
    let head = "pieces  thousand triangles, vertices, triangles left;  pixels worked out, in pictures";
    let text = std::iter::once(head.to_string()).chain([line(all.0, all.1, "all")]).chain(l.iter().map(|x| line(x.1.0 as f64, x.1.1, &x.0))).collect::<Vec<_>>().join("\n");
    say!("work {name}: {}", line(all.0, all.1, "in all"));
    if let Err(e) = std::fs::write(crate::places::get().own.join(format!("{name}-work.txt")), text) {
        say!("the work can't be written: {e}");
    }
    *w = None;
}
/// What is asked for, how many frames, and how many submissions had been timed at each one's end.
static TIMED: Mutex<Option<(String, u32, Vec<usize>)>> = Mutex::new(None);
/// A part's name for the list: a pass by its targets, however many recordings it is cut into; compute work by its program where a
/// level holds one alone, else as one of the mixed ones (whose make-up changes from frame to frame).
fn part_of(what: &str) -> String {
    let w = what.trim_end_matches(", its first part");
    if !w.starts_with("level ") {
        return w.to_string();
    }
    let mut l: Vec<&str> = w.split(" cs ").skip(1).filter_map(|x| x.get(..16)).collect();
    l.sort_unstable();
    l.dedup();
    match l[..] {
        [one] => format!("cs {one}"),
        _ => "levels of several programs".into(),
    }
}
/// The card's own line of three frames in the middle of those timed: each recording's parts, when they began and how long they took, in microseconds: `<name>-line.txt`, `tools/cardline.py`.
fn line_of(name: &str, all: &[Vec<(u64, String)>], ends: &[usize]) {
    let k = ends.len() / 2;
    let (Some(from), Some(to)) = (ends.get(k.saturating_sub(1)), ends.get((k + 2).min(ends.len() - 1))) else { return };
    let us = core().g.caps.timestamps_ns as f64 / 1e3;
    let some = all.get(*from..*to).unwrap_or_default();
    let Some(first) = some.iter().flatten().map(|x| x.0).min() else { return };
    let mut out = String::new();
    for (i, l) in some.iter().enumerate() {
        let frame = ends.partition_point(|e| *e <= from + i);
        for (a, b) in l.iter().zip(l.iter().skip(1)) {
            out += &format!("{frame}\t{i}\t{:.1}\t{:.1}\t{}\n", (a.0 - first) as f64 * us, b.0.saturating_sub(a.0) as f64 * us, b.1);
        }
    }
    let _ = std::fs::write(places::get().own.join(format!("{name}-line.txt")), out);
}
fn timed(submission: u64) {
    let mut t = TIMED.lock().unwrap();
    let Some((name, frames, ends)) = t.as_mut() else { return };
    // (The first of them had begun before anything was timed: it only says where the next one begins.)
    ends.push(gnm::trail::whole_so_far());
    if ends.len() <= *frames as usize {
        return;
    }
    gnm::trail::WHOLE.store(0, Relaxed);
    core().g.wait(submission);
    let moments = gnm::trail::take_moments(core().g);
    line_of(name, &moments, ends);
    let ns = core().g.caps.timestamps_ns as f64;
    let since = |l: &Vec<(u64, String)>| -> Vec<(f64, String)> {
        let mut before = None;
        l.iter().map(|(t, what)| (before.replace(*t).map_or(0.0, |b| t.saturating_sub(b) as f64 * ns), what.clone())).collect()
    };
    let all: Vec<_> = moments.iter().map(since).collect();
    // By part: what it took in each frame, and how many pieces it had in all. (The best of many frames is what the card needs for it: other
    // programs' turns on the card fall into some part of every frame, seldom into the same one.)
    let mut parts: std::collections::HashMap<String, (Vec<f64>, u32)> = Default::default();
    let mut totals = Vec::new();
    let n = *frames as usize;
    for (k, w) in ends.windows(2).enumerate() {
        let mut total = 0.0;
        for (t, what) in all.get(w[0]..w[1]).unwrap_or_default().iter().flatten() {
            let p = parts.entry(part_of(what)).or_default();
            p.0.resize(n, 0.0);
            (p.0[k], p.1) = (p.0[k] + t / 1e6, p.1 + 1);
            total += t / 1e6;
        }
        totals.push(total);
    }
    let n = n as f64;
    let middle = |l: &[f64]| {
        let mut l = l.to_vec();
        l.sort_by(f64::total_cmp);
        l.get(l.len() / 2).copied().unwrap_or(0.0)
    };
    // (A part some frames don't have counts where it is there.)
    let least = |l: &[f64]| l.iter().copied().filter(|t| *t > 0.0).reduce(f64::min).unwrap_or(0.0);
    let mut l: Vec<(f64, f64, f64, String)> = parts.into_iter().map(|(w, (t, k))| (least(&t), middle(&t), k as f64 / n, w)).collect();
    l.sort_by(|a, b| b.1.total_cmp(&a.1));
    let (best, mid) = (l.iter().map(|x| x.0).sum::<f64>(), middle(&totals));
    let head = format!("{best:.3} ms the sum of each part's best, {:.3} the best frame, {mid:.3} the middle one, over {frames} frames in {} submissions\n    best   middle  pieces", least(&totals), all.len());
    let lines: Vec<String> = l.iter().map(|(b, m, k, w)| format!("{b:8.3} {m:8.3} {k:7.1}  {w}")).collect();
    let _ = std::fs::write(places::get().own.join(format!("{name}.txt")), format!("{head}\n{}\n", lines.join("\n")));
    say!("{frames} frames' times in {name}: {best:.2} ms the parts' best, {:.2} the best frame, {mid:.2} the middle one", least(&totals));
    *t = None;
}

fn whole(c: &mut Context) -> Tape {
    let t = c.finish();
    let (k, mut n) = (c.counts, COUNTS.lock().unwrap());
    (n.draws, n.dispatches, n.passes, n.barriers, n.lost, n.points) = (n.draws + k.draws, n.dispatches + k.dispatches, n.passes + k.passes, n.barriers + k.barriers, n.lost + k.lost, n.points + k.points);
    c.counts = Counts::default();
    t
}
/// The next of the frame's lists: which of its passes it is, by the engine's numbers.
pub fn add(c: &mut Context, part: i32) {
    let l = lists_of(c, part);
    LISTS.lock().unwrap().extend(l.map(|t| List::Whole(Box::new(t))));
}
/// One that is finished already.
pub fn add_whole(t: Box<Tape>) {
    LISTS.lock().unwrap().push(List::Whole(t));
}
/// The same, but it stays where it is until the frame's commands are made.
pub fn add_later(recording: usize, part: i32) {
    let mut l = LISTS.lock().unwrap();
    if l.capacity() == 0 {
        l.reserve(super::contexts::ALL + 16);
    }
    l.push(List::Later(recording, part));
}
/// A context's list, and what comes in front of it.
pub fn lists_of(c: &mut Context, part: i32) -> impl Iterator<Item = Tape> + use<> {
    let (mut front, mut t) = (c.front(), whole(c));
    // (What stands in front of it belongs to the same pass. It kept the number of its last use until 2026-12-24: whenever that was by chance the last pass an
    // upscaler looks for, it rested for a frame, a few times in a hundred frames with smoke or fire in them.)
    front.iter_mut().for_each(|f| f.part = part);
    t.part = part;
    front.into_iter().chain([t])
}
fn build(l: Vec<Tape>) -> Vec<Submission> {
    // (Lists for drawing's queue may use textures the helpers are still unpacking.)
    super::behind::tidy();
    let c = core();
    let mut f = Frame::default();
    l.into_iter().for_each(|t| f.add(c, t));
    c.build(c.uploads(), f, None)
}
/// The same for the second queue, beside drawing.
fn build_beside(l: Vec<Tape>, u: gnm::Uploads) -> Vec<Submission> {
    let c = core();
    let mut f = Frame::default();
    f.beside = true;
    l.into_iter().for_each(|t| f.add(c, t));
    c.build(u, f, None)
}

/// The compute queue's lists since the last line in the log: how many, their steps, those touching images, those with passes or
/// other work, handings-over that went to drawing's queue.
static KINDS: Mutex<(usize, usize, usize, usize, usize)> = Mutex::new((0, 0, 0, 0, 0));
/// Work of the compute queue, which the engine waits for before the frame is over. Each piece goes to the card at once. With
/// `ISS_BATCH=1` pieces are held until the engine's step that hands them over one by one is through, the engine waits for them
/// or the frame ends, then sent as one: about 2 submissions a frame in Seattle instead of 20. On this PC, with other ports
/// drawing, one pair of runs was faster that way and one slower (2026-12-22): to be weighed on a card nobody else uses.
pub fn submit_now(c: &mut Context, number: u32) {
    // (What programs read of a package that has just come must be there.)
    if pictures::more_to_come() {
        pictures::unpacked();
    }
    let l: Vec<Tape> = c.front().into_iter().chain([whole(c)]).collect();
    if batching() {
        let mut h = HELD.lock().unwrap();
        h.0.extend(l);
        h.1.push(number);
        // (Never too much at once, should a step hand over more than usual.)
        if h.0.len() < 512 {
            return;
        }
        let (l, numbers) = std::mem::take(&mut *h);
        drop(h);
        return send(l, &numbers);
    }
    send(l, &[number]);
}
/// Waits until the card has done all it was given so far.
pub fn done_so_far() {
    all_sent();
    let g = core().g;
    g.wait(g.next_submission() - 1);
}
/// Sends what is held of the compute queue's work.
pub fn send_held() {
    let (l, numbers) = std::mem::take(&mut *HELD.lock().unwrap());
    if !l.is_empty() {
        send(l, &numbers);
    }
}
/// The compute queue's lists handed over but not sent yet, and the engine's numbers for them.
static HELD: Mutex<(Vec<Tape>, Vec<u32>)> = Mutex::new((Vec::new(), Vec::new()));
fn batching() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("ISS_BATCH").is_ok_and(|v| v == "1"))
}
/// Microseconds the threads that hand the compute queue's work over spent making and sending it, and how many times.
static SENDING: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
fn send(l: Vec<Tape>, numbers: &[u32]) {
    let beside = beside_of(&l);
    if beside && send_apart() {
        // (What the frame's memory holds so far is taken here, while the game's other threads don't write it yet; the commands
        // are made by the sender meanwhile.)
        let u = core().uploads_beside();
        return for_the_sender(Task::Beside(l, numbers.to_vec(), u));
    }
    all_sent();
    let t = Instant::now();
    if beside {
        record_beside(l, numbers, core().uploads_beside());
    } else {
        let n = core().submit(build(l), &[], None);
        numbered(numbers, n);
    }
    SENDING[0].fetch_add(t.elapsed().as_micros() as u64, Relaxed);
    SENDING[1].fetch_add(1, Relaxed);
}
/// The compute queue's work is made into commands and sent by a thread of its own, in the order handed over, where it goes beside drawing, instead of by whoever
/// hands it over (the game's main thread, a ninth of whose time it took in the city). The game sees it done only when it waits for it, and the frame waits until all
/// of it is sent. (While the game still waited for the particles a few calls after handing them over, 2026-12-22, that only moved the waiting. `ISS_SEND_APART=0`,
/// `apart off` in a script: to compare.)
pub static SEND_APART: std::sync::LazyLock<std::sync::atomic::AtomicBool> = std::sync::LazyLock::new(|| std::sync::atomic::AtomicBool::new(std::env::var("ISS_SEND_APART").as_deref() != Ok("0")));
fn send_apart() -> bool {
    SEND_APART.load(Relaxed)
}
/// The engine's number of the last of that work that was sent.
static SENT_UP_TO: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
/// What the sender does, in the order handed over.
enum Task {
    /// Work of the compute queue's: its lists, the engine's numbers, what goes onto the card first.
    Beside(Vec<Tape>, Vec<u32>, gnm::Uploads),
    /// A whole frame: its lists, what goes onto the card first, the picture it draws and which of the two it is; whether it is to be timed; its number; what is known of it where pictures are made behind it, or else what
    /// the port's own steps in it take.
    Whole { lists: Vec<List>, uploads: gnm::Uploads, picture: Option<Arc<Image>>, shown: u32, timed: bool, number: u64, now: Option<Box<super::between::Now>>, parts: Option<Box<super::between::Parts>> },
}
/// Work waiting for the sender, and whether it is at work.
static SENDER: Mutex<(VecDeque<Task>, bool)> = Mutex::new((VecDeque::new(), false));
static SENT_ALL: Condvar = Condvar::new();
fn for_the_sender(t: Task) {
    static START: std::sync::Once = std::sync::Once::new();
    START.call_once(|| {
        let _ = std::thread::Builder::new().name("sender".into()).spawn(|| {
            sys::cores::mine(sys::cores::Side::Beside);
            sender()
        });
    });
    SENDER.lock().unwrap().0.push_back(t);
    SENT_ALL.notify_all();
}
fn sender() {
    loop {
        let task = {
            let mut q = SENDER.lock().unwrap();
            loop {
                if let Some(j) = q.0.pop_front() {
                    q.1 = true;
                    break j;
                }
                q = SENT_ALL.wait(q).unwrap();
            }
        };
        let t = Instant::now();
        match task {
            Task::Beside(l, numbers, u) => {
                let _s = sys::spans::span("commands beside", numbers.first().map_or(0, |n| *n as u64));
                record_beside(l, &numbers, u);
                SENDING[0].fetch_add(t.elapsed().as_micros() as u64, Relaxed);
                SENDING[1].fetch_add(1, Relaxed);
            }
            Task::Whole { lists, uploads, picture, shown, timed, number, now, parts } => {
                whole_frame(lists, uploads, (shown, picture), timed, number, (now, parts));
                FINISHING[0].fetch_add(t.elapsed().as_micros() as u64, Relaxed);
                FINISHING[1].fetch_add(1, Relaxed);
            }
        }
        SENDER.lock().unwrap().1 = false;
        SENT_ALL.notify_all();
    }
}
/// For tests (`slow <ms>`): so many milliseconds are lost before a frame's last commands are made. The game's main thread runs as far ahead then as it does at several hundred frames a second, also
/// where other programs keep the PC busy.
pub static HELD_UP: AtomicU32 = AtomicU32::new(0);
/// Microseconds the sender took for whole frames, and how many.
static FINISHING: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
/// The last of a frame's commands are made, all of them sent, and its picture shown.
fn whole_frame(lists: Vec<List>, mut uploads: gnm::Uploads, (shown, picture): (u32, Option<Arc<Image>>), timed: bool, number: u64, (now, parts): (Option<Box<super::between::Now>>, Option<Box<super::between::Parts>>)) {
    // (Before all else: the next frame's passes are written down in the same contexts.)
    let lists = taken_over(lists);
    // (Then: so the main thread is first wherever both want the same.)
    if let n @ 1.. = HELD_UP.load(Relaxed) {
        std::thread::sleep(std::time::Duration::from_millis(n as u64));
    }
    // (The pictures in front of it come first.)
    super::between::close(number, true);
    let _s = sys::spans::span("a frame's commands", number);
    let c = core();
    // (What the processor wrote for this frame lies in halves of rings of which the frame the card is at has the other: it is copied meanwhile, by a queue for that alone, and drawing waits for it only if it
    // isn't through by then. In front of the frame's own steps it took 0.1 to 0.7 ms in which nothing else was done.)
    if COPIED_BESIDE.load(Relaxed) && (c.g.beside_compute_only() || c.g.copies_apart())
        && let Some(u) = uploads.beside(|to| super::placement::in_rings(to) || super::both::holds(to))
    {
        c.submit_uploads(u);
    }
    let plain = |lists: Vec<Tape>, uploads: gnm::Uploads| {
        let mut f = Frame::default();
        lists.into_iter().for_each(|t| f.add(c, t));
        c.build(uploads, f, None)
    };
    let keeps = now.is_some();
    let mut l = match (now, parts) {
        (Some(now), _) => super::between::kept(lists, *now, (shown, picture.clone()), Some(uploads), |l, u| plain(l, u.unwrap_or_else(gnm::Uploads::none))),
        (_, Some(p)) => {
            let mut u = Some(uploads);
            p.commands(lists, |l| plain(l, u.take().unwrap_or_else(gnm::Uploads::none)))
        }
        _ => plain(lists, uploads),
    };
    let film = picture.as_ref().and_then(|p| film_picture(p, &mut l));
    let timing = if timed && !keeps { super::between::timed(&mut l) } else { None };
    if keeps {
        super::between::newest();
    }
    let submitted = sys::time::ticks();
    let s = sys::spans::span("submits", number);
    crate::begins::given(number, submitted);
    crate::begins::mark(number, Mark::SubmitBegin);
    let n = c.submit(l, &[], None);
    crate::begins::mark(number, Mark::SubmitEnd);
    drop(s);
    went(number, n);
    // (One that went without its work has drawn nothing: the picture before it stays a moment longer.)
    let drawn = !c.g.left_out(n);
    if drawn {
        screen::show_frame(picture.as_deref());
    }
    passed(n, submitted, timing);
    if let Some(p) = picture.filter(|_| drawn) {
        super::watching::take(&p, None);
    }
    if let Some(f) = film {
        filmed(f, n, false, Default::default());
    }
    c.frame();
    if keeps {
        super::between::handed_over(n, number, true);
    }
}
/// A frame that was timed is on its way, and those before it that are done are told of.
fn passed(n: u64, submitted: u64, timing: super::between::Took) {
    static OPEN: Mutex<Vec<(u64, u64, u64, super::between::Took)>> = Mutex::new(Vec::new());
    let c = core();
    let mut o = OPEN.lock().unwrap();
    o.extend(timing.map(|t| (n, screen::frame(), submitted, Some(t))));
    let done = c.g.finished();
    for (_, frame, submitted, t) in o.extract_if(.., |x| x.0 <= done) {
        if let Some([a, b]) = super::between::when(t) {
            let ms = b.wrapping_sub(a) as f64 * c.g.caps.timestamps_ns / 1e6;
            crate::meter::worked(ms);
            super::between::worked(ms);
            crate::begins::passed(frame, submitted, [a, b]);
        }
    }
}
/// (`beside on|off` in a script, to compare.)
pub static COPIED_BESIDE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
/// The end of a frame can be left to the sender, unless a test wants to know more of it. (What an upscaler, pictures between and the like need of the game is written down: `between::Now`,
/// `between::Parts`.) (`ISS_FRAMES_APART=0`, `whole off` in a script: to compare.)
pub static FRAMES_APART: std::sync::LazyLock<std::sync::atomic::AtomicBool> = std::sync::LazyLock::new(|| std::sync::atomic::AtomicBool::new(std::env::var("ISS_FRAMES_APART").as_deref() != Ok("0")));
fn can_go_apart() -> bool {
    fn none<T>(m: &Mutex<Option<T>>) -> bool {
        m.lock().unwrap().is_none()
    }
    static SERIAL: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| std::env::var("ISS_SERIAL").is_ok_and(|v| v == "1"));
    FRAMES_APART.load(Relaxed)
        && send_apart()
        && (!super::between::on() || super::between::goes_apart())
        && !super::between::looks_back()
        && !*SERIAL
        && gnm::trail::COUNTS.load(Relaxed) == 0
        && !gnm::trail::CASTERS.load(Relaxed)
        && WANTED.lock().unwrap().is_empty()
        && FILM.lock().unwrap().as_ref().is_none_or(|f| f.every <= 0.0 && f.pass.is_none() && f.also.is_empty())
        && none(&TARGETS)
        && none(&LOOKED)
        && none(&TRACED)
        && none(&PICKED)
        && none(&COUNTED)
        && none(&GIVEN)
        && none(&COMPARED)
        && none(&FLEETING)
        && none(&WORK)
        && none(&TIMED)
        && none(&CARD)
}
/// Waits until all the compute queue's work handed over is sent, and every frame.
pub fn all_sent() {
    let mut q = SENDER.lock().unwrap();
    while !q.0.is_empty() || q.1 {
        q = SENT_ALL.wait(q).unwrap();
    }
}
/// Waits until that work of the compute queue's is sent.
fn sent(number: u32) {
    let mut q = SENDER.lock().unwrap();
    while SENT_UP_TO.load(Acquire) < number && (!q.0.is_empty() || q.1) {
        q = SENT_ALL.wait(q).unwrap();
    }
}
/// Whether lists go beside drawing (as on the PS4, where nothing in them uses an image or a pass: images' layouts are followed
/// in one order; on a queue for compute alone nothing may draw or use an image in other ways either), and their kinds counted.
fn beside_of(l: &[Tape]) -> bool {
    let only = core().g.beside_compute_only();
    let mut beside = true;
    let mut k = KINDS.lock().unwrap();
    for t in l {
        let (steps, images, passes, other) = t.kinds();
        k.0 += 1;
        k.1 += steps;
        k.2 += (images > 0) as usize;
        k.3 += (passes + other > 0) as usize;
        beside &= images == 0 && passes == 0 && !(only && t.needs_drawing());
    }
    k.4 += !beside as usize;
    beside
}
fn numbered(numbers: &[u32], n: u64) {
    for &number in numbers {
        QUEUE[number as usize % QUEUE.len()].store(n, Relaxed);
        SENT_UP_TO.fetch_max(number, Release);
    }
}
/// Makes lists for beside drawing into commands and sends them.
fn record_beside(l: Vec<Tape>, numbers: &[u32], u: gnm::Uploads) {
    let n = if compute_timed() {
        // (The card's clock at the beginning and the end of the work, for `compute_times`.)
        let g = core().g;
        let mut s = build_beside(l, u);
        let (q0, q1) = (g.query(gnm::gpu::Query::Time), g.query(gnm::gpu::Query::Time));
        if let (Some(q0), Some(q1), Ok(mut a), Ok(mut b)) = (q0, q1, g.commands_beside(), g.commands_beside()) {
            a.note_time(q0);
            b.note_time(q1);
            s.insert(0, a.finish());
            s.push(b.finish());
            let n = core().submit_beside(s);
            TIMED_WORK.lock().unwrap().0.push((n, Instant::now(), q0, q1));
            n
        } else {
            core().submit_beside(s)
        }
    } else {
        core().submit_beside(build_beside(l, u))
    };
    numbered(numbers, n);
}
/// How many draws one of the engine's jobs writes down at most (`calls`; `split <n>` in a script; 0: the game's own way), and the most of its contexts a frame used.
pub static SPLIT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(150);
static CONTEXTS: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);
/// Whether the card is through with the compute queue's work of that number (it may not even be sent yet).
pub fn done(number: u32) -> bool {
    let n = QUEUE[number as usize % QUEUE.len()].load(Relaxed);
    SENT_UP_TO.load(Acquire) >= number && core().g.is_done(n)
}
pub fn wait_for(number: u32) {
    let _s = sys::spans::span("waits for the effects", number as u64);
    send_held();
    sent(number);
    let n = QUEUE[number as usize % QUEUE.len()].load(Relaxed);
    if n != 0 {
        if !compute_timed() {
            core().g.wait(n);
            return;
        }
        let t = Instant::now();
        let free = core().g.finished() >= n;
        core().g.wait(n);
        if !free {
            let mut w = TIMED_WORK.lock().unwrap();
            let handed = w.0.iter().find(|x| x.0 == n).map(|x| x.1);
            w.1.push((t.elapsed().as_secs_f64(), handed.map(|h| h.elapsed().as_secs_f64())));
        }
    }
}

/// Who in the game hands the compute queue's work over (where it is timed): the two innermost callers, how often.
static SUBMITTERS: Mutex<Vec<((u64, u64), u32)>> = Mutex::new(Vec::new());
pub fn submitted_by(sp: u64) {
    if !compute_timed() {
        return;
    }
    let c = crate::report::callers(sp, 2);
    let k = (c.first().copied().unwrap_or(0), c.get(1).copied().unwrap_or(0));
    let mut l = SUBMITTERS.lock().unwrap();
    match l.iter_mut().find(|x| x.0 == k) {
        Some(x) => x.1 += 1,
        None => l.push((k, 1)),
    }
}

/// Whether the compute queue's work is timed on the card (`ISS_COMPUTE_TIMES=1`, for tests).
fn compute_timed() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("ISS_COMPUTE_TIMES").is_ok_and(|v| v == "1"))
}
/// Work handed over (its number, when, the questions for the card's clock before and after it), and the main thread's waits
/// that weren't over at once (how long, and how long since that work was handed over).
static TIMED_WORK: Mutex<(Vec<(u64, Instant, u32, u32)>, Vec<(f64, Option<f64>)>)> = Mutex::new((Vec::new(), Vec::new()));
/// The line about it since the last one, where it is timed.
fn compute_times() -> Option<String> {
    if !compute_timed() {
        return None;
    }
    let g = core().g;
    let done = g.finished();
    let (on_card, waits) = {
        let mut w = TIMED_WORK.lock().unwrap();
        let (over, open): (Vec<_>, Vec<_>) = std::mem::take(&mut w.0).into_iter().partition(|x| x.0 <= done);
        w.0 = open;
        (over, std::mem::take(&mut w.1))
    };
    let ns = g.caps.timestamps_ns;
    let took: Vec<f64> = on_card.iter().filter_map(|&(_, _, q0, q1)| Some((g.answer(gnm::gpu::Query::Time, q1)?.wrapping_sub(g.answer(gnm::gpu::Query::Time, q0)?)) as f64 * ns / 1e6)).collect();
    let mean = |l: &[f64]| if l.is_empty() { 0.0 } else { l.iter().sum::<f64>() / l.len() as f64 };
    let most = |l: &[f64]| l.iter().copied().fold(0.0, f64::max);
    let waited: Vec<f64> = waits.iter().map(|w| w.0 * 1e3).collect();
    let since: Vec<f64> = waits.iter().filter_map(|w| w.1).map(|x| x * 1e3).collect();
    let mut by = std::mem::take(&mut *SUBMITTERS.lock().unwrap());
    by.sort_by_key(|x| std::cmp::Reverse(x.1));
    let by: Vec<String> = by.iter().take(6).map(|((a, b), n)| format!("{n} from {a:x} < {b:x}")).collect();
    Some(format!(
        "  the compute queue's work handed over by: {}\n  the compute queue's work on the card: {} handed over, {:.2} ms each there (at most {:.2}); the main thread waited {} times, {:.2} ms each (at most {:.2}), done {:.2} ms after it was handed over",
        by.join(", "),
        on_card.len(),
        mean(&took),
        most(&took),
        waits.len(),
        mean(&waited),
        most(&waited),
        mean(&since)
    ))
}

/// How many entries each pass of a frame has, and how many of its lists: ` pass:entries/lists`.
fn does(lists: &[Tape]) -> String {
    let mut l: Vec<(i32, usize, usize)> = vec![];
    for t in lists {
        match l.iter_mut().find(|x| x.0 == t.part) {
            Some(x) => (x.1, x.2) = (x.1 + t.entries_made(), x.2 + 1),
            None => l.push((t.part, t.entries_made(), 1)),
        }
    }
    l.iter().map(|(p, n, k)| format!(" {p}:{n}/{k}")).collect()
}
// --- One frame ahead of the card ------------------------------------------------------------------------------------------------------------

/// The engine is one frame ahead of the card: with a frame made it waited until the card had finished the one before, and only then handed it over (0x1f26e7). On a PS4
/// that was next to nothing; here the frame's last commands are made then, a millisecond and more in which the card had nothing to do. So the frame goes to the card at
/// once, and the wait comes behind that, before the engine goes on: from there on all is as it was, the frame before is done and its memory free. (Low latency has
/// something to work with that way, too: frames stand in line for the card now, and the next one begins later by as much. `ISS_ONE_AHEAD=0`, `ahead off` in a script: the
/// engine's own order.)
pub static AHEAD: std::sync::LazyLock<std::sync::atomic::AtomicBool> = std::sync::LazyLock::new(|| std::sync::atomic::AtomicBool::new(std::env::var("ISS_ONE_AHEAD").as_deref() != Ok("0")));
/// The last of the game's frames that was sent, and the submissions of the last ones, by the frames' numbers.
static WENT: Mutex<(u64, [u64; 8])> = Mutex::new((0, [0; 8]));
static WENT_ON: Condvar = Condvar::new();
fn went(frame: u64, submission: u64) {
    let mut w = WENT.lock().unwrap();
    w.1[frame as usize % 8] = submission;
    w.0 = w.0.max(frame);
    WENT_ON.notify_all();
}
/// Whether the card is done with one of the last frames.
pub fn is_done_with(frame: u64) -> bool {
    let w = WENT.lock().unwrap();
    frame == 0 || w.0 >= frame && core().g.is_done(w.1[frame as usize % 8])
}
/// Until the card is done with one of the last frames.
pub fn done_with(frame: u64) {
    if frame == 0 {
        return;
    }
    let _s = sys::spans::span("waits for the card", frame);
    let n = {
        let mut w = WENT.lock().unwrap();
        while w.0 < frame {
            w = WENT_ON.wait(w).unwrap();
        }
        w.1[frame as usize % 8]
    };
    if n != 0 {
        core().g.wait(n);
    }
}
/// A frame was handed over: the engine goes on once the card is done with the one before and with the pictures between the two, or at once, where the next one waits for that on its way (`begins`).
fn before_the_next(frame: u64) {
    let ahead = AHEAD.load(Relaxed);
    if ahead && crate::begins::handed(frame) {
        return;
    }
    super::between::let_be(frame.saturating_sub(1));
    if ahead {
        let from = Instant::now();
        done_with(frame - 1);
        crate::display::held(from);
    }
}
host::for_game! {
    /// In the place of the engine's wait: nothing, or what it did.
    fn frame_before() {
        if !AHEAD.load(Relaxed) {
            done_with(handed_over());
        }
    }
}
pub fn swaps() -> Vec<host::Swap> {
    vec![host::Swap { at: 0x1f26e7, len: 53, ours: frame_before as *const () as usize }]
}

/// The game's frames handed over so far (the sender may still have the last to send).
static HANDED_OVER: AtomicU64 = AtomicU64::new(0);
pub fn handed_over() -> u64 {
    HANDED_OVER.load(Relaxed)
}
/// The same as `submit`, but for what can wait until the game is at its next frame. What the frame reads of the game's memory stays as it is until the card has marked it as
/// done, so its last commands can be made later; what goes onto the card before it is settled here.
fn hand_over_apart(i: u32) {
    let s = sys::spans::span("hands over", 0);
    pictures::flush();
    super::placement::send_rings();
    super::both::frame();
    let lists = std::mem::take(&mut *LISTS.lock().unwrap());
    let now = super::between::on().then(|| Box::new(super::between::Now::of(true)));
    let parts = if now.is_none() { super::between::parts().map(Box::new) } else { None };
    if now.is_none() {
        super::between::passed_by();
    }
    super::size::handed_over();
    super::behind::tidy();
    let timed = crate::meter::wants() || crate::begins::way() != crate::begins::Way::Off || display::lapped() || sys::spans::on() || super::between::rests();
    let number = handed_over();
    crate::begins::mark(number, Mark::Ended);
    for_the_sender(Task::Whole { lists, uploads: core().uploads(), picture: picture(i), shown: i, timed, number, now, parts });
    drop(s);
    before_the_next(number);
    tell();
    display::shown();
    super::shadows::look();
}
/// The frame is whole. `shown`: which of the two pictures for the display it was drawn to.
pub fn submit(shown: Option<u32>) {
    CONTEXTS.fetch_max(super::contexts::took(), Relaxed);
    send_held();
    if let Some(i) = shown {
        HANDED_OVER.fetch_add(1, Relaxed);
        if can_go_apart() {
            return hand_over_apart(i);
        }
    }
    all_sent();
    let c = core();
    pictures::flush();
    super::placement::send_rings();
    super::both::frame();
    let mut lists = taken_over(std::mem::take(&mut *LISTS.lock().unwrap()));
    let sides = shown.and_then(|_| both_sides(&mut lists));
    if shown.is_some() {
        flown();
    }
    let (asks, steps) = if shown.is_some() { film_asks() } else { (false, vec![]) };
    let note = (if asks { does(&lists) } else { String::new() }, steps);
    let mut l = super::between::frame(lists, shown, build);
    if shown.is_some() {
        super::size::handed_over();
    }
    let wanted = std::mem::take(&mut *WANTED.lock().unwrap());
    let mut taken = None;
    if let (Some(i), false) = (shown, wanted.is_empty()) {
        match picture(i).ok_or("there is none".to_string()).and_then(|p| take(&p)) {
            Ok((s, b, w, h)) => {
                l.push(s);
                taken = Some((b, w, h));
            }
            Err(e) => say!("the picture can't be taken: {e}"),
        }
    }
    let film = shown.and_then(picture).and_then(|p| film_picture(&p, &mut l));
    let card = shown.and_then(|_| card_copied(&mut l));
    let lamps = shown.and_then(|_| super::casts::keep_lamps(&mut l));
    let all = shown.and_then(|_| TARGETS.lock().unwrap().take()).map(|(name, only)| (name, take_targets(&mut l, &only)));
    // (Where pictures between are made the frames are timed for them already.)
    let timing = if (crate::meter::wants() || crate::begins::way() != crate::begins::Way::Off || display::lapped() || super::between::rests()) && !super::between::on() { super::between::timed(&mut l) } else { None };
    if shown.is_some() {
        super::between::newest();
    }
    let submitted = sys::time::ticks();
    if shown.is_some() {
        crate::begins::given(handed_over(), submitted);
        crate::begins::mark(handed_over(), Mark::Ended);
        crate::begins::mark(handed_over(), Mark::SubmitBegin);
    }
    let n = c.submit(l, &[], None);
    // (As in `whole_frame`.)
    let drawn = !c.g.left_out(n);
    if let Some(i) = shown {
        crate::begins::mark(handed_over(), Mark::SubmitEnd);
        went(handed_over(), n);
        if drawn {
            screen::show_frame(picture(i).as_deref());
        }
    }
    passed(n, submitted, timing);
    if let Some(p) = shown.filter(|_| drawn).and_then(picture) {
        super::watching::take(&p, None);
    }
    super::casts::kept(lamps, super::watching::latest(), n);
    // (A test: the card ends each frame before the next begins.)
    if std::env::var("ISS_SERIAL").is_ok_and(|v| v == "1") && n != 0 {
        c.g.wait(n);
    }
    if let Some((name, all)) = all {
        save_targets(&name, all, n);
    }
    if let Some((name, b, at)) = card
        && n != 0
        && c.g.wait(n)
    {
        // SAFETY: the card is done with the buffer.
        let bytes = unsafe { std::slice::from_raw_parts(b.ptr(), b.size as usize) };
        let _ = std::fs::write(places::get().own.join(format!("{name}.bin")), bytes);
        say!("the card's memory in {name}: {} KB from {at:#x}", b.size >> 10);
    }
    if let Some((b, w, h)) = taken {
        save(b, w, h, n, wanted);
    }
    if let Some(s) = sides {
        compared(s, n);
    }
    if let Some(b) = film {
        filmed(b, n, false, note);
    }
    c.frame();
    if shown.is_some() {
        looked(n);
        traced();
        counted();
        glares_told();
        super::casts::told(core().frames_so_far());
        given();
        picked(n);
        timed(n);
        worked(n);
        super::between::handed_over(n, handed_over(), false);
        before_the_next(handed_over());
        tell();
        display::shown();
        super::shadows::look();
    } else if AHEAD.load(Relaxed) {
        // (A frame without a picture has no number of its own: the one it follows is the last that has.)
        done_with(handed_over());
    }
}

/// For tests (`glares <frames>`): how many points of each lamp with a glare were seen, with the depth test and without, frame by frame.
fn glares_told() {
    for (frame, l) in gnm::trail::counts(core()) {
        let pairs: Vec<String> = l.chunks(2).map(|p| format!("{}/{}", p[0].1, p.get(1).map_or(0, |x| x.1))).collect();
        say!("glares of frame {frame}: {}", pairs.join(" "));
    }
}

/// Asks for a stretch of the card's memory as it is at the end of the next frame: `<own folder>/<name>.bin`. `at`: a place as `peek` takes it, looked up then.
pub fn card(name: &str, bytes: u64, at: &str) {
    *CARD.lock().unwrap() = Some((name.into(), at.into(), bytes));
}
static CARD: Mutex<Option<(String, String, u64)>> = Mutex::new(None);
fn card_copied(l: &mut Vec<Submission>) -> Option<(String, Buffer, u64)> {
    let (name, at, n) = CARD.lock().unwrap().take()?;
    let mut go = || -> Result<(Buffer, u64), String> {
        let g = core().g;
        // (`nothing`: where addresses without memory lead. On all but NVIDIA's cards that is one piece of zeros, and what programs write there stays.)
        if at == "nothing" {
            let b = core().space.nothing.as_ref().ok_or("there is no such place")?;
            let to = g.readback_buffer(n)?;
            let mut c = g.commands()?;
            c.buffers(Access::All, Access::CopyFrom);
            c.barriers();
            c.copy_buffer(b, 0, &to, 0, n);
            c.buffers(Access::CopyTo, Access::All);
            l.push(c.finish());
            return Ok((to, 0));
        }
        let at = match at.strip_prefix("effect:") {
            Some(name) => crate::probe::particles_of(name)? as u64,
            None => crate::probe::place(&at)? as u64,
        };
        // (A place in the program's data holds the address that is meant.)
        // SAFETY: a word of the game's, or an address the card knows.
        let at = if core().space.find(at).is_some() { at } else { unsafe { calls::rd::<u64>(at as usize) } };
        let (from, o) = core().space.find(at).ok_or(format!("the card has nothing at {at:#x}"))?;
        let to = g.readback_buffer(n)?;
        let mut c = g.commands()?;
        c.buffers(Access::All, Access::CopyFrom);
        c.barriers();
        c.copy_buffer(from, o, &to, 0, n);
        c.buffers(Access::CopyTo, Access::All);
        l.push(c.finish());
        Ok((to, at))
    };
    go().inspect_err(|e| say!("the card's memory in {name}: {e}")).ok().map(|(b, at)| (name, b, at))
}

/// While a film is under way: a copy of this picture for it.
pub fn film_picture(p: &Image, l: &mut Vec<Submission>) -> Option<Filmed> {
    let mut f = FILM.lock().unwrap();
    let f = f.as_mut()?;
    if f.every > 0.0 {
        // SAFETY: the engine's clock: how much of the game's time this frame is.
        let step = unsafe { calls::rd::<f32>(host::at(0xe16298)) }.max(0.0);
        (f.since, f.game) = (f.since + step, f.game + step);
        // (The frame nearest to its moment.)
        if f.since + step * 0.5 < f.every {
            return None;
        }
        f.since = (f.since - f.every).clamp(-f.every * 0.5, f.every * 0.5);
    }
    let k = p.desc.width.div_ceil(f.width).max(1);
    match take_sized(p, (p.desc.width / k).max(1), (p.desc.height / k).max(1)) {
        Ok((s, b, w, h)) => {
            l.push(s);
            let mut also = vec![];
            for (at, t) in pictures::targets().into_iter().filter(|t| f.also.contains(&t.0) && !t.1.is_depth()) {
                if let Ok((s, b, w, h)) = take(&t.image) {
                    l.push(s);
                    also.push((at, b, w, h));
                }
            }
            Some(Filmed { picture: (b, w, h), also })
        }
        Err(e) => {
            say!("a frame of the film can't be taken: {e}");
            None
        }
    }
}
/// What a film takes of a frame.
pub struct Filmed {
    picture: (Buffer, u32, u32),
    also: Vec<(u64, Buffer, u32, u32)>,
}
/// Whether a film under way wants to know what the passes do, and all that one of them did in the frame that is whole now.
fn film_asks() -> (bool, Vec<String>) {
    let f = FILM.lock().unwrap();
    let Some(f) = f.as_ref() else { return (false, vec![]) };
    let steps = f.pass.as_ref().map(|p| {
        let mut l = gnm::trail::take_trace(&core().space);
        l.retain(|s| s.strip_prefix(p.as_str()).is_some_and(|r| r.starts_with([' ', '|'])));
        l
    });
    (!f.also.is_empty(), steps.unwrap_or_default())
}
/// It was handed in with this submission.
pub fn filmed(Filmed { picture: (buffer, width, height), also }: Filmed, submission: u64, between: bool, (note, steps): (String, Vec<String>)) {
    let mut f = FILM.lock().unwrap();
    let Some(film) = f.as_mut() else { return };
    let start = *film.start.get_or_insert_with(Instant::now);
    let note = if film.every > 0.0 { format!("{note} game {:.4}", film.game) } else { note };
    let still = Still { buffer, width, height, submission, number: film.number, time: start.elapsed().as_secs_f64() * 1000.0, between, also, note, steps };
    film.number += 1;
    film.left -= 1;
    let _ = film.to.send(still);
    if film.left == 0 {
        if film.pass.is_some() {
            gnm::trail::TRACING.store(false, Relaxed);
            gnm::trail::VALUES.store(false, Relaxed);
        }
        // (The writer ends once its last frame is written.)
        *f = None;
    }
}

/// The picture for the display: the engine keeps two sets of targets for it.
pub fn picture(i: u32) -> Option<Arc<Image>> {
    // SAFETY: the engine's renderer object: the two sets, 0x78c bytes each.
    let w: [u32; 16] = unsafe { calls::rd(host::at(0xf1bcd0) + 0x8c4 + i as usize * 0x78c + 0x28) };
    pictures::color(&w).map(|t| t.0.image.clone())
}

/// A copy of the picture for the display as it is behind these commands.
pub fn take_shown(shown: u32, l: &mut Vec<Submission>) -> Result<(Buffer, u32, u32), String> {
    let (s, b, w, h) = take(&*picture(shown).ok_or("there is no picture")?)?;
    l.push(s);
    Ok((b, w, h))
}
/// A copy the processor can read, as 8 bits a channel whatever the picture has.
pub(super) fn take(p: &Image) -> Result<(Submission, Buffer, u32, u32), String> {
    take_sized(p, p.desc.width, p.desc.height)
}
/// The picture, made this size.
fn take_sized(p: &Image, w: u32, h: u32) -> Result<(Submission, Buffer, u32, u32), String> {
    let g = core().g;
    let (pw, ph) = (p.desc.width, p.desc.height);
    let to = g.image(&ImageDesc { kind: ImageKind::D2, format: Format(28), width: w, height: h, depth: 1, layers: 1, mips: 1, samples: 1, usage: usage::SAMPLED, cube: false })?;
    let b = g.readback_buffer((w * h * 4) as u64)?;
    let all = Region { mip: 0, layer: 0, layers: 1, offset: [0; 3], size: [w, h, 1] };
    let whole = Region { size: [pw, ph, 1], ..all };
    let mut c = g.commands()?;
    c.buffers(Access::All, Access::CopyFrom);
    c.image(&to, Access::Nothing, Access::CopyTo);
    c.barriers();
    c.blit(p, &whole, &to, &all, (pw, ph) != (w, h));
    c.buffers(Access::CopyTo, Access::CopyFrom);
    c.barriers();
    c.copy_from_image(&to, &all, &b, 0, false);
    c.buffers(Access::CopyTo, Access::All);
    Ok((c.finish(), b, w, h))
}
/// Copies of all targets, at most 480 wide, with 16-bit floats (depth whole, with 32 bits).
pub fn take_targets(l: &mut Vec<Submission>, only: &[u64]) -> Vec<(String, Arc<Buffer>, u32, u32, bool)> {
    let g = core().g;
    let mut out = Vec::new();
    for (at, t) in pictures::targets() {
        let d = t.image.desc;
        let whole = gnm::programs::whole(d.format);
        if whole || d.kind != ImageKind::D2 || !only.is_empty() && !only.contains(&at) {
            continue;
        }
        let mut go = || -> Result<(), String> {
            let depth = t.is_depth();
            let (w, h) = if depth { (d.width, d.height) } else { let k = if only.is_empty() { d.width.div_ceil(480).max(1) } else { 1 }; ((d.width / k).max(1), (d.height / k).max(1)) };
            let b = Arc::new(g.readback_buffer((w * h * if depth { 4 } else { 8 }) as u64)?);
            let mut c = g.commands()?;
            let all = |w, h| Region { mip: 0, layer: 0, layers: 1, offset: [0; 3], size: [w, h, 1] };
            c.buffers(Access::All, Access::CopyFrom);
            if depth {
                c.barriers();
                c.copy_from_image(&t.image, &all(w, h), &b, 0, false);
            } else {
                let to = g.image(&ImageDesc { kind: ImageKind::D2, format: Format(10), width: w, height: h, depth: 1, layers: 1, mips: 1, samples: 1, usage: usage::SAMPLED, cube: false })?;
                c.image(&to, Access::Nothing, Access::CopyTo);
                c.barriers();
                c.blit(&t.image, &all(d.width, d.height), &to, &all(w, h), true);
                c.buffers(Access::CopyTo, Access::CopyFrom);
                c.barriers();
                c.copy_from_image(&to, &all(w, h), &b, 0, false);
            }
            c.buffers(Access::CopyTo, Access::All);
            l.push(c.finish());
            out.push((format!("{at:x}-{}x{}-{:?}", d.width, d.height, d.format).replace([' ', '(', ')'], ""), b, w, h, depth));
            Ok(())
        };
        if let Err(e) = go() {
            say!("the target at {at:#x} can't be taken: {e}");
        }
    }
    // (What compute programs write is no target: asked for by address, every level of it.)
    for t in core().textures.made().iter().filter(|t| only.contains(&t.t.address) && !t.is_depth() && t.image.desc.kind == ImageKind::D2) {
        let d = t.image.desc;
        for mip in 0..d.mips {
            let (w, h) = ((d.width >> mip).max(1), (d.height >> mip).max(1));
            let mut go = || -> Result<(), String> {
                let b = Arc::new(g.readback_buffer((w * h * 8) as u64)?);
                let to = g.image(&ImageDesc { kind: ImageKind::D2, format: Format(10), width: w, height: h, depth: 1, layers: 1, mips: 1, samples: 1, usage: usage::SAMPLED, cube: false })?;
                let of = |mip| Region { mip, layer: 0, layers: 1, offset: [0; 3], size: [w, h, 1] };
                let mut c = g.commands()?;
                c.buffers(Access::All, Access::CopyFrom);
                c.image(&to, Access::Nothing, Access::CopyTo);
                c.barriers();
                c.blit(&t.image, &of(mip), &to, &of(0), false);
                c.buffers(Access::CopyTo, Access::CopyFrom);
                c.barriers();
                c.copy_from_image(&to, &of(0), &b, 0, false);
                c.buffers(Access::CopyTo, Access::All);
                l.push(c.finish());
                out.push((format!("{} level {mip}", t.name), b, w, h, false));
                Ok(())
            };
            if let Err(e) = go() {
                say!("{} can't be taken: {e}", t.name);
            }
        }
    }
    out
}
pub fn save_targets(name: &str, l: Vec<(String, Arc<Buffer>, u32, u32, bool)>, submission: u64) {
    let folder = places::get().own.join(name);
    let _ = std::fs::create_dir_all(&folder);
    if submission == 0 || !core().g.wait(submission) {
        return say!("the targets aren't there: the card didn't finish");
    }
    let half = |v: u16| {
        let (e, m) = ((v >> 10 & 31) as i32, (v & 1023) as f32);
        let x = if e == 0 { m / 1024.0 * 2f32.powi(-14) } else { (1.0 + m / 1024.0) * 2f32.powi(e - 15) };
        if v >> 15 != 0 { -x } else { x }
    };
    // (Brighter than one is still told apart; what is negative is shown by its size.)
    let byte = |v: f32| (v.abs().min(1e4).powf(1.0 / 2.2) * 200.0).min(255.0) as u8;
    let n = l.len();
    for (label, b, w, h, depth) in l {
        // SAFETY: the card is done with the buffer.
        let px: Vec<u8> = if depth {
            let d = unsafe { std::slice::from_raw_parts(b.ptr() as *const f32, (w * h) as usize) };
            if b.size >= (w * h * 5) as u64 {
                // (The stencil's bits 0 to 2 as red, 3 to 5 as green, 6 and 7 as blue.)
                let s = unsafe { std::slice::from_raw_parts(b.ptr().add((w * h * 4) as usize), (w * h) as usize) };
                let s: Vec<u8> = s.iter().flat_map(|v| [(v & 7) * 36, (v >> 3 & 7) * 36, (v >> 6) * 85, 255]).collect();
                let _ = std::fs::write(folder.join(format!("{} stencil.png", label.replace(['/', ':', '|'], "_"))), png(w, h, &s));
            }
            // (The numbers themselves too, where not every pass is asked for.)
            if n < 60 {
                let raw: Vec<u8> = d.iter().flat_map(|v| v.to_le_bytes()).collect();
                let _ = std::fs::write(folder.join(format!("{} {w}x{h}.f32", label.replace(['/', ':', '|'], "_"))), raw);
            }
            d.iter().flat_map(|v| [byte(v.powf(0.5)); 3].into_iter().chain([255])).collect()
        } else {
            let d = unsafe { std::slice::from_raw_parts(b.ptr() as *const [u16; 4], (w * h) as usize) };
            // (The numbers themselves too: what is undefined looks like white.)
            let raw: Vec<u8> = d.iter().flatten().flat_map(|v| v.to_le_bytes()).collect();
            let _ = std::fs::write(folder.join(format!("{} {w}x{h}.f16", label.replace(['/', ':', '|'], "_"))), raw);
            d.iter().flat_map(|p| [byte(half(p[0])), byte(half(p[1])), byte(half(p[2])), 255]).collect()
        };
        let _ = std::fs::write(folder.join(format!("{}.png", label.replace(['/', ':', '|'], "_"))), png(w, h, &px));
    }
    say!("{n} pictures in {name}");
}
pub fn save(b: Buffer, w: u32, h: u32, submission: u64, names: Vec<String>) {
    let go = move || {
        if submission == 0 || !core().g.wait(submission) {
            return say!("the picture isn't there: the card didn't finish");
        }
        // SAFETY: the card is done with the buffer, which holds four bytes for each pixel.
        let px = unsafe { std::slice::from_raw_parts(b.ptr(), (w * h * 4) as usize) };
        let mut plain = Vec::new();
        if super::hdr::on() {
            plain.extend_from_slice(px);
            super::hdr::plain(&mut plain, Some(super::bend::now()));
        } else {
            plain.extend_from_slice(px);
            super::bend::bent(&mut plain, super::bend::now());
        }
        let png = png(w, h, &plain);
        for n in names {
            match std::fs::write(places::get().own.join(format!("{n}.png")), &png) {
                Ok(()) => say!("picture {n}"),
                Err(e) => say!("the picture {n} can't be written: {e}"),
            }
        }
    };
    if let Err(e) = std::thread::Builder::new().name("picture".into()).spawn(go) {
        say!("the picture can't be written: {e}");
    }
}
/// Four bytes a pixel, the last of which (how clear it is) is left away.
pub fn png(w: u32, h: u32, px: &[u8]) -> Vec<u8> {
    let mut raw = Vec::with_capacity((w as usize * 3 + 1) * h as usize);
    for line in px.chunks_exact(w as usize * 4) {
        raw.push(0);
        raw.extend(line.as_chunks::<4>().0.iter().flat_map(|p| [p[0], p[1], p[2]]));
    }
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut part = |kind: &[u8; 4], data: &[u8]| {
        out.extend((data.len() as u32).to_be_bytes());
        let at = out.len();
        out.extend(kind);
        out.extend(data);
        let sum = !out[at..].iter().fold(!0u32, |c, b| (0..8).fold(c ^ *b as u32, |c, _| if c & 1 != 0 { c >> 1 ^ 0xedb8_8320 } else { c >> 1 }));
        out.extend(sum.to_be_bytes());
    };
    let head: Vec<u8> = w.to_be_bytes().into_iter().chain(h.to_be_bytes()).chain([8, 2, 0, 0, 0]).collect();
    part(b"IHDR", &head);
    part(b"IDAT", &miniz_oxide::deflate::compress_to_vec_zlib(&raw, 3));
    part(b"IEND", &[]);
    out
}

/// The draws of the frame before (for a lap's line).
pub fn draws() -> u32 {
    DRAWS.load(Relaxed)
}
static DRAWS: AtomicU32 = AtomicU32::new(0);
/// A line of figures every five seconds.
fn tell() {
    static LAST: Mutex<Option<(Instant, u32)>> = Mutex::new(None);
    let k = std::mem::take(&mut *COUNTS.lock().unwrap());
    DRAWS.store(k.draws as u32, Relaxed);
    let mut l = LAST.lock().unwrap();
    let (since, frames) = l.get_or_insert((Instant::now(), 0));
    *frames += 1;
    if since.elapsed().as_secs() < 5 {
        return;
    }
    let of = (*frames).max(1) as f64;
    (*since, *frames) = (Instant::now(), 0);
    let c = core();
    let (used, has) = c.g.memory_used();
    say!(
        "the last frame: {} draws, {} dispatches, {} passes, {} waits, {} left out, {} lamps' glares; {} programs ({} refused, {} to translate), {} pipelines ({} waited for since the last line, {} ms); {} pictures ({} read, {} MB of pixels since the last line, {} not to be had), {} of {} MB of the card's",
        k.draws,
        k.dispatches,
        k.passes,
        k.barriers,
        k.lost,
        k.points / 2,
        c.programs.count(),
        calls::REFUSED.load(Relaxed),
        c.programs.waiting(),
        c.programs.made.load(Relaxed),
        c.programs.waited.0.swap(0, Relaxed),
        c.programs.waited.1.swap(0, Relaxed) / 1000,
        c.textures.len(),
        pictures::TAKEN.load(Relaxed),
        pictures::SENT.swap(0, Relaxed) >> 20,
        pictures::LOST.load(Relaxed),
        used >> 20,
        has >> 20
    );
    let p = c.programs;
    let ms = |i: usize| p.spent[i].swap(0, Relaxed) / 1000;
    let (translating, parts, variants, in_variants) = (ms(0), ms(1), p.spent[2].swap(0, Relaxed), ms(3));
    let (joined, join_ms) = (p.joined.0.swap(0, Relaxed), p.joined.1.swap(0, Relaxed) / 1000);
    let waited = p.parts_waited.swap(0, Relaxed);
    let (l, late) = c.rays.met();
    if !l.is_empty() {
        say!("  rays in the place of steps: {} triangles; {late} draws in all whose programs weren't made yet", l.iter().map(|x| format!("{} of {} draws", x.0, x.1)).collect::<Vec<_>>().join(", "));
    }
    let k = std::mem::take(&mut *KINDS.lock().unwrap());
    if k.0 > 0 {
        say!("  the compute queue: {} lists, {} steps; {} touch images, {} have passes or other work; {} handed over on drawing's queue", k.0, k.1, k.2, k.3, k.4);
    }
    say!("{}", crate::heap::report());
    let sent: Vec<String> = gnm::arena::sent().into_iter().map(|(w, (n, b))| format!("{w:x}: {:.0} KB in {:.0}", b as f64 / 1024.0 / of, n as f64 / of)).collect();
    say!("  sent to the card a frame, by where it lies (4 GiB each): {}; {:.0} KB back", sent.join(", "), super::both::BACK.swap(0, Relaxed) as f64 / 1024.0 / of);
    if let Some(l) = super::between::report() {
        say!("{l}");
    }
    if let Some(l) = compute_times() {
        say!("{l}");
    }
    say!("  at most {} of {} drawing contexts in use", CONTEXTS.swap(0, Relaxed), super::contexts::ALL);
    let most = super::placement::MOST.each_ref().map(|n| n.swap(0, Relaxed) >> 10);
    say!("  at most in the rings: the processor's {} KB, commands {}, tables {}; {} pieces found no room in theirs", most[0], most[3], most[4], super::placement::ELSEWHERE.swap(0, Relaxed));
    if let Some(l) = super::particles::told() {
        say!("{l}");
    }
    let shared = gnm::tape::JOINED.each_ref().map(|n| n.swap(0, Relaxed) as f64 / of);
    say!("  lists that go on in the pass before them: {:.0} a frame, with their own {:.0}", shared[0], shared[1]);
    let strands = gnm::context::STRANDS.each_ref().map(|n| n.swap(0, Relaxed));
    if strands[0] > 0 {
        say!("  ribbons put in order: {:.1} a frame, at most {} particles", strands[0] as f64 / of, strands[1]);
    }
    let built: Vec<u32> = gnm::tape::BUILT.iter().map(|b| b.swap(0, Relaxed) / 1000).collect();
    if built.iter().any(|&b| b > 0) {
        say!("  commands made: {} ms putting compute work in order, {} ms making commands, {} ms after frames' last lists", built[0], built[1], built[2]);
    }
    let (us, n) = (FINISHING[0].swap(0, Relaxed), FINISHING[1].swap(0, Relaxed));
    if n > 0 {
        say!("  frames finished and sent apart from the main thread: {n}, {:.2} ms each", us as f64 / 1e3 / n as f64);
    }
    let (sent_us, sends) = (SENDING[0].swap(0, Relaxed), SENDING[1].swap(0, Relaxed));
    if sends > 0 {
        say!("  the compute queue's work made and sent: {sends} times, {} ms in all", sent_us / 1000);
    }
    let (unpacked, unpack_waited) = (pictures::UNPACK_COUNTS[0].swap(0, Relaxed), pictures::UNPACK_COUNTS[1].swap(0, Relaxed));
    if unpacked > 0 {
        say!("  textures unpacked by helpers: {unpacked}; waited for them {} ms", unpack_waited / 1000);
    }
    if let Some(l) = crate::moves::report() {
        say!("{l}");
    }
    let woken = crate::waits::WOKEN.swap(0, Relaxed);
    if woken > 0 {
        say!("  script threads woken at the next frame though the clock's ticks hadn't reached them (`waits.rs`): {woken}");
    }
    if let Some(l) = crate::scripts::unswept_report() {
        say!("{l}");
    }
    if let Some(l) = crate::often::told() {
        say!("{l}");
    }
    if let Some(l) = crate::sounds::told() {
        say!("{l}");
    }
    let looks = super::looks::FILLED.each_ref().map(|n| n.swap(0, Relaxed));
    if looks[1] > 0 {
        say!("  the particles' pictures: {} of {} layers filled, laid out anew {} times", looks[0], looks[1], looks[2]);
    }
    let (compute, drawing) = (p.in_frame.0.swap(0, Relaxed), p.in_frame.1.swap(0, Relaxed));
    if compute + drawing > 0 {
        say!("  pipelines a frame made itself: {compute} compute, {drawing} drawing");
    }
    let left = gnm::programs::LEFT.each_ref().map(|n| n.load(Relaxed));
    say!("  programs left on the disk until asked for: {}, {} of them asked for", left[0], left[1]);
    let (ahead, not) = (p.first_used.0.swap(0, Relaxed), p.first_used.1.swap(0, Relaxed));
    if ahead + not > 0 {
        say!("  programs used for the first time: {ahead} read from their package ahead, {not} not");
    }
    if translating + parts + in_variants + join_ms > 0 || waited > 0 {
        say!("  pipelines since the last line: {translating} ms translating and finding modules, {parts} ms for parts, {variants} variants in {in_variants} ms, {joined} joined in {join_ms} ms; {waited} waited for their parts");
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_png_has_its_parts() {
        let p = super::png(2, 1, &[1, 2, 3, 255, 4, 5, 6, 0]);
        assert_eq!(&p[..8], b"\x89PNG\r\n\x1a\n");
        // (The end's checksum is the same in every PNG.)
        assert_eq!(&p[p.len() - 12..], [0, 0, 0, 0, b'I', b'E', b'N', b'D', 0xae, 0x42, 0x60, 0x82]);
        let at = p.windows(4).position(|w| w == b"IDAT").unwrap();
        let n = u32::from_be_bytes(p[at - 4..at].try_into().unwrap()) as usize;
        assert_eq!(miniz_oxide::inflate::decompress_to_vec_zlib(&p[at + 4..at + 4 + n]).unwrap(), [0, 1, 2, 3, 4, 5, 6]);
    }
}
