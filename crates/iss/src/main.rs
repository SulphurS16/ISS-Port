//! A native PC port of inFAMOUS Second Son: starts the player's own copy.
//!
//!   iss [--game <folder>] [--own <folder>] [--safe-mode] [--launcher] [--console] [--seconds <n>] [--limit <frames a second, 0: none>]
//!       [--silent] [--record-sound <file>] [--test] [--window <width>x<height> | --no-window] [--drive <file>] [--tell-files] [--tell-texts]
//!   iss --check-game <folder> [--whole]    whether the game in that folder can be played: a line for each part of it, the first one for the whole; ends with the
//!       code that says the same (0: it can). `--whole` reads every byte.
//!   iss --probe-hardware [<width>x<height>]    this device in a line, then the settings that suit it, a line each (`setting = value`).
//!   iss --prepare    has the graphics driver make what the game will need of it and keeps that (`prepare`); once for each card and driver.
//!   iss --prepared    says `ready` if all of that is there for this card, driver and port, and makes nothing.
//!   iss --version
//!
//! `--game`: where the player's copy lies, if not where the settings say. `--own`: everything of the player's in that folder (`config::paths` has where it lies
//! else). `--safe-mode`: this once with settings as they come, in a window; the player's own stay as they are. `--launcher`: whoever started it tells the player
//! how it ended; else the port's launcher is opened for that.
//! `--silent`: no device is opened, the sound passes unheard. `--drive`: commands for a test run (`drive`). `--test` (or `--behind`): the window stays behind all
//! others, and no device of the player's is looked at. `--tell-files`: every file the game opens goes into the log, `--tell-texts`: every text it looks up.
//!
//! What the codes mean that it ends with stands in `config::exit`.

// (No console window for a player; what it says goes where whoever started it wants it.)
#![cfg_attr(windows, windows_subsystem = "windows")]
// (What the program asks its system for has the system's names.)
#![allow(non_snake_case)]

mod begins;
mod blasts;
mod bodies;
mod boom;
mod buttons;
mod cloth;
mod dialogs;
mod dice;
mod display;
mod drive;
mod effects;
mod even;
mod fetch;
mod fighter;
mod files;
mod first;
mod graphics;
mod hand;
mod heap;
mod hitches;
mod hud;
mod jobs;
mod keeping;
mod inhand;
mod lens;
mod letters;
mod log;
mod memory;
mod menus;
mod meter;
mod mouse;
mod moves;
mod movies;
mod notice;
mod obstacles;
mod often;
mod packages;
mod pages;
mod pads;
mod paper;
mod pieces;
mod places;
mod physics;
mod pointer;
mod pools;
mod prepare;
mod probe;
mod psarc;
mod report;
mod saves;
mod screens;
mod settings;
mod scenes;
mod scripts;
mod shake;
mod signs;
mod slowed;
mod sound;
mod sorts;
mod sounds;
mod stages;
mod stalls;
mod steps;
mod system;
mod texts;
mod threads;
mod ticks;
mod trial;
mod trophies;
mod waits;
mod weather;
mod website;

use config::{exit, game, paths::Paths};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering::{Relaxed, SeqCst}};
use std::time::{Duration, Instant};

/// The game's program: the European release's, update 1.07.
const PROGRAM: host::Known = host::Known {
    identity: config::game::PROGRAM,
    places: include_str!("places.txt"),
    thread_reads: 3616,
    sse4a: &[(0x88fd70, 0x891e90), (0x892a80, 0x894890)],
    kin: &[],
};
/// Where it lies in memory: always the same where that is free, so that addresses in reports mean the same.
const PLACES: [usize; 4] = [0x10_0000_0000, 0x18_0000_0000, 0x60_0000_0000, 0x70_0000_0000];

/// All of ours that goes into the game's program.
struct Ours {
    table: Vec<host::Replace>,
    calls: Vec<host::Call>,
    swaps: Vec<host::Swap>,
    sinces: Vec<host::Since>,
    numbers: Vec<host::Number>,
}
impl Ours {
    /// `tests`: what only test runs need too.
    fn of(tests: bool) -> Ours {
        let tests = if tests { scripts::table().into_iter().chain(fighter::table()).chain(steps::table()).chain(stages::table()).chain(dice::table()).chain(pieces::table()).collect() } else { vec![] };
        Ours {
            table: [begins::table(), blasts::table(), boom::table(), buttons::table(), cloth::table(), effects::table(), files::table(), graphics::calls::all(), graphics::contexts::table(), graphics::marks::table(), graphics::placement::table(), graphics::poses::table(), graphics::both::table(), graphics::quality::table(), graphics::between::table(), graphics::casts::table(), graphics::eye::table(), graphics::hdr::table(), graphics::resolve::table(), graphics::shadows::table(), graphics::size::table(), hand::table(), hud::table(), jobs::hooks(), lens::table(), memory::table(), menus::table(), menus::places(), movies::table(), paper::table(), physics::table(), pointer::table(), if std::env::var("ISS_POOLS").is_ok_and(|v| v == "0") { vec![] } else { pools::table() }, shake::table(), signs::table(), sounds::table(), mouse::table(), obstacles::table(), often::table(), packages::table(), saves::table(), scenes::table(), sorts::hooks(), sound::table(), system::table(), threads::table(), texts::table(), ticks::table(), trophies::table(), waits::hooks(), weather::table(), website::table(), tests].into_iter().flatten().collect(),
            calls: [graphics::placement::calls(), graphics::looks::calls(), graphics::size::calls(), graphics::both::calls(), graphics::particles::calls(), moves::calls(), scenes::calls()].into_iter().flatten().collect(),
            swaps: ticks::swaps().into_iter().chain(graphics::frame::swaps()).collect(),
            sinces: ticks::sinces(),
            numbers: graphics::tiles::numbers(),
        }
    }
}

struct Wishes {
    game: Option<PathBuf>,
    own: Option<PathBuf>,
    console: bool,
    seconds: Option<u64>,
    silent: bool,
    record: Option<PathBuf>,
    limit: Option<u32>,
    drive: Option<PathBuf>,
    /// Steps like those, but beside a player's own play: the window, the devices and the settings are as they always are.
    beside: Option<PathBuf>,
    /// The window's size; none: no window. Kept behind all others (test runs).
    window: Option<(u32, u32)>,
    behind: bool,
    safe: bool,
}
fn wishes() -> Result<Wishes, String> {
    let mut w = Wishes { game: None, own: None, console: false, seconds: None, silent: false, record: None, limit: None, drive: None, beside: None, window: Some((1920, 1080)), behind: false, safe: false };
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
            "--beside" => w.beside = Some(value()?.into()),
            "--tell-files" => files::TELL.store(true, Relaxed),
            "--tell-texts" => texts::TELL.store(true, Relaxed),
            "--window" => {
                let v = value()?;
                w.window = Some(v.split_once('x').and_then(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?))).ok_or("--window needs a size such as 1280x720")?);
            }
            "--no-window" => w.window = None,
            "--behind" | "--test" => w.behind = true,
            "--safe-mode" => w.safe = true,
            "--launcher" => TOLD_BY_OTHERS.store(true, Relaxed),
            "--limit" => w.limit = Some(value()?.parse().map_err(|_| "--limit needs a number")?),
            "--seconds" => w.seconds = Some(value()?.parse().map_err(|_| "--seconds needs a number")?),
            _ => return Err(format!("{k} means nothing here")),
        }
    }
    Ok(w)
}

/// Ends the program by the game's wish, or because it can't go on.
pub fn end(why: Result<i32, &str>) -> ! {
    stop(if why == Ok(0) { exit::FINE } else { exit::GAVE_UP }, why)
}
/// The same, with what the player is to know.
pub fn stop(code: u8, why: Result<i32, &str>) -> ! {
    match why {
        Ok(0) => say!("the game ends"),
        Ok(n) => say!("the game ends with {n}"),
        Err(e) => say!("the game can't go on: {e}"),
    }
    let here = 0u64;
    say!("  called from: {}", report::callers(&raw const here as u64, 16).iter().map(|a| format!("{a:x}")).collect::<Vec<_>>().join(" "));
    in_any_case(code);
    ENDS.store(code as i32, SeqCst);
    all_kept();
    audio::stop();
    graphics::rest(code != exit::CARD_LOST);
    tell_the_player(code);
    sys::leave(code as i32)
}
/// Ends the program in order: the player closed the window or quit, or a test is over. (The one way for all of them. Until 2026-12-29 this one didn't take back that the game runs, and the launcher said after
/// every such end that it hadn't closed properly.)
pub fn close(why: &str) -> ! {
    say!("{why}");
    runs(false);
    in_any_case(exit::FINE);
    ENDS.store(exit::FINE as i32, SeqCst);
    all_kept();
    audio::stop();
    graphics::stop();
    sys::leave(exit::FINE as i32)
}
/// What of the player's is being written just now is on the disk before the program ends.
fn all_kept() {
    saves::at_the_end();
    trophies::at_the_end();
    WRITTEN.store(true, SeqCst);
}
/// The code the program is ending with (-1: it isn't), and that all of the player's is on the disk.
static ENDS: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(-1);
static WRITTEN: AtomicBool = AtomicBool::new(false);
/// Whether the program is on its way out.
pub fn ending() -> bool {
    ENDS.load(SeqCst) >= 0
}
/// A fault while the program ends (a graphics driver on its way out: Intel's did on a player's PC, 2026-12-30) is nobody's crash any more: it ends as it was going to, once what is the player's is written. (From the
/// owner's First Light port, there after their port of Shadow of the Colossus, 5054254.)
pub fn ends_anyway() {
    let code = ENDS.load(SeqCst);
    if code < 0 {
        return;
    }
    let from = Instant::now();
    while !WRITTEN.load(SeqCst) && from.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(20));
    }
    say!("something faulted while the program ended: it ends all the same");
    if code != exit::FINE as i32 {
        tell_the_player(code as u8);
    }
    sys::leave(code)
}
/// The end asks the graphics driver for a few last things. One that never answers again (`display::watched`) doesn't keep the program.
fn in_any_case(code: u8) {
    let end = move || {
        std::thread::sleep(Duration::from_secs(20));
        say!("the graphics driver doesn't answer: the program ends without it");
        tell_the_player(code);
        sys::leave(code as i32)
    };
    let _ = std::thread::Builder::new().name("the end".into()).spawn(end);
}
fn missing(name: &str) -> ! {
    // (The program knows the system's functions by their hashes.)
    let hash = name.split(' ').next().unwrap_or_default();
    let known = include_str!("../../../data/ps4-names.txt").lines().map(str::trim).find(|n| host::hash(n) == hash).unwrap_or("?");
    end(Err(&format!("it calls {known} ({name}), which nobody answers")))
}
fn cant_start(code: u8, why: &str) -> ! {
    say!("can't start: {why}");
    eprintln!("{why}");
    tell_the_player(code);
    std::process::exit(code as i32)
}

/// Whoever started the program tells the player how it ended (`--launcher`).
static TOLD_BY_OTHERS: AtomicBool = AtomicBool::new(false);
/// It ended other than the player wished: the port's launcher says what happened and what to do, unless somebody else does. (Also from a fault: nothing of this
/// program's state is needed.)
pub fn tell_the_player(code: u8) {
    // (However it ends, it wasn't cut off.)
    runs(false);
    if code == exit::FINE || TOLD_BY_OTHERS.load(Relaxed) || settings::TEST.load(Relaxed) {
        return;
    }
    let beside = std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf)).unwrap_or_default();
    let mut c = std::process::Command::new(beside.join(format!("iss-launcher{}", std::env::consts::EXE_SUFFIX)));
    if c.current_dir(&beside).args(["--ended", &code.to_string()]).spawn().is_err() {
        // (Without the launcher a box of the system's, if there is as much as that.)
        if let Some(t) = exit::said(code as u32) {
            window::message(config::NAME, config::texts::say(t));
        }
    }
}
/// For tests (`tongue <language>`): words of ours in a language this copy of the game hasn't got.
static TONGUE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(usize::MAX);
pub fn speak(language: &str) -> Result<(), String> {
    TONGUE.store(if language == "off" { usize::MAX } else { config::texts::number(language).ok_or("a language by the engine's name for it")? }, Relaxed);
    Ok(())
}
/// Which language the port's own words are in: the one the engine has for its texts, before there is an engine the player's choice or the system's.
fn language() -> usize {
    let test = TONGUE.load(Relaxed);
    if test < config::texts::LANGUAGES.len() {
        return test;
    }
    // (The console's numbers.)
    let n = match host::base() {
        0 => system::LANGUAGE.load(Relaxed),
        // SAFETY: the engine's word for it.
        _ => unsafe { *(host::at(0xe17178) as *const i32) },
    };
    let name = usize::try_from(n).ok().and_then(|n| system::LANGUAGES.get(n)).copied().unwrap_or_default();
    config::texts::number(name).filter(|n| letters::can(*n)).unwrap_or(0)
}

/// Whoever has the programs made (the launcher, `ISS_UNTIL_CLOSED`) may end that at any time by closing its standard input: what is made by then is kept, and what the driver is at just then
/// doesn't count as something it crashed in. (After the owner's First Light port.)
fn until_closed() {
    if std::env::var_os("ISS_UNTIL_CLOSED").is_none() {
        return;
    }
    println!("listens");
    std::thread::spawn(|| {
        let _ = std::io::copy(&mut std::io::stdin(), &mut std::io::sink());
        graphics::core().g.ended();
        sys::leave(exit::FINE as i32)
    });
}
/// Where the renderer notes what it learns of the game's programs.
fn notes(paths: &Paths) -> PathBuf {
    if paths.how == config::paths::How::OneFolder { paths.made.clone() } else { paths.made.join("programs") }
}
/// One at a time in a folder of settings and saves: whoever is at it holds a file there for as long as it lives. None: the disk knows no such thing, and it goes
/// without. Else why it can't be.
static HELD: OnceLock<Option<std::fs::File>> = OnceLock::new();
fn one_at_a_time(paths: &Paths) -> Result<Option<std::fs::File>, (u8, String)> {
    let cant = |e: std::io::Error| (exit::FOLDER, format!("The port's own folder can't be written: {e}"));
    std::fs::create_dir_all(&paths.user).and_then(|_| std::fs::create_dir_all(&paths.made)).map_err(cant)?;
    let f = std::fs::File::options().write(true).create(true).truncate(false).open(paths.user.join(config::paths::LOCK)).map_err(cant)?;
    match f.try_lock() {
        Err(std::fs::TryLockError::WouldBlock) => Err((exit::RUNNING, "The game is running already.".into())),
        Err(_) => Ok(None),
        Ok(()) => Ok(Some(f)),
    }
}
/// From now on the file that is held says that the game runs, or no more: the launcher sees by it whether the last run was cut off. (After the owner's First Light port, `crates/ifl/src/main.rs`.)
pub fn runs(on: bool) {
    use std::io::{Seek, Write};
    if let Some(Some(mut f)) = HELD.get().map(Option::as_ref) {
        let said = f.set_len(0).and_then(|()| f.rewind()).and_then(|()| if on { f.write_all(config::paths::RUNNING.as_bytes()) } else { Ok(()) });
        // (On the owner's PC it still said so after a run whose log ends in order, 2026-12-30, and nobody knows why. Another word does as well, where the file can't be emptied.)
        if let Err(e) = said {
            say!("{} can't be written: {e}", config::paths::LOCK);
            let _ = f.rewind().and_then(|()| f.write_all(if on { config::paths::RUNNING } else { "ended. " }.as_bytes()));
        }
    }
}
/// What is asked on the command line instead of playing: answered, and the code to end with.
fn asked() -> Option<u8> {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let a: Vec<&str> = a.iter().map(String::as_str).collect();
    match a[..] {
        ["--version"] => println!("{}", config::VERSION),
        ["--check-game", folder] | ["--check-game", folder, "--whole"] => {
            let l = game::check(Path::new(folder), (a.len() == 3).then_some(&|_, _| true)).unwrap_or_default();
            println!("{}", game::line(&l));
            game::problems(&l).iter().skip(1).for_each(|p| println!("{p}"));
            game::wrong(&l).iter().flat_map(|w| &w.files).for_each(|f| println!("  {f}"));
            return Some(game::code(&l));
        }
        ["--probe-hardware"] | ["--probe-hardware", _] => {
            let size = a.get(1).and_then(|s| s.split_once('x')).and_then(|(w, h)| Some([w.parse().ok()?, h.parse().ok()?])).unwrap_or([1920, 1080]);
            match graphics::card(&Paths::here().made) {
                Ok(g) => {
                    first::write_down(&g.caps, &Paths::here().made);
                    let d = first::of(&g.caps, size);
                    println!("{}", first::said(&d));
                    first::choose(&d).iter().for_each(|(k, v)| println!("{k} = {v}"));
                }
                Err(e) => {
                    println!("{e}");
                    return Some(exit::GRAPHICS);
                }
            }
        }
        ["--prepared"] => {
            let paths = Paths::here();
            let notes = notes(&paths);
            places::set(places::Places { game: Vec::new(), add_ons: Vec::new(), own: paths.user, made: paths.made, notes });
            match gnm::gpu::Gpu::new(&[], false, None) {
                Ok(g) => println!("{}", if prepare::there(&g.caps) { "ready" } else { "not ready" }),
                Err(e) => {
                    println!("{e}");
                    return Some(exit::GRAPHICS);
                }
            }
        }
        ["--prepare"] => {
            let paths = Paths::here();
            let folder = PathBuf::from(config::list::open(&paths.settings()).0.get("game.folder"));
            // (Not while the game is played: it does the same itself.)
            let _held = match one_at_a_time(&paths) {
                Ok(f) => f,
                Err((code, _)) => return Some(code),
            };
            let game = game::find(&folder);
            if game.is_empty() {
                return Some(exit::NO_GAME);
            }
            settings::open(&paths, false);
            log::start(&paths.made.join("prepare.log"), false);
            // SAFETY: nothing has loaded the graphics driver yet, and this is the only thread that looks at the environment.
            unsafe { prepare::driver_cache(&paths.made) };
            let notes = notes(&paths);
            places::set(places::Places { game, add_ons: Vec::new(), own: paths.user, made: paths.made.clone(), notes: notes.clone() });
            match graphics::start(&paths.made, &notes, false).map(|_| until_closed()).and_then(|_| prepare::run()) {
                Ok(true) => {}
                Ok(false) => return Some(exit::FOLDER),
                Err(e) => {
                    println!("{e}");
                    return Some(exit::GRAPHICS);
                }
            }
        }
        _ => return None,
    }
    Some(exit::FINE)
}

fn main() {
    // (First of all: of these places there are few, and drivers and whatever else is loaded later take some too.)
    let _ = sys::thread::word_place();
    sys::console();
    if let Some(code) = asked() {
        sys::leave(code as i32);
    }
    config::texts::read_in(language);
    let _ = config::caps::SIGN.set(window::sign);
    // (No box of a test's, whatever is wrong with what it was given.)
    settings::TEST.store(std::env::args().any(|a| matches!(a.as_str(), "--behind" | "--drive" | "--prepare")), Relaxed);
    let w = wishes().unwrap_or_else(|e| cant_start(exit::ARGUMENTS, &e));
    let test = w.behind || w.drive.is_some();
    settings::TEST.store(test, Relaxed);
    pads::BY_SCRIPT.store(test, Relaxed);
    let mut taken = None;
    let paths = match &w.own {
        Some(own) => Paths::in_one(own),
        // (Whatever a test forgets, it stays away from the player's things.)
        None if test && Paths::here().how == config::paths::How::Installed => Paths::in_one(&std::env::current_exe().unwrap_or_default().with_file_name("data")),
        // (Started before the launcher of a new copy was.)
        None => {
            let (p, t) = config::carry::here(&std::env::current_exe().unwrap_or_default());
            taken = t;
            p
        }
    };
    log::start(&paths.log(std::time::SystemTime::now()), w.console);
    say!("version {} for {}, {}", config::VERSION, std::env::consts::OS, sys::about());
    if let Some(t) = &taken {
        let from = config::paths::nobodys(&t.from.display().to_string());
        say!("settings and saves were taken over from {from}{}", t.wrong.as_ref().map_or(String::new(), |e| format!(", but not all of them: {}", config::paths::nobodys(e))));
    }
    sys::fault::tell(report::fault);
    sys::fault::sent_back(gnm::gpu::guard::way_back);
    // (Where the port itself finds something that can't be: said in the log, not only where nobody reads it.)
    std::panic::set_hook(Box::new(|i| {
        let what = i.payload().downcast_ref::<String>().cloned().or_else(|| i.payload().downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default();
        // (It came through the game's code, which nobody can go back through: the program ends now. What went wrong was said just before.)
        if what.contains("cannot unwind") {
            tell_the_player(exit::CRASH);
            sys::leave(exit::CRASH as i32);
        }
        let here = 0u64;
        let l = report::callers(&raw const here as u64, 20);
        say!("FAULT: the port stopped at {}: {what}", i.location().map_or("an unknown place".into(), |l| l.to_string()));
        if !l.is_empty() {
            say!("  called from: {}", l.iter().map(|a| format!("{a:x}")).collect::<Vec<_>>().join(" "));
        }
    }));
    let lacks = sys::lacks();
    if !lacks.is_empty() {
        cant_start(exit::PROCESSOR, &format!("the processor has no {}", lacks.join(", ")));
    }
    let _ = HELD.set(one_at_a_time(&paths).unwrap_or_else(|(code, e)| cant_start(code, &e)));
    runs(true);
    heap::begin();
    settings::LIMIT_SET.store(w.limit.is_some(), Relaxed);
    settings::open(&paths, w.safe);
    if !test && w.window.is_some() {
        screens::look();
    }
    clib::say_with(log::games);
    // (For tests: pieces of the game's memory all a multiple of 4 GB apart, for code that compares half an address; `pools`.)
    if std::env::var("ISS_HEAP_FAR").is_ok_and(|v| v == "1") {
        clib::heap::far::on();
    }
    clib::run::end_with(end);
    clib::stdio::places(places::any);

    let folder = w.game.clone().unwrap_or_else(|| PathBuf::from(settings::get().get("game.folder")));
    let game = if folder.as_os_str().is_empty() { Vec::new() } else { game::find(&folder) };
    if game.is_empty() {
        cant_start(exit::NO_GAME, "There is no game where the settings say: the folder is needed that has eboot.bin in it, or the two with the game and its update.");
    }
    let t = Instant::now();
    let parts = game::check(&folder, None).unwrap_or_default();
    let add_ons = game::add_ons(&folder);
    say!(
        "the game's files: {} folders; {}; add-ons: {} ({:.0} ms)",
        game.len(),
        parts.iter().map(|p| if p.says.is_empty() { p.id.to_string() } else { format!("{} ({})", p.id, p.says.join(" ")) }).collect::<Vec<_>>().join(", "),
        if add_ons.is_empty() { "none".into() } else { add_ons.join(", ") },
        t.elapsed().as_secs_f64() * 1e3
    );
    if game::state(&parts) == game::State::Wrong {
        cant_start(game::code(&parts), &game::line(&parts));
    }
    let program = std::fs::read(game[0].join("eboot.bin")).unwrap_or_else(|e| cant_start(exit::GAME_UNUSABLE, &format!("The game's program can't be read: {e}")));
    // SAFETY: nothing has loaded the graphics driver yet, and this is the only thread that looks at the environment.
    unsafe { prepare::driver_cache(&paths.made) };
    let notes = notes(&paths);
    places::set(places::Places { game, add_ons, own: paths.user, made: paths.made, notes });
    // (Tests speak American English, or what `ISS_LANGUAGES` says, and leave the logos out unless `ISS_LOGOS=1`.)
    let chosen = settings::get().get("game.language");
    if !settings::as_tests() {
        system::speak(&chosen, &window::languages());
    } else {
        let l = std::env::var("ISS_LANGUAGES").unwrap_or_default();
        if !l.is_empty() || chosen != "auto" {
            system::speak(&chosen, &l.split(',').map(String::from).collect::<Vec<_>>());
        }
        if !std::env::var("ISS_LOGOS").is_ok_and(|v| v == "1") {
            let _ = settings::get().only_now("game.skip_logos", "on");
        }
    }
    if let Some(n) = w.limit {
        display::limit_to(n as f64);
    }
    if let Some(f) = &w.record
        && let Err(e) = audio::record(f)
    {
        say!("the sound can't be recorded: {e}");
    }
    // (`ISS_SOUND=unheard`, for tests: silent all the same, but a device is opened and gets the silence.)
    if std::env::var("ISS_SOUND").is_ok_and(|v| v == "unheard") {
        audio::UNHEARD.store(true, Relaxed);
    }
    if w.silent && !audio::UNHEARD.load(Relaxed) {
        say!("no sound device: none is wanted");
    } else {
        audio::start(|t| say!("sound: {t}"));
    }

    if let Err(e) = video::load(&std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf)).unwrap_or_default()) {
        say!("movies can't be shown: {e}");
    }

    // (The port's threads that make a frame's commands stay near the game's, those that compile what comes later out of their way.)
    let _ = gnm::crew::STARTED.set(|_, waits| sys::cores::mine(if waits { sys::cores::Side::Away } else { sys::cores::Side::Beside }));
    // (`ISS_HELD=6`, `4x1`, `4+4`: as if the processor had no more cores than that.)
    if let Some(t) = std::env::var("ISS_HELD").ok().and_then(|w| sys::cores::held(&w)) {
        say!("{t}");
    }
    let _ = sys::spans::NAME.set(clib::threads::name);
    // (The setting's "home", one half of the processor, has the main thread on a core of its own there: in Eugene's mission a frame took 4.6 ms instead of 5.0, `local/run/sn1`, 2026-12-25.)
    let set = || match settings::get().get("system.processor").as_str() {
        "home" => Some(sys::cores::Plan::Near),
        w => sys::cores::Plan::parse(w),
    };
    let plan = std::env::var("ISS_CORES").ok().and_then(|w| sys::cores::Plan::parse(&w)).or_else(set);
    let plan = plan.unwrap_or(sys::cores::Plan::All);
    say!("{}", sys::cores::settle(plan));
    // (`ISS_EXACT=0`: as it was, to compare.)
    if std::env::var("ISS_EXACT").is_ok_and(|v| v == "0") || !sys::time::exact() {
        say!("whoever waits in this program is woken by the system's coarse beat");
    }
    if let Err(e) = graphics::start(&places::get().made, &places::get().notes, w.safe) {
        cant_start(exit::GRAPHICS, &e);
    }
    // (Whoever starts the game past the launcher is asked by it all the same, as if they had pressed Play there.)
    let alone = !test && !w.safe && w.own.is_none() && w.window.is_some() && !TOLD_BY_OTHERS.load(Relaxed);
    if alone && !prepare::is_done() && prepare::by_the_launcher() {
        runs(false);
        say!("the shaders aren't prepared for this graphics card yet: the launcher asks the player what to do");
        std::process::exit(exit::FINE as i32);
    }
    gnm::gpu::SAYS_COMPILED.store(true, Relaxed);
    graphics::read_through();
    graphics::keep_ready();
    prepare::behind();

    let win = w.window.map(|size| open_window(size, w.behind).unwrap_or_else(|e| cant_start(exit::START, &e)));
    if !w.safe {
        settings::first_start();
    }
    settings::begin();
    // (With the folder the player chose for them.)
    saves::start();
    keeping::at_the_start();
    often::start();
    graphics::eye::start();
    memory::taken();

    let t = Instant::now();
    let imports = [dialogs::imports(), clib::imports(), display::imports(), files::imports(), graphics::calls::imports(), memory::imports(), movies::imports(), pads::imports(), saves::imports(), sound::imports(), system::imports()].concat();
    // (`ISS_KIN=<list>`, for tests: a program that was built a little differently is looked at function by function; `docs/TESTING.md`, "Other releases".)
    let kin = std::env::var_os("ISS_KIN").and_then(|f| std::fs::read(f).ok()).unwrap_or_default();
    let known = host::Known { kin: kin.leak(), ..PROGRAM };
    drive::DRIVEN.store(w.drive.is_some(), Relaxed);
    let ours = Ours::of(w.drive.is_some() || w.beside.is_some());
    let p = host::load(program, &known, &PLACES, &imports, &ours.table, &ours.calls, &ours.swaps, &ours.sinces, &ours.numbers, missing).unwrap_or_else(|e| {
        let code = match &e {
            host::Error::Unreadable(_) => exit::GAME_UNUSABLE,
            host::Error::Unknown(_) => exit::OTHER_PROGRAM,
            host::Error::Broken(_) => exit::ADDRESSES,
        };
        cant_start(code, &e.to_string())
    });
    say!("the program lies at {:#x}; {} functions of ours in it, {} of the system's nobody answers; {:.0} ms", p.base, ours.table.len(), p.missing.len(), t.elapsed().as_secs_f64() * 1e3);
    host::told().iter().for_each(|t| say!("  {t}"));

    // What the program gets to start with: how many words, and the words.
    static WORDS: [usize; 4] = [1, 0, 0, 0];
    static NAME: &[u8] = b"/app0/eboot.bin\0";
    let words = Box::leak(Box::new(WORDS));
    words[1] = NAME.as_ptr() as usize;
    let main = clib::threads::start("Main", 4 << 20, sys::thread::Rank::First, p.base + p.entry, words.as_ptr() as usize).unwrap_or_else(|e| cant_start(exit::START, &format!("A thread can't be started: {e}")));
    if let Some(f) = w.drive {
        stalls::start();
        drive::start(f);
    }
    if let Some(f) = w.beside {
        drive::start(f);
    }
    let until = w.seconds.map(|n| Instant::now() + Duration::from_secs(n));
    match win {
        // (The window belongs to this thread; the game ends by itself through `end`.)
        Some(win) => {
            let mut hands = Hands::default();
            loop {
                win.events(50, |e| match e {
                    window::Event::Close => close("the window is closed"),
                    window::Event::Size(w, h) => screens::sized(w, h),
                    e => hands.tell(e),
                });
                if until.is_some_and(|t| Instant::now() >= t) {
                    close("the time is up");
                }
                if QUIT.load(Relaxed) {
                    close("the player ends the game");
                }
                settings::look();
                hands.look(&win);
            }
        }
        None => match until {
            Some(t) => {
                std::thread::sleep(t.saturating_duration_since(Instant::now()));
                close("the time is up");
            }
            None => clib::threads::join(main),
        },
    }
}

/// The player wants to end the game (a page of the settings).
static QUIT: AtomicBool = AtomicBool::new(false);
pub fn quit() {
    QUIT.store(true, Relaxed);
}

/// For test runs (`front on|off`, `by hand ...` in a script): what the system would tell the window, in order: who comes and goes in front of it, the mouse, its buttons, keys. All of it goes the way a
/// player's does, but for the system's own pointer.
pub static AS_TOLD: std::sync::Mutex<Vec<window::Event>> = std::sync::Mutex::new(Vec::new());
/// What the player does with the window: keyboard, mouse, controllers. (Never in test runs: nothing of the kind is told then.)
#[derive(Default)]
struct Hands {
    front: bool,
    asked: Option<Instant>,
    /// The mouse turns the camera (else it is a pointer).
    turns: bool,
    /// When it last moved, and whether the system's pointer is hidden.
    moved: Option<Instant>,
    hidden: bool,
}
impl Hands {
    fn tell(&mut self, e: window::Event) {
        use window::Event::*;
        match e {
            Front(on) => {
                self.front = on;
                settings::BEHIND.store(!on, Relaxed);
                settings::loudness();
                if !on {
                    pads::let_all_go();
                }
            }
            // Alt and Enter, or F11.
            Key { place, mods, down: true, again: false } if place == 68 || place == 40 && mods & 0x300 != 0 => {
                screens::full_or_framed();
            }
            // (The keyboard plays as a controller's buttons.)
            Key { place, down, again: false, .. } => pads::key(place, down),
            Mouse { by, .. } if self.turns => mouse::moved(by.0 as f64, by.1 as f64),
            Mouse { at, .. } if self.front => {
                self.moved = Some(Instant::now());
                menus::point(graphics::screen::on_picture(at));
            }
            Button { number, down } => pads::mouse_button(number, down),
            Wheel(by) if by != 0.0 => pads::wheel(by),
            e => pads::device(&e),
        }
    }
    /// Now and then: whether the window is to be another, or stands on another display.
    fn look(&mut self, win: &window::Window) {
        if self.asked.is_none_or(|t| t.elapsed() > Duration::from_secs(1)) {
            self.asked = Some(Instant::now());
            settings::rate(graphics::screen::pretended().unwrap_or_else(|| win.rate()));
            display::watched();
            graphics::hdr::system(win.hdr(), win.light());
            if !settings::TEST.load(Relaxed) {
                screens::look();
            }
        }
        if settings::TEST.load(Relaxed) {
            for e in std::mem::take(&mut *AS_TOLD.lock().unwrap()) {
                self.turns = self.front && !menus::open() && !pages::open();
                self.tell(e);
            }
            return;
        }
        screens::place(win);
        screens::rests();
        // (Who comes and goes is told as it happens; should one such word ever get lost, the window itself knows.)
        if win.in_front() != self.front {
            self.tell(window::Event::Front(!self.front));
        }
        // (While in front, the mouse turns the game's camera; in a menu it points.)
        let turns = self.front && !menus::open() && !pages::open();
        if turns != self.turns {
            self.turns = turns;
            win.raw_mouse(turns);
            win.pointer(!turns);
            (self.hidden, self.moved) = (turns, Some(Instant::now()));
            if turns {
                menus::point(None);
            } else if self.front {
                // (A menu came: the pointer begins in the middle.)
                win.mouse_to_the_middle();
            }
        }
        // (The pointer goes when it rests.)
        let rests = turns || self.moved.is_none_or(|t| t.elapsed() > Duration::from_secs(3));
        if rests != self.hidden {
            self.hidden = rests;
            win.pointer(!rests);
        }
    }
}

/// `behind`: for test runs, as `window` says; pictures aren't held back to the display's pace then.
fn open_window(size: (u32, u32), behind: bool) -> Result<window::Window, String> {
    let w = window::Window::open(&window::Wish { title: config::NAME, size, behind })?;
    graphics::hdr::PLAIN.store(behind, Relaxed);
    graphics::hdr::system(w.hdr(), w.light());
    let (g, its) = (graphics::core().g, w.surfaces());
    graphics::screen::open(Box::new(move || g.surface(its.one(g.instance())?)), w.size(), if behind { gnm::gpu::Present::Immediate } else { gnm::gpu::Present::Wait })?;
    Ok(w)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn taken() -> Vec<(u32, &'static str)> {
        let o = Ours::of(true);
        let mut l = host::taken(&o.table, &o.calls, &o.swaps, &o.sinces);
        l.extend(PROGRAM.sse4a.iter().map(|s| (s.0, "SSE4a")));
        l
    }
    /// Whatever the port puts something into is on the list another program is held against. (A new place: `places_are_listed`.)
    #[test]
    fn every_place_is_on_the_list() {
        assert_eq!(host::places::missing(PROGRAM.places, &taken()), []);
    }
    /// Makes that list, on a PC with the game: `ISS_GAME=<the game's folder> cargo test -p iss --release -- --ignored places`.
    #[cfg(target_arch = "x86_64")]
    #[test]
    #[ignore]
    fn places_are_listed() {
        let here = Path::new(env!("CARGO_MANIFEST_DIR"));
        let folders = game::find(Path::new(&std::env::var("ISS_GAME").unwrap()));
        let functions = std::fs::read(here.join("../../testdata/program-1.07.bin")).unwrap();
        let l = host::places::make(std::fs::read(folders[0].join("eboot.bin")).unwrap(), &functions, &taken()).unwrap();
        std::fs::write(here.join("src/places.txt"), &l).unwrap();
        println!("{} functions, {} bytes of code", l.lines().count(), l.lines().filter_map(|l| u32::from_str_radix(l.split(' ').nth(1)?, 16).ok()).sum::<u32>());
    }
}
