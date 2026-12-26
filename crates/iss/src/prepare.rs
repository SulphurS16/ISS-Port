//! All of the game's shader programs made for this card and its driver before anything is drawn with them, so that nothing stutters because it is used for
//! the first time: at the first start, and after an update of the port or of the driver.
//!
//! A program takes the driver a tenth of a second to more than half a one; an effect brings twenty new ones, and the frame that uses them first waits
//! for all. What the driver made is kept in a folder of the port's own (`store`), with what the port has to know of each program: later starts take both
//! from there and neither translate nor compile anything. `iss --prepare` makes all of them at once, as the launcher has it done while the player sets things up (its standard output says how far
//! it is, a line each time: `<done> <all>`, at the end `ready`). Nobody has to wait for it: what isn't there when the game starts is made while it runs (`behind`), after what the game has loaded
//! itself.
//!
//! **Which programs there are is found in the player's own packages** (`gnm::shaders::package::find`): what draws first, for its lack is seen at once, and in that what most packages have. No list
//! of them comes with the port (the owner, 2026-12-26: nothing made from the game is in what is published). Until then one did, with the two in five that play was known to use.

use crate::{places, say};
use gnm::shaders::{Program, package};
use std::collections::{BTreeMap, HashMap};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering::*};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// The packages of the player's copy that can hold programs, the update's in the place of the game's. (The finest pictures of one lie in a file beside it, `<name>.hires.xpps`.)
fn packages() -> Vec<PathBuf> {
    let mut l = BTreeMap::new();
    for e in places::get().game.iter().flat_map(|f| std::fs::read_dir(f.join("art").join("cache")).into_iter().flatten().flatten()) {
        let name = e.file_name().to_string_lossy().to_lowercase();
        if name.ends_with(".xpps") && !name.ends_with(".hires.xpps") {
            l.entry(name).or_insert(e.path());
        }
    }
    l.into_values().collect()
}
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
fn mark() -> PathBuf {
    store().0.join("prepared.txt")
}
/// Whether all of them were made for this card, driver and port.
fn done() -> bool {
    std::fs::read_to_string(mark()).is_ok_and(|s| s == holds_for())
}

/// All programs of all packages, a piece at a time by any number of threads.
struct Work {
    files: Vec<PathBuf>,
    next_file: AtomicUsize,
    /// Packages read, and how many are being read.
    read: AtomicUsize,
    reading: AtomicUsize,
    found: Mutex<Found>,
    /// How many programs there are, once all packages are read.
    all: AtomicUsize,
    made: AtomicUsize,
    there: AtomicUsize,
    failed: AtomicUsize,
    begin: Instant,
}
#[derive(Default)]
struct Found {
    /// Each different program once, and how many packages have it.
    by: HashMap<u64, (Program, usize)>,
    /// Once all are found: those nobody has taken yet, the first one last.
    order: Option<Vec<Program>>,
}
/// So many packages are read at a time: a quick disk has more to give than one, a slow one isn't sent to and fro much.
const READERS: usize = 4;
/// So many programs there are about, to say how far it is before all packages are read.
const ABOUT: usize = 10_000;
impl Work {
    fn new() -> Result<Work, String> {
        let files = packages();
        if files.is_empty() {
            return Err("none of the game's packages is there".into());
        }
        let n = || AtomicUsize::new(0);
        Ok(Work { files, next_file: n(), read: n(), reading: n(), found: Mutex::default(), all: n(), made: n(), there: n(), failed: n(), begin: Instant::now() })
    }
    /// Reads a package, or makes a program: first those that are used most, so that whoever begins to play early has them. False: nothing is left.
    fn piece(&self) -> bool {
        if self.read.load(Acquire) < self.files.len() {
            // (The order is known only once all are read.)
            if self.reading.fetch_add(1, AcqRel) >= READERS || !self.package() {
                self.reading.fetch_sub(1, AcqRel);
                std::thread::sleep(Duration::from_millis(5));
                return true;
            }
            self.reading.fetch_sub(1, AcqRel);
            self.read.fetch_add(1, AcqRel);
            return true;
        }
        let programs = &crate::graphics::core().programs;
        let next = {
            let mut o = self.found.lock().unwrap();
            if o.order.is_none() {
                let mut l: Vec<_> = std::mem::take(&mut o.by).into_iter().collect();
                self.all.store(l.len(), Relaxed);
                // (By what this player's own runs used, where there were any: after a new driver, say.)
                l.sort_by_cached_key(|(k, (p, n))| std::cmp::Reverse((programs.uses.rarity(*k), p.stage == gnm::shaders::Stage::Compute, std::cmp::Reverse(*n), *k)));
                o.order = Some(l.into_iter().map(|x| x.1.0).collect());
                say!("{} programs found in {} packages in {:.1} s", self.all.load(Relaxed), self.files.len(), self.begin.elapsed().as_secs_f64());
            }
            o.order.as_mut().unwrap().pop()
        };
        let Some(p) = next else { return false };
        match programs.make_once(&p) {
            Ok(true) => self.made.fetch_add(1, Relaxed),
            Ok(false) => self.there.fetch_add(1, Relaxed),
            Err(e) => {
                say!("a program can't be made: {e}");
                self.failed.fetch_add(1, Relaxed)
            }
        };
        true
    }
    /// Reads the next one. False: none is left.
    fn package(&self) -> bool {
        let Some(f) = self.files.get(self.next_file.fetch_add(1, Relaxed)) else { return false };
        let mut here = HashMap::new();
        for (stage, head, code) in package::find(f) {
            let Ok(p) = Program::new(stage, &head, &code) else { continue };
            // (Those for the PS4 Pro's chip aren't used. Vertex programs that have their inputs fetched: each way that is likely.)
            if p.for_pro() {
                continue;
            }
            let ways = if p.vertex_inputs.is_empty() { vec![vec![]] } else { crate::graphics::ahead::ways(&p) };
            here.extend(ways.iter().filter_map(|w| p.with_fetch(w).ok()).map(|p| (p.key(), p)));
        }
        let mut o = self.found.lock().unwrap();
        for (k, p) in here {
            o.by.entry(k).or_insert((p, 0)).1 += 1;
        }
        true
    }
    /// Done of how many: packages read and programs made.
    fn far(&self) -> (usize, usize) {
        let n = self.made.load(Relaxed) + self.there.load(Relaxed) + self.failed.load(Relaxed);
        let all = self.all.load(Relaxed);
        (self.read.load(Relaxed) + n, self.files.len() + if all == 0 { ABOUT } else { all })
    }
    fn end(&self, how: &str) {
        let (made, there, bad) = (self.made.load(Relaxed), self.there.load(Relaxed), self.failed.load(Relaxed));
        say!("all programs are there{how}: {made} made in {:.0} s, {there} were, {bad} can't be made; {} packages", self.begin.elapsed().as_secs_f64(), self.files.len());
        // (Each was asked for: what is left of older versions of the port goes.)
        if bad == 0 {
            let n = crate::graphics::core().g.settled();
            if n > 0 {
                say!("{n} pipelines older versions of the port made are let go; the room they take is given back at the next start");
            }
        }
        if let Err(e) = std::fs::write(mark(), holds_for()) {
            say!("that everything is prepared can't be noted: {e}");
        }
    }
}

/// All of them at once, for whoever waits for it (`--prepare`): with two thirds of the processor, behind everything else, so that the PC stays its owner's.
pub fn run() -> Result<(), String> {
    if done() {
        println!("ready");
        return Ok(());
    }
    let w = Work::new()?;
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
                say!("prepared: {n} of {all}, packages and programs");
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
    if done() && !g.unsettled() || !store().1 || std::env::var("ISS_AHEAD").is_ok_and(|v| v == "0") {
        return;
    }
    let w: &'static Work = match Work::new() {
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
