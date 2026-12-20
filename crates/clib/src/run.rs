//! What a C++ program needs around its own functions: start, end, values made once.

use crate::names;
use host::for_game;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU8, Ordering::*};

/// How the program ends: by its own wish (its code), or because it found its stack written over.
static END: OnceLock<fn(Result<i32, &str>) -> !> = OnceLock::new();
pub fn end_with(f: fn(Result<i32, &str>) -> !) {
    let _ = END.set(f);
}
fn end(why: Result<i32, &str>) -> ! {
    match END.get() {
        Some(f) => f(why),
        None => std::process::exit(why.unwrap_or(1)),
    }
}

/// Each function puts this on its stack and looks at its end whether it is still there.
static GUARD: u64 = 0x5EED_0DD5_0BAD_C0DE;
static NEEDED: u64 = 1;

for_game! {
    fn _init_env() {}
    /// (What is to be done at the end is the system's: memory, files and threads end with the program.)
    fn atexit(_f: usize) -> i32 {
        0
    }
    fn __cxa_atexit(_f: usize, _with: usize, _of: usize) -> i32 {
        0
    }
    fn catchReturnFromMain(_code: i32) {}
    fn exit(code: i32) {
        end(Ok(code))
    }
    fn __stack_chk_fail() {
        end(Err("a function of the game wrote over its own stack"))
    }
    fn __cxa_pure_virtual() {
        end(Err("the game called a function that doesn't exist"))
    }
    /// Whether the caller is to make a value that is made once. The first byte says that it is there, the second that someone is at it.
    fn __cxa_guard_acquire(guard: *const AtomicU8) -> i32 {
        // SAFETY: eight bytes of the program's for this alone.
        let (there, busy) = unsafe { (&*guard, &*guard.add(1)) };
        loop {
            if there.load(Acquire) != 0 {
                return 0;
            }
            if busy.compare_exchange(0, 1, Acquire, Relaxed).is_ok() {
                if there.load(Acquire) != 0 {
                    busy.store(0, Release);
                    return 0;
                }
                return 1;
            }
            std::thread::yield_now();
        }
    }
    fn __cxa_guard_release(guard: *const AtomicU8) {
        // SAFETY: as above.
        unsafe {
            (*guard).store(1, Release);
            (*guard.add(1)).store(0, Release);
        }
    }
}
names! {
    _init_env, atexit, __cxa_atexit, catchReturnFromMain, exit, __stack_chk_fail, __cxa_pure_virtual, __cxa_guard_acquire, __cxa_guard_release,
    __stack_chk_guard = &raw const GUARD as usize, _need_sceLibc = &raw const NEEDED as usize,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_are_made_once() {
        static G: [AtomicU8; 8] = [const { AtomicU8::new(0) }; 8];
        let l: Vec<_> = (0..8)
            .map(|_| {
                std::thread::spawn(|| {
                    let mine = __cxa_guard_acquire(&G[0]);
                    if mine != 0 {
                        std::thread::sleep(std::time::Duration::from_millis(10));
                        __cxa_guard_release(&G[0]);
                    }
                    // Nobody goes on before it is there.
                    assert_eq!(G[0].load(SeqCst), 1);
                    mine
                })
            })
            .collect();
        assert_eq!(l.into_iter().map(|t| t.join().unwrap()).sum::<i32>(), 1);
        assert_eq!(__cxa_guard_acquire(&G[0]), 0);
    }
}
