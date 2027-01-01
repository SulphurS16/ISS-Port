//! The controller as the engine reads it: one, always there. What it holds comes from the player's controllers, with keyboard and mouse as its buttons and
//! left stick (the mouse turns the camera itself: `mouse`); in test runs from scripts alone (`hold`, and keys pressed by `key`).
//! (The controls, their settings and what the keys do in menus: after the owner's First Light port, `crates/ifl/src/pads.rs`.)

use crate::say;
use host::for_game;
use config::caps::cap;
use keys::{Bound, Look};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering::*};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Instant;
use window::pads::{BUTTONS, Pad, Stand};

/// The DUALSHOCK 4's buttons, as the engine knows them.
pub mod button {
    pub const L3: u32 = 0x2;
    pub const R3: u32 = 0x4;
    pub const OPTIONS: u32 = 0x8;
    pub const UP: u32 = 0x10;
    pub const RIGHT: u32 = 0x20;
    pub const DOWN: u32 = 0x40;
    pub const LEFT: u32 = 0x80;
    pub const L2: u32 = 0x100;
    pub const R2: u32 = 0x200;
    pub const L1: u32 = 0x400;
    pub const R1: u32 = 0x800;
    pub const TRIANGLE: u32 = 0x1000;
    pub const CIRCLE: u32 = 0x2000;
    pub const CROSS: u32 = 0x4000;
    pub const SQUARE: u32 = 0x8000;
    pub const TOUCHPAD: u32 = 0x10_0000;
}

/// What the player holds.
#[derive(Clone, Copy)]
pub struct Held {
    pub buttons: u32,
    /// Left X, left Y, right X, right Y: -1 to 1, down is 1.
    pub sticks: [f32; 4],
    /// L2 and R2, 0 to 1.
    pub triggers: [f32; 2],
    /// Up to two fingers on the touchpad: its number, where (0 to 1 each way).
    pub fingers: [Option<(u8, f32, f32)>; 2],
    /// How the controller is held (x, y, z, w), how it is pulled (in g), how fast it turns (radians a second).
    pub turned: [f32; 4],
    pub pulled: [f32; 3],
    pub turning: [f32; 3],
}
impl Held {
    pub const NOTHING: Held = Held { buttons: 0, sticks: [0.0; 4], triggers: [0.0; 2], fingers: [None; 2], turned: [0.0, 0.0, 0.0, 1.0], pulled: [0.0, 1.0, 0.0], turning: [0.0; 3] };
}
/// What scripts hold. In a run of theirs that counts, and the player's devices are never looked at.
static HELD: Mutex<Held> = Mutex::new(Held::NOTHING);
pub static BY_SCRIPT: AtomicBool = AtomicBool::new(false);
/// How often the game has read the controller.
pub static READS: AtomicU32 = AtomicU32::new(0);
pub static BY_HAND: AtomicBool = AtomicBool::new(false);
pub fn hold(h: Held) {
    if h.buttons != 0 {
        IN_HAND.store(0, Relaxed);
    }
    *HELD.lock().unwrap() = h;
}

// ---------------------------------------------------------------------------
// What a hand does in the game

pub use config::controls::{CONTROLS, Control, Does};
/// In a menu these do the same whatever is set, so that nobody can lock themselves out: Enter and Space confirm, Escape and Backspace go back, the arrows go
/// about, Q and E go to the pages beside, F1 does what triangle does. (The mouse's buttons and its wheel: `with_keyboard`.)
const IN_MENUS: [(u16, u32); 12] = {
    use button::*;
    [(40, CROSS), (88, CROSS), (44, CROSS), (41, CIRCLE), (42, CIRCLE), (82, UP), (81, DOWN), (80, LEFT), (79, RIGHT), (20, L2), (8, R2), (58, TRIANGLE)]
};
/// Whether the circle confirms in this copy's menus and the cross goes back, as in Japan. The copy's own card says it (`ATTRIBUTE` of its `param.sfo`: with 2 it is the cross), and the game
/// has it out of its `playgo.pgm` (0x15d480). All its menus go by that word, and two of the signs in its texts.
fn turned() -> bool {
    const CARD: u32 = 0xe171a8;
    // SAFETY: the engine's word for it, once there is an engine. (Before it has read the card there is no menu.)
    host::base() != 0 && unsafe { *(host::at(CARD) as *const u32) } & 2 == 0
}
/// The button that confirms in menus, and the one that goes back.
pub fn confirm() -> u32 {
    if turned() { button::CIRCLE } else { button::CROSS }
}
pub fn back() -> u32 {
    if turned() { button::CROSS } else { button::CIRCLE }
}
/// The keys of menus and what they press in this copy's.
fn in_menus() -> impl Iterator<Item = (u16, u32)> {
    let as_here = |b| match b {
        button::CROSS => confirm(),
        button::CIRCLE => back(),
        b => b,
    };
    IN_MENUS.iter().map(move |(k, b)| (*k, as_here(*b)))
}
/// What the player had in hand last.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Hand {
    Keys,
    PlayStation,
    Xbox,
}
/// (3: nothing yet. Then a controller that is connected counts, else the keyboard.)
static IN_HAND: AtomicU32 = AtomicU32::new(3);
pub fn hand() -> Hand {
    match IN_HAND.load(Relaxed) {
        1 => Hand::Keys,
        2 => Hand::Xbox,
        3 if !BY_SCRIPT.load(Relaxed) => Hand::Keys,
        // (Lists of steps press the console's own buttons.)
        _ => Hand::PlayStation,
    }
}
/// Buttons of the console's that count as pressed for one look each, one after another, with a look between them where nothing is (a click on their sign; the
/// way to a row). Only the last one is heard.
static TAPS: Mutex<(std::collections::VecDeque<u32>, bool)> = Mutex::new((std::collections::VecDeque::new(), false));
pub fn tap(buttons: &[u32]) {
    TAPS.lock().unwrap().0.extend(buttons);
}
/// Whether some are still to come.
pub fn taps() -> bool {
    !TAPS.lock().unwrap().0.is_empty()
}
fn and_taps(mut s: Held) -> Held {
    if s.buttons & (button::UP | button::DOWN) != 0 || s.sticks[1].abs() > 0.55 {
        crate::pointer::let_go();
    }
    let mut t = TAPS.lock().unwrap();
    let b = if t.1 { None } else { t.0.pop_front() };
    if b.is_some() || t.1 {
        crate::sounds::QUIET.store(!t.0.is_empty(), Relaxed);
    }
    t.1 = b.is_some();
    let b = b.unwrap_or(0);
    s.buttons |= b;
    // (The game reads how far the triggers are in, menus too.)
    for (i, bit) in [button::L2, button::R2].into_iter().enumerate() {
        if b & bit != 0 {
            s.triggers[i] = 1.0;
        }
    }
    s
}
/// Whose signs are shown: what is in hand, or what the player wants always.
static SIGNS: AtomicU32 = AtomicU32::new(0);
pub fn show_always(whose: &str) {
    SIGNS.store(match whose { "keyboard" => 1, "xbox" => 2, "playstation" => 3, _ => 0 }, Relaxed);
    name_buttons();
}
/// The controller used last: 4 and 5 for the PS4's and the PS5's, else 0.
static KIND: AtomicU8 = AtomicU8::new(0);
/// On the page of the controls its buttons have the names of those whose signs are shown.
fn name_buttons() {
    let kind = KIND.load(Relaxed);
    config::caps::CONTROLLER.store(match SIGNS.load(Relaxed) { 2 => 0, 3 if kind == 0 => 5, _ => kind }, Relaxed);
}
pub fn shown() -> Hand {
    match SIGNS.load(Relaxed) {
        1 => Hand::Keys,
        2 => Hand::Xbox,
        3 => Hand::PlayStation,
        _ => hand(),
    }
}
/// A choice of the story's stands on the screen (`menus::choosing`): one answer to the left, for L2, one to the right, for R2.
pub static CHOOSING: AtomicBool = AtomicBool::new(false);
/// Who aims with the mouse's right button and fires with its left one has those two crossed there: so they change places while it stands, and the left answer is the left button's.
fn crossed(b: u32, l: &Layout, choosing: bool) -> u32 {
    let on = |b: u32, m: u8| CONTROLS.iter().zip(&l.keys).any(|(c, k)| c.does == Does::Button(b) && k.iter().any(|k| k.input == keys::Input::Mouse(m)));
    match b {
        button::L2 | button::R2 if choosing && on(button::L2, 2) && on(button::R2, 1) => button::L2 ^ button::R2 ^ b,
        _ => b,
    }
}
/// The key that presses one of the console's buttons, as it is written on its cap: in menus theirs, else the first of the player's own.
pub fn key_for(b: u32, menu: bool) -> Option<String> {
    if menu && let Some(m) = in_menus().find(|m| m.1 == b) {
        return Some(cap(&keys::Bound { with: 0, input: keys::Input::Key(m.0) }));
    }
    let l = layout();
    let b = crossed(b, &l, CHOOSING.load(Relaxed));
    let n = CONTROLS.iter().position(|c| c.does == Does::Button(b))?;
    Some(l.keys[n].first().map_or("-".into(), cap))
}
/// The four keys for moving, on one cap.
pub fn moving() -> String {
    let l = layout();
    let one = |n: usize| l.keys[n].first().map(cap).unwrap_or_default();
    // (Forward, left, back, right: as they lie under the hand.)
    let four = [0, 2, 1, 3].map(one);
    if four.iter().all(|k| k.chars().count() == 1) { four.concat() } else { config::texts::say("Move").into() }
}
/// A page of the settings waits for a key, or for a controller's button: the next one is its, and nobody else hears it.
#[derive(Clone, PartialEq, Debug)]
enum Catch {
    Off,
    Key,
    Pad,
    /// Its name, as the settings have it; nothing: Escape, which sets nothing.
    Got(String),
}
static CATCH: Mutex<Catch> = Mutex::new(Catch::Off);
/// Waits for one (`pad`: a controller's), or no longer.
pub fn catch(pad: Option<bool>) {
    *CATCH.lock().unwrap() = match pad {
        None => Catch::Off,
        Some(false) => Catch::Key,
        Some(true) => Catch::Pad,
    };
}
/// What was pressed, once.
pub fn caught() -> Option<String> {
    let mut c = CATCH.lock().unwrap();
    match std::mem::replace(&mut *c, Catch::Off) {
        Catch::Got(n) => Some(n),
        other => {
            *c = other;
            None
        }
    }
}
/// One was pressed: whether somebody waited for it.
fn waited(pad: bool, name: impl FnOnce() -> Option<String>) -> bool {
    let mut c = CATCH.lock().unwrap();
    if *c != if pad { Catch::Pad } else { Catch::Key } {
        return false;
    }
    if let Some(n) = name() {
        *c = Catch::Got(n);
    }
    true
}

/// The settings of all this, as they are now.
struct Layout {
    keys: Vec<Vec<Bound>>,
    /// What each of a controller's buttons does (by its number in `keys::PAD`): the console's buttons it presses.
    pad: [u32; keys::PAD.len()],
}
static LAYOUT: RwLock<Option<(u32, Arc<Layout>)>> = RwLock::new(None);
fn layout() -> Arc<Layout> {
    let s = crate::settings::get();
    let changes = s.changes();
    if let Some((of, l)) = LAYOUT.read().unwrap().as_ref()
        && *of == changes
    {
        return l.clone();
    }
    let l = Arc::new(Layout::of(|c| s.get(&format!("keys.{}", c.name)), |c| s.get(&format!("controller.{}", c.name))));
    *LAYOUT.write().unwrap() = Some((changes, l.clone()));
    l
}
impl Layout {
    fn of(keys: impl Fn(&Control) -> String, pad: impl Fn(&Control) -> String) -> Layout {
        let mut l = Layout { keys: CONTROLS.iter().map(|c| keys::bound(&keys(c)).unwrap_or_default()).collect(), pad: [0; keys::PAD.len()] };
        for c in CONTROLS.iter().filter(|c| !c.pad.is_empty()) {
            if let Does::Button(bit) = c.does {
                keys::pad(&pad(c)).unwrap_or_default().into_iter().for_each(|b| l.pad[b as usize] |= bit);
            }
        }
        l
    }
}

// ---------------------------------------------------------------------------
// Keyboard and mouse

/// As the window tells them; in test runs as scripts press them.
static PRESSED: Mutex<keys::Held> = Mutex::new(keys::Held::NOTHING);
/// Whether a menu was open at the last look, and the keys held when that changed: they count again once they have been let go. (Escape, which opened
/// a menu, is not to close it at once.)
static MENU: Mutex<(bool, Vec<u16>)> = Mutex::new((false, Vec::new()));
/// A key went down or up, by its place (USB's number, as SDL tells it).
pub fn key(place: u32, down: bool) {
    let name = || match place {
        41 => Some(String::new()),
        225 | 229 => Some("Shift".into()),
        224 | 228 => Some("Ctrl".into()),
        226 | 230 => Some("Alt".into()),
        _ => keys::key_name(place as u16),
    };
    if down {
        IN_HAND.store(1, Relaxed);
    }
    // (Escape sets nothing, also where a controller's button is waited for.)
    if down && (waited(false, name) || place == 41 && waited(true, || Some(String::new()))) {
        return;
    }
    PRESSED.lock().unwrap().key(place as u16, down);
}
/// A button of the mouse went down or up, as SDL numbers them (1 left, 2 middle, 3 right, 4 and 5 at the side).
pub fn mouse_button(number: u8, down: bool) {
    let number = match number { 2 => 3, 3 => 2, n => n };
    if down {
        IN_HAND.store(1, Relaxed);
    }
    if down && waited(false, || Some(format!("Mouse{number}"))) {
        return;
    }
    // (On a page of the settings, and on the sign that opens them, the left one is the pointer's.)
    if number == 1 && crate::pages::click(down) {
        return;
    }
    // (In the game's own menus too; let go it is wherever it went down.)
    if number == 1 && (crate::menus::open() || !down) {
        crate::pointer::click(down);
        if down {
            return;
        }
    }
    PRESSED.lock().unwrap().button(number, down);
}
/// The wheel was turned, by so many notches (up is more).
pub fn wheel(by: f32) {
    IN_HAND.store(1, Relaxed);
    if waited(false, || Some(if by > 0.0 { "WheelUp" } else { "WheelDown" }.into())) {
        return;
    }
    if crate::pages::open() {
        return crate::pages::wheel(by);
    }
    if crate::pointer::scrolls() {
        return crate::pointer::wheel(by);
    }
    PRESSED.lock().unwrap().wheel(by > 0.0);
}
/// The window lost the keyboard: nothing stays held.
pub fn let_all_go() {
    *PRESSED.lock().unwrap() = keys::Held::NOTHING;
}
/// The keyboard and the mouse's buttons, added to what a controller holds (or to nothing).
fn with_keyboard(mut h: Held, look: &Look, layout: &Layout, menu: bool, choosing: bool) -> Held {
    // (In a menu the mouse points: its buttons do what is under it, the wheel goes up and down.)
    let mouse = |b: &Bound| matches!(b.input, keys::Input::Mouse(_) | keys::Input::Wheel(_));
    let pressed = look.pressed(&layout.keys);
    let (mut x, mut y) = (0i8, 0i8);
    for (n, c) in CONTROLS.iter().enumerate().filter(|(n, _)| pressed >> n & 1 != 0) {
        // (In a menu its own keys go first: Escape is back there, not another pause.)
        if menu && layout.keys[n].iter().any(|b| look.has(b.input) && (mouse(b) || matches!(b.input, keys::Input::Key(k) if IN_MENUS.iter().any(|m| m.0 == k)))) {
            continue;
        }
        match c.does {
            Does::Button(bit) => h.buttons |= crossed(bit, layout, choosing),
            Does::Stick(a, b) => (x, y) = (x + a, y + b),
        }
    }
    if menu {
        in_menus().filter(|(k, _)| look.has(keys::Input::Key(*k))).for_each(|(_, bit)| h.buttons |= bit);
        // (The left one clicks: `mouse_button`.)
        if look.has(keys::Input::Mouse(2)) {
            h.buttons |= back();
        }
        for (up, bit) in [(true, button::UP), (false, button::DOWN)] {
            if look.has(keys::Input::Wheel(up)) {
                h.buttons |= bit;
            }
        }
    }
    // (The triggers go all the way with their buttons: the game reads how far they are in.)
    for (i, bit) in [button::L2, button::R2].into_iter().enumerate() {
        if h.buttons & bit != 0 && h.triggers[i] == 0.0 {
            h.triggers[i] = 1.0;
        }
    }
    let (x, y) = (x.signum(), y.signum());
    if x != 0 || y != 0 {
        // (Diagonals as far as the stick goes in one direction, as a controller's stick reaches its rim.)
        let n = if x != 0 && y != 0 { std::f32::consts::FRAC_1_SQRT_2 } else { 1.0 };
        (h.sticks[0], h.sticks[1]) = (x as f32 * n, y as f32 * n);
    }
    h
}
/// The same for what is held now.
fn and_keyboard(h: Held) -> Held {
    let mut look = PRESSED.lock().unwrap().look();
    let menu = crate::menus::keys();
    {
        let mut m = MENU.lock().unwrap();
        if m.0 != menu {
            *m = (menu, IN_MENUS.iter().map(|k| k.0).filter(|k| look.has(keys::Input::Key(*k))).collect());
        }
        m.1.retain(|k| look.has(keys::Input::Key(*k)));
        m.1.iter().for_each(|k| look.without(*k));
    }
    with_keyboard(h, &look, &layout(), menu, CHOOSING.load(Relaxed))
}

// ---------------------------------------------------------------------------
// Controllers

/// The controllers that are there. The one used last plays.
struct Pads {
    all: Vec<(Pad, Turned)>,
    /// Which one that is.
    last: u32,
    /// Buttons that went down since the game last looked: which controller, which bit.
    new: Vec<(u32, u8)>,
    /// What the game told the controller: motors, light.
    motors: [u8; 2],
    light: Option<[u8; 3]>,
}
static PADS: Mutex<Pads> = Mutex::new(Pads { all: Vec::new(), last: 0, new: Vec::new(), motors: [0; 2], light: None });

/// How a controller is held, worked out of how fast it turns, kept upright by the earth's pull.
struct Turned {
    is: [f32; 4],
    at: Instant,
}
impl Turned {
    fn new() -> Turned {
        Turned { is: Held::NOTHING.turned, at: Instant::now() }
    }
    /// `turning`: radians a second round its own axes; `pulled`: in g.
    fn on(&mut self, turning: [f32; 3], pulled: [f32; 3], seconds: f32) {
        let [x, y, z, w] = self.is;
        // Which way is up for the controller by now, and by what pulls at it; what lies between is a slow turn back.
        let up = [2.0 * (x * y + w * z), w * w - x * x + y * y - z * z, 2.0 * (y * z - w * x)];
        let n = pulled.iter().map(|v| v * v).sum::<f32>().sqrt();
        let mut t = turning;
        // (Only while little else pulls than the earth.)
        if (0.7..1.3).contains(&n) {
            let p = pulled.map(|v| v / n);
            let to = [p[1] * up[2] - p[2] * up[1], p[2] * up[0] - p[0] * up[2], p[0] * up[1] - p[1] * up[0]];
            (0..3).for_each(|i| t[i] += to[i]);
        }
        let h = 0.5 * seconds.min(0.1);
        let q = [x + h * (w * t[0] + y * t[2] - z * t[1]), y + h * (w * t[1] + z * t[0] - x * t[2]), z + h * (w * t[2] + x * t[1] - y * t[0]), w - h * (x * t[0] + y * t[1] + z * t[2])];
        let n = q.iter().map(|v| v * v).sum::<f32>().sqrt().max(1e-6);
        self.is = q.map(|v| v / n);
    }
}

/// A controller came or went, or a button of one went down.
pub fn device(e: &window::Event) {
    match *e {
        window::Event::PadCame(id) => match Pad::open(id) {
            Ok(p) => {
                say!("controller {id}: {} ({:?})", p.name, p.kind);
                let mut l = PADS.lock().unwrap();
                if let Some(c) = l.light {
                    p.light(c);
                }
                l.last = id;
                l.all.push((p, Turned::new()));
            }
            Err(e) => say!("controller {id} can't be used: {e}"),
        },
        window::Event::PadWent(id) => {
            say!("controller {id} is gone");
            let mut l = PADS.lock().unwrap();
            l.all.retain(|p| p.0.id != id);
            l.new.retain(|n| n.0 != id);
        }
        window::Event::PadButton { button, .. } if waited(true, || keys::PAD.get(button as usize).map(|n| n.to_string())) => {}
        window::Event::PadButton { pad, button } if (button as u32) < BUTTONS => PADS.lock().unwrap().new.push((pad, button)),
        _ => {}
    }
}
/// What the controller holds that the player has in hand, and whether it feels how it is held.
fn controller() -> (Held, bool) {
    window::pads::read();
    let mut l = PADS.lock().unwrap();
    let new = std::mem::take(&mut l.new);
    let last = l.last;
    let mut stands: Vec<(u32, Stand, [f32; 4])> = Vec::new();
    for (p, turned) in &mut l.all {
        let mut s = p.stand();
        // (Pressed and let go since the last look: held for this one.)
        new.iter().filter(|n| n.0 == p.id).for_each(|n| s.buttons |= 1 << n.1);
        let now = Instant::now();
        if let (Some(t), Some(a)) = (s.turning, s.pushed) {
            turned.on(t, a.map(|v| v / 9.806_65), (now - turned.at).as_secs_f32());
        }
        turned.at = now;
        stands.push((p.id, s, turned.is));
    }
    let used = |s: &Stand| s.buttons != 0 || s.fingers[0].is_some() || s.axes.iter().any(|a| (*a as i32).abs() > 12_000);
    if let Some((id, ..)) = stands.iter().find(|(id, s, _)| *id != last && used(s)).filter(|_| !stands.iter().any(|(id, s, _)| *id == last && used(s))) {
        l.last = *id;
    }
    if stands.iter().any(|(_, s, _)| used(s)) || IN_HAND.load(Relaxed) == 3 && !stands.is_empty() {
        let kind = l.all.iter().find(|p| p.0.id == l.last).or(l.all.first()).map(|p| p.0.kind);
        let whose = match kind {
            Some(window::pads::Kind::Ps4) => 4,
            Some(window::pads::Kind::Ps5) => 5,
            _ => 0,
        };
        IN_HAND.store(if whose != 0 { 0 } else { 2 }, Relaxed);
        KIND.store(whose, Relaxed);
        name_buttons();
    }
    // (A trigger far in counts as pressed for whoever waits for a button.)
    if let Some(n) = stands.iter().find_map(|(_, s, _)| [4, 5].into_iter().find(|a| s.axes[*a] > 20_000)) {
        waited(true, || Some(keys::PAD[BUTTONS as usize + n - 4].into()));
    }
    let Some((_, s, turned)) = stands.iter().find(|s| s.0 == l.last).or(stands.first()) else { return (Held::NOTHING, false) };
    (Held { turned: *turned, ..from_sdl(s, &layout()) }, s.turning.is_some() && s.pushed.is_some())
}
fn from_sdl(s: &Stand, layout: &Layout) -> Held {
    let mut buttons = (0..BUTTONS as usize).filter(|b| s.buttons >> b & 1 != 0).fold(0, |a, b| a | layout.pad[b]);
    // (A trigger clicks a little way in. The game reads how far its triggers are in: a trigger that does what one of those does hands that on, a button
    // that does presses it all the way.)
    let mut triggers = [button::L2, button::R2].map(|bit| if buttons & bit != 0 { 1.0f32 } else { 0.0 });
    for (n, far) in [s.axes[4], s.axes[5]].map(|v| v.max(0) as f32 / 32767.0).into_iter().enumerate() {
        let does = layout.pad[BUTTONS as usize + n];
        for (i, bit) in [button::L2, button::R2].into_iter().enumerate() {
            if does & bit != 0 {
                triggers[i] = triggers[i].max(far);
            }
        }
        if far > 0.12 {
            buttons |= does;
        }
    }
    let fingers = std::array::from_fn(|i| s.fingers[i].map(|(x, y)| (i as u8 + 1, x, y)));
    Held {
        buttons,
        sticks: std::array::from_fn(|i| (s.axes[i] as f32 / 32767.0).max(-1.0)),
        triggers,
        fingers,
        turned: Held::NOTHING.turned,
        pulled: s.pushed.map_or(Held::NOTHING.pulled, |p| p.map(|v| v / 9.806_65)),
        turning: s.turning.unwrap_or_default(),
    }
}

const WIDTH: f32 = 1920.0;
const HEIGHT: f32 = 942.0;

/// The system's description of a controller's state.
#[repr(C)]
struct State {
    buttons: u32,
    sticks: [u8; 4],
    triggers: [u8; 2],
    _a: [u8; 2],
    turned: [f32; 4],
    pulled: [f32; 3],
    turning: [f32; 3],
    fingers: u8,
    _b: [u8; 7],
    finger: [Finger; 2],
    there: u8,
    _c: [u8; 3],
    time: u64,
    _more: [u8; 16],
    /// Goes up each time one is plugged in.
    times: u8,
    _d: [u8; 2],
    _e: [u8; 13],
}
#[repr(C)]
#[derive(Clone, Copy)]
struct Finger {
    x: u16,
    y: u16,
    number: u8,
    _a: [u8; 3],
}
const _: () = assert!(std::mem::offset_of!(State, there) == 0x4c && std::mem::offset_of!(State, times) == 0x68 && size_of::<State>() == 0x78);

/// How far each stick has to go before it counts, left and right, in hundredths of its way: the player's choice.
static DEAD: [AtomicU8; 2] = [AtomicU8::new(OWN[0].0), AtomicU8::new(OWN[1].0)];
/// The game's own, as the player reads it and as it is. What goes by the left one begins at the 13 of 127 that the PS4's controller says (0x24b010). The camera takes the right one past that
/// (0x24d740) and has a place of its own to begin at, 0.13 in all its rigs (+0x248 and +0x258 of what 0x14ddd0 works with).
const OWN: [(u8, f32); 2] = [(10, 13.0 / 127.0), (13, 0.13)];
/// Off is this much: what a stick at rest says is 128, half a step beside the middle.
const REST: f32 = 0.01;
/// The player's choice, in hundredths.
pub fn dead_zones(hundredths: [u32; 2]) {
    (0..2).for_each(|i| DEAD[i].store(hundredths[i].min(90) as u8, Relaxed));
}
/// A stick (0 the left, 1 the right) from the edge of what counts for nothing on: how far past it, of 1.
fn past(far: f32, which: usize) -> Option<f32> {
    let dead = (DEAD[which].load(Relaxed) as f32 / 100.0).max(REST);
    (far > dead).then(|| (far - dead) / (1.0 - dead))
}
/// The same as a place, for what the port does with a stick itself.
pub fn past_dead(x: f32, y: f32, which: usize) -> [f32; 2] {
    let far = x.hypot(y);
    past(far, which).map_or([0.0; 2], |p| [x, y].map(|v| v / far * p))
}
/// And as the game is told it. It keeps its own dead zones, and the stick's way is laid out anew around them: where the player's ends, the game's does. With the game's own nothing is touched.
fn told(x: f32, y: f32, which: usize) -> [f32; 2] {
    let ((own, begins), far) = (OWN[which], x.hypot(y));
    if DEAD[which].load(Relaxed) == own {
        return [x, y];
    }
    past(far, which).map_or([0.0; 2], |p| [x, y].map(|v| v / far * (begins + p * (1.0 - begins))))
}

/// And of the controller itself.
#[repr(C)]
struct About {
    /// Touchpad: dots a millimetre, size.
    density: f32,
    size: [u16; 2],
    /// How far the sticks' middle may be off.
    dead: [u8; 2],
    /// 0: one that is bound to the console, 1: one over the network.
    how: u8,
    times: u8,
    there: u8,
    _a: [u8; 3],
    kind: i32,
    _b: [u8; 8],
}

// SAFETY, for all of these: the game's own places.
for_game! {
    fn fine() -> i32 {
        0
    }
    fn open() -> i32 {
        1
    }
    fn read(_pad: i32, to: *mut State) -> i32 {
        // (Scripts turn their controller themselves, unless one has given it out of the hand: `hand on`.)
        READS.fetch_add(1, Relaxed);
        let (h, feels) = if BY_SCRIPT.load(Relaxed) { (*HELD.lock().unwrap(), !BY_HAND.load(Relaxed)) } else { controller() };
        let mut h = and_keyboard(h);
        if !feels {
            crate::hand::hold(&mut h);
        }
        let mut h = and_taps(h);
        crate::hand::thumb(&mut h, !feels);
        let h = crate::pages::hands(h);
        let stick = |v: f32| ((v.clamp(-1.0, 1.0) * 127.5) + 127.5).round() as u8;
        let trigger = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        let mut finger = [Finger { x: 0, y: 0, number: 0, _a: [0; 3] }; 2];
        let mut n = 0;
        for (number, x, y) in h.fingers.into_iter().flatten() {
            finger[n] = Finger { x: (x.clamp(0.0, 1.0) * (WIDTH - 1.0)) as u16, y: (y.clamp(0.0, 1.0) * (HEIGHT - 1.0)) as u16, number, _a: [0; 3] };
            n += 1;
        }
        // (Nothing held is the middle, which is 128 and not 127.5.)
        let [lx, ly, rx, ry] = h.sticks;
        let ([lx, ly], [rx, ry]) = (told(lx, ly, 0), told(rx, ry, 1));
        let sticks = [lx, ly, rx, ry].map(|v| if v == 0.0 { 128 } else { stick(v) });
        let s = State {
            buttons: h.buttons,
            sticks,
            triggers: h.triggers.map(trigger),
            _a: [0; 2],
            turned: h.turned,
            pulled: h.pulled,
            turning: h.turning,
            fingers: n as u8,
            _b: [0; 7],
            finger,
            there: 1,
            _c: [0; 3],
            time: clib::time::running().as_micros() as u64,
            _more: [0; 16],
            times: 1,
            _d: [0; 2],
            _e: [0; 13],
        };
        unsafe { to.write(s) };
        0
    }
    fn about(_pad: i32, to: *mut About) -> i32 {
        unsafe { to.write(About { density: 44.86, size: [WIDTH as u16, HEIGHT as u16], dead: [13, 13], how: 0, times: 1, there: 1, _a: [0; 3], kind: 0, _b: [0; 8] }) };
        0
    }
}
for_game! {
    /// The large motor and the small one.
    fn vibrates(_pad: i32, how: *const [u8; 2]) -> i32 {
        let how = unsafe { *how };
        let mut l = PADS.lock().unwrap();
        // (The game says it again and again; the motors go on for a while by themselves.)
        if how != [0; 2] || l.motors != [0; 2] {
            l.motors = how;
            if let Some((p, _)) = l.all.iter().find(|p| p.0.id == l.last) {
                p.rumble(how[0], how[1]);
            }
        }
        0
    }
    fn lights(_pad: i32, color: *const [u8; 4]) -> i32 {
        let [r, g, b, _] = unsafe { *color };
        let mut l = PADS.lock().unwrap();
        if l.light != Some([r, g, b]) {
            l.light = Some([r, g, b]);
            l.all.iter().for_each(|p| p.0.light([r, g, b]));
        }
        0
    }
}
crate::system! {
    scePadInit = fine as *const () as usize,
    scePadOpen = open as *const () as usize,
    scePadClose = fine as *const () as usize,
    scePadReadState = read as *const () as usize,
    scePadGetControllerInformation = about as *const () as usize,
    scePadSetVibration = vibrates as *const () as usize,
    scePadSetLightBar = lights as *const () as usize,
}

#[cfg(test)]
mod tests {
    use super::*;
    fn as_it_comes() -> Layout {
        Layout::of(|c| c.keys.into(), |c| c.pad.into())
    }
    fn look(keys: &[u16], mouse: &[u8]) -> Look {
        let mut h = keys::Held::NOTHING;
        keys.iter().for_each(|k| h.key(*k, true));
        mouse.iter().for_each(|b| h.button(*b, true));
        h.look()
    }
    #[test]
    fn a_stick_that_hardly_moves_counts_for_nothing() {
        // (As the game has it: handed on as it is.)
        for (x, y) in [(0.03, 0.0), (0.2, -0.5), (1.0, 1.0)] {
            assert_eq!([told(x, y, 0), told(x, y, 1)], [[x, y]; 2]);
        }
        dead_zones([20, 30]);
        assert_eq!([told(0.14, 0.14, 0), told(0.2, -0.2, 1), past_dead(0.2, -0.2, 1)], [[0.0; 2]; 3]);
        // (Where the player's ends the game's does, and all the way is all the way.)
        for (which, dead) in [(0, 0.2), (1, 0.3)] {
            let (begins, [x, y]) = (OWN[which].1, told(dead + 0.001, 0.0, which));
            assert!(x > begins && x < begins + 0.002 && y == 0.0);
            assert!((told(0.0, -1.0, which)[1] + 1.0).abs() < 1e-6 && (past_dead(0.0, -1.0, which)[1] + 1.0).abs() < 1e-6);
            let x = past_dead(dead + 0.001, 0.0, which)[0];
            assert!(x > 0.0 && x < 0.002);
        }
        // (Off: what a stick at rest says still counts for nothing, the lightest push begins where the game does.)
        dead_zones([0, 0]);
        for which in 0..2 {
            assert_eq!([told(0.5 / 127.5, -0.5 / 127.5, which), told(0.0, 0.0, which)], [[0.0; 2]; 2]);
            assert!(told(0.02, 0.0, which)[0] > OWN[which].1);
        }
        dead_zones(OWN.map(|o| o.0 as u32));
    }

    #[test]
    fn keys_and_mouse_buttons_press_the_controllers_buttons() {
        let l = as_it_comes();
        let with = |k: &[u16], m: &[u8]| with_keyboard(Held::NOTHING, &look(k, m), &l, false, false);
        let h = with(&[44, 26, 7], &[2]);
        assert_eq!((h.buttons, h.triggers), (button::CROSS | button::L2, [1.0, 0.0]));
        // (W and D: up and right, as far as the stick reaches its rim.)
        assert!((h.sticks[0] - 0.7071).abs() < 1e-3 && (h.sticks[1] + 0.7071).abs() < 1e-3);
        let h = with(&[22], &[1]);
        assert_eq!((h.buttons, h.triggers, h.sticks[1]), (button::R2, [0.0, 1.0], 1.0));
        assert_eq!((with(&[], &[]).buttons, with(&[], &[]).sticks), (0, [0.0; 4]));
        // Running and shooting with the left hand's Shift held.
        assert_eq!(with(&[225, 26], &[1]).buttons, button::CIRCLE | button::R2);
        // Before a choice the left button is the left answer's; not for who has nothing of the kind on the mouse.
        let one = |l: &Layout, k: &[u16], m: &[u8]| { let h = with_keyboard(Held::NOTHING, &look(k, m), l, false, true); (h.buttons, h.triggers) };
        assert_eq!([one(&l, &[], &[1]), one(&l, &[], &[2])], [(button::L2, [1.0, 0.0]), (button::R2, [0.0, 1.0])]);
        let other = Layout::of(|c| match c.does { Does::Button(button::L2) => "K".into(), _ => c.keys.into() }, |c| c.pad.into());
        assert_eq!(one(&other, &[14], &[]).0, button::L2);
        assert_eq!(one(&other, &[], &[1]).0, button::R2);
    }
    #[test]
    fn menus_have_keys_of_their_own() {
        let l = as_it_comes();
        let press = |k: u16, menu: bool| with_keyboard(Held::NOTHING, &look(&[k], &[]), &l, menu, false).buttons;
        // Enter confirms, Escape goes back; in play Escape pauses and Enter does nothing.
        assert_eq!((press(40, true), press(41, true), press(42, true)), (button::CROSS, button::CIRCLE, button::CIRCLE));
        assert_eq!((press(40, false), press(41, false), press(42, false)), (0, button::OPTIONS, 0));
        assert_eq!((press(82, true), press(81, true), press(44, true)), (button::UP, button::DOWN, button::CROSS));
    }
    #[test]
    fn a_controllers_buttons_do_what_they_did() {
        use button::*;
        // (In SDL's order: the console's own buttons at the same places, the touchpad also on Back.)
        let was = [CROSS, CIRCLE, SQUARE, TRIANGLE, TOUCHPAD, 0, OPTIONS, L3, R3, L1, R1, UP, DOWN, LEFT, RIGHT, 0, 0, 0, 0, 0, TOUCHPAD, L2, R2];
        assert_eq!(as_it_comes().pad, was);
        assert!(CONTROLS.iter().all(|c| CONTROLS.iter().filter(|o| o.name == c.name).count() == 1));
        // The left button as a trigger: all the way in; a trigger as a button: a little way in is enough.
        let mut l = as_it_comes();
        (l.pad[9], l.pad[21]) = (L2, L1);
        let mut s = Stand { buttons: 1 << 9, ..Default::default() };
        let h = from_sdl(&s, &l);
        assert_eq!((h.buttons, h.triggers), (L2, [1.0, 0.0]));
        (s.buttons, s.axes[4], s.axes[5]) = (0, 8000, 32767);
        let h = from_sdl(&s, &l);
        assert_eq!((h.buttons, h.triggers), (L1 | R2, [0.0, 1.0]));
    }
    #[test]
    fn a_controller_that_is_turned_knows_how_it_is_held() {
        // A quarter turn to the left about the axis up, in a second; the earth pulls along it all the while.
        let mut t = Turned::new();
        (0..100).for_each(|_| t.on([0.0, std::f32::consts::FRAC_PI_2, 0.0], [0.0, 1.0, 0.0], 0.01));
        let half = std::f32::consts::FRAC_1_SQRT_2;
        assert!((t.is[1] - half).abs() < 1e-2 && (t.is[3] - half).abs() < 1e-2, "{:?}", t.is);
        // Laid on its side without a turn being told: found by the pull alone, after a while.
        let mut t = Turned::new();
        (0..2000).for_each(|_| t.on([0.0; 3], [1.0, 0.0, 0.0], 0.01));
        let [x, y, z, w] = t.is;
        let up = [2.0 * (x * y + w * z), w * w - x * x + y * y - z * z, 2.0 * (y * z - w * x)];
        assert!((up[0] - 1.0).abs() < 0.02, "{up:?}");
    }
}
