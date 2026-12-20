//! The game's threads: the engine's (one class makes them all) and the sound library's.

use clib::threads;
use host::{for_game, ours};
use sys::thread::Rank;

/// How a thread is to be.
#[repr(C)]
struct Wanted {
    stack: u64,
    processors: u64,
    priority: i32,
    _rest: i32,
    name: [u8; 16],
}
/// The sound library's form of the same.
#[repr(C)]
struct SoundWanted {
    priority: i32,
    processors: u64,
    stack: u64,
    policy: i32,
}

/// Text in a field of the game's.
fn field(b: &[u8]) -> String {
    String::from_utf8_lossy(&b[..b.iter().position(|c| *c == 0).unwrap_or(b.len())]).into_owned()
}
fn start(name: &str, stack: u64, rank: Rank, run: usize, with: usize) -> Option<usize> {
    match threads::start(name, (stack as usize).max(64 << 10), rank, run, with) {
        Ok(t) => Some(std::ptr::from_ref(t) as usize),
        Err(e) => {
            crate::say!("the thread {name} can't be started: {e}");
            None
        }
    }
}

// SAFETY, for all of these: the game's own objects.
for_game! {
    /// The object: the thread's number, its function and what that gets, the name. The thread begins in the engine's own function,
    /// which puts the number in and goes on with the object's.
    fn start_thread(object: *mut u64, wanted: *const Wanted, run: usize, with: usize) -> i32 {
        const INVALID: i32 = 0x8002_0016u32 as i32;
        if object.is_null() || run == 0 {
            return INVALID;
        }
        let w = unsafe { wanted.as_ref() };
        let name = w.map(|w| field(&w.name)).filter(|n| !n.is_empty()).unwrap_or_else(|| "engine".into());
        unsafe {
            object.add(1).write(run as u64);
            object.add(2).write(with as u64);
            let mut n = [0u8; 16];
            let l = name.len().min(15);
            n[..l].copy_from_slice(&name.as_bytes()[..l]);
            object.add(3).cast::<[u8; 16]>().write(n);
        }
        match start(&name, w.map_or(0, |w| w.stack), Rank::Same, host::at(0x896100), object as usize) {
            Some(t) => {
                unsafe { object.write(t as u64) };
                0
            }
            None => INVALID,
        }
    }
    fn start_sound_thread(run: usize, with: usize, wanted: *const SoundWanted, number: *mut usize, name: *const u8) {
        let (w, name) = unsafe { (&*wanted, clib::string(name)) };
        // What fills the device's buffer must never be late.
        let rank = if name.contains("AudioOut") { Rank::OnTime } else { Rank::First };
        unsafe { *number = start(&name, w.stack, rank, run, with).unwrap_or(0) };
    }
}
ours! {
    start_thread: 0x895f60, fn(*mut u64, *const Wanted, usize, usize) -> i32, start_thread;
    start_sound_thread: 0x809570, fn(usize, usize, *const SoundWanted, *mut usize, *const u8), start_sound_thread;
}
