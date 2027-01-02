//! All of the game's shader programs made for this card and its driver before anything is drawn with them, so that nothing stutters because it is used for
//! the first time: at the first start, and after an update of the port or of the driver.
//!
//! A program takes the driver a tenth of a second to more than half a one; an effect brings twenty new ones, and the frame that uses them first waits
//! for all. What the driver made is kept in a folder of the port's own (`store`), with what the port has to know of each program: later starts take both
//! from there and neither translate nor compile anything. `iss --prepare` makes them at once, as the launcher has it done once the player asks for it (by Prepare or by Play, never by itself: the owner, 2026-12-28): first what the port's own test runs
//! went through the game with (`uses`: three in five; its standard output says how far that is, a line each time: `<done> <all>`, then `ready`), then the rest, for which nobody waits. What isn't
//! there when the game starts is made while it runs (`behind`), after what the game has loaded itself.
//!
//! **Ready means all of them** (since 2026-12-26, the owner's word: a new player never gets a stutter, from the first logo to the end). Nobody has gone every way through the game that players will,
//! and the first use of a program no test run ever met holds the picture up for a tenth of a second. In play only those that are known to be used are made: the others, which nobody asks for, held up
//! the ones that were needed (found by the owner's First Light port the same day, its c97c69f).
//!
//! **Which programs there are is found in the player's own packages** (`gnm::shaders::package::find`), the likely ones first (`FIRST`). Of those nobody has seen used what draws comes first, for its
//! lack is seen at once, and in that what most packages have.

use crate::{places, say};
use gnm::shaders::{Program, package};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering::*};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// The packages that together hold every program of the release that was tried: 186 of its 1,371 (`crates/shaders/examples/packages.rs`).
const FIRST: &str = include_str!("../../../data/packages-with-programs.txt");
/// The packages of the player's copy that can hold programs, the update's in the place of the game's, those of the list first, and how many of these there are. The others are looked through only
/// where they may hold what nobody knows of, in another release. (The finest pictures of one lie in a file beside it, `<name>.hires.xpps`.)
fn packages() -> (Vec<PathBuf>, usize) {
    let mut l = BTreeMap::new();
    for e in places::get().game.iter().flat_map(|f| std::fs::read_dir(f.join("art").join("cache")).into_iter().flatten().flatten()) {
        let name = e.file_name().to_string_lossy().to_lowercase();
        if name.ends_with(".xpps") && !name.ends_with(".hires.xpps") {
            l.entry(name).or_insert(e.path());
        }
    }
    let listed = FIRST.lines().count();
    let mut files: Vec<PathBuf> = FIRST.lines().filter_map(|n| l.remove(n.trim())).collect();
    let first = files.len();
    if first < listed || !config::game::tried(&places::get().game) {
        files.extend(l.into_values());
    }
    (files, first)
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

fn folder() -> PathBuf {
    std::env::var_os("ISS_PROGRAMS").map_or_else(|| places::get().made.join("programs"), PathBuf::from)
}
/// The folder of what is made of the game's programs, and whether this run adds to it: the first one at work there does, others only read.
/// (`ISS_PROGRAMS`: another folder, one for all test runs.)
pub fn store() -> &'static (PathBuf, bool) {
    static STORE: OnceLock<(PathBuf, bool)> = OnceLock::new();
    STORE.get_or_init(|| {
        let dir = folder();
        let mine = std::fs::create_dir_all(&dir).and_then(|_| std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(dir.join("in-use")));
        // (Held until the process ends.)
        let first = mine.is_ok_and(|f| f.try_lock().is_ok() && Box::leak(Box::new(f)).metadata().is_ok());
        (dir, first)
    })
}

/// Goes up whenever what is prepared by rule changes (`Programs::make_once`, `ahead::ways`, `graphics::own_ahead`): then there is more to prepare, though the lists are the same.
const RULES: u32 = 4;
/// What a preparation holds for: the card, its driver, the port's translator, and the lists that say in which forms programs are used. (An update of the port that has learned of another form has it made
/// before the game starts, not at the moment something is drawn with it.)
fn holds_for(c: &gnm::gpu::Caps) -> String {
    // (Lines end in more than one way.)
    let lists = crate::graphics::lists().iter().chain([&FIRST]).flat_map(|l| l.lines()).fold(0xcbf2_9ce4_8422_2325u64, |h, l| l.bytes().chain([10]).fold(h, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3)));
    // (Cards that blend by themselves have other pixel programs since 0.1.3, those whose compiler merges products and sums other steps for the birth of particles since 0.1.4; the others' stayed the same, and so does their note.)
    format!("{} | {} | {:016x} | {:016x} | {lists:016x} | {RULES}{}{}\n", c.name, c.driver, c.made_by, gnm::shaders::VERSION, if c.blends { " | blends" } else { "" }, if c.merges { " | apart" } else { "" })
}
#[derive(Clone, Copy, PartialEq)]
enum Which {
    All,
    /// Those the game is known to use.
    InUse,
}
fn mark(which: Which) -> PathBuf {
    folder().join(if which == Which::All { "prepared.txt" } else { "prepared-in-use.txt" })
}
/// Whether all of these were made for this card, driver and port.
fn done(which: Which) -> bool {
    noted(which, &crate::graphics::core().g.caps)
}
fn noted(which: Which, c: &gnm::gpu::Caps) -> bool {
    std::fs::read_to_string(mark(which)).is_ok_and(|s| s == holds_for(c))
}
/// Whether everything is there for this card (`iss --prepared`, for the launcher, which begins nothing by itself but says so).
pub fn there(c: &gnm::gpu::Caps) -> bool {
    noted(Which::All, c)
}
pub fn is_done() -> bool {
    done(Which::All)
}
/// The game was started past the launcher and isn't prepared for this card: the launcher does that first and starts it then. False: it can't. (From the owner's First Light port.)
pub fn by_the_launcher() -> bool {
    let beside = std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf)).unwrap_or_default();
    std::process::Command::new(beside.join(format!("iss-launcher{}", std::env::consts::EXE_SUFFIX))).current_dir(&beside).arg("--play").spawn().is_ok()
}
fn note(which: Which) {
    if let Err(e) = std::fs::write(mark(which), holds_for(&crate::graphics::core().g.caps)) {
        say!("that everything is prepared can't be noted: {e}");
    }
}

/// All programs of all packages, a piece at a time by any number of threads.
struct Work {
    files: Vec<PathBuf>,
    /// So many of them are read before anything is made: those of the list, and once what is in these is made all.
    upto: AtomicUsize,
    next_file: AtomicUsize,
    /// Packages read, and how many are being read.
    read: AtomicUsize,
    reading: AtomicUsize,
    found: Mutex<Found>,
    /// How many programs were found, once the first packages are read; those the game is known to use: how many there are, and how many of them aren't made yet.
    all: AtomicUsize,
    in_use: AtomicUsize,
    wanted: AtomicUsize,
    made: AtomicUsize,
    there: AtomicUsize,
    failed: AtomicUsize,
    begin: Instant,
    /// The game runs: only what it is known to use is made.
    in_play: bool,
    /// Pipelines the card needs each in one piece (`Programs::whole_ones`), made once all programs were looked at, and their programs meanwhile.
    whole: Vec<(gnm::programs::Kept, bool)>,
    next_whole: AtomicUsize,
    /// How many of them are done.
    done_whole: AtomicUsize,
    /// Behind those: the steps in whose place rays are sent, with the port's program for that.
    rayed: Vec<gnm::programs::Kept>,
    theirs: HashSet<u64>,
    programs: Mutex<HashMap<u64, Program>>,
}
#[derive(Default)]
struct Found {
    /// Each different program once, and how many packages have it.
    by: HashMap<u64, (Program, usize)>,
    /// Those that were put in order before.
    known: HashSet<u64>,
    /// Once these are found: those nobody has taken yet, the first one last, and whether the game is known to use it.
    order: Option<Vec<(Program, bool)>>,
}
/// So many packages are read at a time: a quick disk has more to give than one, a slow one isn't sent to and fro much.
const READERS: usize = 4;
impl Work {
    fn new(in_play: bool) -> Result<Work, String> {
        let (files, first) = packages();
        if files.is_empty() {
            return Err("none of the game's packages is there".into());
        }
        let n = || AtomicUsize::new(0);
        let upto = AtomicUsize::new(if first == 0 { files.len() } else { first });
        // (In play each is made as its programs are loaded.)
        let whole = if in_play { vec![] } else { crate::graphics::core().programs.whole_ones() };
        let rayed = if in_play { vec![] } else { crate::graphics::rays::ahead() };
        let theirs = whole.iter().flat_map(|k| [k.0.vertex, k.0.pixel]).chain(rayed.iter().map(|k| k.vertex)).collect();
        Ok(Work {
            files, upto, next_file: n(), read: n(), reading: n(), found: Mutex::default(), all: n(), in_use: n(), wanted: n(), made: n(), there: n(), failed: n(), begin: Instant::now(), in_play, whole, next_whole: n(), done_whole: n(), rayed, theirs,
            programs: Mutex::default(),
        })
    }
    /// Reads a package, or makes a program: first those that are used most, so that whoever begins to play early has them. False: nothing is left.
    fn piece(&self) -> bool {
        let upto = self.upto.load(Acquire);
        if self.read.load(Acquire) < upto {
            // (The order is known only once all are read.)
            let mine = self.reading.fetch_add(1, AcqRel) < READERS && self.package(upto);
            self.reading.fetch_sub(1, AcqRel);
            if mine {
                self.read.fetch_add(1, AcqRel);
            } else {
                std::thread::sleep(Duration::from_millis(5));
            }
            return true;
        }
        let programs = &crate::graphics::core().programs;
        let next = {
            let mut o = self.found.lock().unwrap();
            // (Another thread went on to the other packages meanwhile.)
            if self.upto.load(Acquire) != upto {
                return true;
            }
            if o.order.is_none() {
                self.put_in_order(&mut o);
            }
            match o.order.as_mut().and_then(|l| l.pop()) {
                Some(p) => p,
                None if upto < self.files.len() => {
                    o.order = None;
                    self.upto.store(self.files.len(), Release);
                    return true;
                }
                None => {
                    drop(o);
                    return self.whole_one();
                }
            }
        };
        let (p, in_use) = next;
        match programs.make_once(&p) {
            Ok(true) => self.made.fetch_add(1, Relaxed),
            Ok(false) => self.there.fetch_add(1, Relaxed),
            Err(e) => {
                say!("a program can't be made: {e}");
                self.failed.fetch_add(1, Relaxed)
            }
        };
        if in_use && self.wanted.fetch_sub(1, AcqRel) == 1 {
            self.all_in_use();
        }
        true
    }
    /// One of the pipelines the card needs in one piece. False: none is left.
    fn whole_one(&self) -> bool {
        let i = self.next_whole.fetch_add(1, Relaxed);
        let Some((k, light)) = self.whole.get(i) else { return self.with_rays(i - self.whole.len()) };
        // (Once a program looks for light all its pipelines are made so: first the others are through.)
        while *light && self.done_whole.load(Acquire) < self.whole.iter().take_while(|x| !x.1).count() {
            std::thread::sleep(Duration::from_millis(2));
        }
        let (v, p) = {
            let l = self.programs.lock().unwrap();
            (l.get(&k.vertex).cloned(), l.get(&k.pixel).cloned())
        };
        // (Another release may lack one of them.)
        if let Some(v) = v.filter(|_| k.pixel == 0 || p.is_some()) {
            match crate::graphics::core().programs.make_whole(k, *light, &v, p.as_ref()) {
                Ok(()) => _ = self.made.fetch_add(1, Relaxed),
                Err(e) => {
                    say!("a pipeline can't be made: {e}");
                    self.failed.fetch_add(1, Relaxed);
                }
            }
        }
        self.done_whole.fetch_add(1, AcqRel);
        true
    }
    /// One of the steps that send rays. False: none is left.
    fn with_rays(&self, i: usize) -> bool {
        let Some(k) = self.rayed.get(i) else { return false };
        let v = self.programs.lock().unwrap().get(&k.vertex).cloned();
        match v.map(|v| crate::graphics::rays::make(k, &v)) {
            Some(Ok(())) => _ = self.made.fetch_add(1, Relaxed),
            Some(Err(e)) => {
                say!("a pipeline with rays can't be made: {e}");
                self.failed.fetch_add(1, Relaxed);
            }
            // (Another release may lack it.)
            None => {}
        }
        true
    }
    fn put_in_order(&self, o: &mut Found) {
        let uses = &crate::graphics::core().programs.uses;
        let Found { by, known, order } = o;
        if !self.theirs.is_empty() {
            self.programs.lock().unwrap().extend(by.iter().filter(|x| self.theirs.contains(x.0)).map(|(k, x)| (*k, x.0.clone())));
        }
        let mut l: Vec<_> = by.drain().filter(|x| known.insert(x.0)).map(|(k, (p, n))| (uses.rarity(k).min(2), p.stage == gnm::shaders::Stage::Compute, std::cmp::Reverse(n), k, p)).collect();
        l.sort_by(|a, b| (b.0, b.1, b.2, b.3).cmp(&(a.0, a.1, a.2, a.3)));
        let used = l.iter().filter(|x| x.0 < 2).count();
        say!("{} programs found in {} packages in {:.1} s, {used} of them known to be used", l.len(), self.read.load(Relaxed), self.begin.elapsed().as_secs_f64());
        if self.in_play {
            l.retain(|x| x.0 < 2);
        }
        self.all.fetch_add(l.len(), Relaxed);
        self.in_use.fetch_add(used, Relaxed);
        self.wanted.fetch_add(used, AcqRel);
        *order = Some(l.into_iter().map(|x| (x.4, x.0 < 2)).collect());
        if used == 0 {
            self.all_in_use();
        }
    }
    /// What the game is known to use is there.
    fn all_in_use(&self) {
        if crate::graphics::core().g.is_full() {
            return;
        }
        if !done(Which::InUse) {
            say!("what the game is known to use is there after {:.0} s: {} programs", self.begin.elapsed().as_secs_f64(), self.in_use.load(Relaxed));
        }
        note(Which::InUse);
    }
    /// Reads the next one. False: none is left.
    fn package(&self, upto: usize) -> bool {
        let Ok(i) = self.next_file.fetch_update(AcqRel, Acquire, |n| (n < upto).then_some(n + 1)) else { return false };
        let mut here = HashMap::new();
        for (stage, head, code) in package::find(&self.files[i]) {
            let Ok(p) = Program::new(stage, &head, &code) else { continue };
            // (Those for the PS4 Pro's chip aren't used. Vertex programs that have their inputs fetched: each way that is likely.)
            if p.for_pro() {
                continue;
            }
            let ways = if p.vertex_inputs.is_empty() { vec![vec![]] } else { crate::graphics::ahead::ways(&p, true) };
            here.extend(ways.iter().filter_map(|w| p.with_fetch(w).ok()).map(|p| (p.key(), p)));
        }
        let mut o = self.found.lock().unwrap();
        for (k, p) in here {
            o.by.entry(k).or_insert((p, 0)).1 += 1;
        }
        true
    }
    /// How far it is: done of how many, packages read and programs made. (How many there will be isn't known before the packages are read: as many as the release that was tried has.)
    fn far(&self) -> (usize, usize) {
        const THERE: usize = 10_700;
        let (read, first) = (self.read.load(Relaxed), self.upto.load(Relaxed));
        let done = self.made.load(Relaxed) + self.there.load(Relaxed) + self.failed.load(Relaxed);
        let all = first + self.whole.len() + self.rayed.len() + self.all.load(Relaxed).max(if self.all.load(Relaxed) == 0 { THERE } else { 0 });
        ((read + done).min(all), all)
    }
    fn end(&self, how: &str) {
        let (made, there, bad) = (self.made.load(Relaxed), self.there.load(Relaxed), self.failed.load(Relaxed));
        let which = if self.in_play { "that the game is known to use " } else { "" };
        say!("all programs {which}are there{how}: {made} made in {:.0} s, {there} were, {bad} can't be made; {} packages", self.begin.elapsed().as_secs_f64(), self.files.len());
        if self.in_play || crate::graphics::core().g.is_full() {
            return;
        }
        // (Each was asked for, those as well that this driver can't make: what is left of older versions of the port goes.)
        let n = crate::graphics::core().g.settled();
        if n > 0 {
            say!("{n} pipelines older versions of the port made are let go; the room they take is given back at the next start");
        }
        note(Which::All);
    }
}

/// How many threads prepare: as many as the processor has, since the player waits for it (until 2026-12-28 two thirds of them and at most 12, when it began by itself); fewer where the PC has little memory.
fn threads() -> usize {
    // (What one takes at most, and what the rest of the PC is left. 24 of them took 2.5 GB in all, 3 GB promised.)
    const EACH: u64 = 150 << 20;
    const LEFT: u64 = 5 << 30;
    let room = match sys::memory::installed() {
        0 => usize::MAX,
        n => (n.saturating_sub(LEFT) / EACH).max(2) as usize,
    };
    std::thread::available_parallelism().map_or(4, |n| n.get()).min(room)
}
/// All of them, for whoever waits for it (`--prepare`), what the game is known to use first: behind everything else, so that the PC stays its owner's. False: the disk is full.
/// (Whoever has it done may end it at any time: what it has made by then is kept.)
pub fn run() -> Result<bool, String> {
    crate::graphics::own_ahead();
    if done(Which::All) {
        println!("ready");
        return Ok(true);
    }
    let full = || crate::graphics::core().g.is_full();
    let w = Work::new(false)?;
    let threads = std::env::var("ISS_PREPARE_THREADS").ok().and_then(|v| v.parse().ok()).unwrap_or_else(threads);
    std::thread::scope(|s| {
        let work = || {
            sys::thread::set_rank(sys::thread::Rank::Behind);
            while !full() && w.piece() {}
        };
        let l: Vec<_> = (0..threads).map(|i| std::thread::Builder::new().name(format!("prepares {i}")).stack_size(16 << 20).spawn_scoped(s, work)).collect();
        let mut told = Instant::now();
        while l.iter().flatten().any(|t| !t.is_finished()) {
            std::thread::sleep(Duration::from_millis(200));
            let (n, all) = w.far();
            println!("{n} {all}");
            let _ = std::io::stdout().flush();
            if told.elapsed() > Duration::from_secs(10) {
                told = Instant::now();
                let made = w.made.load(Relaxed) + w.there.load(Relaxed) + w.failed.load(Relaxed);
                say!("prepared: {n} of {all}, packages and programs; {made} programs by now");
            }
        }
    });
    w.end(if full() { ", as far as the disk had room" } else { "" });
    let full = full();
    crate::graphics::stop();
    if !full {
        println!("ready");
    }
    Ok(!full)
}

/// What isn't there yet, while the game runs: by threads behind all others, few of them in play, and only while nothing the game has loaded itself waits to
/// be made.
pub fn behind() {
    // (The port's own: none of them at the first moment it is needed.)
    let own = || {
        sys::thread::set_rank(sys::thread::Rank::Behind);
        crate::graphics::own_ahead();
    };
    let _ = std::thread::Builder::new().name("own programs".into()).spawn(own);
    if done(Which::All) || done(Which::InUse) || !store().1 || std::env::var("ISS_AHEAD").is_ok_and(|v| v == "0") {
        return;
    }
    let w: &'static Work = match Work::new(true) {
        Ok(w) => Box::leak(Box::new(w)),
        Err(e) => return say!("{e}"),
    };
    say!("the shader programs the game uses aren't all made for this card, driver and port yet: the rest is made while it runs");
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
