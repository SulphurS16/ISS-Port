//! All of the game's shader programs made for this card and its driver before anything is drawn with them, so that nothing stutters because it is used for
//! the first time: at the first start, and after an update of the port or of the driver.
//!
//! A program takes the driver a tenth of a second to more than half a one; an effect brings twenty new ones, and the frame that uses them first waits
//! for all. What the driver made is kept in a folder of the port's own (`store`), with what the port has to know of each program: later starts take both
//! from there and neither translate nor compile anything. Until all is there the rest is made while the game runs (`behind`), after what the game has
//! loaded itself; nobody has to wait for it. `iss --prepare` makes what the game is known to use (`uses`: two in five) at once, as the launcher has it done while
//! the player sets things up (its standard output says how far it is, a line each time: `<done> <all>`, at the end `ready`); the rest is made as above.

use crate::{places, say};
use gnm::shaders::{Program, package};
use std::collections::HashSet;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering::*};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// The game's packages that hold programs, each different one in at least one of them: 186 of 1,621 (`crates/shaders/examples/packages.rs`).
const PACKAGES: &str = include_str!("../../../data/packages-with-programs.txt");

/// Where the graphics driver is told to keep what it compiled.
const DRIVERS: &str = "__GL_SHADER_DISK_CACHE_PATH";
/// Whether it does keep it there (NVIDIA's, unless its cache is switched off). Else the port keeps the pipelines itself, in one file that is read at
/// each start: a second's work where everything is in it. (Both only where the driver can't hand over what it made: `store`.)
pub fn driver_keeps() -> bool {
    std::env::var_os(DRIVERS).is_some_and(|d| PathBuf::from(d).join("GLCache").is_dir())
}
/// NVIDIA's driver keeps what it compiled in a cache on the disk that all programs share; what others put there pushes ours out, and it is made
/// again at the next start (measured by the owner's Shadow of the Colossus port: 21 seconds of loading). So it gets a folder of the port's own, removed
/// with the port, unless one is given; the driver reads the name when it is loaded. Other makers' drivers don't look at it.
///
/// # Safety
/// Before anything loads the graphics driver, and while no other thread reads the environment.
pub unsafe fn driver_cache(made: &Path) {
    if std::env::var_os(DRIVERS).is_some() {
        return say!("the graphics driver keeps its programs where {DRIVERS} says");
    }
    let dir = made.join("driver-cache");
    match std::fs::create_dir_all(&dir) {
        // SAFETY: the caller's word.
        Ok(()) => unsafe { std::env::set_var(DRIVERS, &dir) },
        Err(e) => say!("the graphics driver keeps its programs where all do: {e}"),
    }
}

/// The folder of what is made of the game's programs, and whether this run adds to it: the first one at work there does, others only read.
/// (`ISS_PROGRAMS`: another folder, one for all test runs.)
pub fn store() -> &'static (PathBuf, bool) {
    static STORE: OnceLock<(PathBuf, bool)> = OnceLock::new();
    STORE.get_or_init(|| {
        let dir = std::env::var_os("ISS_PROGRAMS").map_or_else(|| places::get().made.join("programs"), PathBuf::from);
        let mine = std::fs::create_dir_all(&dir).and_then(|_| std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(dir.join("in-use")));
        // (Held until the process ends.)
        let first = mine.is_ok_and(|f| f.try_lock().is_ok() && Box::leak(Box::new(f)).metadata().is_ok());
        (dir, first)
    })
}

/// What a preparation holds for: the card, its driver, the port's translator.
fn holds_for() -> String {
    let c = &crate::graphics::core().g.caps;
    format!("{} | {} | {:016x}\n", c.name, c.driver, gnm::shaders::VERSION)
}
fn mark(which: Which) -> PathBuf {
    store().0.join(if which == Which::All { "prepared.txt" } else { "prepared-in-use.txt" })
}
#[derive(Clone, Copy, PartialEq)]
enum Which {
    All,
    /// Those the game is known to use.
    InUse,
}
/// Whether all of these were made for this card, driver and port.
fn done(which: Which) -> bool {
    std::fs::read_to_string(mark(which)).is_ok_and(|s| s == holds_for())
}

/// All programs of all packages, a piece at a time by any number of threads.
struct Work {
    which: Which,
    files: Vec<PathBuf>,
    next_file: AtomicUsize,
    read: AtomicUsize,
    /// The programs found, each different one once; those nobody has taken yet: used nearly everywhere, used somewhere, the rest.
    found: Mutex<(HashSet<u64>, [Vec<Program>; 3])>,
    made: AtomicUsize,
    there: AtomicUsize,
    failed: AtomicUsize,
    begin: Instant,
}
impl Work {
    fn new(which: Which) -> Result<Work, String> {
        let roots = &places::get().game;
        let files: Vec<PathBuf> = PACKAGES.lines().filter_map(|n| roots.iter().map(|r| r.join("art/cache").join(n.trim())).find(|p| p.is_file())).collect();
        if files.is_empty() {
            return Err("none of the game's packages with programs is there".into());
        }
        Ok(Work { which, files, next_file: AtomicUsize::new(0), read: AtomicUsize::new(0), found: Mutex::default(), made: AtomicUsize::new(0), there: AtomicUsize::new(0), failed: AtomicUsize::new(0), begin: Instant::now() })
    }
    /// Reads a package, or makes a program: first those that are used most, so that whoever begins to play early has them. False: nothing is left.
    fn piece(&self) -> bool {
        let Some(f) = self.files.get(self.next_file.fetch_add(1, Relaxed)) else {
            // (The others may still be reading; what they find belongs to the order.)
            if self.read.load(Acquire) < self.files.len() {
                std::thread::sleep(Duration::from_millis(5));
                return true;
            }
            let Some(p) = self.found.lock().unwrap().1.iter_mut().find_map(|l| l.pop()) else { return false };
            match crate::graphics::core().programs.make_once(&p) {
                Ok(true) => self.made.fetch_add(1, Relaxed),
                Ok(false) => self.there.fetch_add(1, Relaxed),
                Err(e) => {
                    say!("a program can't be made: {e}");
                    self.failed.fetch_add(1, Relaxed)
                }
            };
            return true;
        };
        let l = std::fs::read(f).map(|m| package::programs(&m)).unwrap_or_default();
        let mut o = self.found.lock().unwrap();
        for (stage, head, code) in l {
            let Ok(p) = Program::new(stage, &head, &code) else { continue };
            // (Those for the PS4 Pro's chip aren't used. Vertex programs that have their inputs fetched: each way that is likely.)
            if p.for_pro() {
                continue;
            }
            let ways = if p.vertex_inputs.is_empty() { vec![vec![]] } else { crate::graphics::ahead::ways(&p) };
            for p in ways.iter().filter_map(|w| p.with_fetch(w).ok()) {
                // (2: nobody has seen it used.)
                let rarity = crate::graphics::core().programs.uses.rarity(p.key()).min(2);
                if (self.which == Which::All || rarity < 2) && o.0.insert(p.key()) {
                    o.1[rarity].push(p);
                }
            }
        }
        drop(o);
        self.read.fetch_add(1, AcqRel);
        true
    }
    /// Done of how many. (While packages are still being read: as many as are known to be used.)
    fn far(&self) -> (usize, usize) {
        let n = self.made.load(Relaxed) + self.there.load(Relaxed) + self.failed.load(Relaxed);
        let read = self.read.load(Relaxed) >= self.files.len();
        (n, if read { self.found.lock().unwrap().0.len() } else { crate::graphics::core().programs.uses.count() })
    }
    fn end(&self, how: &str) {
        let (made, there, bad) = (self.made.load(Relaxed), self.there.load(Relaxed), self.failed.load(Relaxed));
        say!("all programs{} are there{how}: {made} made in {:.0} s, {there} were, {bad} can't be made; {} packages", if self.which == Which::All { "" } else { " in use" }, self.begin.elapsed().as_secs_f64(), self.files.len());
        // (Each was asked for: what is left of older versions of the port goes.)
        if self.which == Which::All && bad == 0 {
            let n = crate::graphics::core().g.settled();
            if n > 0 {
                say!("{n} pipelines older versions of the port made are let go; the room they take is given back at the next start");
            }
        }
        // (With all of them those in use are there too.)
        for w in [Which::InUse, Which::All].into_iter().filter(|w| *w == self.which || self.which == Which::All) {
            if let Err(e) = std::fs::write(mark(w), holds_for()) {
                say!("that everything is prepared can't be noted: {e}");
            }
        }
    }
}

/// Those in use at once, for whoever waits for it (`--prepare`): with two thirds of the processor, behind everything else, so that the PC stays its owner's.
pub fn run() -> Result<(), String> {
    if done(Which::InUse) || done(Which::All) {
        println!("ready");
        return Ok(());
    }
    let w = Work::new(Which::InUse)?;
    let threads = std::env::var("ISS_PREPARE_THREADS").ok().and_then(|v| v.parse().ok()).unwrap_or_else(|| (std::thread::available_parallelism().map_or(4, |n| n.get()) * 2 / 3).clamp(1, 12));
    std::thread::scope(|s| {
        let work = || {
            sys::thread::set_rank(sys::thread::Rank::Behind);
            while w.piece() {}
        };
        let l: Vec<_> = (0..threads).map(|i| std::thread::Builder::new().name(format!("prepares {i}")).stack_size(16 << 20).spawn_scoped(s, work)).collect();
        let mut told = Instant::now();
        while l.iter().flatten().any(|t| !t.is_finished()) {
            std::thread::sleep(Duration::from_millis(200));
            let (n, all) = w.far();
            println!("{n} {}", all.max(n));
            let _ = std::io::stdout().flush();
            if told.elapsed() > Duration::from_secs(10) {
                told = Instant::now();
                say!("prepared: {n} of about {all} programs, {} of {} packages read", w.read.load(Relaxed), w.files.len());
            }
        }
    });
    w.end("");
    crate::graphics::stop();
    println!("ready");
    Ok(())
}

/// What isn't there yet, while the game runs: by threads behind all others, few of them in play, and only while nothing the game has loaded itself waits to
/// be made.
pub fn behind() {
    let g = crate::graphics::core().g;
    if done(Which::All) && !g.unsettled() || !store().1 || std::env::var("ISS_AHEAD").is_ok_and(|v| v == "0") {
        return;
    }
    let w: &'static Work = match Work::new(Which::All) {
        Ok(w) => Box::leak(Box::new(w)),
        Err(e) => return say!("{e}"),
    };
    say!("the game's shader programs aren't all made for this card, driver and port yet: the rest is made while it runs");
    let n = std::thread::available_parallelism().map_or(4, |n| n.get());
    let n = std::env::var("ISS_PREPARE_THREADS").ok().and_then(|v| v.parse().ok()).unwrap_or(n / 2).max(1);
    static LEFT: AtomicUsize = AtomicUsize::new(0);
    LEFT.store(n, Relaxed);
    for i in 0..n {
        let work = move || {
            sys::thread::set_rank(sys::thread::Rank::Behind);
            let programs = &crate::graphics::core().programs;
            loop {
                let turn = if programs.busy() { None } else { programs.turn() };
                if turn.is_none() {
                    std::thread::sleep(Duration::from_millis(20));
                } else if !w.piece() {
                    break;
                }
            }
            if LEFT.fetch_sub(1, AcqRel) == 1 {
                w.end(" now, made while the game ran");
            }
        };
        if std::thread::Builder::new().name(format!("prepares {i}")).stack_size(16 << 20).spawn(work).is_err() {
            LEFT.fetch_sub(1, AcqRel);
        }
    }
}
