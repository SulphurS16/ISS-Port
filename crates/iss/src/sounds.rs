//! The game's own sounds of its menus, for the port's pages.
//!
//! A sound that comes from nowhere in the world is started by its number (the hash of its name): 0x482f30, as the engine's menus do it; scripts go through
//! 0x483010 (such a one) and 0x483410 (one of an object's). Which one belongs to what was heard with `sounds on` in a list of steps (`TELL`).

use crate::moves::Four;
use crate::say;
use host::{for_game, ours, theirs};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};

/// What the game's own list of options sounds like (heard with `sounds on`, 2026-12-24): another row, another value, a bar's next step, the list opens, back
/// again.
pub const ROW: u64 = 0x8283_4aff_d1f7_cfb8;
pub const VALUE: u64 = 0x8283_4ad8_bcb1_49a2;
pub const STEP: u64 = 0xa1b1_d8f0_a8cc_2cae;
pub const PAGE: u64 = 0x012c_88ce_e0e6_12a8;
pub const BACK: u64 = 0xa471_7d63_0cf1_597e;

/// For tests: every sound that starts is told, with its number.
pub static TELL: AtomicBool = AtomicBool::new(false);

/// No sound starts (what the pointer does in one go is heard once).
pub static QUIET: AtomicBool = AtomicBool::new(false);
/// A sound's number, or none if it isn't to be heard.
fn heard(number: u64) -> u64 {
    if QUIET.load(Relaxed) { u64::MAX } else { number }
}
theirs! {
    start: 0x482f30, fn(usize, *const *const [u32; 2], u64);
    place_of: 0x47f870, fn(usize);
}
/// Starts one. For the game's main thread.
pub fn play(number: u64) {
    // (A text of the engine's kind with nothing in it, held by nobody.)
    static NOTHING: [u32; 2] = [0; 2];
    let nothing: *const [u32; 2] = &NOTHING;
    if number != 0 {
        theirs::start()(0, &nothing, number);
    }
}
// --- Where sounds are ------------------------------------------------------------------------------------------------------------------
//
// Once a frame a job (0x487180) goes through all that sounds and tells Wwise of each where it is (some things in up to 84 places at once), how fast, how far, what stands in between: a dozen
// messages for one, worked out anew from where things are. Wwise's thread takes them in and mixes in blocks of 1,024 samples, 47 a second: only what holds as a block begins is ever heard. On
// the console a frame has no more than that. At 240 frames a second one district (`msn_shdn_13`) sent 260,000 messages a second, some 40 MB, more than the thread could take in: the queue
// (512 KB) was full every fifth frame, and whoever wants to send into a full one waits until all of it is worked off. That was a frame of 12 ms among four of 2.4. So the job runs once a
// block; in between only what began to sound since is told of, as the engine leaves out what is silent. (`places each` in a script: every frame, to compare.)

/// Off: every frame.
pub static BY_BLOCKS: AtomicBool = AtomicBool::new(true);
/// The things something began to sound at since the job last ran, by Wwise's names for them.
static BEGAN: Mutex<Vec<u64>> = Mutex::new(Vec::new());
/// The block it last ran in.
static BLOCK: AtomicU32 = AtomicU32::new(u32::MAX);
/// How often it ran for all, for some, and how often there was nothing to do, since this was last asked; messages by their kind.
static RAN: [AtomicU32; 3] = [const { AtomicU32::new(0) }; 3];
static SENT: [AtomicU32; 64] = [const { AtomicU32::new(0) }; 64];
/// What a test (`sounds places`) holds against each other: the things something begins to sound at, and what Wwise is told of where they are.
#[derive(Default)]
struct Check {
    /// How often the job that tells of places has run.
    round: u64,
    /// Of each thing: the round and the block in which its place was told last.
    placed: std::collections::HashMap<u64, (u64, u32)>,
    /// Began to sound since the job last began to run, and before that.
    began: Vec<u64>,
    due: Vec<u64>,
    /// Begun; of those: with a place told by the end of the job's next run, with one told before that, never placed; how many blocks old those told before were at most.
    counts: [u32; 5],
}
static CHECK: Mutex<Option<Check>> = Mutex::new(None);
static CHECKS: AtomicBool = AtomicBool::new(false);
pub fn check(on: bool) {
    *CHECK.lock().unwrap() = on.then(Check::default);
    CHECKS.store(on, Relaxed);
}
/// What it found since this was last asked.
fn checked() -> Option<String> {
    let mut c = CHECK.lock().unwrap();
    let c = c.as_mut()?;
    let [all, same, before, never, old] = std::mem::take(&mut c.counts);
    Some(format!("  of {all} that began to sound {same} were given their place in the same frame, {before} had one from before ({old} blocks old at most), {never} had none"))
}
impl Check {
    fn heard(&mut self, kind: usize, thing: u64, block: u32) {
        match kind {
            BEGINS => self.began.push(thing),
            PLACE | PLACES => drop(self.placed.insert(thing, (self.round, block))),
            FORGOTTEN => drop(self.placed.remove(&thing)),
            _ => {}
        }
    }
    /// The job begins to run.
    fn begins(&mut self) {
        self.due.append(&mut self.began);
    }
    /// It has run: whoever began before it is to have a place now.
    fn ends(&mut self, block: u32) {
        for t in self.due.drain(..) {
            self.counts[0] += 1;
            match self.placed.get(&t) {
                Some((r, _)) if *r == self.round => self.counts[1] += 1,
                Some((_, b)) => {
                    self.counts[2] += 1;
                    self.counts[4] = self.counts[4].max(block.wrapping_sub(*b));
                }
                None => self.counts[3] += 1,
            }
        }
        self.round += 1;
    }
}
/// Wwise's manager of messages, and where it counts the blocks it has mixed.
const MANAGER: u32 = 0x7fa3e88;
const MIXED: usize = 0x98;
/// The kind of a message that lets something sound; where it names the thing.
const BEGINS: usize = 1;
const THING: usize = 8;
/// Of others: a thing is forgotten, where one is, up to 84 places of one.
const FORGOTTEN: usize = 0xc;
const PLACE: usize = 0xd;
const PLACES: usize = 0x21;
/// How many blocks Wwise has mixed.
fn mixed() -> u32 {
    // SAFETY: Wwise's manager, there as long as sounds are.
    unsafe {
        let m = *(host::at(MANAGER) as *const usize);
        if m == 0 { 0 } else { (&*((m + MIXED) as *const AtomicU32)).load(Relaxed) }
    }
}
/// Of a thing that sounds: Wwise's name for it, the next one.
const NAME: usize = 0;
const NEXT: usize = 0x30;

/// For the log: how often the job ran, and what was sent.
pub fn told() -> Option<String> {
    let ran = RAN.each_ref().map(|n| n.swap(0, Relaxed));
    let mut l: Vec<(usize, u32)> = SENT.iter().map(|n| n.swap(0, Relaxed)).enumerate().filter(|x| x.1 > 0).collect();
    l.sort_by_key(|x| std::cmp::Reverse(x.1));
    let l: Vec<String> = l.iter().map(|(k, n)| format!("{k:x}: {n}")).collect();
    let checked = checked().map_or(String::new(), |c| format!("\n{c}"));
    (ran[0] > 0).then(|| format!("  where sounds are: told {} times of all, {} of those that began, {} frames of none; messages by kind {}{checked}", ran[0], ran[1], ran[2], l.join(", ")))
}
/// All of it once a block, in between only what began to sound.
fn tell(list: *const usize) {
    let block = mixed();
    let began = std::mem::take(&mut *BEGAN.lock().unwrap());
    if BLOCK.swap(block, Relaxed) != block || !BY_BLOCKS.load(Relaxed) {
        RAN[0].fetch_add(1, Relaxed);
        return own::places()(list);
    }
    RAN[1 + began.is_empty() as usize].fetch_add(1, Relaxed);
    if began.is_empty() {
        return;
    }
    // SAFETY: the engine's list of what sounds, which stays as it is while this job runs.
    unsafe {
        let mut o = *list;
        while o != 0 {
            if began.contains(&*((o + NAME) as *const u64)) {
                theirs::place_of()(o);
            }
            o = *((o + NEXT) as *const usize);
        }
    }
}
for_game! {
    fn places(list: *const usize) {
        let checks = CHECKS.load(Relaxed);
        if checks && let Some(c) = CHECK.lock().unwrap().as_mut() {
            c.begins();
        }
        tell(list);
        if checks && let Some(c) = CHECK.lock().unwrap().as_mut() {
            c.ends(mixed());
        }
    }
    /// A message to Wwise's thread: its size, its kind, what it says.
    fn message(manager: usize, m: *const u16, size: u32) -> u32 {
        // SAFETY: the engine's message.
        let kind = unsafe { *m.add(1) } as usize & 63;
        SENT[kind].fetch_add(1, Relaxed);
        // SAFETY: as above, of a kind that has it.
        let thing = || unsafe { m.byte_add(THING).cast::<u64>().read_unaligned() };
        if kind == BEGINS {
            BEGAN.lock().unwrap().push(thing());
        }
        if CHECKS.load(Relaxed)
            && let Some(c) = CHECK.lock().unwrap().as_mut()
        {
            c.heard(kind, thing(), mixed());
        }
        own::message()(manager, m, size)
    }
    fn plain(out: usize, a: usize, b: usize, number: u64) -> usize {
        if TELL.load(Relaxed) {
            say!("sound {number:016x}");
        }
        own::plain()(out, a, b, heard(number))
    }
    /// `place`: where on its object it sounds, or where in the world if it has none: four numbers in one register. (Until 2026-12-26 it was taken for a single one here, of which two went on by
    /// their type: only what the compiler made of it kept the height. `tools/re/unread.py` finds such. The engine never looks at `_a` and `_b`.)
    #[allow(improper_ctypes_definitions)]
    fn of_one(place: Four, out: usize, _a: usize, _b: usize, number: u64, of: usize, c: u32) -> usize {
        if TELL.load(Relaxed) {
            say!("sound {number:016x} of {of:x}");
        }
        own::of_one()(place, out, _a, _b, heard(number), of, c)
    }
}
ours! {
    places(also): 0x487180, fn(*const usize), places;
    message(also): 0x803f80, fn(usize, *const u16, u32) -> u32, message;
    plain(also): 0x483010, fn(usize, usize, usize, u64) -> usize, plain;
    of_one(also): 0x483410, fn(Four, usize, usize, usize, u64, usize, u32) -> usize, of_one;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn who_begins_without_a_place_is_counted() {
        let mut c = Check::default();
        for (told, block) in [(&[(BEGINS, 1), (PLACE, 1)][..], 0), (&[(BEGINS, 1), (BEGINS, 2), (PLACES, 3), (BEGINS, 3)], 3), (&[(FORGOTTEN, 1), (BEGINS, 1)], 4)] {
            told.iter().for_each(|(kind, thing)| c.heard(*kind, *thing, block));
            c.begins();
            c.ends(block);
        }
        // Five began: the first and the last thing with a place at once, one with that from three blocks before, two without any.
        assert_eq!(c.counts, [5, 2, 1, 2, 3]);
    }
}
