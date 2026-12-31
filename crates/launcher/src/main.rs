//! The port's launcher: the game's folder and what may be wrong with it, every PC setting, keys and buttons, saves and their backups, updates, links, and help when the game
//! ended other than it should. A plain window drawn by the processor, so that it opens where the game itself can't; mouse, keyboard or controller each do for all of it.
//!
//!   iss-launcher                  the window
//!   iss-launcher --ended CODE     the same, with what is to say about the game's end (the game's program opens it so when nobody else would tell)
//!   iss-launcher --play           prepares the game and then starts it (the game's program opens it so when it was started by itself and isn't prepared yet)
//!   iss-launcher --fetch-dlss     without a window: fetches NVIDIA's file for DLSS, for the game's own page (how far it is in percent, a line each, then `ready`, or what is wrong)
//!   iss-launcher --updated        the same as the first, after an update (the launcher before waits for its window)
//!   iss-launcher --script FILE    for tests, without a window: see `script`
//!
//! (After the owner's Bloodborne port, `crates/launcher`, by way of their First Light port's.)

#![cfg_attr(windows, windows_subsystem = "windows")]

mod app;
mod dlss;
mod ended;
mod icon;
mod remove;
mod shortcuts;
mod ui;
mod update;
mod words;
mod work;

use app::{Act, App, Here, Opened};
use canvas::Paper;
use std::sync::atomic::Ordering::Relaxed;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use ui::{Input, Key, Stay, Ui};
use words::Words;
use work::{Told, Work};

/// The window's size, in ninety-sixths of an inch.
const SIZE: (f32, f32) = (780.0, 600.0);

fn main() {
    let own = std::env::current_exe().unwrap_or_default();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let (mut opened, mut updated) = (Opened::ByThePlayer, false);
    match args[..] {
        ["--script", file] => return script(own, Path::new(file)),
        ["--ended", code] => opened = code.parse().map_or(opened, Opened::Ended),
        ["--play"] => opened = Opened::ToPlay,
        ["--fetch-dlss"] => return fetch_dlss(&own),
        ["--updated"] => updated = true,
        _ => {}
    }
    if let Err(e) = window(&own, opened, updated) {
        // (No window at all: the system's own box if there is as much as that, else a file beside the program.)
        let text = format!("The launcher can't open its window. {e}");
        if !sdl::message(config::NAME, &text) {
            let _ = std::fs::write(own.with_file_name("launcher-error.txt"), text);
        }
        std::process::exit(1);
    }
}

/// For the game, which reaches no network itself.
fn fetch_dlss(own: &Path) {
    use std::io::Write;
    let tell = |t: &str| {
        let mut o = std::io::stdout();
        let _ = writeln!(o, "{t}").and_then(|()| o.flush());
    };
    let made = config::carry::here(own).0.made;
    let folder = made.join(dlss::FOLDER);
    let last = std::cell::Cell::new(u32::MAX);
    match dlss::fetch(&folder, |f| {
        let n = (f * 100.0) as u32;
        if last.replace(n) != n {
            tell(&n.to_string());
        }
    }) {
        Ok(()) => {
            dlss::noted(&made);
            tell("ready");
        }
        Err(e) => tell(&e),
    }
}

/// The screens and what plays sound, as the game would see them.
fn devices(wanted: &str) -> Here {
    let l = sdl::screens();
    let sounds = sdl::sounds().into_iter().map(|d| d.1).filter(|n| !n.is_empty()).collect();
    let Some(s) = l.iter().find(|s| !wanted.is_empty() && s.name.to_lowercase().contains(&wanted.to_lowercase())).or(l.first()) else { return Here { sounds, ..Here::default() } };
    let m = s.modes();
    let mut sizes: Vec<[u32; 2]> = m.iter().map(|m| m.size).collect();
    sizes.sort();
    sizes.dedup();
    let mut rates: Vec<u32> = m.iter().map(|m| m.rate.round() as u32).collect();
    rates.sort();
    rates.dedup();
    Here { names: l.iter().map(|s| s.name.clone()).collect(), sizes, rates, size: Some(s.desktop.size), rate: (s.desktop.rate * 1e3) as u32, sounds, hdr: Some(s.hdr), ..Here::default() }
}

/// The keys the launcher itself goes by, by their places (USB's numbers).
mod key {
    pub const ENTER: u32 = 40;
    pub const ESCAPE: u32 = 41;
    pub const BACKSPACE: u32 = 42;
    pub const TAB: u32 = 43;
    pub const SPACE: u32 = 44;
    pub const PAGE_UP: u32 = 75;
    pub const PAGE_DOWN: u32 = 78;
    pub const RIGHT: u32 = 79;
    pub const LEFT: u32 = 80;
    pub const DOWN: u32 = 81;
    pub const UP: u32 = 82;
    pub const NUMPAD_ENTER: u32 = 88;
    pub const V: u32 = 25;
}
/// The bits of a controller's buttons (`sdl::Stand`, `keys::PAD`).
mod pad {
    pub const A: u32 = 1;
    pub const B: u32 = 1 << 1;
    pub const START: u32 = 1 << 6;
    pub const LB: u32 = 1 << 9;
    pub const RB: u32 = 1 << 10;
    pub const UP: u32 = 1 << 11;
    pub const DOWN: u32 = 1 << 12;
    pub const LEFT: u32 = 1 << 13;
    pub const RIGHT: u32 = 1 << 14;
}

/// Waits for the input that a control is to have.
#[derive(Default)]
struct Catch {
    /// Shift, Ctrl and Alt held, and one of them pressed and nothing after it.
    mods: [bool; 3],
    alone: Option<&'static str>,
    /// What the controller held when it began.
    held: Option<u32>,
}
/// A controller as bits: its buttons, and the triggers behind them (the order of `keys::PAD`).
fn bits(s: &sdl::Stand) -> u32 {
    s.buttons & 0x1F_FFFF | (0..2).filter(|i| s.axes[4 + i] > 16000).fold(0, |a, i| a | 1 << (21 + i))
}
impl Catch {
    fn with(&self, name: &str) -> String {
        let m = ["Shift+", "Ctrl+", "Alt+"].iter().zip(self.mods).filter(|m| m.1).map(|m| *m.0).collect::<String>();
        m + name
    }
    /// A key's way down or up. Some: that is it (None in it: left as it was).
    fn key(&mut self, key: u32, down: bool, again: bool) -> Option<Option<String>> {
        const MODS: [(&str, [u32; 2]); 3] = [("Shift", [225, 229]), ("Ctrl", [224, 228]), ("Alt", [226, 230])];
        if let Some(i) = MODS.iter().position(|m| m.1.contains(&key)) {
            self.mods[i] = down;
            if down {
                self.alone = Some(MODS[i].0);
                return None;
            }
            return self.alone.take().map(|n| Some(n.to_string()));
        }
        if !down || again {
            return None;
        }
        self.alone = None;
        if key == key::ESCAPE {
            return Some(None);
        }
        u16::try_from(key).ok().and_then(keys::key_name).map(|n| Some(self.with(&n)))
    }
    fn pad(&mut self, now: u32) -> Option<String> {
        let Some(held) = self.held else {
            self.held = Some(now);
            return None;
        };
        let new = now & !held;
        self.held = Some(held & now);
        // (The button in the middle is the system's.)
        (0..keys::PAD.len()).find(|i| new >> i & 1 != 0 && keys::PAD[*i] != "Guide").map(|i| keys::PAD[i].to_string())
    }
}

fn window(own: &Path, opened: Opened, updated: bool) -> Result<(), String> {
    use sdl::Event;
    // (For tests: behind all others, and nobody's controllers are read.)
    let quiet = std::env::var_os("ISS_LAUNCHER_QUIET").is_some();
    let beside = own.parent().map(Path::to_path_buf).unwrap_or_default();
    // (Before anything of the package is used: an update that was interrupted is taken back.)
    let recovered = !updated && update::recover(&beside);
    let (paths, taken) = config::carry::here(own);
    if quiet {
        sdl::hint("SDL_WINDOW_ACTIVATE_WHEN_SHOWN", "0");
    }
    sdl::hint("SDL_VIDEO_ALLOW_SCREENSAVER", "1");
    sdl::hint("SDL_JOYSTICK_ALLOW_BACKGROUND_EVENTS", "0");
    sdl::start(config::NAME, sdl::VIDEO | if quiet { 0 } else { sdl::PADS })?;
    // (Only to know what plays sound. Without any the launcher works all the same.)
    let _ = sdl::start(config::NAME, sdl::SOUND);
    let w = sdl::Window::plain(&format!("{} {}", config::NAME, config::VERSION), SIZE.0 as i32, SIZE.1 as i32, quiet)?;
    // (Never larger than the screen.)
    let most = w.screen_size().unwrap_or([1920, 1080]);
    let k = w.scale().min(most[0] as f32 * 0.95 / SIZE.0).min(most[1] as f32 * 0.88 / SIZE.1).max(0.7);
    let size = ((SIZE.0 * k) as i32, (SIZE.1 * k) as i32);
    w.resize(size.0, size.1);
    w.at_least(size.0, size.1);
    // (Windows takes it out of the program's own file, in each size it shows.)
    if !cfg!(windows) {
        w.icon(&icon::windows(), icon::WINDOWS, icon::WINDOWS);
    }
    sys::light_frame(w.handle());
    let mut work = Work::new(Arc::new(sdl::wake));
    work.test = quiet;
    let mut app = App::new(paths, own.to_path_buf(), devices(""), opened, work);
    let wanted = app.value("display.monitor");
    app.devices(devices(&wanted));
    if let Some(t) = &taken {
        app.taken(t);
    }
    if recovered {
        app.recovered();
    }
    let fonts = words::best();
    let mut paper = Paper::new(1, 1);
    let mut stay = Stay::default();
    let mut pads: Vec<sdl::Pad> = Vec::new();
    let mut last_pad = 0;
    let (mut pointer, mut held, mut shown, mut hidden, mut writing) = (None, false, false, false, false);
    // Since when the window is to go: once the game's is in front. (Gone before that, another program's would be, and the game's comes up behind it. From the owner's First Light port.)
    let mut leaves = None::<Instant>;
    let (mut catch, mut shift, mut ctrl) = (None::<Catch>, false, false);
    let mut before = 0u32;
    // When a direction held on a controller goes on.
    let mut goes = Instant::now();
    let mut dirty = true;
    // (A test's window closes by itself.)
    let ends = std::env::var("ISS_LAUNCHER_ENDS").ok().and_then(|v| v.parse().ok()).map(|s| Instant::now() + Duration::from_secs_f32(s));
    loop {
        if ends.is_some_and(|e| Instant::now() > e) {
            return Ok(());
        }
        let mut inputs = Vec::new();
        let mut next = sdl::next(if dirty { 0 } else if hidden { 500 } else if !pads.is_empty() { 16 } else { 250 });
        while let Some(e) = next {
            dirty = true;
            let mut i = Input::default();
            match e {
                Event::Quit => {
                    if app.closing() {
                        return Ok(());
                    }
                }
                Event::Key { code, down, again, .. } if catch.is_some() => {
                    if let Some(c) = catch.as_mut().and_then(|c| c.key(code, down, again)) {
                        app.caught(c);
                        catch = None;
                    }
                }
                Event::Key { code: 225 | 229, down, .. } => shift = down,
                Event::Key { code: 224 | 228, down, .. } => ctrl = down,
                Event::Key { code, down: true, .. } => {
                    i.key = match code {
                        key::ENTER | key::NUMPAD_ENTER => Some(Key::Ok),
                        key::SPACE if !stay.writing() => Some(Key::Ok),
                        key::ESCAPE => Some(Key::Back),
                        key::BACKSPACE => Some(Key::Erase),
                        key::UP => Some(Key::Up),
                        key::DOWN => Some(Key::Down),
                        key::LEFT => Some(Key::Left),
                        key::RIGHT => Some(Key::Right),
                        key::TAB if ctrl => Some(if shift { Key::PreviousTab } else { Key::NextTab }),
                        key::TAB => Some(if shift { Key::Previous } else { Key::Next }),
                        key::PAGE_UP => Some(Key::PreviousTab),
                        key::PAGE_DOWN => Some(Key::NextTab),
                        key::V if ctrl && stay.writing() => {
                            i.text = sdl::clipboard();
                            None
                        }
                        _ => None,
                    }
                }
                Event::Text(t) => i.text = t,
                Event::Mouse { at, .. } => (pointer, i.moved) = (Some((at.0 / k, at.1 / k)), true),
                Event::Button { number, down: true } if catch.is_some() => {
                    // (Games count the right one as the second.)
                    let n = match number { 2 => 3, 3 => 2, b => b };
                    if app.catching() == Some(false) && let Some(c) = catch.take() {
                        app.caught(Some(c.with(&format!("Mouse{n}"))));
                    }
                }
                Event::Button { number: 1, down } => (held, i.click) = (down, down),
                Event::Wheel { y, .. } if catch.is_some() && y != 0.0 => {
                    if app.catching() == Some(false) && let Some(c) = catch.take() {
                        app.caught(Some(c.with(if y > 0.0 { "WheelUp" } else { "WheelDown" })));
                    }
                }
                Event::Wheel { y, .. } => i.wheel = y,
                Event::Displays => {
                    let wanted = app.value("display.monitor");
                    app.devices(devices(&wanted));
                }
                // (The game may have changed its settings meanwhile.)
                Event::Focus(true) => {
                    app.read_again();
                    sys::light_frame(w.handle());
                }
                Event::Focus(false) => {
                    (shift, ctrl) = (false, false);
                    if leaves.take().is_some() {
                        hidden = true;
                        w.hide();
                    }
                }
                Event::PadCame(id) => pads.extend(sdl::Pad::open(id).ok()),
                Event::PadWent(id) => pads.retain(|p| p.id != id),
                _ => {}
            }
            inputs.push(i);
            next = sdl::next(0);
        }
        if !pads.is_empty() && !hidden {
            sdl::read_pads();
            let stands: Vec<sdl::Stand> = pads.iter().map(sdl::Pad::stand).collect();
            // (The buttons go by the names of the controller used last, else the first.)
            if let Some(i) = stands.iter().position(|s| bits(s) != 0) {
                last_pad = pads[i].id;
            }
            let whose = match pads.iter().find(|p| p.id == last_pad).or(pads.first()).map(|p| p.kind) {
                Some(sdl::Kind::Ps4) => 4,
                Some(sdl::Kind::Ps5) => 5,
                _ => 0,
            };
            dirty |= config::caps::CONTROLLER.swap(whose, Relaxed) != whose;
            let mut now = stands.iter().fold(0, |a, s| a | bits(s));
            if let Some(c) = catch.as_mut() {
                if app.catching() == Some(true) && let Some(n) = c.pad(now) {
                    app.caught(Some(n));
                    catch = None;
                    dirty = true;
                }
            } else {
                for s in &stands {
                    let far = 18000;
                    for (axis, less, more) in [(0, pad::LEFT, pad::RIGHT), (1, pad::UP, pad::DOWN)] {
                        now |= if s.axes[axis] > far { more } else if s.axes[axis] < -far { less } else { 0 };
                    }
                }
                let new = now & !before;
                let ways = [(pad::UP, Key::Up), (pad::DOWN, Key::Down), (pad::LEFT, Key::Left), (pad::RIGHT, Key::Right)];
                let goes_on = now & ways.iter().fold(0, |m, w| m | w.0) != 0 && Instant::now() >= goes;
                if new != 0 {
                    goes = Instant::now() + Duration::from_millis(400);
                } else if goes_on {
                    goes = Instant::now() + Duration::from_millis(90);
                }
                for (b, key) in ways.into_iter().chain([(pad::A, Key::Ok), (pad::START, Key::Ok), (pad::B, Key::Back), (pad::LB, Key::PreviousTab), (pad::RB, Key::NextTab)]) {
                    if new & b != 0 || goes_on && ways.iter().any(|w| w.0 == b) && now & b != 0 {
                        inputs.push(Input { key: Some(key), ..Input::default() });
                        dirty = true;
                    }
                }
            }
            before = now;
        }
        while let Some(t) = app.work.next() {
            app.told(t);
            dirty = true;
        }
        dirty |= app.busy();
        if leaves.is_some_and(|l| l.elapsed() > Duration::from_secs(10)) {
            (leaves, hidden) = (None, true);
            w.hide();
        }
        if !dirty && !hidden {
            continue;
        }
        // (Each input has a picture of its own: what one of them opens, the next one is for.)
        if inputs.is_empty() {
            inputs.push(Input::default());
        }
        if !hidden {
            let (pw, ph) = w.size();
            for mut i in inputs {
                (i.pointer, i.held) = (pointer, held);
                dirty = picture(&mut app, &mut paper, &*fonts, (pw, ph), k, i, &mut stay);
            }
            if pw > 0 && ph > 0 {
                let px: Vec<u32> = paper.pixels.as_chunks::<4>().0.iter().map(|p| 0xFF00_0000 | (p[0] as u32) << 16 | (p[1] as u32) << 8 | p[2] as u32).collect();
                w.picture(&px, pw as usize, ph as usize);
            }
            if app.catching().is_some() && catch.is_none() {
                catch = Some(Catch::default());
            }
            if stay.writing() != writing {
                writing = !writing;
                w.typing(writing);
            }
        }
        if !std::mem::replace(&mut shown, true) {
            w.show();
            if quiet {
                sys::window_behind(w.handle());
            }
            sys::light_frame(w.handle());
            // (Shown it wants its picture once more.)
            dirty = true;
            if updated {
                app.updated();
            }
        }
        for a in std::mem::take(&mut app.acts) {
            match a {
                Act::Close => return Ok(()),
                // (A test's window is never in front.)
                Act::Hide if quiet => {
                    hidden = true;
                    w.hide();
                }
                Act::Hide => leaves = Some(Instant::now()),
                Act::Show if leaves.take().is_some() && !hidden => {}
                Act::Show if hidden => {
                    (hidden, dirty) = (false, true);
                    if quiet {
                        w.show();
                        sys::window_behind(w.handle());
                    } else {
                        w.raise();
                    }
                }
                Act::Show => {}
                Act::Open(to) => {
                    sdl::open(&to);
                }
                Act::Pick(what, from) => {
                    let tell = app.work.tell.clone();
                    w.pick_folder(from.as_deref(), move |p| tell.tell(Told::Picked(what, p)));
                }
            }
        }
    }
}

/// One picture of the window, after one input. Whether another has to follow.
fn picture(app: &mut App, paper: &mut Paper, fonts: &dyn Words, (w, h): (u32, u32), k: f32, i: Input, stay: &mut Stay) -> bool {
    if (paper.width, paper.height) != (w.max(1), h.max(1)) {
        *paper = Paper::new(w.max(1), h.max(1));
    }
    let again = app.draw(Ui::new(paper, fonts, k, i, stay));
    let turned = std::mem::take(&mut app.turned);
    if turned {
        stay.turn();
    }
    again || turned
}

/// The same without a window, by a file's lines, for tests: `from play` or `from CODE` (first: why it was opened), `updated` (as after an update), `size W H SCALE`, `at X Y`, `click X Y`, `wheel N`,
/// `key NAME`, `text ...`, `page NAME`, `set KEY VALUE`, `choose KEY VALUE` (from its list), `catch KEY` (an input given to the control that waits), `picked game|saves|import PATH`, `wait MS [NAME...]` (what comes
/// until then, or until one of these came), `ended CODE`, `value KEY`, `said`, `shot FILE`. What it finds goes to FILE.out. (`ISS_HOME`: the player's things in that folder.)
fn script(own: PathBuf, file: &Path) {
    let text = files::read(file).ok().flatten().unwrap_or_default();
    let recovered = update::recover(own.parent().unwrap_or(Path::new(".")));
    let opened = match text.lines().next().and_then(|l| l.strip_prefix("from ")).map(str::trim) {
        Some("play") => Opened::ToPlay,
        Some(c) => c.parse().map_or(Opened::ByThePlayer, Opened::Ended),
        None => Opened::ByThePlayer,
    };
    let here = || Here {
        names: vec!["A Screen".into(), "Another".into()],
        sizes: vec![[1920, 1080], [2560, 1440]],
        rates: vec![60, 144, 165],
        size: Some([2560, 1440]),
        rate: 165_000,
        sounds: vec!["Speakers".into(), "Headphones".into()],
        ..Here::default()
    };
    let mut work = Work::new(Arc::new(|| {}));
    work.test = true;
    let (paths, taken) = config::carry::here(&own);
    let mut app = App::new(paths, own, here(), opened, work);
    if let Some(t) = &taken {
        app.taken(t);
    }
    if recovered {
        app.recovered();
    }
    let fonts = words::best();
    let (mut paper, mut stay) = (Paper::new(1, 1), Stay::default());
    let (mut size, mut k, mut pointer) = ((SIZE.0 as u32, SIZE.1 as u32), 1.0f32, None);
    let mut out = String::new();
    for l in text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with(['#']) && !l.starts_with("from ")) {
        let (what, rest) = l.split_once(' ').unwrap_or((l, ""));
        let n: Vec<f32> = rest.split_whitespace().filter_map(|v| v.parse().ok()).collect();
        let mut i = Input::default();
        match what {
            // (As after an update: what is new stands in `.update/changes.txt` beside the launcher.)
            "updated" => app.updated(),
            "size" if n.len() == 3 => (size, k) = (((n[0] * n[2]) as u32, (n[1] * n[2]) as u32), n[2]),
            "at" | "click" if n.len() == 2 => (pointer, i.moved, i.click) = (Some((n[0], n[1])), true, what == "click"),
            "wheel" => i.wheel = n.first().copied().unwrap_or(1.0),
            "key" => {
                i.key = Some(match rest {
                    "up" => Key::Up,
                    "down" => Key::Down,
                    "left" => Key::Left,
                    "right" => Key::Right,
                    "ok" => Key::Ok,
                    "back" => Key::Back,
                    "next" => Key::Next,
                    "previous" => Key::Previous,
                    "next-tab" => Key::NextTab,
                    "previous-tab" => Key::PreviousTab,
                    _ => Key::Erase,
                })
            }
            "text" => i.text = rest.to_string(),
            "page" => app.turn_to(rest),
            "set" => app.give(rest.split_once(' ').unwrap_or((rest, ""))),
            "choose" => {
                let (k, v) = rest.split_once(' ').unwrap_or((rest, ""));
                app.choose(k, v);
            }
            "catch" => app.caught((rest != "none").then(|| rest.to_string())),
            "picked" => {
                let (w, p) = rest.split_once(' ').unwrap_or((rest, ""));
                app.told(Told::Picked(match w { "saves" => work::For::Saves, "import" => work::For::Import, _ => work::For::Game }, Some(p.into())));
            }
            "ended" => app.told(Told::Ended(rest.parse().unwrap_or(1))),
            "wait" => {
                let (ms, names) = rest.split_once(' ').unwrap_or((rest, "-"));
                let end = Instant::now() + Duration::from_millis(ms.parse().unwrap_or(1000));
                while let Some(t) = app.work.wait(end.saturating_duration_since(Instant::now()).as_millis() as u64) {
                    let said = format!("{t:?}");
                    if !matches!(t, Told::Far(_) | Told::DlssFar(_) | Told::Checking(_) | Told::Preparing(_)) {
                        out += &format!("told: {}\n", said.chars().take(200).collect::<String>());
                    }
                    app.told(t);
                    if names.split(' ').any(|n| said.starts_with(n) || said.contains(&format!(", {n}"))) {
                        break;
                    }
                }
            }
            "value" => out += &format!("{rest} = {}\n", app.value(rest)),
            "said" => out += &format!("said: {}\n", app.said()),
            "shot" => {
                // (What came of the line before is seen.)
                while picture(&mut app, &mut paper, &*fonts, size, k, Input { pointer, ..Input::default() }, &mut stay) {}
                let _ = std::fs::write(rest, canvas::png(paper.width as usize, &paper.pixels));
                continue;
            }
            o => out += &format!("?? {o}\n"),
        }
        i.pointer = pointer;
        let mut again = picture(&mut app, &mut paper, &*fonts, size, k, i, &mut stay);
        for _ in 0..3 {
            if again {
                again = picture(&mut app, &mut paper, &*fonts, size, k, Input { pointer, ..Input::default() }, &mut stay);
            }
        }
        for a in app.acts.drain(..) {
            out += &format!("-> {a:?}\n");
        }
    }
    let mut to = file.as_os_str().to_os_string();
    to.push(".out");
    let _ = std::fs::write(to, out);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_input_a_control_gets_has_its_name() {
        let mut c = Catch::default();
        assert_eq!(c.key(26, true, false), Some(Some("W".into())));
        assert_eq!(c.key(225, true, false), None);
        assert_eq!(c.key(26, true, false), Some(Some("Shift+W".into())));
        assert_eq!(c.with("Mouse1"), "Shift+Mouse1");
        assert_eq!(c.key(225, false, false), None);
        // A key like Shift alone, once it is let go.
        assert_eq!((c.key(224, true, false), c.key(224, false, false)), (None, Some(Some("Ctrl".into()))));
        assert_eq!(c.key(key::ESCAPE, true, false), Some(None));
        // A controller: what was held already doesn't count, and its triggers are buttons too.
        let mut c = Catch::default();
        assert_eq!((c.pad(pad::A), c.pad(pad::A), c.pad(0)), (None, None, None));
        assert_eq!(c.pad(pad::A).as_deref(), Some("A"));
        let s = sdl::Stand { axes: [0, 0, 0, 0, 0, 30000], ..Default::default() };
        let mut c = Catch::default();
        assert_eq!((c.pad(0), c.pad(bits(&s)).as_deref()), (None, Some("RT")));
        assert_eq!((keys::PAD[0], keys::PAD[6], keys::PAD[9], keys::PAD[11], keys::PAD[14]), ("A", "Start", "LB", "Up", "Right"));
    }
}
