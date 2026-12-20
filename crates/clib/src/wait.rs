//! Locks, conditions, semaphores and flags: the program keeps a word for each, in which ours stands.

use crate::{names, string};
use host::for_game;
use std::sync::atomic::{AtomicPtr, Ordering::*};
use std::time::{Duration, Instant};
use sync::{Condition, Flags, Lock, Semaphore, Taken, Waited, Want};

/// The system's errors: the kernel's functions add this to the C library's numbers.
const KERNEL: i32 = 0x8002_0000u32 as i32;
const NOT_PERMITTED: i32 = 1;
const DEADLOCK: i32 = 11;
const BUSY: i32 = 16;
const INVALID: i32 = 22;
const TIMED_OUT: i32 = 60;
fn kernel(e: i32) -> i32 {
    if e == 0 { 0 } else { KERNEL + e }
}

/// The kinds of locks by number: 1 tells when its owner locks it again, 2 counts, 4 as 1 (3 would wait for itself for ever).
pub struct Mutex {
    lock: Lock,
    counts: bool,
}
/// What stands in a word that was never prepared: made now. (Two may try at once: one wins.)
fn there<T>(word: *const AtomicPtr<T>, make: impl FnOnce() -> T) -> &'static T {
    // SAFETY: a word of the program's for this alone; what is in it stays until the program gives it back.
    unsafe {
        let w = &*word;
        let p = w.load(Acquire);
        if p as usize > 1 {
            return &*p;
        }
        let new = Box::into_raw(Box::new(make()));
        match w.compare_exchange(p, new, AcqRel, Acquire) {
            Ok(_) => &*new,
            Err(other) => {
                drop(Box::from_raw(new));
                &*other
            }
        }
    }
}
fn put<T>(word: *const AtomicPtr<T>, v: T) {
    // SAFETY: as above.
    unsafe { (*word).store(Box::into_raw(Box::new(v)), Release) };
}
fn drop_it<T>(word: *const AtomicPtr<T>) -> i32 {
    // SAFETY: as above; nobody may use it any more.
    unsafe {
        let p = (*word).swap(std::ptr::null_mut(), AcqRel);
        if p as usize > 1 {
            drop(Box::from_raw(p));
        }
    }
    0
}
fn mutex(word: *const AtomicPtr<Mutex>) -> &'static Mutex {
    there(word, || Mutex { lock: Lock::new(), counts: false })
}
fn taken(m: &Mutex, t: Taken, no: i32) -> i32 {
    match t {
        Taken::Yes => 0,
        Taken::Already if m.counts => {
            m.lock.again();
            0
        }
        Taken::Already => no,
        Taken::No => BUSY,
    }
}
/// The time until which is waited: so many microseconds from now, where the program names any.
unsafe fn until(us: *const u32) -> Option<Instant> {
    // SAFETY: the caller's word.
    (!us.is_null()).then(|| Instant::now() + Duration::from_micros(unsafe { *us } as u64))
}

// SAFETY, for all of these: words and places of the program's own.
for_game! {
    // What a lock is to be like: its kind, in the program's word.
    fn pthread_mutexattr_init(a: *mut u64) -> i32 {
        unsafe { *a = 1 };
        0
    }
    fn pthread_mutexattr_settype(a: *mut u64, kind: i32) -> i32 {
        unsafe { *a = kind as u64 };
        0
    }
    fn pthread_mutexattr_destroy(_a: *mut u64) -> i32 {
        0
    }
    pub fn pthread_mutex_init(m: *const AtomicPtr<Mutex>, a: *const u64, _name: *const u8) -> i32 {
        put(m, Mutex { lock: Lock::new(), counts: !a.is_null() && unsafe { *a } == 2 });
        0
    }
    fn pthread_mutex_destroy(m: *const AtomicPtr<Mutex>) -> i32 {
        drop_it(m)
    }
    pub fn pthread_mutex_lock(m: *const AtomicPtr<Mutex>) -> i32 {
        let m = mutex(m);
        taken(m, m.lock.lock(None), DEADLOCK)
    }
    fn pthread_mutex_trylock(m: *const AtomicPtr<Mutex>) -> i32 {
        let m = mutex(m);
        taken(m, m.lock.try_lock(), BUSY)
    }
    pub fn pthread_mutex_unlock(m: *const AtomicPtr<Mutex>) -> i32 {
        if mutex(m).lock.unlock() { 0 } else { NOT_PERMITTED }
    }
    fn scePthreadMutexInit(m: *const AtomicPtr<Mutex>, a: *const u64, _name: *const u8) -> i32 {
        pthread_mutex_init(m, a, std::ptr::null())
    }
    fn scePthreadMutexLock(m: *const AtomicPtr<Mutex>) -> i32 {
        kernel(pthread_mutex_lock(m))
    }
    fn scePthreadMutexUnlock(m: *const AtomicPtr<Mutex>) -> i32 {
        kernel(pthread_mutex_unlock(m))
    }

    fn scePthreadCondInit(c: *const AtomicPtr<Condition>, _a: usize, _name: *const u8) -> i32 {
        put(c, Condition::new());
        0
    }
    fn scePthreadCondDestroy(c: *const AtomicPtr<Condition>) -> i32 {
        drop_it(c)
    }
    fn scePthreadCondBroadcast(c: *const AtomicPtr<Condition>) -> i32 {
        there(c, Condition::new).broadcast();
        0
    }
    fn scePthreadCondSignal(c: *const AtomicPtr<Condition>) -> i32 {
        there(c, Condition::new).signal();
        0
    }
    fn scePthreadCondWait(c: *const AtomicPtr<Condition>, m: *const AtomicPtr<Mutex>) -> i32 {
        match there(c, Condition::new).wait(&mutex(m).lock, None) {
            Waited::NotLocked => KERNEL + NOT_PERMITTED,
            _ => 0,
        }
    }
    fn scePthreadCondTimedwait(c: *const AtomicPtr<Condition>, m: *const AtomicPtr<Mutex>, us: u32) -> i32 {
        match there(c, Condition::new).wait(&mutex(m).lock, unsafe { until(&us) }) {
            Waited::Signalled => 0,
            Waited::TimedOut => KERNEL + TIMED_OUT,
            Waited::NotLocked => KERNEL + NOT_PERMITTED,
        }
    }

    fn sceKernelCreateSema(s: *const AtomicPtr<Semaphore>, _name: *const u8, _how: u32, n: i32, most: i32, _o: usize) -> i32 {
        put(s, Semaphore::new(n, most));
        0
    }
    fn sceKernelDeleteSema(s: *mut Semaphore) -> i32 {
        drop_it(&AtomicPtr::new(s))
    }
    fn sceKernelSignalSema(s: *const Semaphore, n: i32) -> i32 {
        if unsafe { &*s }.give(n) { 0 } else { KERNEL + INVALID }
    }
    fn sceKernelWaitSema(s: *const Semaphore, n: i32, us: *const u32) -> i32 {
        if unsafe { (*s).take(n, until(us)) } { 0 } else { KERNEL + TIMED_OUT }
    }

    fn sceKernelCreateEventFlag(f: *const AtomicPtr<Flags>, _name: *const u8, _how: u32, bits: u64, _o: usize) -> i32 {
        put(f, Flags::new(bits));
        0
    }
    fn sceKernelDeleteEventFlag(f: *mut Flags) -> i32 {
        drop_it(&AtomicPtr::new(f))
    }
    fn sceKernelSetEventFlag(f: *const Flags, bits: u64) -> i32 {
        unsafe { &*f }.set(bits);
        0
    }
    /// How: 1 all of the bits, 2 any; 0x10 takes all away then, 0x20 these.
    fn sceKernelWaitEventFlag(f: *const Flags, bits: u64, how: u32, was: *mut u64, us: *const u32) -> i32 {
        let w = Want { bits, all: how & 1 != 0, clear_all: how & 0x10 != 0, clear_these: how & 0x20 != 0 };
        let r = unsafe { (*f).take(w, until(us)) };
        if !was.is_null() {
            unsafe { *was = r.unwrap_or_else(|b| b) };
        }
        if r.is_ok() { 0 } else { KERNEL + TIMED_OUT }
    }
}
/// The name the program gave something, for reports.
#[allow(dead_code)]
fn name(n: *const u8) -> String {
    // SAFETY: the program's own.
    unsafe { string(n) }
}
names! {
    pthread_mutexattr_init, pthread_mutexattr_settype, pthread_mutexattr_destroy, pthread_mutex_init, pthread_mutex_destroy,
    pthread_mutex_lock, pthread_mutex_trylock, pthread_mutex_unlock,
    scePthreadMutexattrInit = pthread_mutexattr_init as *const () as usize, scePthreadMutexattrSettype = pthread_mutexattr_settype as *const () as usize,
    scePthreadMutexattrDestroy = pthread_mutexattr_destroy as *const () as usize, scePthreadMutexInit,
    scePthreadMutexDestroy = pthread_mutex_destroy as *const () as usize, scePthreadMutexLock, scePthreadMutexUnlock,
    scePthreadCondInit, scePthreadCondDestroy, scePthreadCondBroadcast, scePthreadCondSignal, scePthreadCondWait, scePthreadCondTimedwait,
    sceKernelCreateSema, sceKernelDeleteSema, sceKernelSignalSema, sceKernelWaitSema,
    sceKernelCreateEventFlag, sceKernelDeleteEventFlag, sceKernelSetEventFlag, sceKernelWaitEventFlag,
}

#[cfg(test)]
mod tests {
    use super::*;
    const NONE: AtomicPtr<Mutex> = AtomicPtr::new(std::ptr::null_mut());

    /// The engine's own way: lock, whoever has it already, and count beside it; unlock when the count is back at nothing.
    #[test]
    fn a_lock_tells_its_owner() {
        let (m, mut a) = (NONE, 0u64);
        pthread_mutexattr_init(&mut a);
        pthread_mutexattr_settype(&mut a, 4);
        scePthreadMutexInit(&m, &a, std::ptr::null());
        assert_eq!((scePthreadMutexLock(&m), scePthreadMutexLock(&m) as u32, pthread_mutex_trylock(&m)), (0, 0x8002_000B, BUSY));
        assert_eq!((scePthreadMutexUnlock(&m), scePthreadMutexUnlock(&m) as u32), (0, 0x8002_0001));
        pthread_mutex_destroy(&m);
        pthread_mutexattr_settype(&mut a, 2);
        pthread_mutex_init(&m, &a, std::ptr::null());
        assert_eq!((pthread_mutex_lock(&m), pthread_mutex_lock(&m), pthread_mutex_unlock(&m), pthread_mutex_unlock(&m), pthread_mutex_unlock(&m)), (0, 0, 0, 0, NOT_PERMITTED));
        pthread_mutex_destroy(&m);
        // Never prepared: works all the same.
        let m = NONE;
        assert_eq!((pthread_mutex_lock(&m), pthread_mutex_unlock(&m), pthread_mutex_destroy(&m)), (0, 0, 0));
    }
    #[test]
    fn flags_and_semaphores() {
        let f = AtomicPtr::new(std::ptr::null_mut());
        sceKernelCreateEventFlag(&f, std::ptr::null(), 0, 0, 0);
        let (p, mut was, short) = (f.load(SeqCst), 0, 2000u32);
        sceKernelSetEventFlag(p, 5);
        assert_eq!((sceKernelWaitEventFlag(p, 1, 0x12, &mut was, std::ptr::null()), was), (0, 5));
        assert_eq!(sceKernelWaitEventFlag(p, 1, 0x12, &mut was, &short) as u32, 0x8002_003C);
        sceKernelDeleteEventFlag(p);
        let s = AtomicPtr::new(std::ptr::null_mut());
        sceKernelCreateSema(&s, std::ptr::null(), 0, 1, 2, 0);
        let p = s.load(SeqCst);
        assert_eq!((sceKernelWaitSema(p, 1, std::ptr::null()), sceKernelWaitSema(p, 1, &short) as u32), (0, 0x8002_003C));
        assert_eq!((sceKernelSignalSema(p, 2), sceKernelSignalSema(p, 1) as u32), (0, 0x8002_0016));
        sceKernelDeleteSema(p);
    }
}
