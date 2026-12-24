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

mod dialogs;
mod display;
mod drive;
mod effects;
mod files;
mod graphics;
mod hand;
mod heap;
mod hud;
mod lens;
mod log;
mod memory;
mod menus;
mod meter;
mod mouse;
mod moves;
mod movies;
mod packages;
mod pages;
mod pads;
mod paper;
mod places;
mod pointer;
mod pools;
mod prepare;
mod probe;
mod psarc;
mod report;
mod saves;
mod settings;
mod scripts;
mod signs;
mod sound;
mod sounds;
mod stalls;
mod steps;
mod system;
mod texts;
mod threads;
mod ticks;
mod waits;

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
    /// The window's size; none: no window. Kept behind all others (test runs).
    window: Option<(u32, u32)>,
    behind: bool,
    /// Only make the game's shader programs, for the card and its driver.
    prepare: bool,
}
fn wishes() -> Result<Wishes, String> {
    let mut w = Wishes { game: None, own: None, console: false, seconds: None, silent: false, record: None, limit: None, drive: None, window: Some((1920, 1080)), behind: false, prepare: false };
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
            "--window" => {
                let v = value()?;
                w.window = Some(v.split_once('x').and_then(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?))).ok_or("--window needs a size such as 1280x720")?);
            }
            "--no-window" => w.window = None,
            "--behind" => w.behind = true,
            "--prepare" => w.prepare = true,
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
    // (First of all: of these places there are few, and drivers and whatever else is loaded later take some too.)
    let _ = sys::thread::word_place();
    let w = wishes().unwrap_or_else(|e| cant_start(&e));
    let own = w.own.unwrap_or_else(|| std::env::current_exe().ok().and_then(|p| p.parent().map(|p| p.join("data"))).unwrap_or_else(|| "data".into()));
    log::start(&own, w.console);
    sys::fault::tell(report::fault);
    // (Where the port itself finds something that can't be: said in the log, not only where nobody reads it.)
    std::panic::set_hook(Box::new(|i| say!("FAULT: the port stopped at {}: {}", i.location().map_or("an unknown place".into(), |l| l.to_string()), i.payload_as_str().unwrap_or("no reason given"))));
    settings::TEST.store(w.behind || w.drive.is_some(), std::sync::atomic::Ordering::Relaxed);
    pads::BY_SCRIPT.store(w.behind || w.drive.is_some(), std::sync::atomic::Ordering::Relaxed);
    settings::LIMIT_SET.store(w.limit.is_some(), std::sync::atomic::Ordering::Relaxed);
    settings::open(&own);
    if !w.behind && w.window.is_some() {
        settings::screen(window::desktop());
    }
    clib::say_with(log::games);
    // (For tests: pieces of the game's memory all a multiple of 4 GB apart, for code that compares half an address; `pools`.)
    if std::env::var("ISS_HEAP_FAR").is_ok_and(|v| v == "1") {
        clib::heap::far::on();
    }
    clib::run::end_with(end);
    clib::stdio::places(places::any);

    let Some(folder) = w.game else { cant_start("Where is the game? (--game <folder>)") };
    let game = places::find_game(&folder);
    let Some(newest) = game.first() else { cant_start("There is no game in that folder: a folder with eboot.bin in it is needed.") };
    let program = std::fs::read(newest.join("eboot.bin")).unwrap_or_else(|e| cant_start(&format!("The game's program can't be read: {e}")));
    // (Beside the game where the folder is the game's own.)
    let add_ons = places::find_add_ons(if folder.join("eboot.bin").is_file() { folder.parent().unwrap_or(&folder) } else { &folder });
    say!("the game's files: {} folders; add-ons: {}", game.len(), if add_ons.is_empty() { "none".into() } else { add_ons.join(", ") });
    // SAFETY: nothing has loaded the graphics driver yet, and this is the only thread that looks at the environment.
    unsafe { prepare::driver_cache(&own) };
    places::set(places::Places { game, add_ons, own });
    // (Tests speak American English, or what `ISS_LANGUAGES` says, and leave the logos out unless `ISS_LOGOS=1`.)
    if !w.drive.is_some() && !w.behind {
        system::speak(&window::languages());
    } else {
        std::env::var("ISS_LANGUAGES").into_iter().for_each(|l| system::speak(&l.split(',').map(String::from).collect::<Vec<_>>()));
        if !std::env::var("ISS_LOGOS").is_ok_and(|v| v == "1") {
            let _ = settings::get().only_now("game.skip_logos", "on");
        }
    }
    if w.prepare {
        graphics::start(&places::get().own).and_then(|_| prepare::run()).unwrap_or_else(|e| cant_start(&e));
        sys::leave(0)
    }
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

    // (The port's threads that make a frame's commands stay near the game's, those that compile what comes later out of their way.)
    let _ = gnm::crew::STARTED.set(|_, waits| sys::cores::mine(if waits { sys::cores::Side::Away } else { sys::cores::Side::Beside }));
    let plan = std::env::var("ISS_CORES").ok().and_then(|w| sys::cores::Plan::parse(&w)).or(sys::cores::Plan::parse(&settings::get().get("system.processor")));
    let plan = plan.unwrap_or(sys::cores::Plan::All);
    say!("{}", sys::cores::settle(plan));
    if let Err(e) = graphics::start(&places::get().own) {
        cant_start(&e);
    }
    prepare::behind();

    let win = w.window.map(|size| open_window(size, w.behind).unwrap_or_else(|e| cant_start(&e)));
    settings::begin();

    let t = Instant::now();
    let imports = [dialogs::imports(), clib::imports(), display::imports(), files::imports(), graphics::calls::imports(), memory::imports(), movies::imports(), pads::imports(), saves::imports(), sound::imports(), system::imports()].concat();
    let tests = if w.drive.is_some() { scripts::table().into_iter().chain(steps::table()).collect() } else { vec![] };
    let table: Vec<_> = [effects::table(), files::table(), graphics::calls::all(), graphics::placement::table(), graphics::both::table(), graphics::quality::table(), graphics::between::table(), graphics::hdr::table(), graphics::resolve::table(), graphics::shadows::table(), graphics::size::table(), hud::table(), lens::table(), memory::table(), menus::table(), paper::table(), pointer::table(), if std::env::var("ISS_POOLS").is_ok_and(|v| v == "0") { vec![] } else { pools::table() }, signs::table(), sounds::table(), mouse::table(), packages::table(), saves::table(), sound::table(), system::table(), threads::table(), texts::table(), ticks::table(), waits::hooks(), tests].into_iter().flatten().collect();
    let p = host::load(program, &PROGRAM, &PLACES, &imports, &table, &[graphics::placement::calls(), graphics::both::calls(), graphics::frame::calls(), moves::calls()].into_iter().flatten().collect::<Vec<_>>(), &ticks::swaps(), missing).unwrap_or_else(|e| cant_start(&e.to_string()));
    say!("the program lies at {:#x}; {} functions of ours in it, {} of the system's nobody answers; {:.0} ms", p.base, table.len(), p.missing.len(), t.elapsed().as_secs_f64() * 1e3);

    // What the program gets to start with: how many words, and the words.
    static WORDS: [usize; 4] = [1, 0, 0, 0];
    static NAME: &[u8] = b"/app0/eboot.bin\0";
    let words = Box::leak(Box::new(WORDS));
    words[1] = NAME.as_ptr() as usize;
    let main = clib::threads::start("Main", 4 << 20, sys::thread::Rank::First, p.base + p.entry, words.as_ptr() as usize).unwrap_or_else(|e| cant_start(&format!("A thread can't be started: {e}")));
    if let Some(f) = w.drive {
        stalls::start();
        drive::start(f);
    }
    let until = w.seconds.map(|n| Instant::now() + Duration::from_secs(n));
    let stop = |why: &str| {
        say!("{why}");
        audio::stop();
        graphics::stop();
        sys::leave(0)
    };
    match win {
        // (The window belongs to this thread; the game ends by itself through `end`.)
        Some(win) => {
            let mut hands = Hands::default();
            loop {
                win.events(50, |e| match e {
                    window::Event::Close => stop("the window is closed"),
                    window::Event::Size(w, h) => graphics::screen::sized(w, h),
                    e => hands.tell(e),
                });
                if until.is_some_and(|t| Instant::now() >= t) {
                    stop("the time is up");
                }
                if QUIT.load(std::sync::atomic::Ordering::Relaxed) {
                    stop("the player ends the game");
                }
                settings::look();
                hands.look(&win);
            }
        }
        None => match until {
            Some(t) => {
                std::thread::sleep(t.saturating_duration_since(Instant::now()));
                stop("the time is up");
            }
            None => clib::threads::join(main),
        },
    }
}

/// The player wants to end the game (a page of the settings).
static QUIT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
pub fn quit() {
    QUIT.store(true, std::sync::atomic::Ordering::Relaxed);
}

/// What the player does with the window: keyboard, mouse, controllers. (Never in test runs: nothing of the kind is told then.)
#[derive(Default)]
struct Hands {
    front: bool,
    full: bool,
    asked: Option<Instant>,
    /// The mouse turns the camera (else it is a pointer).
    turns: bool,
}
impl Hands {
    fn tell(&mut self, e: window::Event) {
        use window::Event::*;
        match e {
            Front(on) => {
                self.front = on;
                settings::BEHIND.store(!on, std::sync::atomic::Ordering::Relaxed);
                settings::loudness();
                if !on {
                    pads::let_all_go();
                }
            }
            // Alt and Enter, or F11.
            Key { place, mods, down: true, again: false } if place == 68 || place == 40 && mods & 0x300 != 0 => {
                let next = if self.full { "window" } else { "fullscreen" };
                if let Err(e) = settings::set("display.mode", next) {
                    say!("settings: {e}");
                }
            }
            // (The keyboard plays as a controller's buttons.)
            Key { place, down, again: false, .. } => pads::key(place, down),
            Mouse { by, .. } if self.turns => mouse::moved(by.0 as f64, by.1 as f64),
            Mouse { at, .. } if self.front => menus::point(graphics::screen::on_picture(at)),
            Button { number, down } => pads::mouse_button(number, down),
            Wheel(by) if by != 0.0 => pads::wheel(by),
            e => pads::device(&e),
        }
    }
    /// Now and then: whether the window is to be another, or stands on another display.
    fn look(&mut self, win: &window::Window) {
        if settings::TEST.load(std::sync::atomic::Ordering::Relaxed) {
            return;
        }
        let full = settings::FULLSCREEN.load(std::sync::atomic::Ordering::Relaxed);
        if full != self.full {
            self.full = full;
            win.fullscreen(full);
        }
        // (While in front, the mouse turns the game's camera; in a menu it points.)
        let turns = self.front && !menus::open() && !pages::open();
        if turns != self.turns {
            self.turns = turns;
            win.raw_mouse(turns);
            win.pointer(!turns);
            if turns {
                menus::point(None);
            }
        }
        if self.asked.is_none_or(|t| t.elapsed() > Duration::from_secs(1)) {
            self.asked = Some(Instant::now());
            settings::rate(win.rate());
        }
    }
}

/// `behind`: for test runs, as `window` says; pictures aren't held back to the display's pace then.
fn open_window(size: (u32, u32), behind: bool) -> Result<window::Window, String> {
    let w = window::Window::open(&window::Wish { title: "inFAMOUS Second Son", size, behind })?;
    let g = graphics::core().g;
    let s = g.surface(w.surface(g.instance())?)?;
    graphics::screen::open(s, w.size(), if behind { gnm::gpu::Present::Immediate } else { gnm::gpu::Present::Wait })?;
    Ok(w)
}
