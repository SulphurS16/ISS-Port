//! A native PC port of inFAMOUS Second Son: starts the player's own copy.
//!
//!   iss --game <folder> [--own <folder>] [--console] [--seconds <n>] [--silent] [--record-sound <file>] [--limit <n>]
//!       [--drive <file>] [--tell-files] [--tell-texts]
//!
//! --silent: no device is opened, the sound passes unheard. --limit: frames a second at most, 0 for none. --drive: commands for a
//! test run (`drive`). --tell-files: every file the game opens goes into the log, --tell-texts: every text it looks up.
//!
//! Codes it ends with: 0 as wished, 1 the game ended by itself with an error, 2 it can't start (a message says why), 3 a fault
//! (the log says where).

// (What the program asks its system for has the system's names.)
#![allow(non_snake_case)]

mod display;
mod drive;
mod files;
mod graphics;
mod log;
mod memory;
mod movies;
mod pads;
mod places;
mod psarc;
mod report;
mod saves;
mod sound;
mod system;
mod texts;
mod threads;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// The game's program: European version, update 1.07.
const PROGRAM: host::Known = host::Known {
    sha256: "2d1ca79630d7bbe6fa29575f59aa7996d43071d74ac8e4f7d40137967d9039ab",
    thread_reads: 3616,
    sse4a: &[(0x88fd70, 0x891e90), (0x892a80, 0x894890)],
};
/// Where it lies in memory: always the same where that is free, so that addresses in reports mean the same.
const PLACES: [usize; 4] = [0x10_0000_0000, 0x18_0000_0000, 0x60_0000_0000, 0x70_0000_0000];

struct Wishes {
    game: Option<PathBuf>,
    own: Option<PathBuf>,
    console: bool,
    seconds: Option<u64>,
    silent: bool,
    record: Option<PathBuf>,
    limit: Option<u32>,
    drive: Option<PathBuf>,
}
fn wishes() -> Result<Wishes, String> {
    let mut w = Wishes { game: None, own: None, console: false, seconds: None, silent: false, record: None, limit: None, drive: None };
    let mut a = std::env::args().skip(1);
    while let Some(k) = a.next() {
        let mut value = || a.next().ok_or(format!("{k} needs something behind it"));
        match k.as_str() {
            "--game" => w.game = Some(value()?.into()),
            "--own" => w.own = Some(value()?.into()),
            "--console" => w.console = true,
            "--silent" => w.silent = true,
            "--record-sound" => w.record = Some(value()?.into()),
            "--drive" => w.drive = Some(value()?.into()),
            "--tell-files" => files::TELL.store(true, std::sync::atomic::Ordering::Relaxed),
            "--tell-texts" => texts::TELL.store(true, std::sync::atomic::Ordering::Relaxed),
            "--limit" => w.limit = Some(value()?.parse().map_err(|_| "--limit needs a number")?),
            "--seconds" => w.seconds = Some(value()?.parse().map_err(|_| "--seconds needs a number")?),
            _ => return Err(format!("{k} means nothing here")),
        }
    }
    Ok(w)
}

/// Ends the program by the game's wish, or because it can't go on.
pub fn end(why: Result<i32, &str>) -> ! {
    match why {
        Ok(0) => say!("the game ends"),
        Ok(n) => say!("the game ends with {n}"),
        Err(e) => say!("the game can't go on: {e}"),
    }
    let here = 0u64;
    say!("  called from: {}", report::callers(&raw const here as u64, 16).iter().map(|a| format!("{a:x}")).collect::<Vec<_>>().join(" "));
    audio::stop();
    sys::leave(if why == Ok(0) { 0 } else { 1 })
}
fn missing(name: &str) -> ! {
    // (The program knows the system's functions by their hashes.)
    let hash = name.split(' ').next().unwrap_or_default();
    let known = include_str!("../../../data/ps4-names.txt").lines().map(str::trim).find(|n| host::hash(n) == hash).unwrap_or("?");
    end(Err(&format!("it calls {known} ({name}), which nobody answers")))
}
fn cant_start(why: &str) -> ! {
    say!("can't start: {why}");
    eprintln!("{why}");
    std::process::exit(2)
}

fn main() {
    let w = wishes().unwrap_or_else(|e| cant_start(&e));
    let own = w.own.unwrap_or_else(|| std::env::current_exe().ok().and_then(|p| p.parent().map(|p| p.join("data"))).unwrap_or_else(|| "data".into()));
    log::start(&own, w.console);
    sys::fault::tell(report::fault);
    clib::say_with(log::games);
    clib::run::end_with(end);
    clib::stdio::places(places::any);

    let Some(folder) = w.game else { cant_start("Where is the game? (--game <folder>)") };
    let game = places::find_game(&folder);
    let Some(newest) = game.first() else { cant_start("There is no game in that folder: a folder with eboot.bin in it is needed.") };
    let program = std::fs::read(newest.join("eboot.bin")).unwrap_or_else(|e| cant_start(&format!("The game's program can't be read: {e}")));
    // (Beside the game where the folder is the game's own.)
    let add_ons = places::find_add_ons(if folder.join("eboot.bin").is_file() { folder.parent().unwrap_or(&folder) } else { &folder });
    say!("the game's files: {} folders; add-ons: {}", game.len(), if add_ons.is_empty() { "none".into() } else { add_ons.join(", ") });
    places::set(places::Places { game, add_ons, own });
    saves::start();
    if let Some(n) = w.limit {
        display::LIMIT.store(n, std::sync::atomic::Ordering::Relaxed);
    }
    if let Some(f) = &w.record
        && let Err(e) = audio::record(f)
    {
        say!("the sound can't be recorded: {e}");
    }
    match if w.silent { Err("none is wanted".into()) } else { audio::start() } {
        Ok(d) => say!("sound: {d}"),
        Err(e) => say!("no sound device: {e}"),
    }

    if let Err(e) = video::load(&std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf)).unwrap_or_default()) {
        say!("movies can't be shown: {e}");
    }

    let t = Instant::now();
    let imports = [clib::imports(), display::imports(), files::imports(), graphics::imports(), memory::imports(), movies::imports(), pads::imports(), saves::imports(), sound::imports(), system::imports()].concat();
    let table: Vec<_> = [files::table(), graphics::all(), memory::table(), saves::table(), sound::table(), system::table(), texts::table(), threads::table()].into_iter().flatten().collect();
    let p = host::load(program, &PROGRAM, &PLACES, &imports, &table, missing).unwrap_or_else(|e| cant_start(&e.to_string()));
    say!("the program lies at {:#x}; {} functions of ours in it, {} of the system's nobody answers; {:.0} ms", p.base, table.len(), p.missing.len(), t.elapsed().as_secs_f64() * 1e3);

    // What the program gets to start with: how many words, and the words.
    static WORDS: [usize; 4] = [1, 0, 0, 0];
    static NAME: &[u8] = b"/app0/eboot.bin\0";
    let words = Box::leak(Box::new(WORDS));
    words[1] = NAME.as_ptr() as usize;
    let main = clib::threads::start("Main", 4 << 20, sys::thread::Rank::First, p.base + p.entry, words.as_ptr() as usize).unwrap_or_else(|e| cant_start(&format!("A thread can't be started: {e}")));
    if let Some(f) = w.drive {
        drive::start(f);
    }
    match w.seconds {
        Some(n) => {
            std::thread::sleep(Duration::from_secs(n));
            say!("the time is up");
            audio::stop();
            sys::leave(0);
        }
        None => clib::threads::join(main),
    }
}
