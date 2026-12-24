//! The engine's file requests, answered from the player's files. The engine keeps a list of what it wants and in which order; ours
//! begin where it hands a request over, read on threads of their own, and end where the engine takes the answer.

use crate::{places, psarc::Archive, say};
use clib::wait::{Mutex as GamesMutex, pthread_mutex_init, pthread_mutex_lock, pthread_mutex_unlock};
use clib::{bytes, heap, string, threads};
use host::{for_game, ours, theirs};
use std::collections::{HashMap, VecDeque};
use std::fs::File;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicPtr, Ordering::*};
use std::sync::{Arc, Condvar, Mutex, OnceLock, RwLock};

/// The system's errors, and those of the file library the engine was written for.
const NO_FILE: i32 = 0x8002_0002u32 as i32;
const CANT_READ: i32 = 0x8002_0005u32 as i32;
const BAD_NUMBER: i32 = 0x8082_000Bu32 as i32;
const BAD_ARCHIVE: i32 = 0x8082_000Eu32 as i32;
const CANCELLED: i32 = 0x8082_0012u32 as i32;
const READ_ONLY: i32 = 0x8082_0014u32 as i32;

// ---------------------------------------------------------------------------
// The engine's objects

/// The engine's lock: it counts beside the lock how often its owner has it.
#[repr(C)]
struct Lock {
    word: AtomicPtr<GamesMutex>,
    times: i32,
    made: bool,
}
/// Held by a caller, who may give it up for a while.
#[repr(C)]
pub struct Held {
    lock: *mut Lock,
    held: bool,
}
// SAFETY, for all of these: the engine's one lock for files, and its words while it is held.
impl Held {
    fn take(&mut self) {
        let l = self.lock;
        self.held = true;
        unsafe {
            if !(*l).made {
                (*l).made = true;
                pthread_mutex_init(&raw const (*l).word, &4, std::ptr::null());
                (*l).times = 0;
            }
            pthread_mutex_lock(&raw const (*l).word);
            (*l).times += 1;
        }
    }
    fn give_up(&mut self) {
        let l = self.lock;
        if std::mem::take(&mut self.held) {
            unsafe {
                (*l).times -= 1;
                if (*l).times == 0 {
                    pthread_mutex_unlock(&raw const (*l).word);
                }
            }
        }
    }
    fn new() -> Held {
        let mut h = Held { lock: host::at(0xe87d78) as *mut Lock, held: false };
        h.take();
        h
    }
}

/// A place in one of the engine's objects.
unsafe fn at<T>(o: *mut u8, offset: usize) -> *mut T {
    // SAFETY: the caller's word.
    unsafe { o.add(offset).cast() }
}
/// One more user of an object.
fn also_mine(o: *mut u8) {
    // SAFETY: the count of every such object.
    unsafe { &*at::<AtomicI32>(o, 0x10) }.fetch_add(1, SeqCst);
}
/// The engine's object for all of its files.
fn all_files() -> *mut u8 {
    host::at(0xe87d88) as *mut u8
}

theirs! {
    one_user_fewer: 0x1be900, fn(*mut u8);
    request_done: 0x1bf540, fn(*mut u8, *mut u8, bool);
    start_more: 0x1bfde0, fn(*mut u8, *mut Held) -> u64;
    note_error: 0x1c0a90, fn(i32);
    file_state: 0x1c1bd0, fn(*mut u8, *mut u8, u64, i32, *mut Held);
    file_goes_on: 0x1c1dd0, fn(*mut u8, *mut u8, i32, *mut Held);
    read_failed: 0x1c3af0, fn(*mut u8, *mut u8, *mut Held);
    read_more: 0x1c4820, fn(*mut u8, *mut u8, *mut Held);
    read_over: 0x1c3db0, fn(*mut u8, *mut u8, *mut Held);
    look_over: 0x1c60c0, fn(*mut u8, *mut u8, u64, *mut Held);
    look_goes_on: 0x1c5b00, fn(*mut u8, *mut u8, i32, *mut Held);
    archive_state: 0x90870, fn(*mut u8, *mut u8, u64, i32, *mut Held);
    archive_goes_on: 0x90a20, fn(*mut u8, *mut u8, i32, *mut Held);
    removal_over: 0x17a1e0, fn(*mut u8, *mut u8, u64, *mut Held);
    removal_goes_on: 0x179c60, fn(*mut u8, *mut u8, i32, *mut Held);
}

/// Every file that is opened goes into the log.
pub static TELL: AtomicBool = AtomicBool::new(false);

// ---------------------------------------------------------------------------
// Open files

enum Open {
    File(File, u64),
    InArchive(Arc<Archive>, usize),
}
impl Open {
    fn size(&self) -> u64 {
        match self {
            Open::File(_, n) => *n,
            Open::InArchive(a, i) => a.size(*i),
        }
    }
    /// As much as there is.
    fn read(&self, to: &mut [u8], from: u64) -> std::io::Result<usize> {
        match self {
            Open::File(f, _) => {
                let mut n = 0;
                while n < to.len() {
                    match sys::file::read_at(f, &mut to[n..], from + n as u64) {
                        Ok(0) => break,
                        Ok(k) => n += k,
                        Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                        Err(e) => return Err(e),
                    }
                }
                Ok(n)
            }
            Open::InArchive(a, i) => a.read(*i, to, from),
        }
    }
}
struct Numbers<T> {
    list: HashMap<i32, T>,
    next: i32,
}
impl<T> Numbers<T> {
    fn put(&mut self, v: T) -> i32 {
        self.next = if self.next == i32::MAX { 1 } else { self.next + 1 };
        self.list.insert(self.next, v);
        self.next
    }
}
/// For looking for what costs (`frame::census`): what came out of files, by its 4 KB, as a sum of its bytes.
pub static KEEP: AtomicBool = AtomicBool::new(false);
static READ: Mutex<Option<HashMap<u64, u64>>> = Mutex::new(None);
fn sum(page: u64) -> u64 {
    // SAFETY: a page of the game's memory.
    let w = unsafe { std::slice::from_raw_parts(page as *const u64, 512) };
    w.iter().fold(0xCBF2_9CE4_8422_2325, |h: u64, v| (h ^ v).wrapping_mul(0x100_0000_01B3).rotate_left(23))
}
fn note_read(at: u64, n: u64) {
    let l: Vec<_> = (at.div_ceil(4096)..(at + n) / 4096).map(|p| (p * 4096, sum(p * 4096))).collect();
    READ.lock().unwrap().get_or_insert_default().extend(l);
}
/// Whether a page is as it was read from a file; None: none came there.
pub fn as_read(page: u64) -> Option<bool> {
    READ.lock().unwrap().as_ref()?.get(&page).map(|s| *s == sum(page))
}

static OPEN: RwLock<Option<Numbers<Arc<Open>>>> = RwLock::new(None);
/// Archives whose files lie under a path of the game's: the number, the path, the archive.
static MOUNTED: RwLock<Vec<(i32, String, Arc<Archive>)>> = RwLock::new(Vec::new());

/// The makers' logos before the title are left out (a setting). They are a movie; where it isn't there the game goes on without it.
pub static NO_LOGOS: AtomicBool = AtomicBool::new(false);
fn open(name: &str) -> Result<Open, i32> {
    if NO_LOGOS.load(Relaxed) && name.contains("/cutscene/splash_") {
        return Err(NO_FILE);
    }
    for (_, under, a) in MOUNTED.read().unwrap().iter().rev() {
        if let Some(i) = name.strip_prefix(under.as_str()).and_then(|n| a.find(n)) {
            return Ok(Open::InArchive(a.clone(), i));
        }
    }
    let path = places::read(name).ok_or(NO_FILE)?;
    let f = File::open(&path).map_err(|e| if e.kind() == std::io::ErrorKind::NotFound { NO_FILE } else { CANT_READ })?;
    let n = f.metadata().map_err(|_| CANT_READ)?.len();
    // (A package's shader programs are made ahead of their first use.)
    if name.ends_with(".xpps") {
        crate::graphics::ahead::package(path);
    }
    Ok(Open::File(f, n))
}
fn put_open(o: Open) -> i32 {
    OPEN.write().unwrap().get_or_insert_with(|| Numbers { list: HashMap::new(), next: 0 }).put(Arc::new(o))
}
fn get_open(n: i32) -> Option<Arc<Open>> {
    OPEN.read().unwrap().as_ref()?.list.get(&n).cloned()
}

// ---------------------------------------------------------------------------
// The threads that read

/// What has been handed over and isn't answered yet.
struct Job {
    cancelled: AtomicBool,
    over: Mutex<bool>,
    end: Condvar,
}
type Answer = (i32, i64);
type Work = Box<dyn FnOnce() -> Answer + Send>;
type Finish = fn(*mut u8, Answer);
struct Waiting {
    number: i32,
    job: Arc<Job>,
    work: Work,
    request: usize,
    finish: Finish,
}
static QUEUE: (Mutex<VecDeque<Waiting>>, Condvar) = (Mutex::new(VecDeque::new()), Condvar::new());
static JOBS: Mutex<Option<Numbers<Arc<Job>>>> = Mutex::new(None);
/// The engine takes answers one at a time, as it got them from one thread on the PS4.
static ANSWERING: Mutex<()> = Mutex::new(());

fn start_threads() {
    static ONCE: OnceLock<()> = OnceLock::new();
    ONCE.get_or_init(|| {
        let n = std::thread::available_parallelism().map_or(4, |n| n.get() / 4).clamp(2, 6);
        for i in 1..=n {
            let name = format!("Files{i}");
            let run = {
                let name = name.clone();
                move || {
                    threads::enter(&name);
                    sys::cores::mine(sys::cores::Side::Away);
                    read_for_ever()
                }
            };
            if let Err(e) = sys::thread::start(&name, 1 << 20, Box::new(run)) {
                say!("the thread {name} can't be started: {e}");
            }
        }
    });
}
fn read_for_ever() {
    loop {
        let w = {
            let mut q = QUEUE.0.lock().unwrap();
            loop {
                match q.pop_front() {
                    Some(w) => break w,
                    None => q = QUEUE.1.wait(q).unwrap(),
                }
            }
        };
        let answer = if w.job.cancelled.load(SeqCst) { (CANCELLED, 0) } else { (w.work)() };
        {
            let _one = ANSWERING.lock().unwrap();
            (w.finish)(w.request as *mut u8, answer);
        }
        if let Some(j) = JOBS.lock().unwrap().as_mut() {
            j.list.remove(&w.number);
        }
        *w.job.over.lock().unwrap() = true;
        w.job.end.notify_all();
    }
}
/// Hands work over for a request; its number stands in the request afterwards, unless it is answered already.
fn hand_over(request: *mut u8, held: &mut Held, work: Work, finish: Finish) {
    // SAFETY: a request of the engine's, under its lock.
    unsafe {
        let (number_at, turn_at) = (at::<i32>(request, 0x38), at::<i32>(request, 0x3c));
        let turn = *turn_at;
        held.give_up();
        let job = Arc::new(Job { cancelled: AtomicBool::new(false), over: Mutex::new(false), end: Condvar::new() });
        let number = JOBS.lock().unwrap().get_or_insert_with(|| Numbers { list: HashMap::new(), next: 0 }).put(job.clone());
        QUEUE.0.lock().unwrap().push_back(Waiting { number, job, work, request: request as usize, finish });
        QUEUE.1.notify_one();
        held.take();
        if *turn_at == turn {
            *number_at = number;
        }
    }
}
fn job(number: i32) -> Option<Arc<Job>> {
    JOBS.lock().unwrap().as_ref()?.list.get(&number).cloned()
}

// ---------------------------------------------------------------------------
// The answers, as the engine takes them

fn kind(request: *mut u8) -> u8 {
    // SAFETY: a request of the engine's.
    unsafe { *at::<u8>(request, 0x4e) }
}
/// What all answers have in common: the object a request is for, kept meanwhile; the lock.
fn answer(request: *mut u8, error: i32, take: impl FnOnce(*mut u8, &mut Held)) {
    // SAFETY: a request of the engine's.
    let o = unsafe { *at::<*mut u8>(request, 0x18) };
    theirs::note_error()(error);
    also_mine(o);
    let mut h = Held::new();
    take(o, &mut h);
    theirs::one_user_fewer()(o);
    h.give_up();
}

// SAFETY, for all of these: the engine's objects at the places its own functions have them, under its lock.
fn opened_or_closed(request: *mut u8, (error, _): Answer) {
    answer(request, error, |o, h| unsafe {
        let opening = kind(request) == 5;
        theirs::request_done()(all_files(), request, error == 0);
        let mut state = if opening { 6 } else { 7 };
        if error == 0 {
            if opening {
                *at::<u64>(o, 0x68) = 0;
                *at::<u64>(o, 0x70) = get_open(*at::<i32>(o, 0x78)).map_or(0, |f| f.size());
                state = 2;
            }
        } else if *at::<i32>(o, 0x7c) == 0 {
            *at::<i32>(o, 0x7c) = error;
            *at::<u8>(o, 0xf0) |= 2;
        }
        theirs::file_state()(all_files(), o, 0, state, h);
        if *at::<i32>(o, 0xec) == 0 {
            theirs::file_goes_on()(all_files(), o, 0, h);
        }
        theirs::start_more()(all_files(), h);
    });
}
fn piece_read(request: *mut u8, (error, n): Answer) {
    answer(request, error, |o, h| unsafe {
        if n > 0 {
            *at::<i64>(o, 0x78) += n;
        }
        theirs::request_done()(all_files(), request, error == 0);
        let flags = at::<u8>(o, 0x1d4);
        let failed = at::<i32>(o, 0x1cc);
        if *flags & 2 == 0 {
            if error != 0 {
                *flags |= 2;
                if *failed == 0 {
                    *failed = error;
                    theirs::read_failed()(all_files(), o, h);
                }
                *flags &= !2;
            }
            if *failed == 0 && *at::<i16>(o, 0x1d2) <= *at::<i16>(o, 0x1d0) {
                theirs::read_more()(all_files(), o, h);
                return;
            }
            // Up to three pieces are read at a time.
            if (0..3).all(|i| *at::<i32>(o, 0xc8 + i * 0x68) < 0) {
                theirs::read_over()(all_files(), o, h);
            }
        }
        theirs::start_more()(all_files(), h);
    });
}
fn looked_at(request: *mut u8, (error, _): Answer) {
    let error = if error == CANT_READ { NO_FILE } else { error };
    answer(request, error, |o, h| unsafe {
        theirs::request_done()(all_files(), request, error == 0);
        if error != 0 && *at::<i32>(o, 0x48) == 0 {
            *at::<i32>(o, 0x48) = error;
        }
        if *at::<i32>(o, 0x4c) != 2 {
            also_mine(o);
            *at::<i32>(o, 0x4c) = 2;
            theirs::look_over()(all_files(), o, 0, h);
            theirs::one_user_fewer()(o);
        }
        if *at::<i32>(o, 0x50) == 0 {
            theirs::look_goes_on()(all_files(), o, 0, h);
        }
        theirs::start_more()(all_files(), h);
    });
}
fn archive_answered(request: *mut u8, (error, n): Answer) {
    answer(request, error, |o, h| unsafe {
        let kind = kind(request);
        theirs::request_done()(all_files(), request, error == 0);
        if error != 0 && *at::<i32>(o, 0x54) == 0 {
            *at::<i32>(o, 0x54) = error;
            *at::<u8>(o, 0xc4) |= 1;
        }
        let state = match kind {
            4 => if error != 0 { 8 } else { 5 },
            3 if *at::<i32>(o, 0x54) == 0 => {
                *at::<i64>(o, 0x28) = n;
                *at::<*mut u8>(o, 0x20) = heap::take(n as usize, 16);
                3
            }
            3 => 8,
            _ => 9,
        };
        theirs::archive_state()(all_files(), o, 0, state, h);
        if *at::<i32>(o, 0xbc) == 0 {
            theirs::archive_goes_on()(all_files(), o, 0, h);
        }
        theirs::start_more()(all_files(), h);
    });
}
fn removed(request: *mut u8, (error, _): Answer) {
    answer(request, error, |o, h| unsafe {
        theirs::request_done()(all_files(), request, error == 0);
        if error != 0 && *at::<i32>(o, 0x40) == 0 {
            *at::<i32>(o, 0x40) = error;
        }
        if *at::<i32>(o, 0x44) != 2 {
            also_mine(o);
            *at::<i32>(o, 0x44) = 2;
            theirs::removal_over()(all_files(), o, 0, h);
            theirs::one_user_fewer()(o);
        }
        if *at::<i32>(o, 0x48) == 0 {
            theirs::removal_goes_on()(all_files(), o, 0, h);
        }
        theirs::start_more()(all_files(), h);
    });
}

// ---------------------------------------------------------------------------
// Where the engine hands its requests over

/// Nothing in it: the engine wants a piece of memory for each archive, ours keep their own.
const ARCHIVE_MEMORY: i64 = 64;

/// A pointer that goes to another thread: the engine keeps what it points to until the answer.
#[derive(Clone, Copy)]
struct Far(*mut u8);
// SAFETY: see above.
unsafe impl Send for Far {}
impl Far {
    fn get(self) -> *mut u8 {
        self.0
    }
}

/// An object is busy with a request: its state, and itself kept meanwhile.
unsafe fn busy(o: *mut u8, state: usize) {
    // SAFETY: the caller's word.
    unsafe {
        if *at::<i32>(o, state) != 1 {
            *at::<i32>(o, state) = 1;
        }
    }
}

// SAFETY, for all of these: as above.
for_game! {
    /// Starts the files.
    fn start_files(all: *mut u8) -> u64 {
        unsafe { *all |= 1 };
        start_threads();
        1
    }
    fn end_files(all: *mut u8) {
        unsafe { *all &= !1 };
    }
    fn open_or_close(all: *mut u8, request: *mut u8, _order: u32, _how: u64, held: *mut Held) {
        unsafe {
            let (o, held) = (*at::<*mut u8>(request, 0x18), &mut *held);
            also_mine(o);
            let opening = kind(request) == 5;
            theirs::file_state()(all, o, 0, if opening { 1 } else { 5 }, held);
            let work: Work = if opening {
                let (name, number) = (string(at::<u8>(o, 0xf1)), Far(at::<u8>(o, 0x78)));
                Box::new(move || match open(&name) {
                    Ok(f) => {
                        if TELL.load(Relaxed) {
                            say!("opens {name}");
                        }
                        *number.get().cast::<i32>() = put_open(f);
                        (0, 0)
                    }
                    Err(e) => {
                        if !(NO_LOGOS.load(Relaxed) && name.contains("/splash_")) {
                            say!("no file {name}");
                        }
                        (e, 0)
                    }
                })
            } else {
                let n = *at::<i32>(o, 0x78);
                Box::new(move || (if OPEN.write().unwrap().as_mut().and_then(|l| l.list.remove(&n)).is_some() { 0 } else { BAD_NUMBER }, 0))
            };
            hand_over(request, held, work, opened_or_closed);
            theirs::one_user_fewer()(o);
        }
    }
    /// A piece of at most a megabyte.
    fn read_or_write(_all: *mut u8, request: *mut u8, _order: u32, _how: u64, held: *mut Held) {
        const PIECE: i64 = 1 << 20;
        unsafe {
            let (o, held) = (*at::<*mut u8>(request, 0x18), &mut *held);
            also_mine(o);
            let skip = *at::<i32>(request, 0x60) as i64 * PIECE;
            let n = (*at::<i64>(o, 0x70) - skip).min(PIECE);
            let (from, file) = (*at::<i64>(o, 0x80) + skip, *at::<i32>(*at::<*mut u8>(o, 0x50), 0x78));
            // (On the PS4 pieces for the card's memory went through another place first. Here they go where they belong.)
            let to = Far((*at::<*mut u8>(o, 0x60)).offset(skip as isize));
            *at::<u64>(request, 0x58) = 0;
            let writing = *at::<i32>(o, 0x1c0) != 0;
            let work: Work = Box::new(move || {
                if writing {
                    return (READ_ONLY, 0);
                }
                let Some(f) = get_open(file) else { return (BAD_NUMBER, 0) };
                match f.read(std::slice::from_raw_parts_mut(to.get(), n.max(0) as usize), from as u64) {
                    Ok(n) => {
                        let source = f.clone();
                        crate::graphics::behind::came(to.get() as u64, n as u64, from as u64, move |to, from| source.read(to, from).is_ok_and(|n| n == to.len()));
                        // SAFETY: just read, and the engine looks at it only once it is told.
                        crate::graphics::behind::told(to.get() as u64, n as u64);
                        if KEEP.load(Relaxed) {
                            note_read(to.get() as u64, n as u64);
                        }
                        (0, n as i64)
                    }
                    Err(e) => {
                        say!("a file can't be read: {e}");
                        (CANT_READ, 0)
                    }
                }
            });
            hand_over(request, held, work, piece_read);
            theirs::one_user_fewer()(o);
        }
    }
    /// How large a file is, and whether it is a folder.
    fn look_at(_all: *mut u8, request: *mut u8, _order: u32, _how: u64, held: *mut Held) {
        unsafe {
            let (o, held) = (*at::<*mut u8>(request, 0x18), &mut *held);
            also_mine(o);
            busy(o, 0x4c);
            let (name, to) = (string(at::<u8>(o, 0xb8)), Far(*at::<*mut u8>(o, 0x20)));
            let work: Work = Box::new(move || {
                let (size, folder) = match places::read(&name).and_then(|p| p.metadata().ok()) {
                    Some(m) => (m.len(), m.is_dir()),
                    None => match open(&name) {
                        Ok(f) => (f.size(), false),
                        Err(e) => return (e, 0),
                    },
                };
                // Size, three dates, what it is (1: folder, 2: can be read).
                let to = to.get().cast::<u64>();
                to.write(size);
                (1..4).for_each(|i| to.add(i).write(0));
                to.add(4).write(folder as u64 | 2);
                (0, 0)
            });
            hand_over(request, held, work, looked_at);
            theirs::one_user_fewer()(o);
        }
    }
    /// Archives: how much memory one takes (3), mounted (4), taken away again (1).
    fn archives(all: *mut u8, request: *mut u8, _order: u32, _how: u64, held: *mut Held) {
        unsafe {
            let (o, held) = (*at::<*mut u8>(request, 0x18), &mut *held);
            also_mine(o);
            let kind = kind(request);
            theirs::archive_state()(all, o, 0, match kind { 3 => 2, 4 => 4, _ => 7 }, held);
            let name = string(at::<u8>(o, 0xc5));
            let (under, number) = (string(*at::<*const u8>(all, 0xf8)), Far(at::<u8>(o, 0x50)));
            let work: Work = Box::new(move || match kind {
                3 => if places::read(&name).is_some() { (0, ARCHIVE_MEMORY) } else { (NO_FILE, 0) },
                4 => {
                    let Some(path) = places::read(&name) else { return (NO_FILE, 0) };
                    match Archive::open(&path) {
                        Ok(a) => {
                            say!("{name}: {} files under {under}", a.len());
                            let mut l = MOUNTED.write().unwrap();
                            let n = l.iter().map(|m| m.0).max().unwrap_or(0) + 1;
                            l.push((n, under, Arc::new(a)));
                            *number.get().cast::<i32>() = n;
                            (0, 0)
                        }
                        Err(e) => {
                            say!("{name} can't be read: {e}");
                            (BAD_ARCHIVE, 0)
                        }
                    }
                }
                _ => {
                    let n = *number.get().cast::<i32>();
                    MOUNTED.write().unwrap().retain(|m| m.0 != n);
                    (0, 0)
                }
            });
            hand_over(request, held, work, archive_answered);
            theirs::one_user_fewer()(o);
        }
    }
    /// Nothing of the player's is ever removed.
    fn remove(_all: *mut u8, request: *mut u8, _order: u32, _how: u64, held: *mut Held) {
        unsafe {
            let (o, held) = (*at::<*mut u8>(request, 0x18), &mut *held);
            also_mine(o);
            busy(o, 0x44);
            say!("the game wants to remove {}", string(at::<u8>(o, 0xb0)));
            hand_over(request, held, Box::new(|| (READ_ONLY, 0)), removed);
            theirs::one_user_fewer()(o);
        }
    }
    /// Whether a folder can be written into: none of the game's can.
    fn can_write(_folder: *const u8) -> bool {
        false
    }

    // The numbers the engine keeps in its requests are ours: it cancels and waits by them.
    fn cancel_request(number: i32) -> i32 {
        if let Some(j) = job(number) {
            j.cancelled.store(true, SeqCst);
        }
        0
    }
    fn wait_for_request(number: i32) -> i32 {
        if let Some(j) = job(number) {
            let mut over = j.over.lock().unwrap();
            while !*over {
                over = j.end.wait(over).unwrap();
            }
        }
        0
    }
    fn is_there(_how: usize, name: *const u8) -> bool {
        unsafe { open(&string(name)).is_ok() }
    }
    fn is_folder(_how: usize, name: *const u8) -> bool {
        places::read(&unsafe { string(name) }).is_some_and(|p| p.is_dir())
    }
    fn make_folder(_how: usize, name: *const u8) -> i32 {
        match places::write(&unsafe { string(name) }) {
            Some(p) if std::fs::create_dir_all(&p).is_ok() => 0,
            _ => READ_ONLY,
        }
    }
    fn remove_now(_how: usize, name: *const u8) -> i32 {
        say!("the game wants to remove {}", String::from_utf8_lossy(unsafe { bytes(name) }));
        READ_ONLY
    }
}
ours! {
    start_files: 0x1bed80, fn(*mut u8) -> u64, start_files;
    end_files: 0x1bf060, fn(*mut u8), end_files;
    open_or_close: 0x1c30c0, fn(*mut u8, *mut u8, u32, u64, *mut Held), open_or_close;
    read_or_write: 0x1c4b10, fn(*mut u8, *mut u8, u32, u64, *mut Held), read_or_write;
    look_at: 0x1c6340, fn(*mut u8, *mut u8, u32, u64, *mut Held), look_at;
    archives: 0x91980, fn(*mut u8, *mut u8, u32, u64, *mut Held), archives;
    remove: 0x17a450, fn(*mut u8, *mut u8, u32, u64, *mut Held), remove;
    can_write: 0x1daf50, fn(*const u8) -> bool, can_write;
}
crate::system! {
    sceFiosOpCancel = cancel_request as *const () as usize,
    sceFiosOpWait = wait_for_request as *const () as usize,
    sceFiosFileExistsSync = is_there as *const () as usize,
    sceFiosDirectoryExistsSync = is_folder as *const () as usize,
    sceFiosDirectoryCreateSync = make_folder as *const () as usize,
    sceFiosDeleteSync = remove_now as *const () as usize,
}
