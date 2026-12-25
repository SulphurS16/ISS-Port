//! Threads that run the program's code.

use crate::names;
use host::{for_game, game_fn};
use std::cell::Cell;
use std::sync::{Condvar, Mutex};
use sys::cores::Side;
use sys::thread::Rank;

/// One of them. Never given back: there are few, and the program may ask after one that has ended.
pub struct Thread {
    pub name: String,
    ended: Mutex<bool>,
    end: Condvar,
}
static ALL: Mutex<Vec<&'static Thread>> = Mutex::new(Vec::new());
thread_local!(static ME: Cell<Option<&'static Thread>> = const { Cell::new(None) });

fn new(name: &str) -> &'static Thread {
    let t: &'static Thread = Box::leak(Box::new(Thread { name: name.into(), ended: Mutex::new(false), end: Condvar::new() }));
    ALL.lock().unwrap().push(t);
    t
}
/// The calling thread; one that the port made becomes one of the program's when its code first asks.
pub fn me() -> &'static Thread {
    ME.with(|m| {
        m.get().unwrap_or_else(|| {
            let t = new(std::thread::current().name().unwrap_or("?"));
            m.set(Some(t));
            t
        })
    })
}
/// The calling thread's name, without making it one of the program's.
pub fn name() -> Option<&'static str> {
    ME.with(|m| m.get().map(|t| t.name.as_str()))
}
/// Makes the calling thread one of the program's, with the data its code expects.
pub fn enter(name: &str) {
    ME.with(|m| m.set(Some(new(name))));
    host::enter_thread();
}
type Run = game_fn!(fn(usize) -> usize);

/// Starts a thread with the program's function. (Its stack holds our functions too: they get room of their own on top.)
pub fn start(name: &str, stack: usize, rank: Rank, run: usize, with: usize) -> std::io::Result<&'static Thread> {
    const OURS: usize = 512 << 10;
    let t = new(name);
    let go = move || {
        ME.with(|m| m.set(Some(t)));
        host::enter_thread();
        if rank != Rank::Same {
            sys::thread::set_rank(rank);
        }
        sys::cores::mine(if t.name == "Main" { Side::First } else { Side::Home });
        // SAFETY: the program's own function for this.
        let run = unsafe { std::mem::transmute::<usize, Run>(run) };
        run(with);
        *t.ended.lock().unwrap() = true;
        t.end.notify_all();
    };
    sys::thread::start(name, stack + OURS, Box::new(go))?;
    Ok(t)
}
pub fn join(t: &Thread) {
    let mut e = t.ended.lock().unwrap();
    while !*e {
        e = t.end.wait(e).unwrap();
    }
}
/// The thread of a number the program has.
pub fn of(number: usize) -> Option<&'static Thread> {
    ALL.lock().unwrap().iter().copied().find(|t| std::ptr::from_ref(*t) as usize == number)
}

for_game! {
    fn scePthreadSelf() -> usize {
        std::ptr::from_ref(me()) as usize
    }
    fn scePthreadEqual(a: usize, b: usize) -> i32 {
        (a == b) as i32
    }
    fn scePthreadYield() {
        std::thread::yield_now();
    }
    fn scePthreadJoin(t: usize, value: *mut usize) -> i32 {
        let Some(t) = of(t) else { return 0x8002_0003u32 as i32 };
        join(t);
        if !value.is_null() {
            // SAFETY: the program's own place.
            unsafe { *value = 0 };
        }
        0
    }
}
names! {
    scePthreadSelf, pthread_self = scePthreadSelf as *const () as usize, scePthreadEqual, scePthreadYield,
    scePthreadJoin, pthread_join = scePthreadJoin as *const () as usize,
}
