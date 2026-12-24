//! Where figures and things stand in the frame the game is drawing, as early as the engine knows it: what a picture between that one and the one before goes
//! towards (`between`).
//!
//! The engine's update is over when a frame's drawing begins. Then it goes through the world for what is to be seen: each part of a thing becomes an entry of a
//! list all views share (0x80 bytes: +0x10 the thing, +0x18 the part, +0x40 its four rows, the place less the camera's); and five jobs (0x41ad40) work out the
//! bones of all figures drawn, in the ring's memory for the card. Both are done long before the first of the frame's passes is.
//!
//! Which entries moved, the engine asks while it draws how far everything moved: it has a part's place before worked out then (0x1a1b90), by the thing and the
//! part, and the program that draws it is given that place. So what is known of a thing in one frame is found again in the next.
//!
//! (That pictures stand between two known poses: the owner's Demon's Souls port, `render/between.rs`.)

use super::calls::rd;
use super::core;
use crate::moves::Four;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU32, Ordering::*};
use std::sync::{Condvar, Mutex};
use std::time::Duration;

/// The engine's list of the figures drawn in a frame, and how many.
const FIGURES: u32 = 0x7f111e0 + 0x257b0;
const HOW_MANY: u32 = 0x7f111e0 + 0x257b8;
/// A figure (a thing with bones): where they lie for the card, how many.
const BONES: usize = 8;
const COUNT: usize = 0x54;
/// So many jobs work the bones out.
const JOBS: u32 = 5;
/// What the main view sees (an object; its first word: whose view that is), whether it sees anything; the engine's count of the jobs that gather it: 2, all are done.
const SEEN: u32 = 0x7f2d5b0;
const SEES: usize = 0xd;
const GATHERED: usize = 0xe8;
/// The entries (a pointer), and how many there are.
const ENTRIES: u32 = 0x7f2d5a0;
const ENTRIES_NUMBER: u32 = 0x7f2d5a8;
const ENTRY: usize = 0x80;
/// Which of them the main view sees: a chain of stretches (0x198f70 adds one; each begins with the next one's place), and in each the numbers of its first entry
/// and of the one behind its last.
const STRETCHES: usize = 0x4718;
const FIRST: usize = 0x10;
const END: usize = 0x62;

/// A thing and one of its parts, by the engine's own places for them: only names here, nothing is read there.
pub type Part = (usize, usize);
/// By a figure: where its bones lie for the card, how many there are.
pub type Figures = HashMap<usize, (u64, usize)>;

/// The figures of the frame that is drawn, and which frame that is the next of (`between`: so many were handed over).
struct Known {
    number: u64,
    figures: Figures,
}
static KNOWN: Mutex<Option<Known>> = Mutex::new(None);
static THERE: Condvar = Condvar::new();
/// Parts that moved in the frame that is drawn: where each was, as its program is told it.
static MOVED: Mutex<Vec<([u32; 12], Part)>> = Mutex::new(Vec::new());

/// The three numbers of each of four rows, to the last bit.
pub fn bits(m: &[f32]) -> [u32; 12] {
    std::array::from_fn(|i| m[i / 3 * 4 + i % 3].to_bits())
}

/// What is known of the frame that is handed over now: its figures, its parts that moved.
pub fn of_this() -> (Figures, Vec<([u32; 12], Part)>) {
    let moved = std::mem::take(&mut *MOVED.lock().unwrap());
    (KNOWN.lock().unwrap().take().map(|k| k.figures).unwrap_or_default(), moved)
}
fn gathered() -> bool {
    // SAFETY: the engine's own.
    unsafe {
        let s = host::at(SEEN);
        rd::<usize>(s) != 0 && rd::<u8>(s + SEES) != 0 && rd::<i32>(s + GATHERED) == 2
    }
}
/// Whether all of the frame behind `number` is known.
pub fn there(number: u64) -> bool {
    KNOWN.lock().unwrap().as_ref().is_some_and(|k| k.number == number) && gathered()
}
/// Waits for that, not for long.
pub fn wait(number: u64) {
    let k = KNOWN.lock().unwrap();
    let late = THERE.wait_timeout_while(k, Duration::from_millis(5), |k| k.as_ref().is_none_or(|k| k.number != number)).unwrap().1;
    if late.timed_out() {
        return;
    }
    // (What is seen is there first as a rule: the bones are of that.)
    for _ in 0..20 {
        if gathered() {
            return;
        }
        std::thread::sleep(Duration::from_micros(100));
    }
}
/// The figures of the frame behind `number`.
pub fn figures(number: u64) -> Option<Figures> {
    KNOWN.lock().unwrap().as_ref().filter(|k| k.number == number).map(|k| k.figures.clone())
}
/// Where these parts stand in it: four rows each, the place less its camera's (on the screen: as it is). (Only what the main view sees: a thing that is in a
/// mirror image as well stands in the list twice, the second time less the place of a camera below the ground.)
///
/// # Safety
/// When it is `there`, and before the frame behind that one begins.
pub unsafe fn places(wanted: &HashSet<Part>) -> HashMap<Part, [f32; 16]> {
    let mut l = HashMap::with_capacity(wanted.len());
    if wanted.is_empty() {
        return l;
    }
    // SAFETY: the engine's list, which nobody changes any more in that time.
    unsafe {
        let (at, n) = (rd::<usize>(host::at(ENTRIES)), rd::<i32>(host::at(ENTRIES_NUMBER)).max(0) as usize);
        if at == 0 {
            return l;
        }
        let mut s = rd::<usize>(host::at(SEEN) + STRETCHES);
        for _ in 0..n {
            if s == 0 {
                break;
            }
            for e in (rd::<u16>(s + FIRST) as usize..rd::<u16>(s + END) as usize).take_while(|i| *i < n).map(|i| at + i * ENTRY) {
                let part = (rd::<usize>(e + 0x10), rd::<usize>(e + 0x18));
                if wanted.contains(&part) {
                    l.insert(part, rd::<[f32; 16]>(e + 0x40));
                }
            }
            s = rd(s);
        }
    }
    l
}

host::for_game! {
    /// One of the jobs for the bones; the last to end says that all are there.
    fn bones(a: usize, b: usize) {
        own::bones()(a, b);
        static DONE: AtomicU32 = AtomicU32::new(0);
        if DONE.fetch_add(1, AcqRel) % JOBS != JOBS - 1 || !core().keeping.load(Relaxed) {
            return;
        }
        // SAFETY: the engine's own list, whole until the next frame's drawing begins.
        let figures = unsafe {
            let (l, n) = (rd::<usize>(host::at(FIGURES)), rd::<i32>(host::at(HOW_MANY)).max(0) as usize);
            (0..n).map(|i| rd::<usize>(l + 8 * i)).map(|f| (f, (rd::<u64>(f + BONES), rd::<u16>(f + COUNT) as usize))).collect()
        };
        *KNOWN.lock().unwrap() = Some(Known { number: super::between::number(), figures });
        THERE.notify_all();
    }
    #[allow(improper_ctypes_definitions)]
    fn before(eye: Four, to: usize, thing: usize, part: usize, mesh: usize) -> usize {
        let r = own::before()(eye, to, thing, part, mesh);
        if core().keeping.load(Relaxed) {
            // SAFETY: what the engine has just put there.
            let m = unsafe { rd::<[f32; 16]>(to) };
            MOVED.lock().unwrap().push((bits(&m), (thing, part)));
        }
        r
    }
}
host::ours! {
    bones(also): 0x41ad40, fn(usize, usize), bones;
    before(also): 0x1a1b90, fn(Four, usize, usize, usize, usize) -> usize, before;
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_place_by_its_bits() {
        let m: Vec<f32> = (0..16).map(|i| i as f32).collect();
        assert_eq!(bits(&m), [0.0f32, 1.0, 2.0, 4.0, 5.0, 6.0, 8.0, 9.0, 10.0, 12.0, 13.0, 14.0].map(f32::to_bits));
    }
}
