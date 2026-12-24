//! The port's launcher: the first start step by step, the game's files checked, the display, saves and their backups, and help when something is wrong.
//! It needs no graphics driver (the pages are drawn by the processor), works by mouse, keyboard or controller alone, and leaves when the game starts; it comes back
//! only when the game ends other than it should, to say why.
//!
//!   iss-launcher                     the window
//!   iss-launcher --ended CODE        the same, at the page that says why the game ended (the game's program opens it when nobody else would tell)
//!   iss-launcher --play              prepares the game and then starts it (the game's program opens it so when it was started by itself and isn't prepared yet)
//!   iss-launcher --script FILE       for tests, without a window: a line each, `up` `down` `left` `right` `ok` `back` (a key), `at X Y` `click X Y` (the mouse,
//!                                    in units of the page), `folder PATH` (what the folder dialog answers), `wait` (until the work is done), `played` (until the game has ended), `rows` (the page in words),
//!                                    `shot FILE [WxH]`, `ended CODE` (as if the game had), `pad` or `keys` (whose buttons are named); what it finds goes to FILE.out
//!   iss-launcher --icon N FILE       for the build: the programs' picture, N points wide and high, as raw RGBA
//!
//! (From the owner's First Light port, `crates/launcher`, which has it after the SOTC port's.)

#![cfg_attr(windows, windows_subsystem = "windows")]

mod links;
mod look;
mod state;
mod words;
mod work;

use config::paths::Paths;
use look::{Painter, Place};
use pages::Input;
use state::{Act, Opened, Screen, State};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};
use words::say;
use work::{Told, Work};

/// Which device was used last: its buttons are named.
#[derive(Clone, Copy, PartialEq)]
enum Device {
    Keys,
    Pad(sdl::Kind),
}
fn buttons(d: Device) -> Vec<(String, String)> {
    let (ok, back) = match d {
        Device::Keys => ("Enter", "Esc"),
        Device::Pad(sdl::Kind::Ps4 | sdl::Kind::Ps5) => ("\u{d7}", "\u{25cb}"),
        Device::Pad(_) => ("A", "B"),
    };
    vec![(ok.into(), say("Select").into()), (back.into(), say("Back").into())]
}

/// The programs' picture as a file, for systems whose shortcuts want one.
pub fn picture(paths: &Paths) -> Option<PathBuf> {
    if cfg!(any(windows, target_os = "macos")) {
        return None;
    }
    let p = paths.user.join("icon.png");
    let (n, px) = (256, look::icon(256));
    // (The canvas knows no clearness: round, on black.)
    let c = canvas::Canvas { w: n, h: n, px: px.iter().map(|p| { let a = p >> 24; 0xFF00_0000 | [16, 8, 0].iter().fold(0, |o, s| o | (((p >> s & 255) * a / 255) << s)) }).collect() };
    std::fs::create_dir_all(&paths.user).ok()?;
    std::fs::write(&p, canvas::encode(&c)).ok()?;
    Some(p)
}

fn main() {
    let own = std::env::current_exe().unwrap_or_default();
    // (A new copy goes on with what the one before it had.)
    let (paths, taken) = config::carry::here(&own);
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let mut opened = Opened::ByThePlayer;
    match args[..] {
        ["--script", file] => return script(paths, own, file),
        ["--icon", n, file] => {
            let n = n.parse().unwrap_or(256);
            let _ = std::fs::write(file, look::icon(n).iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8, (p >> 24) as u8]).collect::<Vec<u8>>());
            return;
        }
        ["--ended", code] => opened = code.parse().map_or(opened, Opened::Ended),
        ["--play"] => opened = Opened::ToPlay,
        _ => {}
    }
    if let Err(e) = window(paths, own.clone(), opened, taken) {
        // (No window at all: the system's own box if SDL is there, else a file beside the program.)
        let t = format!("The launcher can't open its window: {e}.\n\nStart the game itself (iss{}) beside it.", std::env::consts::EXE_SUFFIX);
        if !sdl::message(config::NAME, &t) {
            let _ = std::fs::write(own.with_file_name("launcher-error.txt"), &t);
        }
        std::process::exit(1);
    }
}

/// USB's numbers for keys, as SDL has them.
mod key {
    pub const OK: [u32; 3] = [40, 88, 44];
    pub const BACK: [u32; 2] = [41, 42];
    pub const UP: [u32; 2] = [82, 26];
    pub const DOWN: [u32; 2] = [81, 22];
    pub const LEFT: [u32; 2] = [80, 4];
    pub const RIGHT: [u32; 2] = [79, 7];
}
/// The bits of a controller's buttons (`sdl::Stand`).
mod pad {
    pub const OK: u32 = 1 | 1 << 6;
    pub const BACK: u32 = 1 << 1;
    pub const UP: u32 = 1 << 11;
    pub const DOWN: u32 = 1 << 12;
    pub const LEFT: u32 = 1 << 13;
    pub const RIGHT: u32 = 1 << 14;
}

/// The screens as the game would see them, the one the settings choose first.
fn screen(wanted: &str) -> Screen {
    let l = sdl::screens();
    let Some(s) = l.iter().find(|s| !wanted.is_empty() && s.name.to_lowercase().contains(&wanted.to_lowercase())).or(l.first()) else { return Screen::default() };
    let m = s.modes();
    let mut sizes: Vec<[u32; 2]> = m.iter().map(|m| m.size).collect();
    sizes.sort();
    sizes.dedup();
    let mut rates: Vec<u32> = m.iter().map(|m| m.rate.round() as u32).collect();
    rates.sort();
    rates.dedup();
    Screen { names: l.iter().map(|s| s.name.clone()).collect(), sizes, rates, size: Some(s.desktop.size), rate: (s.desktop.rate * 1e3) as u32 }
}

fn window(paths: Paths, own: PathBuf, opened: Opened, taken: Option<config::carry::Taken>) -> Result<(), String> {
    use sdl::Event;
    // (For tests: behind all others, and nobody's controllers are read.)
    let quiet = std::env::var_os("ISS_LAUNCHER_QUIET").is_some();
    if quiet {
        sdl::hint("SDL_WINDOW_ACTIVATE_WHEN_SHOWN", "0");
    }
    sdl::hint("SDL_VIDEO_ALLOW_SCREENSAVER", "1");
    sdl::hint("SDL_JOYSTICK_ALLOW_BACKGROUND_EVENTS", "0");
    sdl::start(config::NAME, if quiet { sdl::VIDEO } else { sdl::VIDEO | sdl::PADS })?;
    let mut work = Work::new(Arc::new(sdl::wake));
    work.test = quiet;
    let mut s = State::new(paths, own, screen(""), opened, &work);
    if let Some(t) = &taken {
        s.taken(t);
    }
    // As large as a window should be on this screen: two thirds of its height, the design's shape.
    let high = s.screen.size.map_or(1080, |s| s[1]);
    let h = (high * 2 / 3).clamp(600, 1600) as i32;
    let w = sdl::Window::plain(config::NAME, h * 16 / 10, h, quiet)?;
    w.at_least(800, 500);
    w.icon(&look::icon(64), 64, 64);
    let mut painter = Painter::new();
    let mut pads: Vec<sdl::Pad> = Vec::new();
    let (mut held, mut pointer, mut moved, mut button) = (Vec::<u32>::new(), None::<(f32, f32)>, false, false);
    let mut device = Device::Keys;
    let (mut last, mut dirty, mut shown) = (Instant::now(), true, false);
    let mut before = (0u32, [0i16; 2]);
    let mut away = false;
    loop {
        let mut i = Input::default();
        // (Still: what happens next is waited for, a controller looked at now and then.)
        let mut next = sdl::next(if away { 200 } else if dirty { 0 } else { 30 });
        while let Some(e) = next {
            match e {
                Event::Quit => return Ok(()),
                Event::Key { code, down: true, again, .. } if !away => {
                    device = Device::Keys;
                    i.ok |= key::OK.contains(&code) && !again;
                    i.back |= key::BACK.contains(&code) && !again;
                    if !held.contains(&code) {
                        held.push(code);
                    }
                }
                Event::Key { code, down: false, .. } => held.retain(|k| *k != code),
                Event::Focus(false) => held.clear(),
                Event::Mouse { at, .. } => (pointer, moved) = (Some(at), true),
                Event::Button { number: 1, down } => {
                    button = down;
                    (i.click, device) = (i.click | down, Device::Keys);
                }
                Event::Button { number: 3, down: true } => i.back = true,
                Event::Wheel { y, .. } => i.wheel += y,
                Event::PadCame(id) => pads.extend(sdl::Pad::open(id).ok()),
                Event::PadWent(id) => pads.retain(|p| p.id != id),
                _ => {}
            }
            dirty = true;
            next = sdl::next(0);
        }
        // Controllers.
        if !pads.is_empty() && !away {
            sdl::read_pads();
            let mut now = (0u32, [0i16; 2]);
            for p in &pads {
                let st = p.stand();
                if st.buttons != 0 || st.axes[..2].iter().any(|a| a.unsigned_abs() > 18000) {
                    device = Device::Pad(p.kind);
                }
                now.0 |= st.buttons;
                for (a, v) in now.1.iter_mut().zip(st.axes) {
                    if v.unsigned_abs() > a.unsigned_abs() {
                        *a = v;
                    }
                }
            }
            let hit = |m: u32| now.0 & !before.0 & m != 0;
            i.ok |= hit(pad::OK);
            i.back |= hit(pad::BACK);
            let far = 18000;
            i.up = now.0 & pad::UP != 0 || now.1[1] < -far;
            i.down = now.0 & pad::DOWN != 0 || now.1[1] > far;
            i.left = now.0 & pad::LEFT != 0 || now.1[0] < -far;
            i.right = now.0 & pad::RIGHT != 0 || now.1[0] > far;
            dirty |= now != before;
            before = now;
        }
        let any = |l: &[u32]| held.iter().any(|k| l.contains(k));
        (i.up, i.down, i.left, i.right) = (i.up || any(&key::UP), i.down || any(&key::DOWN), i.left || any(&key::LEFT), i.right || any(&key::RIGHT));
        while let Some(t) = work.next() {
            dirty = true;
            let ended = matches!(t, Told::Ended(_));
            match s.told(t, &work) {
                Some(Act::Quit) => return Ok(()),
                Some(Act::Play) => {
                    away = true;
                    held.clear();
                    w.hide();
                }
                _ => {}
            }
            if ended {
                away = false;
                w.raise();
            }
        }
        if away {
            continue;
        }
        if !dirty && !s.busy() && held.is_empty() && !(i.up || i.down || i.left || i.right) {
            last = Instant::now();
            continue;
        }
        let (pw, ph) = w.size();
        let size = (pw.max(1) as usize, ph.max(1) as usize);
        let page = s.page();
        let around = look::Around { buttons: buttons(device), ..s.around() };
        let place = Place::new(size, &around, &painter.words);
        i.time = last.elapsed().as_secs_f32().min(0.1);
        last = Instant::now();
        i.pointer = pointer.map(|p| place.point(p.0, p.1));
        (i.moved, i.held) = (std::mem::take(&mut moved), button);
        let was = s.book().clone();
        for d in s.book().work(&page, &place.look, &i) {
            match s.done(d, &work) {
                Some(Act::Quit) => return Ok(()),
                Some(Act::Play) => {
                    away = true;
                    held.clear();
                    w.hide();
                }
                Some(Act::Open(p)) => {
                    sdl::open(&p.to_string_lossy());
                }
                Some(Act::Folder(from)) => {
                    let (to, wake) = (work.to.clone(), work.wake.clone());
                    w.pick_folder(from.as_deref(), move |d| {
                        let _ = to.send(Told::Folder(d));
                        wake();
                    });
                }
                None => {}
            }
        }
        if away {
            continue;
        }
        // (The page may be another one now; what glides comes to its place first.)
        let page = s.page();
        let around = look::Around { buttons: buttons(device), ..s.around() };
        dirty = s.book().glides(&was);
        if pw > 0 && ph > 0 {
            let c = painter.paint(size, &page, s.book(), &around);
            w.picture(&c.px, c.w, c.h);
        }
        if !std::mem::replace(&mut shown, true) {
            w.show();
            if quiet {
                sys::window_behind(w.handle());
            }
            // (Shown it wants its picture once more.)
            dirty = true;
        }
        // (No faster than anybody sees.)
        std::thread::sleep(Duration::from_millis(7).saturating_sub(last.elapsed()));
    }
}

/// The same without a window, by a file's lines; what it finds goes to `<file>.out`.
fn script(paths: Paths, own: PathBuf, file: &str) {
    use std::fmt::Write;
    let mut work = Work::new(Arc::new(|| {}));
    work.test = true;
    let text = std::fs::read_to_string(file).unwrap_or_default();
    // (`from CODE` as the first line: opened because the game ended so; `from play`: because it wants to be prepared.)
    let opened = match text.lines().next().and_then(|l| l.strip_prefix("from ")).map(str::trim) {
        Some("play") => Opened::ToPlay,
        Some(c) => c.parse().map_or(Opened::ByThePlayer, Opened::Ended),
        None => Opened::ByThePlayer,
    };
    let screen = Screen { names: vec!["A Screen".into()], sizes: vec![[1920, 1080], [2560, 1440]], rates: vec![60, 165], size: Some([2560, 1440]), rate: 165_000 };
    let mut s = State::new(paths, own, screen, opened, &work);
    let mut painter = Painter::new();
    let mut out = String::new();
    let size = (1152usize, 720usize);
    let mut device = Device::Keys;
    let (mut folder, mut acts) = (None::<PathBuf>, Vec::new());
    for l in text.lines() {
        let (what, rest) = l.trim().split_once(' ').unwrap_or((l.trim(), ""));
        let mut i = Input { time: 0.05, ..Input::default() };
        let numbers: Vec<f32> = rest.split_whitespace().filter_map(|n| n.parse().ok()).collect();
        match what {
            "" | "#" | "from" => continue,
            "up" => i.up = true,
            "down" => i.down = true,
            "left" => i.left = true,
            "right" => i.right = true,
            "ok" => i.ok = true,
            "back" => i.back = true,
            "pad" => device = Device::Pad(sdl::Kind::Xbox),
            "keys" => device = Device::Keys,
            "at" | "click" if numbers.len() == 2 => (i.pointer, i.moved, i.click, i.held) = (Some([numbers[0], numbers[1]]), true, what == "click", what == "click"),
            "folder" => folder = Some(PathBuf::from(rest)),
            "ended" => {
                let a = s.told(Told::Ended(rest.trim().parse().unwrap_or(1)), &work);
                acts.extend(a);
            }
            "wait" => {
                // (Until nothing has come for a while; how far the preparation is doesn't count.)
                let most = Duration::from_millis(rest.parse().unwrap_or(1500));
                let mut last = Instant::now();
                while let Some(t) = work.wait(most.saturating_sub(last.elapsed()).as_millis() as u64) {
                    if !matches!(t, Told::Preparing(_)) {
                        last = Instant::now();
                    }
                    acts.extend(s.told(t, &work));
                }
            }
            // (Until the game has ended.)
            "played" => {
                while let Some(t) = work.wait(600_000) {
                    let over = matches!(t, Told::Ended(_));
                    acts.extend(s.told(t, &work));
                    if over {
                        break;
                    }
                }
            }
            "rows" => {
                let (p, a) = (s.page(), s.around());
                let _ = writeln!(out, "== {}{}", p.title, if a.step.is_empty() { String::new() } else { format!(" ({})", a.step) });
                if !a.note.is_empty() {
                    let _ = writeln!(out, "   {}{}", if a.wrong { "! " } else { "" }, a.note);
                }
                for (k, r) in p.rows.iter().enumerate() {
                    let v = match &r.what {
                        pages::What::Press(t) | pages::What::Keys(t) => t.clone(),
                        pages::What::Choice { text, .. } => format!("< {text} >"),
                        pages::What::Bar { text, .. } => text.clone(),
                        pages::What::Heading => "---".into(),
                    };
                    let _ = writeln!(out, " {} {}  [{v}]{}", if k == s.book().row { ">" } else { " " }, r.label, r.off.as_ref().map_or(String::new(), |o| format!("  (off: {o})")));
                }
                let _ = writeln!(out, "   ({})", p.rows.get(s.book().row).map_or(String::new(), |r| r.help.replace('\n', " / ")));
            }
            "shot" => {
                let mut w = rest.split_whitespace();
                let to = w.next().unwrap_or("launcher.png");
                let px = w.next().and_then(|v| v.split_once('x')).and_then(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?))).unwrap_or(size);
                let page = s.page();
                let around = look::Around { buttons: buttons(device), ..s.around() };
                let place = Place::new(px, &around, &painter.words);
                s.book().settle(&page, &place.look);
                let c = painter.paint(px, &page, s.book(), &around);
                let _ = std::fs::write(to, canvas::encode(&c));
            }
            o => {
                let _ = writeln!(out, "?? {o}");
            }
        }
        let page = s.page();
        let place = Place::new(size, &s.around(), &painter.words);
        for d in s.book().work(&page, &place.look, &i) {
            let a = s.done(d, &work);
            if let Some(f) = matches!(a, Some(Act::Folder(_))).then(|| folder.take()).flatten() {
                let _ = work.to.send(Told::Folder(Some(f)));
                while let Some(t) = work.wait(300) {
                    s.told(t, &work);
                }
            } else {
                acts.extend(a);
            }
        }
        // (Let go again; the page may be another one now.)
        let page = s.page();
        let place = Place::new(size, &s.around(), &painter.words);
        s.book().work(&page, &place.look, &Input { time: 0.05, ..Input::default() });
        for a in acts.drain(..) {
            let _ = writeln!(out, "-> {a:?}");
        }
    }
    let _ = std::fs::write(format!("{file}.out"), out);
}
