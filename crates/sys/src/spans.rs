//! For development: who did what when, over a few frames, to be looked at as a picture (`spans <frames>` in a list of steps, `tools/spans.py`). While it is off a note costs one look at a number.

use std::cell::Cell;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};

static ON: AtomicBool = AtomicBool::new(false);
/// A thread's number, what it did, a number that says more, from when to when (`time::ticks`).
type Note = (u32, &'static str, u64, u64, u64);
struct Notes {
    l: Vec<Note>,
    names: Vec<String>,
}
/// What the program calls the calling thread, where it has names of its own for its threads.
pub static NAME: std::sync::OnceLock<fn() -> Option<&'static str>> = std::sync::OnceLock::new();
static NOTES: Mutex<Notes> = Mutex::new(Notes { l: Vec::new(), names: Vec::new() });
/// So many at most (some 200 bytes of text each).
const MOST: usize = 1 << 19;

fn me() -> u32 {
    thread_local!(static ME: Cell<u32> = const { Cell::new(u32::MAX) });
    ME.with(|m| {
        if m.get() == u32::MAX {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let mut n = NOTES.lock().unwrap();
            m.set(NEXT.fetch_add(1, Relaxed));
            let name = NAME.get().and_then(|f| f()).map_or_else(|| std::thread::current().name().unwrap_or("?").to_string(), |n| n.to_string());
            n.names.resize_with(m.get() as usize + 1, String::new);
            n.names[m.get() as usize] = name;
        }
        m.get()
    })
}
/// Until it goes out of use.
pub struct Span(&'static str, u64, u64);
impl Drop for Span {
    fn drop(&mut self) {
        let to = crate::time::ticks();
        let who = me();
        let mut n = NOTES.lock().unwrap();
        if n.l.len() < MOST {
            n.l.push((who, self.0, self.1, self.2, to));
        }
    }
}
/// The calling thread does this from now until the answer goes.
#[inline]
pub fn span(what: &'static str, which: u64) -> Option<Span> {
    ON.load(Relaxed).then(|| Span(what, which, crate::time::ticks()))
}
/// When something begins that the calling thread will say to be over later (`over`); 0 while nothing is noted.
#[inline]
pub fn now() -> u64 {
    if ON.load(Relaxed) { crate::time::ticks() } else { 0 }
}
/// It is over now.
#[inline]
pub fn over(what: &'static str, which: u64, from: u64) {
    if from != 0 && ON.load(Relaxed) {
        drop(Span(what, which, from));
    }
}
/// Something that was over already, by whoever it was (the card).
pub fn was(what: &'static str, which: u64, from: u64, to: u64) {
    if ON.load(Relaxed) {
        NOTES.lock().unwrap().l.push((u32::MAX, what, which, from, to));
    }
}
/// Whether notes are being taken.
pub fn on() -> bool {
    ON.load(Relaxed)
}
pub fn set(on: bool) {
    if on {
        NOTES.lock().unwrap().l.clear();
    }
    ON.store(on, Relaxed);
}
/// Every note, a line each: the thread, what, which (hexadecimal), from and to in microseconds from the first on.
pub fn told() -> String {
    let n = NOTES.lock().unwrap();
    let first = n.l.iter().map(|x| x.3).min().unwrap_or(0);
    let us = |t: u64| t.saturating_sub(first) as f64 * 1e6 / crate::time::per_second() as f64;
    n.l.iter().map(|x| format!("{}\t{}\t{:x}\t{:.1}\t{:.1}\n", n.names.get(x.0 as usize).map_or("card", |s| s), x.1, x.2, us(x.3), us(x.4))).collect()
}
