//! The port's settings on pages of the game's own menu: in its place, with its letters and colours, worked like it. Everything stands in `settings` once; here
//! is which page has what, what a value is called, and what the player's hands do meanwhile (`pads`: while a page is open the game's menu hears nothing).
//!
//! They open from the game's own list of options (which the pause menu has) and from the title, with triangle or F1, or by a click on their sign.
//! (After the owner's First Light port, `crates/ifl/src/pages.rs`; how they look is this game's.)

use crate::pads::{Held, button};
use crate::paper::Theirs;
use crate::screens::Here;
use crate::{dialogs, keeping, menus, say, settings, sounds};
use ::pages::{Book, Done, Draw, Input, Letters, Look, Page, Rect, Row, Style, What};
use ::settings::Setting;
use config::list;
use config::texts::{fill, say as words, upper};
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
        // (Shorter than the game's own, 250: labels as long as a language has them need the room.)
        bar: [200.0, 9.0],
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
pub const ACCENT: [f32; 4] = [0.96, 0.72, 0.06, 1.0];
/// Where the list of options stands: left, bottom, right, top; and the help's panel.
const LIST: Rect = Rect::new(-644.0, -447.0, 97.0, 447.0);
pub const HELP: Rect = Rect::new(146.0, -300.0, 854.0, 447.0);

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
/// The player doesn't want DLSS's file fetched in this run.
static LATER: AtomicBool = AtomicBool::new(false);
/// The upscaler the device was made without, whose question stands there now (`resolve::left_out`); and the player doesn't want one tried again in this run.
static ASKED_FOR: Mutex<Option<upscale::Method>> = Mutex::new(None);
static NOT_AGAIN: AtomicBool = AtomicBool::new(false);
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

const NAMES: [&str; 20] = [
    "pc", "display", "graphics", "effects", "audio", "interface", "controls", "bindings", "keys", "controller", "saves", "backups", "bring", "import", "told", "trophies", "quit", "settings", "dlss", "again",
];
/// The page of what the game asks the system for.
const DIALOG: &str = "dialog";
/// A page as it is now, in the player's language. (Their names and order are the launcher's too: `config::list::PAGES`.)
fn page(name: &'static str) -> Page {
    if name == DIALOG {
        return dialogs::page();
    }
    let heading = |t: &str| Row::heading(&upper(words(t)));
    let press = |id: &str, label: &str, help: &str| Row::new(id, words(label), help, What::Press(String::new()));
    let to = |id: &str, label: &str, help: &str| press(&format!("page {id}"), label, words(help));
    let one = |k: &str| if k == list::QUALITY_PRESET { Some(config::shown::quality_row(settings::get())) } else { settings::get().about(k).map(row) };
    let of = |p: &'static list::Page| -> Vec<Row> { std::iter::once(heading(p.name)).chain(p.keys.iter().filter_map(|k| one(k))).collect() };
    let section = |s: &str| settings::get().list().iter().filter(|x| x.key.split_once('.').is_some_and(|k| k.0 == s)).map(row).collect::<Vec<_>>();
    if let Some(p) = list::PAGES.iter().find(|p| p.name.eq_ignore_ascii_case(name)) {
        let mut rows = of(p);
        match name {
            "saves" => rows.extend([
                to("backups", "Restore a Backup", "Restores your saves from a backup."),
                press("page import", "Import PS4 Save", &fill("Put decrypted PS4 saves in {}.", &[config::keeping::IMPORT])),
            ]),
            _ => {}
        }
        return whole(name, words(p.name), rows);
    }
    let (title, rows) = match name {
        "bindings" => (
            list::BINDINGS.0,
            vec![
                heading(list::BINDINGS.0),
                to("keys", "Keyboard & Mouse", "Choose an action, then press its new key or mouse button."),
                to("controller", "Controller", "Choose an action, then press its new controller button."),
            ],
        ),
        "keys" => ("Keyboard & Mouse", [vec![heading("Keyboard & Mouse")], section("keys"), vec![all_default("keys", "Puts all keys and mouse buttons back to default.")]].concat()),
        "controller" => ("Controller", [vec![heading("Controller")], section("controller"), vec![all_default("controller", "Puts all controller buttons back to default.")]].concat()),
        "dlss" => ("DLSS", dlss_rows()),
        // (One the device couldn't be made with this time: only the next start can bring it.)
        "again" => {
            let name = ASKED_FOR.lock().unwrap().unwrap_or(upscale::Method::Dlss).vendor_name();
            let ask = fill("{} couldn't start. Try it again at the next start?", &[name.rsplit(' ').next().unwrap_or(name)]);
            ("Upscaling", vec![Row::heading(name), press("try_again", "Try Again", &ask), press("not_again", "Not Now", "")])
        }
        "backups" => ("Restore a Backup", listed("Restore a Backup", "bring", keeping::backups(), words("There are no backups yet."))),
        "import" => ("Import PS4 Save", listed("Import PS4 Save", "take", keeping::others(), &fill("There is no PS4 save in {}.", &[config::keeping::IMPORT]))),
        "bring" => {
            let c = keeping::chosen();
            let help = format!("{}\n{}\n\n{}", c.label, c.help, words("Your current saves are backed up first."));
            ("Restore a Backup", vec![heading("Restore this backup?"), press("back", "No", ""), press("restore", "Yes", &help)])
        }
        "told" => ("Saves", vec![heading("Saves"), press("back", "OK", &keeping::said())]),
        "trophies" => {
            let l = crate::trophies::all();
            let earned = l.iter().filter(|t| t.when.is_some()).count();
            let mut rows = vec![Row::heading(&format!("{}  {earned}/{}", upper(words("Trophies")), l.len()))];
            rows.extend(l.into_iter().enumerate().map(|(i, t)| Row::new(&format!("trophy {i}"), &t.name, &t.asks, What::Press(t.when.unwrap_or_default()))));
            ("Trophies", rows)
        }
        "quit" => (
            "Quit Game",
            vec![heading("Quit Game"), press("back", "Keep Playing", ""), press("quit", "Quit to Desktop", words("Back to the desktop. Unsaved progress is lost."))],
        ),
        _ => {
            let l = crate::trophies::all();
            let earned = l.iter().filter(|t| t.when.is_some()).count();
            let mut rows = vec![heading("Settings")];
            // (Keys and buttons in front of the last, as in the launcher.)
            let (last, first) = list::PAGES.split_last().expect("pages");
            rows.extend(first.iter().map(|p| to(&p.name.to_ascii_lowercase(), p.name, p.help)));
            rows.push(to("bindings", list::BINDINGS.0, list::BINDINGS.1));
            rows.push(to(&last.name.to_ascii_lowercase(), last.name, last.help));
            rows.push(heading("Game"));
            rows.push(press("page trophies", "Trophies", &fill("{} of {} trophies earned.", &[&earned.to_string(), &l.len().to_string()])));
            rows.push(to("quit", "Quit Game", "Back to the desktop. Unsaved progress is lost."));
            ("PC Settings", rows)
        }
    };
    whole(name, words(title), rows)
}
/// DLSS was chosen without NVIDIA's file for it: the question whether to fetch that, how far it is, what came of it.
fn dlss_rows() -> Vec<Row> {
    let press = |id: &str, label: String, help: &str| Row::new(id, &label, help, What::Press(String::new()));
    let ask = words("DLSS needs a file from NVIDIA. Download it now? By doing so you accept NVIDIA's license.");
    match crate::fetch::stands() {
        crate::fetch::Stands::Not => vec![press("fetch", words("Download").into(), ask), press("later", words("Not Now").into(), "")],
        crate::fetch::Stands::Going(n) => vec![press("back", words("Back").into(), &fill("Downloading DLSS, {} %", &[&n.to_string()]))],
        crate::fetch::Stands::There => vec![press("back", words("OK").into(), words("DLSS is ready."))],
        crate::fetch::Stands::Wrong(e) => vec![press("fetch", words("Download").into(), &e), press("later", words("Not Now").into(), "")],
    }
}
/// A row that sets a whole page back (its settings: a part of their names).
fn all_default(part: &str, help: &str) -> Row {
    Row::new(&format!("default {part}"), words("Reset Bindings"), words(help), What::Press(String::new()))
}
/// A page of these rows; a heading that only says its title again is left out.
fn whole(name: &str, title: &str, mut rows: Vec<Row>) -> Page {
    if rows.first().is_some_and(|r| r.what == What::Heading && r.label == upper(title)) {
        rows.remove(0);
    }
    Page { name: name.into(), title: title.into(), rows }
}
/// A list of saves or backups: each row with what pressing it does.
fn listed(title: &str, id: &str, l: Vec<keeping::Shown>, none: &str) -> Vec<Row> {
    let mut rows = vec![Row::heading(&upper(words(title)))];
    if l.is_empty() {
        rows.push(Row::new("back", words("OK"), none, What::Press(String::new())));
    }
    rows.extend(l.into_iter().enumerate().map(|(i, s)| Row::new(&format!("{id} {i}"), &s.label, &s.help, What::Press(s.right))));
    rows
}

/// The graphics' quality at one stroke, so many steps further, or as on the PS4.
fn turn_quality(by: Option<i32>) {
    for (key, value) in config::shown::quality_turned(settings::get(), by) {
        if let Err(e) = settings::set(key, value) {
            say!("pages: {e}");
        }
    }
}
fn row(s: &Setting) -> Row {
    config::shown::row(s, settings::get().get(s.key), settings::get(), &Here)
}
fn turned(s: &Setting, by: i32) -> String {
    config::shown::turned(s, settings::get().get(s.key), by, &Here)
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
    let list: Vec<(u32, &str)> = list.iter().map(|(b, t)| (*b, words(t))).collect();
    let wide: f32 = list.iter().map(|(b, t)| Theirs.width(style, sign(*b)) + 8.0 + Theirs.width(style, t)).sum::<f32>() + apart * list.len().saturating_sub(1) as f32;
    // (The game's band for "Back" ends 168 units before the edge, its words begin 26 from its other end.)
    let edge = if right { PROMPTS_FROM } else { PROMPTS_FROM + 66.0 };
    let band = if right { Rect::new(edge - wide - 52.0, -456.0, 4000.0, -400.0) } else { Rect::new(-4000.0, -456.0, wide - edge + 52.0, -400.0) };
    out.push(Draw::Box { at: band, colour: [0.02, 0.02, 0.02, 0.62 * strength], clip: WHOLE });
    let mut x = if right { edge - wide - 26.0 } else { 26.0 - edge };
    let y = -428.0;
    for (b, text) in list {
        out.push(Draw::Text { x, y, style, colour, text: sign(b).into(), clip: WHOLE });
        x += Theirs.width(style, sign(b)) + 8.0;
        out.push(Draw::Text { x, y, style, colour, text: text.to_string(), clip: WHOLE });
        x += Theirs.width(style, text) + apart;
    }
    band
}
const PROMPTS_FROM: f32 = 818.0;
const WHOLE: Rect = Rect::new(-4000.0, -540.0, 4000.0, 540.0);

/// A panel as the game's: dark, with a thin light frame, a small square at its upper left corner and a thicker piece of the frame at the upper right.
pub fn panel(r: Rect, strength: f32, dark: f32, out: &mut Vec<Draw>) {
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

/// The two panels of a page and its title, as the game's list of options has them; over the title and in tests with a shade over everything behind. In the place of the game's own page they stand
/// from the first moment on: that one is gone at once, and while they came the bright scene behind them flashed up.
fn panels(title: &str, place: Place, strength: f32, size: f32, out: &mut Vec<Draw>) {
    let theirs = matches!(place, Place::Options { .. });
    if !theirs {
        let all = WHOLE.sized(1.0 / size);
        out.push(Draw::Box { at: all, colour: [0.0, 0.0, 0.0, 0.45 * strength], clip: all });
    }
    let stands = if theirs { 1.0 } else { strength };
    // (Whole: the game's own page lies behind them, and its letters shone through until 2026-12-28.)
    panel(LIST, stands, 1.0, out);
    panel(HELP, stands, 1.0, out);
    out.push(Draw::Text { x: -612.0, y: 381.0, style: Style { font: 1, size: TITLE }, colour: [ACCENT[0], ACCENT[1], ACCENT[2], strength], text: upper(title), clip: LIST });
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
/// Everything for this frame: what the player did since the last one, then the page as it is, as large as the player has the menus.
pub fn draw() -> Vec<Draw> {
    let size = menus::size();
    let l = drawn(size);
    if size == 1.0 { l } else { l.into_iter().map(|d| d.sized(size)).collect() }
}
fn drawn(size: f32) -> Vec<Draw> {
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
            s.sign = Some(prompts(&[(button::TRIANGLE, "PC Settings")], false, 1.0, &mut out).sized(size));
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
        ok: pressed(crate::pads::confirm()),
        back: pressed(crate::pads::back()),
        reset: pressed(button::TRIANGLE),
        pointer: s.pointer.map(|p| p.map(|v| v / size)),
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
    let (mut sound, mut last) = (0, None);
    for d in &done {
        let of = |id: &str| settings::get().about(id);
        sound = match d {
            Done::Chose => sounds::ROW,
            Done::Turn(id, _) if of(id).is_some_and(config::shown::is_bar) => sounds::STEP,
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
            Done::Turn(id, by) if id == list::QUALITY_PRESET => turn_quality(Some(*by)),
            Done::Reset(id) if id == list::QUALITY_PRESET => turn_quality(None),
            Done::Turn(id, by) => {
                if let Some(x) = of(id) {
                    let v = turned(x, *by);
                    // (Without NVIDIA's file for it DLSS is offered to be fetched; whoever doesn't want that now goes on past it.)
                    if id == "graphics.upscaling" && let Some(m) = crate::graphics::resolve::left_out(&v) {
                        if NOT_AGAIN.load(Relaxed) {
                            set(id, turned(x, by * 2));
                        } else {
                            *ASKED_FOR.lock().unwrap() = Some(m);
                            let place = s.place;
                            s.go("again", place);
                        }
                    } else if id == "graphics.upscaling" && v == "dlss" && upscale::lack(upscale::Method::Dlss) == Some(upscale::Lack::File) {
                        if LATER.load(Relaxed) {
                            set(id, turned(x, by * 2));
                        } else {
                            let place = s.place;
                            s.go("dlss", place);
                        }
                    } else {
                        set(id, v);
                    }
                }
            }
            Done::Pull(id, full) => {
                if let Some(v) = of(id).and_then(|x| config::shown::pulled(x, *full)) {
                    set(id, v);
                }
            }
            Done::Reset(id) => {
                if let Some(x) = of(id) {
                    set(id, x.default.into());
                }
            }
            Done::Press(id) if id.starts_with("default ") => {
                let l: Vec<_> = settings::get().list().iter().filter(|x| x.key.split('.').next() == id.strip_prefix("default ")).map(|x| (x.key, x.default)).collect();
                l.into_iter().for_each(|(key, first)| set(key, first.into()));
            }
            Done::Press(id) if id == "quit" => crate::quit(),
            Done::Press(id) if id == "back" => last = s.open.pop(),
            Done::Press(id) if id == "fetch" => crate::fetch::begin(),
            Done::Press(id) if id == "later" => {
                LATER.store(true, Relaxed);
                last = s.open.pop();
            }
            Done::Press(id) if id == "try_again" => {
                if let Some(m) = *ASKED_FOR.lock().unwrap() {
                    crate::graphics::resolve::next_time(m);
                    set("graphics.upscaling", if m == upscale::Method::Xess { "xess" } else { "dlss" }.into());
                }
                last = s.open.pop();
            }
            Done::Press(id) if id == "not_again" => {
                NOT_AGAIN.store(true, Relaxed);
                last = s.open.pop();
            }
            Done::Press(id) if id == "restore" => {
                keeping::bring_back();
                // (Back to the page of saves, with what came of it over that.)
                let left = s.open.len().saturating_sub(2).max(1);
                s.open.truncate(left);
                let place = s.place;
                s.go("told", place);
            }
            Done::Press(id) => {
                let place = s.place;
                let which = |id: &str, of: &str| id.strip_prefix(of).and_then(|n| n.parse::<usize>().ok());
                if let Some(i) = which(id, "bring ") {
                    if keeping::choose(i) {
                        s.go("bring", place);
                    }
                } else if let Some(i) = which(id, "take ") {
                    keeping::take_over(i);
                    s.open.pop();
                    s.go("told", place);
                } else if let Some(n) = id.strip_prefix("page ").and_then(|n| NAMES.iter().find(|x| **x == n)) {
                    if ["backups", "import"].contains(n) {
                        keeping::look();
                    }
                    s.go(n, place);
                }
            }
            Done::Ask(id) => {
                let pad = id.starts_with("controller.");
                crate::pads::catch(Some(pad));
                s.asked = Some(id.clone());
                s.open.last_mut().unwrap().1.ask(Some(words(if pad { "Press a button" } else { "Press a key" })));
            }
            Done::Back => last = s.open.pop(),
            Done::Chose | Done::Refuse => {}
        }
        if s.open.is_empty() {
            sounds::play(sound);
            let (strength, place) = (s.strength, s.place);
            s.close();
            // (The game's own page is drawn again from the next frame on, so this one still has ours. Until 2026-12-27 it had neither: found by the owner's First Light port, 24b2d02.)
            if let Some((name, book)) = last.filter(|_| own.is_none() && matches!(place, Place::Options { .. })) {
                let p = page(name);
                panels(&p.title, place, strength, size, &mut out);
                out.extend(book.draw(&p, &look, &Theirs, strength));
            }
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
    let p = page(name);
    if let Some((at, text)) = own {
        if !matches!(place, Place::Options { .. }) {
            let all = WHOLE.sized(1.0 / size);
            out.push(Draw::Box { at: all, colour: [0.0, 0.0, 0.0, 0.45 * strength], clip: all });
        }
        panel(at, strength, 0.97, &mut out);
        out.extend(text);
    } else {
        panels(&p.title, place, strength, size, &mut out);
    }
    out.extend(book.draw(&p, &look, &Theirs, strength));
    let mut l = Vec::new();
    match p.rows.get(book.row).map(|r| &r.what) {
        Some(What::Press(_)) => l.push((crate::pads::confirm(), "Select")),
        Some(What::Keys(_)) if !book.waits() => l.extend([(crate::pads::confirm(), "Change"), (button::TRIANGLE, "Default")]),
        Some(What::Choice { .. } | What::Bar { .. }) => l.push((button::TRIANGLE, "Default")),
        _ => {}
    }
    // (All on the right: on the left they would lie over the list.)
    l.push((crate::pads::back(), "Back"));
    prompts(&l, true, strength, &mut out);
    out
}
/// A key or a button is this control's now, and no other's: what else had it loses it.
fn only_there(id: &str, name: &str) {
    for (k, v) in config::controls::only_there(settings::get(), id, name) {
        if let Err(e) = settings::set(k, &v) {
            say!("pages: {e}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
