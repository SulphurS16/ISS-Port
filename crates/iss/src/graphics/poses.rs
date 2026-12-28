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
use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering::*};
use std::sync::{Arc, Condvar, Mutex};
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
    figures: Arc<Figures>,
}
static KNOWN: Mutex<Option<Known>> = Mutex::new(None);
static THERE: Condvar = Condvar::new();
/// Parts that moved in the frame that is drawn: where each was, as its program is told it.
static MOVED: Mutex<Vec<([u32; 12], Part)>> = Mutex::new(Vec::new());

/// The three numbers of each of four rows, to the last bit.
pub fn bits(m: &[f32]) -> [u32; 12] {
    std::array::from_fn(|i| m[i / 3 * 4 + i % 3].to_bits())
}

/// What is known of the frame that is handed over now, the one behind `number`: its figures, its parts that moved. (The figures stay: the pictures in front of this frame may still ask for them.)
pub fn of_this(number: u64) -> (Arc<Figures>, Vec<([u32; 12], Part)>) {
    let moved = std::mem::take(&mut *MOVED.lock().unwrap());
    (figures(number).unwrap_or_default(), moved)
}
fn gathered() -> bool {
    // SAFETY: the engine's own.
    unsafe {
        let s = host::at(SEEN);
        rd::<usize>(s) != 0 && rd::<u8>(s + SEES) != 0 && rd::<i32>(s + GATHERED) == 2
    }
}
/// What the main view sees in the frame that is drawn: the engine's entries and which of them, kept as soon as its jobs have them all. **The engine clears its list once it has drawn everything**, before the
/// frame is handed over, so whoever comes a moment too late finds nothing there. (On 2026-12-28 that was so for up to two frames in three where the game has little to draw or waits for a limit: no
/// picture between came for them. Before that day they were guessed.)
struct Seen {
    number: u64,
    entries: Vec<[u64; ENTRY / 8]>,
    of: Vec<(u32, u32)>,
}
static KEPT: Mutex<Seen> = Mutex::new(Seen { number: 0, entries: Vec::new(), of: Vec::new() });
/// By whom it was kept: the jobs for the bones, the game's own thread once all was drawn, whoever makes the pictures; and by nobody.
pub static KEPT_BY: [AtomicU32; 4] = [const { AtomicU32::new(0) }; 4];
/// Keeps it, if it is there. True: it is kept.
fn keep(number: u64, by: usize) -> bool {
    let mut k = KEPT.lock().unwrap();
    if k.number == number {
        return true;
    }
    if !gathered() {
        return false;
    }
    let Seen { entries, of, .. } = &mut *k;
    entries.clear();
    of.clear();
    // SAFETY: the engine's list, whole since its jobs are through; it is looked at again behind this whether it still was.
    unsafe {
        let (at, n) = (rd::<usize>(host::at(ENTRIES)), rd::<i32>(host::at(ENTRIES_NUMBER)).max(0) as usize);
        if at != 0 {
            entries.extend_from_slice(std::slice::from_raw_parts(at as *const [u64; ENTRY / 8], n));
        }
        let mut s = rd::<usize>(host::at(SEEN) + STRETCHES);
        for _ in 0..n {
            if s == 0 {
                break;
            }
            of.push((rd::<u16>(s + FIRST) as u32, rd::<u16>(s + END) as u32));
            s = rd(s);
        }
    }
    let there = gathered();
    k.number = if there { number } else { 0 };
    if there {
        KEPT_BY[by].fetch_add(1, Relaxed);
    }
    there
}
/// All of the frame behind `number` is drawn, and the engine hasn't cleared its list yet (on the game's own thread).
pub fn seen(number: u64) {
    keep(number, 1);
}
/// Whether all of the frame behind `number` is known. (Once it is about to be handed over that is so without a word of its figures, too: it draws none.)
pub fn there(number: u64) -> bool {
    (KNOWN.lock().unwrap().as_ref().is_some_and(|k| k.number == number) || OVER.load(Acquire) == number) && KEPT.lock().unwrap().number == number
}
static OVER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
/// For tests: what is known.
pub fn state() -> String {
    // SAFETY: the engine's own.
    let (sees, gathered) = unsafe { (rd::<u8>(host::at(SEEN) + SEES), rd::<i32>(host::at(SEEN) + GATHERED)) };
    format!("known {:?}, over {}, kept {}, sees {sees}, gathered {gathered}", KNOWN.lock().unwrap().as_ref().map(|k| (k.number, k.figures.len())), OVER.load(Acquire), KEPT.lock().unwrap().number)
}
/// Waits for that until `over`: the frame behind is about to be handed over, so all of it is there by then, or it has none. (Until 2026-12-28 for 5 ms, by the clock. Where the game took longer, on a busy
/// PC or a slow one, everybody was sent on as they had gone before, in one picture and not in the next: figures, faces and lights jumped. That was one figure in ten or more in tours. Found by the
/// owner's First Light port, its 3ec1b35.)
pub fn wait(number: u64, over: &dyn Fn() -> bool) {
    let mut k = KNOWN.lock().unwrap();
    while k.as_ref().is_none_or(|k| k.number != number) && !over() {
        k = THERE.wait_timeout(k, Duration::from_millis(1)).unwrap().0;
    }
    drop(k);
    // (What is seen is there first as a rule: the bones are of that.)
    while !keep(number, 2) && !over() {
        std::thread::sleep(Duration::from_micros(100));
    }
    if over() {
        OVER.store(number, Release);
        if KEPT.lock().unwrap().number != number {
            KEPT_BY[3].fetch_add(1, Relaxed);
        }
    }
}
/// The figures of the frame behind `number`.
pub fn figures(number: u64) -> Option<Arc<Figures>> {
    KNOWN.lock().unwrap().as_ref().filter(|k| k.number == number).map(|k| k.figures.clone())
}
/// By a part: where it stands.
pub type Places = gnm::quick::Map<Part, [f32; 16]>;
/// Where all parts stand that the main view sees, in a frame (none: it isn't known any more) and in the one behind it: four rows each, the place less its camera's (on the screen: as it is). (A thing that is
/// in a mirror image as well stands in the engine's list twice, the second time less the place of a camera below the ground.)
/// (`there`: whether the frame behind `number` is known.)
pub fn with_places<R>(number: u64, there: bool, f: impl FnOnce(Option<&Places>, &Places) -> R) -> R {
    // (Of the last two frames asked for, each with its number. Their room is used again: some thousand parts want a megabyte, and new pages of the system's for it took longer than all else.)
    static STOOD: Mutex<Option<[(u64, Places); 2]>> = Mutex::new(None);
    let mut s = STOOD.lock().unwrap();
    let [now, next] = s.get_or_insert_with(Default::default);
    next.1.clear();
    if there {
        let k = KEPT.lock().unwrap();
        for e in k.of.iter().flat_map(|&(from, to)| k.entries.get(from as usize..(to as usize).min(k.entries.len())).unwrap_or_default()) {
            let row = |i: usize| f32::from_bits((e[8 + i / 2] >> (32 * (i % 2))) as u32);
            next.1.insert((e[2] as usize, e[3] as usize), std::array::from_fn(row));
        }
    }
    next.0 = if there { number + 1 } else { 0 };
    let r = f((now.0 == number && number > 0).then_some(&now.1), &next.1);
    std::mem::swap(now, next);
    r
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
        let number = super::between::number();
        *KNOWN.lock().unwrap() = Some(Known { number, figures: Arc::new(figures) });
        keep(number, 0);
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
