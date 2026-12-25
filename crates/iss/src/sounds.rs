//! The game's own sounds of its menus, for the port's pages.
//!
//! A sound that comes from nowhere in the world is started by its number (the hash of its name): 0x482f30, as the engine's menus do it; scripts go through
//! 0x483010 (such a one) and 0x483410 (one of an object's). Which one belongs to what was heard with `sounds on` in a list of steps (`TELL`).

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
/// Wwise's manager of messages, and where it counts the blocks it has mixed.
const MANAGER: u32 = 0x7fa3e88;
const MIXED: usize = 0x98;
/// The kind of a message that lets something sound; where it names the thing.
const BEGINS: usize = 1;
const THING: usize = 8;
/// Of a thing that sounds: Wwise's name for it, the next one.
const NAME: usize = 0;
const NEXT: usize = 0x30;

/// For the log: how often the job ran, and what was sent.
pub fn told() -> Option<String> {
    let ran = RAN.each_ref().map(|n| n.swap(0, Relaxed));
    let mut l: Vec<(usize, u32)> = SENT.iter().map(|n| n.swap(0, Relaxed)).enumerate().filter(|x| x.1 > 0).collect();
    l.sort_by_key(|x| std::cmp::Reverse(x.1));
    let l: Vec<String> = l.iter().map(|(k, n)| format!("{k:x}: {n}")).collect();
    (ran[0] > 0).then(|| format!("  where sounds are: told {} times of all, {} of those that began, {} frames of none; messages by kind {}", ran[0], ran[1], ran[2], l.join(", ")))
}
for_game! {
    fn places(list: *const usize) {
        // SAFETY: Wwise's manager, there as long as sounds are.
        let block = unsafe {
            let m = *(host::at(MANAGER) as *const usize);
            if m == 0 { 0 } else { (&*((m + MIXED) as *const AtomicU32)).load(Relaxed) }
        };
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
    /// A message to Wwise's thread: its size, its kind, what it says.
    fn message(manager: usize, m: *const u16, size: u32) -> u32 {
        // SAFETY: the engine's message.
        let kind = unsafe { *m.add(1) } as usize & 63;
        SENT[kind].fetch_add(1, Relaxed);
        if kind == BEGINS {
            // SAFETY: as above, of that kind.
            BEGAN.lock().unwrap().push(unsafe { *m.byte_add(THING).cast() });
        }
        own::message()(manager, m, size)
    }
    fn plain(out: usize, a: usize, b: usize, number: u64) -> usize {
        if TELL.load(Relaxed) {
            say!("sound {number:016x}");
        }
        own::plain()(out, a, b, heard(number))
    }
    // (`loud` goes in a register of its own, whatever it is to the engine.)
    fn of_one(loud: f64, out: usize, who: usize, a: usize, number: u64, b: usize, c: u32) -> usize {
        if TELL.load(Relaxed) {
            say!("sound {number:016x} of {who:x}");
        }
        own::of_one()(loud, out, who, a, heard(number), b, c)
    }
}
ours! {
    places(also): 0x487180, fn(*const usize), places;
    message(also): 0x803f80, fn(usize, *const u16, u32) -> u32, message;
    plain(also): 0x483010, fn(usize, usize, usize, u64) -> usize, plain;
    of_one(also): 0x483410, fn(f64, usize, usize, usize, u64, usize, u32) -> usize, of_one;
}
