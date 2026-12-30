//! The engine's job queue, the port's own in its place. (From the owner's First Light port, `crates/ifl/src/jobs.rs`, whose engine is the same one game later; this game's own places.)
//!
//! The engine's (at 0x1d1bfe0; `docs/ENGINE.md`, "Jobs") is a row of lists of jobs. Its main thread puts them in, calls out for its five workers, and waits for a list; they and it take one job
//! after the other from the front, all under one lock. On the console that is cheap. Here all five woke at each call, met the main thread at the lock and mostly found nothing left; and the
//! main thread, waiting for a list whose last job was being done, took whatever stood in front, sometimes a job far longer than what it waited for.
//!
//! Here the row has a lock of its own, held for a few instructions; who has nothing to do looks at one number, not at the lock; a call wakes one worker, who wakes the next while there is
//! work; and who waits for a list does that list's own jobs, then others' only where no worker comes for them. The lists stay the engine's, their states too (its other code reads them):
//! +0 state (2 in the row, 3 all taken, 4 done), +4 how many jobs, +8 and +0x10 its neighbours in a chain, then each job 0x18 bytes: state (1 taken, 2 done), +8 what it calls, +0x10 with what.
//!
//! **Further helpers** (`FINE`): on the console six threads do the jobs, on its six cores. Half of a processor with twelve cores had nothing to do here.
//!
//! In use since 2026-12-25 (`ISS_JOBS=0`: the engine's own).

use std::collections::VecDeque;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, AtomicI32, Ordering::*};
use std::time::{Duration, Instant};

/// The queue's flag that the program ends.
const QUIT: u32 = 0x1d1c240;
const NEXT: usize = 8;
const JOBS: usize = 0x18;
const JOB: usize = 0x18;

/// The lists with jobs left, and how many of each are taken.
static ROW: Mutex<VecDeque<(usize, u32)>> = Mutex::new(VecDeque::new());
/// All jobs left.
static LEFT: AtomicU32 = AtomicU32::new(0);
/// How often the workers were called. Who has nothing to do waits for the next call, not for a job: as with the engine's own.
static CALLS: AtomicU32 = AtomicU32::new(0);
static IDLE: sync::Idle = sync::Idle::new();
/// The jobs that write down a pass's draws, or a piece of them.
const DRAWS: u64 = 0x1ef5c0;
/// What the further helpers do (`Helpers`): draws written down (0x1ef5c0), what is to be seen (0x58b510, 0x1d1710, 0x5872d0, 0x3ae260, 0x1d2e80, 0x1981b0), people's poses (0x6f490): the
/// same eight as in First Light. None of them comes near the physics, which has memory for eight threads and no more.
const FINE: [usize; 8] = [DRAWS as usize, 0x58b510, 0x1d1710, 0x5872d0, 0x3ae260, 0x1d2e80, 0x1981b0, 0x6f490];
/// Jobs of those kinds left, and who waits for them alone.
static FINE_LEFT: AtomicU32 = AtomicU32::new(0);
static HELPERS: sync::Idle = sync::Idle::new();
/// Those that take nothing now (`helpers` in a list of steps).
static RESTING: sync::Idle = sync::Idle::new();
thread_local! {
    /// The how manieth of the further helpers the calling thread is (None: none of them), and where it was told to run.
    static HELPS: std::cell::Cell<Option<Option<u32>>> = const { std::cell::Cell::new(None) };
    static RUNS: std::cell::Cell<sys::cores::Side> = const { std::cell::Cell::new(sys::cores::Side::Home) };
}
fn helps() -> Option<u32> {
    HELPS.get().unwrap_or_else(|| {
        let is = clib::threads::name().and_then(|n| n.strip_prefix(HELPER)?.parse().ok());
        HELPS.set(Some(is));
        is
    })
}
const HELPER: &str = "JobHelper";
/// So many of them take jobs, with the game's threads and beside them.
static ACTIVE: [AtomicU32; 2] = [const { AtomicU32::new(0) }; 2];
/// How many: the game has six threads for jobs, so where the processor has more cores, some of those: two where 12 threads run at once, three where 16 do, four from 18 on (more gain nothing:
/// a frame in `msn_vp` took 4.49 ms with three, 4.24 with four, 4.30 to 4.40 with six or eight, wherever they ran; `local/run/hp1`, 2026-12-25). How many of them stay with the game's
/// threads, and how many run where the port's own do (`sys::cores`). **Eight at most, both together**: each registers with the physics, whose memory system has room for 16 threads (0x6556a0, "Too many threads"), and the main thread, the five
/// workers and up to two others are there already; the 17th falls over an address that isn't there, as First Light saw. (`ISS_HELPERS=<n>+<m>`, and `helpers <n>+<m>` in a list of steps, for
/// comparing.)
fn helpers() -> [u32; 2] {
    std::env::var("ISS_HELPERS").ok().and_then(|v| many(&v)).unwrap_or_else(|| [(sys::cores::count() / 3).saturating_sub(2).min(4) as u32, 0])
}
const MOST: usize = 8;
pub fn many(word: &str) -> Option<[u32; 2]> {
    let (a, b) = word.split_once('+')?;
    let (a, b) = (a.parse::<u32>().ok()?, b.parse::<u32>().ok()?);
    (a + b <= MOST as u32).then_some([a, b])
}
/// From now on so many help.
pub fn help(n: [u32; 2]) {
    ACTIVE.iter().zip(n).for_each(|(a, n)| a.store(n, Relaxed));
    RESTING.wake(16);
}
/// Others' jobs are the workers' to do for so long, for one who waits for something else.
const THEIRS: Duration = Duration::from_micros(20);

// SAFETY, for all of these: the engine's own lists, which stay where they are until all their jobs are done; it hands each to the queue once.
fn state(at: usize) -> &'static AtomicI32 {
    unsafe { &*(at as *const AtomicI32) }
}
fn count(list: usize) -> u32 {
    unsafe { *((list + 4) as *const i32) }.max(0) as u32
}
fn quits() -> bool {
    unsafe { *(host::at(QUIT) as *const u8) != 0 }
}
fn put(list: usize) {
    let n = count(list);
    if n == 0 {
        return state(list).store(4, Release);
    }
    state(list).store(2, Release);
    let fine = (0..n as usize).filter(|i| is_fine(list + JOBS + i * JOB)).count() as u32;
    let first = LEADS.load(Relaxed) && leads(list + JOBS);
    let mut r = ROW.lock().unwrap();
    if first { r.push_front((list, 0)) } else { r.push_back((list, 0)) }
    FINE_LEFT.fetch_add(fine, SeqCst);
    LEFT.fetch_add(n, SeqCst);
}
/// Jobs that make work for others, one of them each time: a view's draws are put in order by one, and its passes wait for that; a pass, or a map of shadows, is cut into pieces by its own first. They
/// come before all others: the sun's far map, a third of all draws, is the last of the passes to be seen, put in order and cut, and until 2026-12-30 its job stood behind all pieces of the others. Then
/// everybody waited for it, and its own pieces came when nothing else was left. (`leads off` in a list of steps, to compare.)
fn leads(job: usize) -> bool {
    /// What a context's job calls.
    const CALLS: usize = 0xde98;
    // SAFETY: a job of the engine's, as in `run`; that of the draws has a context of its own.
    unsafe {
        let [what, with] = *((job + 8) as *const [usize; 2]);
        match host::known(what) as u64 {
            0x1981b0 => true,
            DRAWS => matches!(host::known(*((with + CALLS) as *const usize)), 0x198720 | 0x442ba0),
            _ => false,
        }
    }
}
pub static LEADS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
fn is_fine(job: usize) -> bool {
    // SAFETY: a job of the engine's, as in `run`.
    FINE.contains(&host::known(unsafe { *((job + 8) as *const usize) }))
}
fn call() {
    CALLS.fetch_add(1, SeqCst);
    more();
}
fn more() {
    if LEFT.load(SeqCst) != 0 {
        IDLE.wake(1);
        if FINE_LEFT.load(SeqCst) != 0 {
            HELPERS.wake(1);
        }
    }
}
/// The next job: of this list, or of whichever stands in front; for a helper the first it may do that is next in its list.
fn take(of: Option<usize>) -> Option<usize> {
    let helps = of.is_none() && helps().is_some();
    if LEFT.load(Acquire) == 0 || helps && FINE_LEFT.load(Acquire) == 0 {
        return None;
    }
    let mut r = ROW.lock().unwrap();
    let i = match of {
        Some(l) => r.iter().position(|x| x.0 == l)?,
        None if helps => r.iter().position(|x| is_fine(x.0 + JOBS + x.1 as usize * JOB))?,
        None => 0,
    };
    let (list, taken) = r.get_mut(i)?;
    let job = *list + JOBS + *taken as usize * JOB;
    if is_fine(job) {
        FINE_LEFT.fetch_sub(1, SeqCst);
    }
    state(job).store(1, Relaxed);
    *taken += 1;
    if *taken >= count(*list) {
        state(*list).store(3, Release);
        r.remove(i);
    }
    LEFT.fetch_sub(1, SeqCst);
    Some(job)
}
/// For the notes: how many draws a job wrote down.
fn many_draws(what: u64, context: usize) -> u64 {
    if what & 0xFF_FFFF == DRAWS { crate::graphics::calls::draws_of(context).min(0xFFFF) as u64 } else { 0 }
}
/// The same: which pass a job's draws belong to, and which piece of it.
fn which(what: u64, context: usize) -> u64 {
    if what != DRAWS {
        return what;
    }
    // SAFETY: one of the engine's drawing contexts.
    let [pass, piece] = unsafe { *((context + 0xde90) as *const [u32; 2]) };
    what | (pass as u64 & 0xFF) << 24 | (piece as u64 & 0xFFFF) << 32
}
fn run(job: usize) {
    unsafe {
        let (f, with) = (*((job + 8) as *const usize), *((job + 0x10) as *const usize));
        let from = sys::spans::now();
        std::mem::transmute::<usize, host::game_fn!(fn(usize))>(f)(with);
        host::rest_wide();
        if from != 0 {
            let what = which(host::known(f) as u64, with);
            sys::spans::over("job", what | many_draws(what, with) << 48, from);
        }
    }
    state(job).store(2, Release);
}
/// Until `done`: the jobs of `of` first; others' where nobody comes for them within a moment, or at once if whatever is left may be what is waited for (`of`: None).
fn until(done: impl Fn() -> bool, of: Option<usize>) {
    let (mut looks, mut since) = (0u32, None::<Instant>);
    while !done() {
        if let Some(j) = of.filter(|l| state(*l).load(Relaxed) == 2).and_then(|l| take(Some(l))) {
            run(j);
            continue;
        }
        // (What is waited for may be one that shares out what it has.)
        if piece(None) {
            continue;
        }
        if LEFT.load(Relaxed) != 0 {
            let t = *since.get_or_insert_with(Instant::now);
            if (of.is_none() || IDLE.many() == 0 || t.elapsed() > THEIRS) && let Some(j) = take(None) {
                run(j);
                since = None;
                continue;
            }
            IDLE.wake(1);
        } else {
            since = None;
        }
        looks += 1;
        // (A worker that is at it may have been put aside by the system, for one of another program: it gets this processor.)
        if looks.is_multiple_of(2048) { std::thread::yield_now() } else { (0..8).for_each(|_| std::hint::spin_loop()) }
    }
}

// --- Work of the port's own, shared out ---------------------------------------------------------------------------------------------------

/// Something cut into pieces, which whoever has nothing to do takes; it lies on the stack of the one who shares it out and goes on once all are done.
struct Shared {
    run: unsafe fn(*const (), usize),
    with: *const (),
    pieces: usize,
    /// The next piece nobody has (under the lock of `SHARED`), and how many are done.
    next: std::cell::Cell<usize>,
    done: std::sync::atomic::AtomicUsize,
}
/// What is being shared out, by address, and how many pieces of it nobody has yet.
static SHARED: Mutex<Vec<usize>> = Mutex::new(Vec::new());
static PIECES: AtomicU32 = AtomicU32::new(0);
/// (`share off` in a list of steps: whoever has something does all of it.)
pub static SHARES: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

/// Calls `f` with each number below `pieces`, on this thread and on those of the job queue that have nothing to do, and comes back when all are done. Pieces of a twentieth of a millisecond
/// and more pay. `f` may not wait for the queue.
pub fn share(pieces: usize, f: impl Fn(usize) + Sync) {
    if pieces < 2 || !SHARES.load(Relaxed) {
        return (0..pieces).for_each(f);
    }
    let s = Shared { run: runs(&f), with: std::ptr::from_ref(&f).cast(), pieces, next: Default::default(), done: Default::default() };
    let at = std::ptr::from_ref(&s) as usize;
    SHARED.lock().unwrap().push(at);
    PIECES.fetch_add(pieces as u32, SeqCst);
    CALLS.fetch_add(1, SeqCst);
    // (One who comes wakes the next, as with jobs.)
    HELPERS.wake(1);
    IDLE.wake(1);
    while piece(Some(at)) {}
    let mut looks = 0u32;
    while s.done.load(Acquire) < pieces {
        looks += 1;
        if looks.is_multiple_of(2048) { std::thread::yield_now() } else { std::hint::spin_loop() }
    }
}
/// What calls an `F` by its address.
fn runs<F: Fn(usize)>(_: &F) -> unsafe fn(*const (), usize) {
    unsafe fn call<F: Fn(usize)>(with: *const (), i: usize) {
        // SAFETY: an `F` that stays until all pieces are done.
        unsafe { (*with.cast::<F>())(i) }
    }
    call::<F>
}
/// Does a piece of `of`, or of whatever is shared out. False: there is none.
fn piece(of: Option<usize>) -> bool {
    if PIECES.load(Acquire) == 0 {
        return false;
    }
    let (at, i, last) = {
        let mut l = SHARED.lock().unwrap();
        let Some(k) = l.iter().position(|a| of.is_none_or(|o| o == *a)) else { return false };
        let at = l[k];
        // SAFETY: who shares it out stays until all of its pieces are done, and this one isn't yet.
        let s = unsafe { &*(at as *const Shared) };
        let i = s.next.get();
        s.next.set(i + 1);
        if i + 1 == s.pieces {
            l.remove(k);
        }
        (at, i, i + 1 == s.pieces)
    };
    PIECES.fetch_sub(1, SeqCst);
    if of.is_none() && !last {
        HELPERS.wake(1);
        IDLE.wake(1);
    }
    let from = sys::spans::now();
    // SAFETY: as above.
    let s = unsafe { &*(at as *const Shared) };
    unsafe { (s.run)(s.with, i) };
    if from != 0 {
        sys::spans::over("a shared piece", i as u64, from);
    }
    // (The last look at it: it may be gone right after.)
    s.done.fetch_add(1, Release);
    true
}

host::for_game! {
    fn add(_q: usize, list: usize) {
        put(list);
    }
    fn go(_q: usize) {
        call();
    }
    /// (What waited behind a gate that is open already.)
    fn add_and_go(_q: usize, list: usize) {
        put(list);
        call();
    }
    /// A chain of lists that waited for something: its first and its last.
    fn add_chain(_q: usize, chain: *mut [usize; 2]) {
        let mut at = unsafe { (*chain)[0] };
        unsafe { *chain = [0; 2] };
        while at != 0 {
            let next = unsafe { *((at + NEXT) as *const usize) };
            unsafe { *((at + NEXT) as *mut [usize; 2]) = [0; 2] };
            put(at);
            at = next;
        }
        // (Its caller calls out on the engine's own condition.)
        call();
    }
    /// For a worker: its next job. 0: the program ends.
    fn next() -> usize {
        // (For `spans`: the engine's own loop does the jobs, so one is over when the next is asked for.)
        thread_local!(static AT: std::cell::Cell<(u64, u64, usize)> = const { std::cell::Cell::new((0, 0, 0)) });
        let (what, from, with) = AT.replace((0, 0, 0));
        if from != 0 {
            sys::spans::over("job", what | many_draws(what, with) << 48, from);
        }
        loop {
            let calls = CALLS.load(SeqCst);
            if quits() {
                return 0;
            }
            if let Some(i) = helps() {
                let [near, beside] = [0, 1].map(|k| ACTIVE[k].load(Relaxed));
                if i > near + beside {
                    RESTING.wait(Duration::from_millis(50), || i <= ACTIVE[0].load(Relaxed) + ACTIVE[1].load(Relaxed));
                    continue;
                }
                let side = if i <= near { sys::cores::Side::Home } else { sys::cores::Side::Beside };
                if RUNS.replace(side) != side {
                    sys::cores::mine(side);
                }
            }
            // (Whoever shares something out waits for it already.)
            if piece(None) {
                continue;
            }
            if let Some(j) = take(None) {
                // (While there is more, one more comes.)
                more();
                // SAFETY: the engine's job: what it calls, with what.
                let what = unsafe { which(host::known(*((j + 8) as *const usize)) as u64, *((j + 0x10) as *const usize)) };
                // SAFETY: the engine's job.
                AT.set((what, sys::spans::now(), unsafe { *((j + 0x10) as *const usize) }));
                return j;
            }
            // (Woken by another worker it looks too: that one was called.)
            let there = || CALLS.load(SeqCst) != calls;
            if helps().is_some() { HELPERS.wait(Duration::from_millis(50), there) } else { IDLE.wait(Duration::from_millis(50), there) }
        }
    }
    /// For one who waits: a job, or 0.
    fn any() -> usize {
        take(None).unwrap_or(0)
    }
    fn wait(_q: usize, list: usize) {
        if state(list).load(Acquire) | 4 == 4 {
            return;
        }
        let _s = sys::spans::span("waits for a list", 0);
        for i in 0..count(list) as usize {
            until(|| state(list + JOBS + i * JOB).load(Acquire) == 2 || quits(), Some(list));
        }
        state(list).store(4, Release);
    }
    /// Until as many contexts are done as were begun: what the passes' jobs draw into. **Done is read first, as the engine does**: a job that is at work may begin another context, so
    /// with the two read the other way round both can be alike while two are still drawn into. (First Light had it so for an hour: a frame went to the card half written, a
    /// program read an address made of two numbers, and the card stopped.)
    fn drawn(o: usize) {
        let (begun, done) = (state(o + 0xdf0ef0), state(o + 0xdf0ef4));
        let _s = sys::spans::span("waits for the draws", 0);
        let all = || {
            let d = done.load(SeqCst);
            d == begun.load(SeqCst)
        };
        until(
            || {
                let there = all();
                if !there && test() {
                    // (For tests: how often the other order would have been wrong.)
                    let b = begun.load(SeqCst);
                    if b == done.load(SeqCst) && !all() {
                        WRONG.fetch_add(1, Relaxed);
                    }
                }
                there || quits()
            },
            None,
        );
        crate::graphics::between::all_drawn();
    }
}
/// The helpers' numbers, behind the five workers' own: the physics takes a thread's from there. (More workers for all of the jobs can't be: with a sixth and a seventh the physics' steps
/// read at an address that isn't there, as First Light found on 2026-12-25.)
static NUMBERS: [i32; MOST] = [7, 8, 9, 10, 11, 12, 13, 14];
host::for_game! {
    fn make_workers(q: usize) {
        own::make_workers()(q);
        let n = helpers();
        help(n);
        // (For tests all that can be asked for later are there; those not asked for only sleep.)
        let all = if test() { MOST } else { (n[0] + n[1]) as usize };
        for (i, number) in NUMBERS.iter().enumerate().take(all) {
            // (The workers' own function, with the place of their number.)
            if let Err(e) = clib::threads::start(&format!("{HELPER}{}", i + 1), 1 << 20, sys::thread::Rank::First, host::at(0x243680), std::ptr::from_ref(number) as usize) {
                crate::say!("no further helper: {e}");
            }
        }
        crate::say!("the game's jobs: a queue of ours, five workers, and {} and {} helpers for draws, poses and what is to be seen", n[0], n[1]);
    }
}
/// How often the other order in `drawn` would have let a frame go too soon.
pub static WRONG: AtomicU32 = AtomicU32::new(0);
host::ours! {
    add: 0x243b00, fn(usize, usize), add;
    go: 0x243940, fn(usize), go;
    add_and_go: 0x244950, fn(usize, usize), add_and_go;
    add_chain: 0x243a40, fn(usize, *mut [usize; 2]), add_chain;
    next: 0x243f30, fn() -> usize, next;
    any: 0x243d70, fn() -> usize, any;
    wait: 0x243c50, fn(usize, usize), wait;
    drawn: 0x1f2e30, fn(usize), drawn;
    make_workers (also): 0x243460, fn(usize), make_workers;
}
/// The functions of the game's these replace, unless `ISS_JOBS=0`.
pub fn hooks() -> Vec<host::Replace> {
    if std::env::var("ISS_JOBS").is_ok_and(|v| v == "0") { vec![] } else { table() }
}
/// Whether this is a test run (a script drives it).
fn test() -> bool {
    crate::drive::driven()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicBool;

    #[test]
    fn what_is_shared_out_is_done_once_and_whole() {
        // Threads that look for pieces as the queue's own do, and two who share something out again and again.
        let over = AtomicBool::new(false);
        std::thread::scope(|s| {
            for _ in 0..3 {
                s.spawn(|| while !over.load(Acquire) { if !piece(None) { std::thread::yield_now() } });
            }
            let two: Vec<_> = (0..2).map(|k| s.spawn(move || {
                for round in 0..2000usize {
                    let n = 1 + (round * 7 + k) % 40;
                    let done: Vec<AtomicU32> = (0..n).map(|_| AtomicU32::new(0)).collect();
                    share(n, |i| {
                        done[i].fetch_add(1, Relaxed);
                    });
                    assert!(done.iter().all(|d| d.load(Relaxed) == 1), "{round}");
                }
            })).collect();
            let fine = two.into_iter().all(|t| t.join().is_ok());
            over.store(true, Release);
            assert!(fine);
        });
        assert!(PIECES.load(Relaxed) == 0 && SHARED.lock().unwrap().is_empty());
    }
}
