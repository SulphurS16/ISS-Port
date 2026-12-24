//! The port's settings on pages of the game's own menu: in its place, with its letters and colours, worked like it. Everything stands in `settings` once; here
//! is which page has what, what a value is called, and what the player's hands do meanwhile (`pads`: while a page is open the game's menu hears nothing).
//!
//! They open from the game's own list of options (which the pause menu has) and from the title, with triangle or F1, or by a click on their sign.
//! (After the owner's First Light port, `crates/ifl/src/pages.rs`; how they look is this game's.)

use crate::pads::{Held, button};
use crate::paper::Theirs;
use crate::{dialogs, menus, say, settings, sounds};
use ::pages::{Book, Done, Draw, Input, Letters, Look, Page, Rect, Row, Style, What};
use ::settings::{Kind, Setting};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::time::Instant;

/// The rows and the letters as the game's own list of options has them (measured on a picture of 1920 by 1080, 2026-12-24: 35 from row to row, 64 to the next
/// heading; the letters' sizes by the width of its own words).
fn look() -> Look {
    let heading = Style { font: 1, size: HEADING };
    let row = Style { font: 0, size: ROW };
    Look {
        list: Rect::new(-638.0, -441.0, 97.0, 318.0),
        help: Rect::new(178.0, -270.0, 822.0, 392.0),
        heading,
        row,
        help_title: Style { font: 1, size: HEADING * 1.15 },
        help_text: row,
        step: 35.0,
        apart: 64.0,
        first: 38.0,
        heading_in: 65.0,
        label_in: 93.0,
        value_in: 73.0,
        chosen_in: [80.0, 60.0],
        chosen_high: 35.0,
        bar: [250.0, 9.0],
        scroll: [17.0, 14.0, 52.0],
        text: [0.93, 0.93, 0.93, 1.0],
        headings: [0.97, 0.97, 0.97, 1.0],
        dim: [0.93, 0.93, 0.93, 0.35],
        // (The game marks the chosen row by its letters alone.)
        chosen: [0.0; 4],
        on_chosen: ACCENT,
        accent: ACCENT,
        track: [1.0, 1.0, 1.0, 0.16],
    }
}
/// (Its words "Aim Sensitivity", "SOUND & VOLUME" and "OPTIONS" are 136, 193 and 186 wide.)
const ROW: f32 = 37.2;
const HEADING: f32 = 49.5;
const TITLE: f32 = 97.4;
/// The game's own yellow.
const ACCENT: [f32; 4] = [0.96, 0.72, 0.06, 1.0];
/// Where the list of options stands: left, bottom, right, top; and the help's panel.
const LIST: Rect = Rect::new(-644.0, -447.0, 97.0, 447.0);
const HELP: Rect = Rect::new(146.0, -300.0, 854.0, 447.0);

/// Where the pages lie: over the game's own list of options (that menu, and how strong it was), over the title, or anywhere (tests; and what the game asks the
/// PS4's system for, `dialogs`).
#[derive(Clone, Copy, PartialEq, Debug)]
enum Place {
    Options { menu: usize, strength: f32 },
    Title,
    Anywhere,
}
/// What is open: the pages from the first one on, with where the player is on each.
struct State {
    open: Vec<(&'static str, Book)>,
    place: Place,
    /// How strong they are drawn: they come and go in a moment.
    strength: f32,
    /// When it was last drawn.
    last: Option<Instant>,
    /// How the controller stood at the last look, and now.
    before: Held,
    now: Held,
    /// The pointer, in the menus' units, whether it moved, its button and the wheel.
    pointer: Option<[f32; 2]>,
    moved: bool,
    click: bool,
    held: bool,
    wheel: f32,
    /// Where the sign stands that opens the pages.
    sign: Option<Rect>,
    /// Which row waits for a key or a button.
    asked: Option<String>,
    /// When it last made a sound.
    ticked: Option<Instant>,
}
static STATE: Mutex<State> = Mutex::new(State {
    open: Vec::new(),
    place: Place::Anywhere,
    strength: 0.0,
    last: None,
    before: Held::NOTHING,
    now: Held::NOTHING,
    pointer: None,
    moved: false,
    click: false,
    held: false,
    wheel: 0.0,
    sign: None,
    asked: None,
    ticked: None,
});
/// The sign for the pages stands on the screen now: its button opens them. And: it was pressed.
static OFFERED: AtomicBool = AtomicBool::new(false);
static WANTED: AtomicBool = AtomicBool::new(false);
static OPEN: AtomicBool = AtomicBool::new(false);
/// Buttons held as something of ours closed: the game doesn't hear them until they are let go. (What goes back here isn't to go back there too.)
static SPENT: AtomicU32 = AtomicU32::new(0);

/// Opens a page (over the one that is open), or, without a name, closes all.
pub fn show(name: Option<&str>) -> Result<(), String> {
    let mut s = STATE.lock().unwrap();
    match name {
        None => s.close(),
        Some(n) => {
            let n = NAMES.iter().find(|x| **x == n).ok_or_else(|| format!("no page is called {n}; there are {}", NAMES.join(", ")))?;
            let at = if s.open.is_empty() { Place::Anywhere } else { s.place };
            s.go(n, at);
        }
    }
    Ok(())
}
/// The buttons that do something at once. (What goes on while it is held, up and down, needs no letting go first.)
const ANSWERS: u32 = button::CROSS | button::CIRCLE | button::TRIANGLE | button::SQUARE | button::OPTIONS;
impl State {
    fn go(&mut self, name: &'static str, place: Place) {
        if self.open.is_empty() {
            self.strength = 0.0;
        }
        self.open.push((name, Book::new(&page(name))));
        self.place = place;
        // (What is held now opened them: it does nothing on them until it is let go. How the controller stands was last noted when a page was open, so until
        // the next look everything counts as held.)
        self.before = Held { buttons: ANSWERS, ..Held::NOTHING };
        self.now = self.before;
        OPEN.store(true, Relaxed);
    }
    fn close(&mut self) {
        self.open.clear();
        self.asked = None;
        crate::pads::catch(None);
        if let Place::Options { menu, strength } = self.place {
            // (It may be gone already, with its memory.)
            if menus::top() == menu {
                menus::set_strength(menu, strength);
            }
        }
        self.place = Place::Anywhere;
        SPENT.store(self.now.buttons, Relaxed);
        OPEN.store(false, Relaxed);
    }
}
pub fn open() -> bool {
    OPEN.load(Relaxed)
}
/// What the player's hands do, on its way to the game: while a page is open it is the page's, and the game sees them at rest.
pub fn hands(stand: Held) -> Held {
    static HELD: AtomicBool = AtomicBool::new(false);
    // (It was down already at the last look: then it was pressed for something else, as for the game's list of options itself.)
    static DOWN: AtomicBool = AtomicBool::new(false);
    let spent = SPENT.load(Relaxed) & stand.buttons;
    SPENT.store(spent, Relaxed);
    let stand = if open() { stand } else { Held { buttons: stand.buttons & !spent, ..stand } };
    let pressed = stand.buttons & button::TRIANGLE != 0;
    let before = DOWN.swap(pressed, Relaxed);
    if !open() {
        // The pages' own button, until it is let go.
        let was = HELD.load(Relaxed);
        if pressed && (was || !before && OFFERED.load(Relaxed)) {
            HELD.store(true, Relaxed);
            if !was {
                WANTED.store(true, Relaxed);
            }
            return Held { buttons: stand.buttons & !button::TRIANGLE, ..stand };
        }
        HELD.store(false, Relaxed);
        return stand;
    }
    let mut s = STATE.lock().unwrap();
    s.now = stand;
    // (The button that ends the pause: these close, and the game hears it.)
    if stand.buttons & button::OPTIONS != 0 && s.before.buttons & button::OPTIONS == 0 && matches!(s.place, Place::Options { .. }) && s.asked.is_none() && dialogs::wanted().is_none() {
        s.close();
        SPENT.store(0, Relaxed);
        return stand;
    }
    Held::NOTHING
}
/// The mouse's pointer in the menus' units (none: it is gone), its left button and the wheel (up is more).
pub fn point(at: Option<[f32; 2]>) {
    let mut s = STATE.lock().unwrap();
    s.moved |= at.is_some();
    s.pointer = at;
}
/// True: it was a click on something of the port's own.
pub fn click(down: bool) -> bool {
    let mut s = STATE.lock().unwrap();
    if s.open.is_empty() {
        // (On the sign that opens the pages.)
        let on = s.pointer.is_some_and(|p| s.sign.is_some_and(|r| r.has(p)));
        if on && down {
            WANTED.store(true, Relaxed);
        }
        return on;
    }
    s.click |= down;
    s.held = down;
    true
}
pub fn wheel(by: f32) {
    STATE.lock().unwrap().wheel += by;
}

const NAMES: [&str; 9] = ["pc", "display", "mouse", "keys", "controller", "sound", "game", "system", "quit"];
/// The page of what the game asks the system for.
const DIALOG: &str = "dialog";
/// A page as it is now.
fn page(name: &'static str) -> Page {
    if name == DIALOG {
        return dialogs::page();
    }
    let to = |id: &str, label: &str, help: &str| Row::new(&format!("page {id}"), label, help, What::Press(String::new()));
    let of = |keys: &[&str]| keys.iter().filter_map(|k| settings::get().about(k)).map(row).collect::<Vec<_>>();
    let section = |s: &str| settings::get().list().iter().filter(|x| x.key.split_once('.').is_some_and(|k| k.0 == s)).map(row).collect::<Vec<_>>();
    let (title, rows) = match name {
        "display" => (
            "Display and Graphics",
            [
                vec![Row::heading("DISPLAY")],
                of(&["display.mode", "display.resolution", "display.frame_limit", "display.v_sync", "display.pictures_between", "display.overlay"]),
                vec![Row::heading("GRAPHICS")],
                of(&["graphics.field_of_view", "graphics.camera_distance", "graphics.render_scale", "graphics.smoothing", "graphics.sharpening", "graphics.texture_filtering", "graphics.shadows", "graphics.shadow_distance", "graphics.detail_distance"]),
                vec![Row::heading("EFFECTS")],
                of(&["graphics.motion_blur", "graphics.depth_of_field", "graphics.bloom", "graphics.lens_flares", "graphics.vignette", "graphics.film_grain"]),
            ]
            .concat(),
        ),
        "mouse" => ("Mouse", [vec![Row::heading("CAMERA")], section("controls")].concat()),
        "keys" => ("Keyboard", [vec![Row::heading("KEYS AND MOUSE BUTTONS")], section("keys")].concat()),
        "controller" => ("Controller", [vec![Row::heading("BUTTONS")], section("controller")].concat()),
        "quit" => (
            "Quit Game",
            vec![
                Row::heading("QUIT GAME"),
                Row::new("back", "Go on playing", "", What::Press(String::new())),
                Row::new("quit", "Quit to the desktop", "What was not saved is lost. The game saves by itself at every checkpoint.", What::Press(String::new())),
            ],
        ),
        "sound" => ("Sound", [vec![Row::heading("DEVICE AND VOLUME")], section("sound")].concat()),
        "game" => ("Interface", [vec![Row::heading("HINTS AND HUD")], section("game")].concat()),
        "system" => ("System", [vec![Row::heading("PROCESSOR AND LOG")], section("system")].concat()),
        _ => (
            "PC Settings",
            vec![
                Row::heading("SETTINGS"),
                to("display", "Display and Graphics", "Resolution, frame rate, V-Sync, pictures between frames, field of view, DLSS, FSR and XeSS, effects."),
                to("mouse", "Mouse", "How the mouse turns the camera."),
                to("keys", "Keyboard and Mouse Buttons", "Which key does what."),
                to("controller", "Controller", "Which of the controller's buttons does what."),
                to("sound", "Sound", "The device that plays, speakers, volume, and whether anything is heard while another program is in front."),
                to("game", "Interface", "Which buttons and keys the game's texts show, how large the HUD is and where it lies."),
                to("system", "System", "How the game uses the processor, and what the log tells."),
                Row::heading("GAME"),
                to("quit", "Quit Game", "Ends the game and goes back to the desktop."),
            ],
        ),
    };
    Page { name: name.into(), title: title.into(), rows }
}

/// The values the page offers for a setting that may be many things, in their order: the player's own always among them.
fn offered(s: &Setting, now: &str) -> Vec<String> {
    let mut l: Vec<String> = match (s.kind, s.key) {
        (Kind::Switch, _) => vec!["off".into(), "on".into()],
        (Kind::Choice(l), _) => l.iter().map(|w| w.to_string()).collect(),
        (Kind::Number(words, ..), "display.frame_limit") => {
            words.iter().map(|w| w.to_string()).chain([30, 60, 90, 120, 144, 165, 240].map(|n| n.to_string())).collect()
        }
        (Kind::Size(words), _) => {
            const SIZES: [[u32; 2]; 14] = [
                [1280, 720], [1280, 800], [1600, 900], [1920, 1080], [1920, 1200], [2560, 1080], [2560, 1440], [2560, 1600], [3440, 1440], [3840, 1080], [3840, 1600], [3840, 2160], [5120, 1440], [5120, 2160],
            ];
            words.iter().map(|w| w.to_string()).chain(SIZES.iter().map(|[w, h]| format!("{w}x{h}"))).collect()
        }
        (Kind::Text, "sound.device") => std::iter::once(String::new()).chain(audio::devices()).collect(),
        _ => Vec::new(),
    };
    if !l.iter().any(|v| v == now) {
        // (Among numbers and sizes at its place, else last.)
        let size = |v: &str| v.split('x').filter_map(|n| n.parse::<u64>().ok()).product::<u64>();
        let at = l.iter().position(|v| size(v) > size(now) && size(now) > 1).unwrap_or(l.len());
        l.insert(at, now.into());
    }
    l
}
/// What a value is called on the page.
fn called(s: &Setting, value: &str) -> String {
    match (s.key, value) {
        ("display.mode", "fullscreen") => "Fullscreen".into(),
        ("display.mode", "window") => "Window".into(),
        ("display.resolution", "display") => settings::screen_size().map_or("The screen's".into(), |(w, h)| format!("The screen's ({w} x {h})")),
        ("display.resolution", v) => v.replace('x', " x "),
        ("display.frame_limit", "display") => match settings::screen_rate() {
            0 => "The screen's".into(),
            n => format!("The screen's ({})", (n as f64 / 1e3).round()),
        },
        ("display.v_sync", "fast") => "Fast".into(),
        ("display.overlay", "rate") => "FPS".into(),
        ("display.overlay", "all") => "Everything".into(),
        ("graphics.field_of_view", v) => format!("{v}\u{b0}"),
        ("display.pictures_between", "1") => "One".into(),
        ("display.pictures_between", "2") => "Two".into(),
        ("display.pictures_between", "3") => "Three".into(),
        ("system.processor", "all") => "All cores".into(),
        ("system.processor", "home") => "One half".into(),
        ("system.processor", "split") => "Both halves, apart".into(),
        ("game.prompts", "keyboard") => "Keyboard and mouse".into(),
        ("game.prompts", "xbox") => "Xbox".into(),
        ("game.prompts", "playstation") => "PlayStation".into(),
        ("graphics.smoothing" | "graphics.texture_filtering" | "graphics.shadows", "game") => "The game's own".into(),
        ("graphics.texture_filtering", v) => v.into(),
        ("graphics.smoothing", "dlss") => "NVIDIA DLSS".into(),
        ("graphics.smoothing", "fsr") => "AMD FSR".into(),
        ("graphics.smoothing", "xess") => "Intel XeSS".into(),
        ("sound.device", "") => "The system's choice".into(),
        (_, "same") => "As sideways".into(),
        (_, "none") => "None".into(),
        (_, v) if is_bar(s) => format!("{v} %"),
        (_, v) => {
            let mut c = v.chars();
            c.next().map_or(String::new(), |f| f.to_uppercase().chain(c).collect())
        }
    }
}
fn is_bar(s: &Setting) -> bool {
    matches!(s.kind, Kind::Number(..)) && s.key != "display.frame_limit"
}
fn row(s: &Setting) -> Row {
    let now = settings::get().get(s.key);
    let what = match s.kind {
        Kind::Checked(_) => What::Keys(if now.is_empty() { "-".into() } else { now }),
        Kind::Number(_, from, to) if is_bar(s) => {
            let full = now.parse::<i32>().map_or(0.0, |n| (n - from) as f32 / (to - from) as f32);
            What::Bar { full, text: called(s, &now) }
        }
        _ => {
            let l = offered(s, &now);
            let at = l.iter().position(|v| *v == now).unwrap_or(0);
            What::Choice { text: called(s, &now), before: at > 0, after: at + 1 < l.len() }
        }
    };
    let mut help = s.help.to_string();
    if matches!(s.kind, Kind::Checked(_)) {
        let what = if s.key.starts_with("controller.") { "the new button" } else { "the new key or mouse button" };
        help = format!("Choose it, then press {what}. Whatever else it did before loses it. Escape keeps what is set.");
    }
    if s.next_start {
        help += "\n\nTakes effect at the next start.";
    }
    Row::new(s.key, s.label, &help, what)
}
/// The value so many further than now (at the end the first one again, if only one step is asked for and there is no more).
fn turned(s: &Setting, by: i32) -> String {
    let now = settings::get().get(s.key);
    match s.kind {
        Kind::Number(words, from, to) if is_bar(s) => match now.parse::<i32>() {
            Ok(n) if n == from && by < 0 && !words.is_empty() => words[0].into(),
            Ok(n) => (n + by).clamp(from, to).to_string(),
            Err(_) if by > 0 => from.to_string(),
            Err(_) => now,
        },
        _ => {
            let l = offered(s, &now);
            let at = l.iter().position(|v| *v == now).unwrap_or(0) as i32 + by;
            l[if at >= l.len() as i32 { 0 } else { at.max(0) as usize }].clone()
        }
    }
}
fn pulled(s: &Setting, full: f32) -> Option<String> {
    let Kind::Number(_, from, to) = s.kind else { return None };
    Some((from + ((to - from) as f32 * full).round() as i32).to_string())
}

/// What buttons do here, as the game writes them on dark bands at the screen's lower corners: to the left (`at` left of nought) or to the right.
fn prompts(list: &[(u32, &str)], right: bool, strength: f32, out: &mut Vec<Draw>) -> Rect {
    let style = Style { font: 0, size: ROW };
    let colour = [0.86, 0.86, 0.86, strength];
    let apart = 34.0;
    // (The game's own letters for them; with a keyboard or another controller in hand something else stands there: `signs`.)
    let sign = |b: u32| match b {
        button::CIRCLE => "\u{f080}",
        button::TRIANGLE => "\u{f082}",
        _ => "\u{f083}",
    };
    let wide: f32 = list.iter().map(|(b, t)| Theirs.width(style, sign(*b)) + 8.0 + Theirs.width(style, t)).sum::<f32>() + apart * list.len().saturating_sub(1) as f32;
    // (The game's band for "Back" ends 168 units before the edge, its words begin 26 from its other end.)
    let edge = if right { PROMPTS_FROM } else { PROMPTS_FROM + 66.0 };
    let band = if right { Rect::new(edge - wide - 52.0, -456.0, 4000.0, -400.0) } else { Rect::new(-4000.0, -456.0, wide - edge + 52.0, -400.0) };
    out.push(Draw::Box { at: band, colour: [0.02, 0.02, 0.02, 0.62 * strength], clip: WHOLE });
    let mut x = if right { edge - wide - 26.0 } else { 26.0 - edge };
    let y = -428.0;
    for (b, text) in list {
        out.push(Draw::Text { x, y, style, colour, text: sign(*b).into(), clip: WHOLE });
        x += Theirs.width(style, sign(*b)) + 8.0;
        out.push(Draw::Text { x, y, style, colour, text: text.to_string(), clip: WHOLE });
        x += Theirs.width(style, text) + apart;
    }
    band
}
const PROMPTS_FROM: f32 = 818.0;
const WHOLE: Rect = Rect::new(-4000.0, -540.0, 4000.0, 540.0);

/// A panel as the game's: dark, with a thin light frame, a small square at its upper left corner and a thicker piece of the frame at the upper right.
fn panel(r: Rect, strength: f32, dark: f32, out: &mut Vec<Draw>) {
    let mut part = |at: Rect, colour: [f32; 4]| out.push(Draw::Box { at, colour: [colour[0], colour[1], colour[2], colour[3] * strength], clip: WHOLE });
    const LINE: [f32; 4] = [0.95, 0.95, 0.95, 0.95];
    part(Rect::new(r.left, r.bottom, r.right, r.top), [0.045, 0.05, 0.062, dark]);
    part(Rect::new(r.left, r.top - 2.0, r.right, r.top), LINE);
    part(Rect::new(r.left, r.bottom, r.right, r.bottom + 2.0), LINE);
    part(Rect::new(r.left, r.bottom, r.left + 2.0, r.top), LINE);
    part(Rect::new(r.right - 2.0, r.bottom, r.right, r.top), LINE);
    part(Rect::new(r.left - 6.0, r.top - 6.0, r.left + 6.0, r.top + 6.0), LINE);
    out.push(Draw::Shape {
        corners: [[r.right - 124.0, r.top + 8.0], [r.right - 132.0, r.top], [r.right, r.top], [r.right, r.top + 8.0]],
        colour: [LINE[0], LINE[1], LINE[2], LINE[3] * strength],
        clip: WHOLE,
    });
}

/// Where the pages can be opened from just now: the game's list of options, and the title.
fn here() -> Option<Place> {
    match menus::top_name() {
        n if menus::is_options(n) => {
            let menu = menus::top();
            // (One that comes or goes doesn't count yet.)
            let strength = menus::strength(menu);
            (strength > 0.9).then_some(Place::Options { menu, strength })
        }
        menus::TITLE => Some(Place::Title),
        _ => None,
    }
}
/// For a test: reads where nothing is, here or on the game's main thread with the next frame.
pub fn fault(main: bool) {
    if main {
        FAULT.store(true, Relaxed);
    } else {
        // SAFETY: none: that is what it is for.
        unsafe { (0x88 as *const u64).read_volatile() };
    }
}
static FAULT: AtomicBool = AtomicBool::new(false);
/// Everything for this frame: what the player did since the last one, then the page as it is.
pub fn draw() -> Vec<Draw> {
    if FAULT.load(Relaxed) {
        fault(false);
    }
    let mut s = STATE.lock().unwrap();
    let time = s.last.replace(Instant::now()).map_or(0.0, |t| t.elapsed().as_secs_f32().min(0.1));
    let mut out = Vec::new();
    let place = here();
    // What the game asks the system for comes and goes by itself, over whatever is open.
    static ASKED: AtomicU32 = AtomicU32::new(0);
    let wanted = dialogs::wanted();
    if s.open.last().is_some_and(|o| o.0 == DIALOG) && wanted != Some(ASKED.load(Relaxed)) {
        s.open.pop();
        if s.open.is_empty() {
            s.close();
        }
        // (What was held for it does nothing else until it is let go.)
        s.before = Held { buttons: ANSWERS, ..Held::NOTHING };
    }
    if let Some(n) = wanted.filter(|_| s.open.last().is_none_or(|o| o.0 != DIALOG)) {
        ASKED.store(n, Relaxed);
        // (A list takes the place of the game's own; a question stands in front of it.)
        let place = match place {
            _ if !s.open.is_empty() => s.place,
            Some(p @ Place::Options { .. }) if dialogs::lists() => p,
            _ => Place::Anywhere,
        };
        s.go(DIALOG, place);
    }
    if s.open.is_empty() {
        OFFERED.store(place.is_some(), Relaxed);
        s.sign = None;
        let Some(p) = place else {
            WANTED.store(false, Relaxed);
            return out;
        };
        if !WANTED.swap(false, Relaxed) {
            s.sign = Some(prompts(&[(button::TRIANGLE, "PC Settings")], false, 1.0, &mut out));
            return out;
        }
        sounds::play(sounds::PAGE);
        s.go("pc", p);
    }
    OFFERED.store(false, Relaxed);
    // (The menu they were opened from is gone: so are they.)
    match (s.place, place) {
        (Place::Options { menu, .. }, _) if menu == menus::top() && menus::is_options(menus::top_name()) => menus::set_strength(menu, 0.0),
        (Place::Options { .. }, _) | (Place::Title, None | Some(Place::Options { .. })) => {
            s.close();
            return out;
        }
        _ => {}
    }
    s.strength = (s.strength + time * 8.0).min(1.0);

    let (now, before) = (s.now, s.before);
    s.before = now;
    let down = |b: u32| now.buttons & b != 0;
    let pressed = |b: u32| down(b) && before.buttons & b == 0;
    // (The stick counts from halfway on, one direction at a time.)
    let stick = |k: usize, way: f32| now.sticks[k] * way > 0.55 && now.sticks[k].abs() >= now.sticks[1 - k].abs();
    let input = Input {
        time,
        up: down(button::UP) || stick(1, -1.0),
        down: down(button::DOWN) || stick(1, 1.0),
        left: down(button::LEFT) || stick(0, -1.0),
        right: down(button::RIGHT) || stick(0, 1.0),
        ok: pressed(button::CROSS),
        back: pressed(button::CIRCLE),
        reset: pressed(button::TRIANGLE),
        pointer: s.pointer,
        moved: std::mem::take(&mut s.moved),
        click: std::mem::take(&mut s.click),
        held: s.held,
        wheel: std::mem::take(&mut s.wheel),
    };
    let set = |id: &str, v: String| {
        if let Err(e) = settings::set(id, &v) {
            say!("pages: {e}");
        }
    };
    let mut look = look();
    let mut own = None;
    if s.open.last().is_some_and(|o| o.0 == DIALOG) {
        (look, own) = dialogs::look(look, s.strength);
    }
    // A key or a button that was waited for.
    if let Some(id) = s.asked.clone()
        && let Some(name) = crate::pads::caught()
    {
        if !name.is_empty() {
            only_there(&id, &name);
        }
        s.asked = None;
        // (It was pressed for this, and does nothing else until it is let go.)
        s.before = Held { buttons: ANSWERS, ..Held::NOTHING };
        s.open.last_mut().unwrap().1.ask(None);
    }
    let name = s.open.last().unwrap().0;
    let done = s.open.last_mut().unwrap().1.work(&page(name), &look, &input);
    let mut sound = 0;
    for d in &done {
        let of = |id: &str| settings::get().about(id);
        sound = match d {
            Done::Chose => sounds::ROW,
            Done::Turn(id, _) if of(id).is_some_and(is_bar) => sounds::STEP,
            Done::Pull(..) => sounds::STEP,
            Done::Turn(..) | Done::Reset(_) | Done::Ask(_) => sounds::VALUE,
            Done::Press(_) => sounds::PAGE,
            Done::Back => sounds::BACK,
            // (Silent where a bar or a list of values ends, as the game's are.)
            Done::Refuse => 0,
        };
        if name == DIALOG {
            match d {
                Done::Press(id) => dialogs::pressed(id),
                Done::Back => dialogs::back(),
                _ => {}
            }
            continue;
        }
        match d {
            Done::Turn(id, by) => {
                if let Some(x) = of(id) {
                    set(id, turned(x, *by));
                }
            }
            Done::Pull(id, full) => {
                if let Some(v) = of(id).and_then(|x| pulled(x, *full)) {
                    set(id, v);
                }
            }
            Done::Reset(id) => {
                if let Some(x) = of(id) {
                    set(id, x.default.into());
                }
            }
            Done::Press(id) if id == "quit" => crate::quit(),
            Done::Press(id) if id == "back" => drop(s.open.pop()),
            Done::Press(id) => {
                if let Some(n) = id.strip_prefix("page ").and_then(|n| NAMES.iter().find(|x| **x == n)) {
                    let place = s.place;
                    s.go(n, place);
                }
            }
            Done::Ask(id) => {
                let pad = id.starts_with("controller.");
                crate::pads::catch(Some(pad));
                s.asked = Some(id.clone());
                s.open.last_mut().unwrap().1.ask(Some(if pad { "Press a button" } else { "Press a key" }));
            }
            Done::Back => drop(s.open.pop()),
            Done::Chose | Done::Refuse => {}
        }
        if s.open.is_empty() {
            sounds::play(sound);
            s.close();
            return out;
        }
    }
    // (A bar that is pulled ticks at most so often.)
    if sound != 0 && (sound != sounds::STEP || s.ticked.is_none_or(|t| t.elapsed().as_millis() > 70)) {
        s.ticked = Some(Instant::now());
        sounds::play(sound);
    }
    let (strength, place) = (s.strength, s.place);
    let (name, book) = s.open.last().unwrap();
    // The panels, as the game's list of options has them; over the title and in tests with a shade over everything behind.
    if !matches!(place, Place::Options { .. }) {
        out.push(Draw::Box { at: WHOLE, colour: [0.0, 0.0, 0.0, 0.45 * strength], clip: WHOLE });
    }
    let p = page(name);
    if let Some((at, text)) = own {
        panel(at, strength, 0.97, &mut out);
        out.extend(text);
    } else {
        panel(LIST, strength, 0.9, &mut out);
        panel(HELP, strength, 0.9, &mut out);
        let title = Style { font: 1, size: TITLE };
        out.push(Draw::Text { x: -612.0, y: 381.0, style: title, colour: [ACCENT[0], ACCENT[1], ACCENT[2], strength], text: p.title.to_uppercase(), clip: LIST });
    }
    out.extend(book.draw(&p, &look, &Theirs, strength));
    let mut l = Vec::new();
    match p.rows.get(book.row).map(|r| &r.what) {
        Some(What::Press(_)) => l.push((button::CROSS, "Select")),
        Some(What::Keys(_)) if !book.waits() => l.extend([(button::CROSS, "Change"), (button::TRIANGLE, "Default")]),
        Some(What::Choice { .. } | What::Bar { .. }) => l.push((button::TRIANGLE, "Default")),
        _ => {}
    }
    // (All on the right: on the left they would lie over the list.)
    l.push((button::CIRCLE, "Back"));
    prompts(&l, true, strength, &mut out);
    out
}
/// A key or a button is this control's now, and no other's: what else had it loses it.
fn only_there(id: &str, name: &str) {
    let s = settings::get();
    let section = id.split('.').next().unwrap_or_default();
    for x in s.list().iter().filter(|x| x.key != id && x.key.split('.').next() == Some(section)) {
        let now = s.get(x.key);
        let left: Vec<&str> = now.split(',').map(str::trim).filter(|n| !n.eq_ignore_ascii_case(name)).collect();
        if left.join(", ") != now {
            let _ = settings::set(x.key, &left.join(", "));
        }
    }
    if let Err(e) = settings::set(id, name) {
        say!("pages: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn about(key: &str) -> Setting {
        *settings::all().iter().find(|s| s.key == key).unwrap()
    }
    /// The button that opened a page, or a question of the game's, doesn't answer it.
    #[test]
    fn what_opened_it_does_nothing_on_it() {
        let mut s = STATE.lock().unwrap();
        s.now = Held::NOTHING;
        s.go("quit", Place::Anywhere);
        // Drawn before the controller was looked at; held on; let go; pressed anew.
        let mut answered = Vec::new();
        for held in [button::CROSS, button::CROSS, 0, button::CROSS, button::CROSS] {
            let (now, before) = (s.now, s.before);
            (s.before, s.now) = (now, Held { buttons: held, ..Held::NOTHING });
            answered.push(now.buttons & !before.buttons & button::CROSS != 0);
        }
        assert_eq!(answered, [false, false, false, false, true]);
        s.close();
    }
    #[test]
    fn a_value_of_the_players_own_stands_among_the_others() {
        let l = offered(&about("display.frame_limit"), "100");
        assert_eq!(l, ["display", "none", "30", "60", "90", "100", "120", "144", "165", "240"]);
        let l = offered(&about("display.resolution"), "2048x1152");
        assert_eq!(l.iter().position(|v| v == "2048x1152"), Some(6), "{l:?}");
        assert_eq!(offered(&about("display.v_sync"), "on"), ["on", "fast", "off"]);
    }
    #[test]
    fn values_have_names() {
        assert_eq!(called(&about("graphics.render_scale"), "67"), "67 %");
        assert_eq!(called(&about("display.frame_limit"), "144"), "144");
        assert_eq!(called(&about("display.v_sync"), "off"), "Off");
        assert_eq!(called(&about("display.resolution"), "2560x1440"), "2560 x 1440");
        assert_eq!(pulled(&about("sound.volume"), 0.5).as_deref(), Some("50"));
    }
}
