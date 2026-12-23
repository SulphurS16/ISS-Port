//! Makes all of the game's shader programs once for this card and its driver, so that nothing stutters because it is used for the first time: at the
//! first start, and after an update of the port or of the driver (`iss --game <folder> --prepare`; the launcher's to call).
//!
//! A program takes the driver a tenth of a second to more than half a one; an effect brings twenty new ones, and the frame that uses them first waits
//! for all. The driver keeps what it made in a folder of the port's own (`driver_cache`), so that it is there in play, and at every later start.
//!
//! How far it is stands on the standard output, a line each time: `<done> of <all>`.

use crate::{places, say};
use gnm::shaders::{Program, package};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering::*};
use std::time::{Duration, Instant};

/// The game's packages that hold programs, each different one in at least one of them: 186 of 1,621 (`crates/shaders/examples/packages.rs`).
const PACKAGES: &str = include_str!("../../../data/packages-with-programs.txt");

/// Where the graphics driver is told to keep what it compiled.
const DRIVERS: &str = "__GL_SHADER_DISK_CACHE_PATH";
/// Whether it does keep it there (NVIDIA's, unless its cache is switched off). Else the port keeps the pipelines itself, in one file that is read at
/// each start: a second's work where everything is in it.
pub fn driver_keeps() -> bool {
    std::env::var_os(DRIVERS).is_some_and(|d| PathBuf::from(d).join("GLCache").is_dir())
}
/// NVIDIA's driver keeps what it compiled in a cache on the disk that all programs share; what others put there pushes ours out, and it is made
/// again at the next start (measured by the owner's Shadow of the Colossus port: 21 seconds of loading). So it gets a folder of the port's own, removed
/// with the port, unless one is given; the driver reads the name when it is loaded. Other makers' drivers don't look at it.
///
/// # Safety
/// Before anything loads the graphics driver, and while no other thread reads the environment.
pub unsafe fn driver_cache(own: &std::path::Path) {
    if std::env::var_os(DRIVERS).is_some() {
        return say!("the graphics driver keeps its programs where {DRIVERS} says");
    }
    let dir = own.join("driver-cache");
    match std::fs::create_dir_all(&dir) {
        // SAFETY: the caller's word.
        Ok(()) => unsafe { std::env::set_var(DRIVERS, &dir) },
        Err(e) => say!("the graphics driver keeps its programs where all do: {e}"),
    }
}

/// What a preparation holds for: the card, its driver, the port's translator.
fn holds_for() -> String {
    let c = &crate::graphics::core().g.caps;
    format!("{} | {} | {:016x}\n", c.name, c.driver, gnm::shaders::VERSION)
}
fn mark() -> PathBuf {
    places::get().own.join("prepared.txt")
}
/// Whether everything was made for this card, driver and port.
pub fn done() -> bool {
    std::fs::read_to_string(mark()).is_ok_and(|s| s == holds_for())
}

pub fn run() -> Result<(), String> {
    let begin = Instant::now();
    let roots = &places::get().game;
    let files: Vec<PathBuf> = PACKAGES.lines().filter_map(|n| roots.iter().map(|r| r.join("art/cache").join(n.trim())).find(|p| p.is_file())).collect();
    if files.is_empty() {
        return Err("none of the game's packages with programs is there".into());
    }
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
    let (next_file, read) = (AtomicUsize::new(0), AtomicUsize::new(0));
    // The programs found, each different one once; how many were taken, made, refused.
    let found: Mutex<(HashSet<u64>, Vec<Program>)> = Mutex::default();
    let (made, failed) = (AtomicUsize::new(0), AtomicUsize::new(0));
    let core = crate::graphics::core();
    let work = || {
        sys::thread::set_rank(sys::thread::Rank::Behind);
        loop {
            // (Programs first: what was read is made before more is.)
            let one = found.lock().unwrap().1.pop();
            if let Some(p) = one {
                match core.programs.make_once(p) {
                    Ok(()) => made.fetch_add(1, Relaxed),
                    Err(e) => {
                        say!("a program can't be made: {e}");
                        failed.fetch_add(1, Relaxed)
                    }
                };
                continue;
            }
            let Some(f) = files.get(next_file.fetch_add(1, Relaxed)) else {
                if read.load(Acquire) >= files.len() && found.lock().unwrap().1.is_empty() {
                    return;
                }
                std::thread::sleep(Duration::from_millis(20));
                continue;
            };
            let l = std::fs::read(f).map(|m| package::programs(&m)).unwrap_or_default();
            let mut o = found.lock().unwrap();
            for (stage, head, code) in l {
                let Ok(p) = Program::new(stage, &head, &code) else { continue };
                // (Those for the PS4 Pro's chip aren't used. Vertex programs that have their inputs fetched: each way that is likely.)
                if p.for_pro() {
                    continue;
                }
                let ways = if p.vertex_inputs.is_empty() { vec![vec![]] } else { crate::graphics::ahead::ways(&p) };
                for p in ways.iter().filter_map(|w| p.with_fetch(w).ok()) {
                    if o.0.insert(p.key()) {
                        o.1.push(p);
                    }
                }
            }
            drop(o);
            read.fetch_add(1, AcqRel);
        }
    };
    std::thread::scope(|s| {
        let l: Vec<_> = (0..threads).map(|i| std::thread::Builder::new().name(format!("prepares {i}")).stack_size(16 << 20).spawn_scoped(s, work)).collect();
        let mut told = Instant::now();
        while l.iter().flatten().any(|t| !t.is_finished()) {
            std::thread::sleep(Duration::from_millis(200));
            let (n, all) = (made.load(Relaxed) + failed.load(Relaxed), found.lock().unwrap().0.len());
            // (While packages are still being read, the whole is a guess: as many more as the ones read had.)
            let all = all * files.len() / read.load(Relaxed).max(1);
            println!("{n} of {all}");
            if told.elapsed() > Duration::from_secs(10) {
                told = Instant::now();
                say!("prepared: {n} of about {all} programs, {} of {} packages read", read.load(Relaxed), files.len());
            }
        }
    });
    let (n, bad) = (made.load(Relaxed), failed.load(Relaxed));
    say!("prepared: {n} programs of {} packages in {:.0} s, {bad} not to be made", files.len(), begin.elapsed().as_secs_f64());
    crate::graphics::stop();
    std::fs::write(mark(), holds_for()).map_err(|e| format!("that everything is prepared can't be noted: {e}"))
}
