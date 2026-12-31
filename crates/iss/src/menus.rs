//! The game's menus, as far as the port has to know of them.
//!
//! A menu (class 0x2b) is worked once a frame (0x27f060) while it is on top: its items at +0x5d8 (an id and the thing, 16 bytes each), how many +0x5e0; its
//! actions at +0x5f0 (0x18 bytes each: a kind, 0 goes to an item; the buttons; from which item; to which), how many +0x5f8; the id in focus +0x608 (set by
//! 0x27e4d0); the controller +0x5c0. What menus and the HUD show are things with shapes, drawn by 0x561810 out of a view's list.
//!
//! **The mouse's pointer**: what a frame draws of each thing is noted with the rectangle it takes on the screen. Before the engine works its menu, the item
//! under the pointer gets the focus, as if one had gone there with the stick; a click on it is the button that confirms, the right button goes back
//! (`button`, for `pads`).

use crate::hand::Wants;
use host::{for_game, ours, theirs};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::{LazyLock, Mutex};

mod at {
    /// The menu on top (nought: none is open). (0x27d890 opens one.)
    pub const TOP: u32 = 0x1d1f800;
    pub const ITEMS: usize = 0x5d8;
    pub const COUNT: usize = 0x5e0;
    pub const FOCUS: usize = 0x608;
    /// The sound of going to another item; no buttons are taken while this is above 0.
    pub const SOUND: usize = 0x638;
    pub const HELD_BACK: usize = 0x648;
    /// Of a thing: what it hangs on; what describes it (the hash of its name at +0x18).
    pub const ON: usize = 0x38;
    pub const GOES_WITH: usize = 0xf0;
    pub const ABOUT: usize = 0x28;
    pub const STRENGTH: usize = 0x4fc;
    pub const PARTS: usize = 0x2f8;
    /// Its joints (64 bytes each, the first its own place), how many; what it is pegged to; that it stands in the world.
    pub const JOINTS: usize = 0x288;
    pub const HOW_MANY: usize = 0x290;
    pub const PEGS: usize = 0x4f4;
    pub const IN_WORLD: usize = 0x586;
    /// The engine's object that has all others; its lists by class.
    pub const OBJECTS: u32 = 0x7f111e0;
    pub const BY_CLASS: usize = 0x18058;
    pub const NEXT: usize = 0x88;
    /// The function that says of a part that it is a text.
    pub const IS_TEXT: u32 = 0x2db8d0;
    /// Of a step that draws: which of the kinds of passes it is for (0x22: the menus and the HUD on the screen), how it places things.
    pub const PASS: usize = 0x110;
    /// How much larger everything's numbers are read (as good as 1).
    pub const LARGER: u32 = 0xda0850;
    /// Of a view: the shapes to draw (0x80 bytes each), and in which order.
    pub const SHAPES: usize = 0x4db8;
    pub const ORDER: usize = 0x4dc0;
}
fn get<T: Copy>(at: usize) -> T {
    // SAFETY: a field of an object of the engine's, or a word of its data.
    unsafe { (at as *const T).read_unaligned() }
}

/// The menu on top (nought: none is open).
pub fn top() -> usize {
    if host::base() == 0 { 0 } else { get(host::at(at::TOP)) }
}
/// Names of the engine's menus (its hashes): the list of options, the title's menu.
pub const PAUSE: u64 = 0x0db7_e58f_9dc7_b9e7;
/// (The pause menu's and the title's.)
const OPTIONS: [u64; 2] = [0xafd2_9c6e_627d_f6f4, 0x98ab_50b6_f86c_b2e9];
pub fn is_options(name: u64) -> bool {
    OPTIONS.contains(&name)
}
pub const TITLE: u64 = 0x002c_f6fa_4d5b_ea5b;
/// The name of the menu on top (nought: none is open).
pub fn top_name() -> u64 {
    name_of(top())
}
/// The things of the menus and the HUD of a class. (The engine's lists by class: the first at 16 bytes each, the next object at +0x88. The menus' plainest
/// class is 0x2a, a menu 0x2b, all made from it lie below 0x3b.) For the game's main thread.
pub fn of_class(class: usize) -> impl Iterator<Item = usize> {
    chain(get(host::at(at::OBJECTS) + at::BY_CLASS + class * 16), at::NEXT, 20_000)
}
/// The first object of a class in the engine's lists.
pub fn first_of(class: usize) -> usize {
    get(host::at(at::OBJECTS) + at::BY_CLASS + class * 16)
}
/// One after another from `first` on, each saying at `next` where the one behind it is, until there is none (or `most` were seen).
fn chain(first: usize, next: usize, most: usize) -> impl Iterator<Item = usize> {
    let there = |o: usize| Some(o).filter(|o| *o != 0);
    std::iter::successors(there(first), move |o| there(get(o + next))).take(most)
}
/// Whether a thing is another one or hangs on it, at any depth.
pub fn hangs_on(thing: usize, top: usize) -> bool {
    chain(thing, at::ON, 12).any(|o| o == top)
}
/// The things on `top` with a name.
pub fn things_on(top: usize, name: u64) -> Vec<usize> {
    of_class(0x2a).filter(|o| name_of(*o) == name && hangs_on(*o, top)).collect()
}
pub fn thing_on(top: usize, name: u64) -> Option<usize> {
    things_on(top, name).first().copied()
}
/// The map on the pause menu's page (class 0x39). (The HUD has another one.)
pub fn map_on(top: usize) -> Option<usize> {
    of_class(0x39).find(|o| hangs_on(*o, top))
}
/// Where a thing stands on the screen, in the menus' units.
pub fn place_of(thing: usize) -> [f32; 2] {
    get(thing + 0x190)
}
/// The texts on a thing. (Its parts from +0x2f8 on, the next at +0x40; a text by the function that says its class, 0x8d.)
pub fn texts_of(thing: usize) -> Vec<usize> {
    chain(get(thing + at::PARTS), 0x40, 500).filter(|p| get::<usize>(get::<usize>(*p) + 0x28) == host::at(at::IS_TEXT)).collect()
}
/// Every thing of the menus and the HUD. For the game's main thread.
pub fn each(f: impl FnMut(usize)) {
    CLASSES.flat_map(|c| of_class(c as usize)).for_each(f);
}
/// (By the engine's own table of classes, 0x80 bytes each from 0xce56a0 on: what one is made from, its number, the last of those made from it, at +0x7c its bytes. 0x3b
/// begins another family, 0x500 bytes long: it was among these until 2026-12-24, and what was read behind its end was chance, or nothing at all.)
const CLASSES: std::ops::RangeInclusive<i32> = 0x2a..=0x3a;
/// Every text on them, with its thing.
pub fn each_text(mut f: impl FnMut(usize, usize)) {
    each(|o| texts_of(o).into_iter().for_each(|t| f(o, t)));
}
/// Whether an object is one of those things: by their own function for where they are on the screen.
pub fn is_theirs(o: usize) -> bool {
    get::<usize>(get::<usize>(o) + 0x100) == host::at(0x564cf0)
}
// ---------------------------------------------------------------------------
// Their size, and screens of another shape than the PS4's

/// Half the PS4's width in the menus' units, and half its height.
const PS4: f32 = 960.0;
const HIGH: f32 = 540.0;
/// How large the player has the menus, in hundredths of the game's own size. They are made smaller about the screen's middle, where the engine itself does it for
/// a screen that is too narrow for them (0x564cf0, `hud.rs`), and all that hangs on them goes with them. (This part after First Light, `crates/ifl/src/menus.rs`.)
static SIZE: AtomicU32 = AtomicU32::new(100);
pub fn set_size(hundredths: u32) {
    if SIZE.swap(hundredths, Relaxed) != hundredths {
        crate::hud::again();
    }
}
pub fn size() -> f32 {
    SIZE.load(Relaxed) as f32 / 100.0
}
/// The question a menu asks, the same while playing, the plain menu in scenes.
const QUESTIONS: [u64; 3] = [0x64a7_a2fd_2199_a967, 0xab42_0317_d84a_9337, 0xab44_89d4_c5bb_1324];
/// Whether a thing is one of the menus this counts for. (The title's menu and what the HUD has keep the game's.)
pub fn sized(o: usize) -> bool {
    let name = name_of(o);
    name == PAUSE || is_options(name) || QUESTIONS.contains(&name)
}
/// Whether a thing is one of these menus, or hangs on one.
fn on_a_menu(o: usize) -> bool {
    chain(o, at::ON, 12).take_while(|o| is_theirs(*o)).last().is_some_and(sized)
}
/// How large the menu is that a thing hangs on.
pub fn size_of(o: usize) -> f32 {
    let size = size();
    if size == 1.0 || !on_a_menu(o) { 1.0 } else { size }
}
/// How much farther out something has to be that lies `x` from the middle, in a menu of such a size: what waits beside the PS4's screen keeps its distance from
/// the screen's edge. What is seen on the PS4 stays where it is, and what slides in comes the longer way in the same time.
fn farther(x: f32, half: f32, size: f32) -> f32 {
    ((x.abs() / size - PS4) / PS4).clamp(0.0, 1.0) * (half - PS4 * size).max(0.0) * x.signum()
}
/// By how much something that reaches from `low` to `high`, in a menu of such a size, is made larger: what covers the PS4's screen from edge to edge (`ps4` from
/// the middle) covers this one (`half`), as it does with the menu at the game's own size. (What seems to reach many times as far doesn't.)
fn wider(low: f32, high: f32, ps4: f32, half: f32, size: f32) -> f32 {
    let least = high.min(-low) / size;
    if (ps4 - 1.0..ps4 * 4.0).contains(&least) { (half / least).max(1.0) / size } else { 1.0 }
}
/// How a band is drawn out that begins beyond one side of the PS4's screen and ends on it (what lies behind the signs of buttons at the bottom): to this screen's
/// edge, its other end where it is. What x becomes: so many times itself, and so much more.
fn drawn_out([left, low, right, high]: [f32; 4], half: f32, size: f32) -> Option<[f32; 2]> {
    let edge = (PS4 - 1.0) * size;
    let to = match (left <= -edge, right >= edge) {
        (true, false) => -half,
        (false, true) => half,
        _ => return None,
    };
    let (from, stays) = if to < 0.0 { (left, right) } else { (right, left) };
    let by = (to - stays) / (from - stays);
    (high - low < 90.0 * size && right - left > 200.0 * size && by > 1.0).then_some([by, stays * (1.0 - by)])
}
/// Where the joints of the menus' things were left, by where they are.
static LEFT: LazyLock<Mutex<HashMap<usize, Vec<u32>>>> = LazyLock::new(Default::default);
/// An object has been brought up to date: if it is a menu, what it has waiting beside the screen goes as far out as this screen and this size want it.
fn put_out(o: usize) {
    let half = wide() as f32 * 0.5;
    if (half <= PS4 && size() == 1.0) || !is_theirs(o) || get::<u8>(o + at::IN_WORLD) != 0 || get::<u32>(o + at::PEGS) & 0x3f != 0 {
        return;
    }
    // (What hangs on another of them has gone with that one.)
    let on: usize = get(o + at::ON);
    if on != 0 && is_theirs(on) {
        return;
    }
    let size = size_of(o);
    let (first, count) = (get::<usize>(o + at::JOINTS), get::<i32>(o + at::HOW_MANY).max(1) as usize);
    let mut left = LEFT.lock().unwrap();
    let left = left.entry(first).or_default();
    left.resize(count, f32::NAN.to_bits());
    for i in 1..count {
        // (One that still is where it was left hasn't been worked out anew.)
        let x: f32 = get(first + i * 64 + 48);
        if x.to_bits() != left[i] {
            let to = x + farther(x, half, size);
            // SAFETY: a joint of an object of the engine's, on its main thread.
            unsafe { ((first + i * 64 + 48) as *mut f32).write_unaligned(to) };
            left[i] = to.to_bits();
        }
    }
}
/// The matrices `stretch` has left, by where they stand.
static STRETCHED: LazyLock<Mutex<HashMap<usize, [[f32; 4]; 4]>>> = LazyLock::new(Default::default);
/// Makes a shape as wide as the screen that was made for the PS4's whole width, and one that covers all of it as high, through its matrix in the view's list.
fn stretch(step: usize, [_, view, _, range]: [usize; 4]) {
    let half = wide() as f32 * 0.5;
    if (half <= PS4 && size() == 1.0) || get::<i32>(step + at::PASS) != 0x22 {
        return;
    }
    let larger: f32 = get(host::at(at::LARGER));
    let (shapes, order): (usize, usize) = (get(view + at::SHAPES), get(view + at::ORDER));
    for i in range as u32 as usize..range >> 32 {
        let e = shapes + get::<u16>(order + 8 * i) as usize * 0x80;
        let owner: usize = get(get::<usize>(e + 0x10) + 0x88);
        if owner == 0 || !is_theirs(owner) || get::<u8>(owner + at::IN_WORLD) != 0 {
            continue;
        }
        let head: usize = get(get::<usize>(e + 0x18));
        let mut m: [[f32; 4]; 4] = get(e + 0x40);
        let r = rectangle(get(head + 0x20), get(head + 0x2c), get(head + 0x38), get::<f32>(head + 0x44) * larger, &m);
        let size = size_of(owner);
        let by = wider(r[0], r[2], PS4, half, size);
        let out = if by <= 1.0 { drawn_out(r, half, size).filter(|_| on_a_menu(owner)) } else { None };
        if by <= 1.0 && out.is_none() {
            continue;
        }
        let up = wider(r[1], r[3], HIGH, HIGH, size);
        let mut left = STRETCHED.lock().unwrap();
        // (One that still is as it was left hasn't been worked out anew.)
        if left.get(&e).is_some_and(|l| l.as_flattened().iter().zip(m.as_flattened()).all(|(a, b)| a.to_bits() == b.to_bits())) {
            continue;
        }
        if let Some([by, more]) = out {
            m.iter_mut().for_each(|row| row[0] *= by);
            m[3][0] += more;
        } else {
            m.iter_mut().for_each(|row| (row[0], row[1]) = (row[0] * by, row[1] * up));
        }
        // SAFETY: the shape's matrix in the view's list for this frame.
        unsafe { ((e + 0x40) as *mut [[f32; 4]; 4]).write_unaligned(m) };
        left.insert(e, m);
    }
}

/// How wide the screen is in the menus' units (1080 high).
pub fn wide() -> i32 {
    get(host::at(0x1d0ccc0))
}
/// Every one of them is measured anew when it is drawn next. (A text says at +0x249 that it changed.)
pub fn measure_again() {
    // SAFETY: a byte of the engine's own texts.
    each_text(|_, t| unsafe { ((t + 0x249) as *mut u8).write(1) });
}
/// How strong a thing is drawn, with all that hangs on it (its own share, 0 to 1; 0x562850 works out the whole).
pub fn strength(thing: usize) -> f32 {
    get(thing + at::STRENGTH)
}
pub fn set_strength(thing: usize, to: f32) {
    if strength(thing) != to {
        // SAFETY: a field of an object of the engine's.
        unsafe { ((thing + at::STRENGTH) as *mut f32).write_unaligned(to) };
    }
}
/// Whether a menu is open: keys and the mouse mean something else then.
pub fn open() -> bool {
    top() != 0
}
/// Whether the keyboard means what it does in menus: one of the game's is open, or a page of the port's own, as a question of the system's is one too (in the middle of play as well).
pub fn keys() -> bool {
    open() || crate::pages::open()
}

// ---------------------------------------------------------------------------
// The pointer

/// Where the pointer is, from the picture's middle in the menus' units: 1080 to its height, up is up. None: the mouse isn't in use.
static POINTER: Mutex<Option<[f32; 2]>> = Mutex::new(None);
/// It moved since the menu was last worked: only then does it take the focus from where keys or a controller put it.
static MOVED: AtomicBool = AtomicBool::new(false);
/// `at`: in parts of the picture's height from its middle, right and up.
pub fn point(at: Option<[f32; 2]>) {
    let at = at.map(|a| a.map(|v| v * 1080.0));
    crate::pages::point(at);
    crate::pointer::point(at);
    *POINTER.lock().unwrap() = at;
    MOVED.store(at.is_some(), Relaxed);
}
/// What a frame drew on the screen: of which thing, and the rectangle it took (left, bottom, right, top).
#[derive(Default)]
struct Drawn {
    frame: u64,
    now: Vec<(usize, [f32; 4])>,
    last: Vec<(usize, [f32; 4])>,
}
static DRAWN: Mutex<Drawn> = Mutex::new(Drawn { frame: 0, now: Vec::new(), last: Vec::new() });

/// The rectangle a shape takes: its box from `low` to `high`, by the matrix that takes its packed numbers to the screen.
fn rectangle(low: [f32; 3], high: [f32; 3], middle: [f32; 3], times: f32, m: &[[f32; 4]; 4]) -> [f32; 4] {
    let mut r = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
    for i in 0..8 {
        let v: [f32; 3] = std::array::from_fn(|k| (if i >> k & 1 == 0 { low[k] } else { high[k] } - middle[k]) / times.max(1e-9));
        let p: [f32; 2] = std::array::from_fn(|c| v[0] * m[0][c] + v[1] * m[1][c] + v[2] * m[2][c] + m[3][c]);
        r = [r[0].min(p[0]), r[1].min(p[1]), r[2].max(p[0]), r[3].max(p[1])];
    }
    r
}
/// The prompt of the HUD that says what a button does here ("Drain Shard"): a moving picture of the console's button over a label. Which of the engine's
/// controls it was made for stands in it. (That from First Light, `crates/ifl/src/menus.rs`.)
const PROMPT: u64 = 0x9c32_3e2f_0e40_22c4;
/// It has an entry of 16 bytes for each of the engine's buttons (by its bit): the number of what the button does here, -1 where it does nothing.
const FOR_BUTTONS: usize = 0x748;
/// The one that wants a finger drawn over the touchpad ("Open Door"): its label, and on it the arrow.
const STROKE: u64 = 0xa5a2_ce95_74dd_af62;
const ARROW: u64 = 0x002c_f6f9_f0df_904b;
/// While he holds what he lifted: the touchpad's picture with the finger on it, the arrow, and R2 beside them, without a label. Its joints: where it stands is the first, R2 the fifth.
const HOLDS: u64 = 0x3479_e17d_9672_44da;
const JOINTS: usize = 0x288;
const JOINTS_NUMBER: usize = 0x290;
/// It was drawn in this frame: where its middle and R2 are, how strong it is.
static HELD: Mutex<Option<([[f32; 2]; 2], f32)>> = Mutex::new(None);
/// The prompt that was drawn in this frame: where its label begins, how strong the picture is, and which sign belongs there.
static PROMPTED: Mutex<Option<([f32; 2], f32, u32)>> = Mutex::new(None);
/// For tests: the button of the engine's that the prompt last drawn asks for (`fighter`); 0: none, or the touchpad.
pub static ASKED: AtomicU32 = AtomicU32::new(0);
/// Whose it was.
static PROMPT_OF: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
pub fn prompt_of() -> usize {
    PROMPT_OF.load(Relaxed)
}
/// What can be done to an enemy who gives up or to somebody hurt ("Subdue", "Execute", "Heal"): one or two lines that stand in the world itself, each with its
/// button painted on a square before it. The engine says of each line which button it is (4 the square's, 5 the triangle's) and its text's number.
const DEEDS: u64 = 0x033b_c57c_c3f2_2a42;
const DEEDS_CLASS: i32 = 0x34;
const FAR_CLASS: i32 = 0x2a;
/// The class of an object of the engine's, by its own word. (What stands in the world isn't told by `is_theirs`: it has another way to its place.)
fn class_of(o: usize) -> i32 {
    // SAFETY: the sixth function of every such object, which says it.
    let f = unsafe { std::mem::transmute::<usize, host::game_fn!(fn(usize) -> i32)>(get(get::<usize>(o) + 0x28)) };
    f(o)
}
/// Whether an object is one of the menus' or the HUD's things at all, those that stand in the world included.
pub fn is_a_thing(o: usize) -> bool {
    CLASSES.contains(&class_of(o))
}
/// One answer of a choice the story asks for ("Turn yourself in", "Sacrifice the tribe"), with L2 or R2 before it; it is in the world only while the choice stands.
const ANSWER: u64 = 0x9c18_53fd_bbe3_d66c;
pub fn choosing() -> bool {
    // (Every thing of the menus and the HUD is looked at for it, 0.05 ms of the main thread: thirty times a second is enough to know.)
    static LAST: Mutex<Option<(std::time::Instant, bool)>> = Mutex::new(None);
    let mut l = LAST.lock().unwrap();
    match *l {
        Some((at, yes)) if at.elapsed() < std::time::Duration::from_millis(33) => yes,
        _ => {
            let yes = of_class(0x2a).any(|t| name_of(t) == ANSWER);
            *l = Some((std::time::Instant::now(), yes));
            yes
        }
    }
}
static LINES: Mutex<[(u32, u64); 2]> = Mutex::new([(0, 0); 2]);
/// Half as wide as that square is.
const SQUARE: f32 = 20.0;
/// What stands in the world where something can be opened, lifted or destroyed, until he is close enough for the label (`STROKE`): the touchpad on a square, and before it the arrow, half as
/// wide and high as that.
const FAR_STROKE: u64 = 0xb134_c038_7118_421b;
const FAR_ARROW: [f32; 2] = [62.4, 124.8];
/// One of those squares, or that arrow, as it would have been drawn in this frame: its middle and from there to its upper edge (less the camera's place), how strong, the sign.
struct Deed {
    at: [f64; 3],
    up: [f64; 3],
    strong: f32,
    sign: char,
    /// Whose it is, where that went behind whatever stood before it; else 0.
    hides: usize,
}
static DONE: Mutex<Vec<Deed>> = Mutex::new(Vec::new());
/// With another thing in hand than the console's controller the square isn't drawn, and `deeds` puts the player's own key there. Which of the view's shapes are
/// left out so.
fn other_deeds([context, view, _, range]: [usize; 4]) -> Vec<usize> {
    let mut out = Vec::new();
    if crate::pads::shown() == crate::pads::Hand::PlayStation {
        return out;
    }
    let (shapes, order): (usize, usize) = (get(view + at::SHAPES), get(view + at::ORDER));
    for i in range as u32 as usize..range >> 32 {
        let e = shapes + get::<u16>(order + 8 * i) as usize * 0x80;
        let part: usize = get(e + 0x10);
        let owner: usize = get(part + 0x88);
        if owner == 0 {
            continue;
        }
        let head: usize = get(get::<usize>(e + 0x18));
        let half: [f32; 2] = get(head + 0x2c);
        let m: [[f32; 4]; 4] = get(e + 0x40);
        let middle: [f32; 3] = get(head + 0x38);
        let place = |middle: [f32; 3]| -> [f64; 3] { std::array::from_fn(|c| (0..3).map(|r| (middle[r] * m[r][c]) as f64).sum::<f64>() + m[3][c] as f64) };
        if name_of(owner) == FAR_STROKE && class_of(owner) == FAR_CLASS {
            // (Both go, and the key stands in the square's middle, as large as the arrow was high.)
            out.push(i);
            if half.iter().zip(FAR_ARROW).any(|(x, y)| (x - y).abs() > 0.5) {
                continue;
            }
            let (at, up) = (place([0.0; 3]), std::array::from_fn(|c| (m[1][c] * half[1]) as f64));
            DONE.lock().unwrap().push(Deed { at, up, strong: theirs::strong()(owner, get(part + 0xec)), sign: '\u{f098}', hides: owner });
            let camera = crate::graphics::between::camera();
            if let Some((a, b, c)) = camera.and_then(|c| Some((c.sees(at)?, c.sees(std::array::from_fn(|k| at[k] + up[k]))?, c))) {
                // (As wide as high, in halves of the picture.)
                let high = ((b[1] - a[1]) as f32).abs();
                let half = [high * 1080.0 / wide() as f32, high];
                crate::graphics::sight::ask(context, &crate::graphics::sight::Spot { of: owner, middle: a.map(|x| x as f32), half, ahead: (0..3).map(|k| at[k] * c.ahead[k]).sum() });
            }
            continue;
        }
        // (The other shape is what lies behind the words.)
        if class_of(owner) != DEEDS_CLASS || name_of(owner) != DEEDS || half.iter().any(|x| (x - SQUARE).abs() > 0.5) {
            continue;
        }
        let at = place(middle);
        // Its line: the text beside it.
        let Some(camera) = crate::graphics::between::camera() else { return out };
        let high = |t: usize| {
            let mut m = [[0f32; 4]; 4];
            theirs::stands()(&mut m, t);
            (m[3][2] as f64 - camera.place[2] - at[2]).abs()
        };
        let line = texts_of(owner).into_iter().filter(|t| get::<i32>(t + 0x170) > 0).min_by(|a, b| high(*a).total_cmp(&high(*b)));
        let Some(number) = line.map(|t| get::<u64>(t + 0x1a0)) else { continue };
        let sign = match LINES.lock().unwrap().iter().find(|l| l.1 == number).map(|l| l.0) {
            Some(4) => '\u{f081}',
            Some(5) => '\u{f082}',
            _ => continue,
        };
        DONE.lock().unwrap().push(Deed { at, up: std::array::from_fn(|c| (m[1][c] * SQUARE) as f64), strong: theirs::strong()(owner, get(part + 0xec)), sign, hides: 0 });
        out.push(i);
    }
    out
}
/// What stands there instead, each with its place in the world.
pub fn deeds() -> Vec<([f64; 3], pages::Draw)> {
    let mut l = std::mem::take(&mut *DONE.lock().unwrap());
    let Some(camera) = (!l.is_empty()).then(crate::graphics::between::camera).flatten() else { return Vec::new() };
    let (half, all) = ([wide() as f64 * 0.5, 540.0], pages::Rect::new(-4000.0, -540.0, 4000.0, 540.0));
    let on = |p: [f64; 3]| camera.sees(p).map(|s| [s[0] * half[0], s[1] * half[1]]);
    for d in l.iter_mut().filter(|d| d.hides != 0) {
        d.strong *= crate::graphics::sight::share(d.hides);
    }
    let one = |d: Deed| {
        let (a, b) = (on(d.at)?, on(std::array::from_fn(|k| d.at[k] + d.up[k]))?);
        let high = (b[0] - a[0]).hypot(b[1] - a[1]) as f32;
        // (As high as the square was. A wide key grows to the left: the words begin right behind it.)
        let style = pages::Style { font: 1, size: high * 2.0 };
        let text = d.sign.to_string();
        let w = pages::Letters::width(&crate::paper::Theirs, style, &text);
        let x = (a[0] as f32 + high - w).min(a[0] as f32 - w * 0.5);
        let world = std::array::from_fn(|k| d.at[k] + camera.place[k]);
        (d.strong > 0.004).then(|| (world, pages::Draw::Text { x, y: a[1] as f32, style, colour: [1.0, 1.0, 1.0, d.strong], text, clip: all }))
    };
    l.into_iter().filter_map(one).collect()
}
/// Tells what the prompts want of the touchpad (`hand`). With another thing in hand than the console's controller the button's picture isn't drawn (its shapes
/// are made as small as a point), and `prompt` puts the player's own key there.
fn other_prompt(step: usize, [_, view, _, range]: [usize; 4]) {
    if get::<i32>(step + at::PASS) != 0x22 {
        return;
    }
    let larger: f32 = get(host::at(at::LARGER));
    let (shapes, order): (usize, usize) = (get(view + at::SHAPES), get(view + at::ORDER));
    for i in range as u32 as usize..range >> 32 {
        let e = shapes + get::<u16>(order + 8 * i) as usize * 0x80;
        let part: usize = get(e + 0x10);
        let owner: usize = get(part + 0x88);
        if owner == 0 || !is_theirs(owner) {
            continue;
        }
        let on = |o: usize| get::<usize>(o + at::ON);
        let thing = match name_of(owner) {
            PROMPT | STROKE | HOLDS => owner,
            // (What hangs on what he holds is the finger's place, and goes with the touchpad.)
            ARROW => on(owner),
            _ => 0,
        };
        if thing != 0 {
            let head: usize = get(get::<usize>(e + 0x18));
            let r = rectangle(get(head + 0x20), get(head + 0x2c), get(head + 0x38), get::<f32>(head + 0x44) * larger, &get(e + 0x40));
            if name_of(thing) == HOLDS { held(thing, part, e, r) } else { prompted(thing, part, e, r) }
        }
    }
}
/// (One shape of what he holds something with, and the rectangle it takes.)
fn held(owner: usize, part: usize, entry: usize, r: [f32; 4]) {
    let strong = theirs::strong()(owner, get(part + 0xec));
    if strong > 0.3 {
        crate::hand::prompted(Wants::Stay);
    }
    if crate::pads::shown() == crate::pads::Hand::PlayStation || get::<i32>(owner + JOINTS_NUMBER) < 5 {
        return;
    }
    let joint = |i: usize| get::<[f32; 2]>(get::<usize>(owner + JOINTS) + i * 64 + 48);
    *HELD.lock().unwrap() = Some(([joint(0), joint(4)], strong));
    // (The arrow stays, the only shape that is higher than wide: it turns orange when the thing is up.)
    if r[3] - r[1] < (r[2] - r[0]) * 1.5 {
        not_drawn(entry);
    }
}
/// Leaves a shape of the view's list out of this frame: as small as a point.
fn not_drawn(entry: usize) {
    // SAFETY: the shape's matrix in the view's list for this frame.
    (0..3).for_each(|k| unsafe { ((entry + 0x40 + k * 16) as *mut [f32; 4]).write_unaligned([0.0; 4]) });
}
/// (One shape of it: `entry` of the view's list, the rectangle it takes. `owner` has the label.)
fn prompted(owner: usize, part: usize, entry: usize, r: [f32; 4]) {
    let Some(text) = texts_of(owner).into_iter().find(|t| get::<i32>(t + 0x170) > 0) else { return };
    let mut m = [[0f32; 4]; 4];
    theirs::stands()(&mut m, text);
    // (Its label is the wide one, at the height of its text. The prints of both thumbs on the touchpad are one shape too, nearly as wide: until 2026-12-31 they stayed beside the player's own key, "Move Car".)
    let (wide, high) = (r[2] - r[0], r[3] - r[1]);
    let by_its_text = (get::<f32>(entry + 0x40 + 52) - m[3][1]).abs() < high * 0.5;
    if wide > high * 2.5 && (by_its_text || name_of(owner) != PROMPT) {
        return;
    }
    let ([left, _, right, _], wide): ([f32; 4], f32) = (get(text + 0x214), get(text + 0x188));
    let left = match get::<i32>(text + 0x1cc) {
        0 => left,
        1 => (left + right - wide) * 0.5,
        _ => right - wide,
    };
    let strong = theirs::strong()(owner, get(part + 0xec));
    // (While it fades away it stands for no button any more: then the last one still.)
    static LAST: AtomicU32 = AtomicU32::new(0xf098);
    let (sign, wants) = if name_of(owner) == STROKE {
        // (Which of the two is wanted stands in its label: the number of the text.)
        static LIFT: LazyLock<u64> = LazyLock::new(|| crate::probe::number("u_destruction"));
        (0xf098, Some(if get::<u64>(text + 0x1a0) == *LIFT { Wants::Lift } else { Wants::Stroke }))
    } else {
        match (0..32).find(|b| get::<u64>(owner + FOR_BUTTONS + 16 * b) != u64::MAX) {
            Some(17) => (0xf098, Some(Wants::BothThumbs)),
            Some(16 | 18) => (0xf098, Some(Wants::Press)),
            Some(b) => {
                if strong > 0.5 {
                    ASKED.store(1 << b, Relaxed);
                }
                (theirs::sign_of()(1 << b) & 0xffff, None)
            }
            None => (LAST.load(Relaxed), None),
        }
    };
    LAST.store(sign, Relaxed);
    if let Some(w) = wants.filter(|_| strong > 0.3) {
        crate::hand::prompted(w);
    }
    if crate::pads::shown() == crate::pads::Hand::PlayStation {
        return;
    }
    PROMPT_OF.store(owner, Relaxed);
    let mut p = PROMPTED.lock().unwrap();
    *p = Some(([m[3][0] + left * m[0][0], m[3][1]], p.map_or(0.0, |x| x.1).max(strong), sign));
    not_drawn(entry);
}
/// What stands there instead: above the label, from where that begins; and while he holds something, the key for it beside the arrow and the one for R2 in its place.
pub fn prompt() -> Vec<pages::Draw> {
    let all = pages::Rect::new(-4000.0, -540.0, 4000.0, 540.0);
    let one = |x: f32, y: f32, size: f32, strong: f32, sign: u32| {
        let text = char::from_u32(sign).filter(|_| strong > 0.004)?.to_string();
        Some(pages::Draw::Text { x, y, style: pages::Style { font: 1, size }, colour: [1.0, 1.0, 1.0, strong], text, clip: all })
    };
    let mut l = Vec::new();
    if let Some(([x, y], strong, sign)) = PROMPTED.lock().unwrap().take() {
        l.extend(one(x - 4.0, y + 62.0, 76.0, strong, sign));
    }
    if let Some(([[x, y], [fire, at]], strong)) = HELD.lock().unwrap().take() {
        l.extend(one(x - 20.0, y + 10.0, 76.0, strong, 0xf098));
        l.extend(one(fire - 24.0, at - 10.0, 60.0, strong, 0xf087));
    }
    l
}
fn gather(step: usize, [_, view, _, range]: [usize; 4]) {
    if get::<i32>(step + at::PASS) != 0x22 {
        return;
    }
    let larger: f32 = get(host::at(at::LARGER));
    let (shapes, order): (usize, usize) = (get(view + at::SHAPES), get(view + at::ORDER));
    let mut l = Vec::new();
    for i in range as u32 as usize..range >> 32 {
        let e = shapes + get::<u16>(order + 8 * i) as usize * 0x80;
        let (part, shape): (usize, usize) = (get(e + 0x10), get(e + 0x18));
        let (head, owner): (usize, usize) = (get(shape), get(part + 0x88));
        l.push((owner, rectangle(get(head + 0x20), get(head + 0x2c), get(head + 0x38), get::<f32>(head + 0x44) * larger, &get(e + 0x40))));
    }
    let mut d = DRAWN.lock().unwrap();
    let frame = crate::display::SHOWN.load(Relaxed);
    if d.frame != frame {
        d.frame = frame;
        d.last = std::mem::take(&mut d.now);
    }
    d.now.append(&mut l);
}
/// Which of the things on this list a thing is, or hangs on.
fn whose(mut thing: usize, items: &[(i64, usize)]) -> Option<usize> {
    for _ in 0..6 {
        if thing == 0 {
            return None;
        }
        if let Some(i) = items.iter().position(|x| x.1 == thing) {
            return Some(i);
        }
        thing = get(thing + at::ON);
    }
    None
}
/// The item under a place: of several the smallest.
fn under(p: [f32; 2], areas: &[Option<[f32; 4]>]) -> Option<usize> {
    let in_it = |r: &[f32; 4]| (r[0]..=r[2]).contains(&p[0]) && (r[1]..=r[3]).contains(&p[1]);
    let size = |r: &[f32; 4]| (r[2] - r[0]) * (r[3] - r[1]);
    areas.iter().enumerate().filter_map(|(i, r)| r.filter(in_it).map(|r| (i, size(&r)))).min_by(|a, b| a.1.total_cmp(&b.1)).map(|x| x.0)
}
/// Before the engine works its menu, one that keeps its items itself: what is under the pointer gets the focus. Whether something is.
fn look(menu: usize) -> bool {
    let Some(p) = *POINTER.lock().unwrap() else { return false };
    let (from, n): (usize, i32) = (get(menu + at::ITEMS), get(menu + at::COUNT));
    let items: Vec<(i64, usize)> = (0..n.clamp(0, 200) as usize).map(|i| (get(from + 16 * i), get(from + 16 * i + 8))).filter(|x: &(i64, usize)| x.1 != 0).collect();
    // (One without any is a question to go on, or a page to look at.)
    if items.is_empty() {
        return true;
    }
    let mut areas: Vec<Option<[f32; 4]>> = vec![None; items.len()];
    {
        let d = DRAWN.lock().unwrap();
        for (thing, r) in &d.last {
            if let Some(i) = whose(*thing, &items) {
                let a = areas[i].get_or_insert(*r);
                *a = [a[0].min(r[0]), a[1].min(r[1]), a[2].max(r[2]), a[3].max(r[3])];
            }
        }
    }
    let found = under(p, &areas);
    let Some(i) = found.filter(|_| MOVED.swap(false, Relaxed) && get::<i32>(menu + at::HELD_BACK) < 1) else { return found.is_some() };
    if get::<i64>(menu + at::FOCUS) != items[i].0 {
        theirs::focus()(menu, items[i].0);
        // (A text of the engine's kind with nothing in it, held by nobody.)
        static NOTHING: [u32; 2] = [0; 2];
        let nothing: *const [u32; 2] = &NOTHING;
        theirs::sounds()(menu, &nothing, get(menu + at::SOUND));
    }
    true
}

// ---------------------------------------------------------------------------
// The map's picture

/// The size of the map's picture in units (both a multiple of 8, at most the screen's) for a map of so many units that is shown as such a share of the screen's
/// width. The engine reckons as if the screen were always 1920 wide: on a wide one it was too small and its edges drawn out. (That from First Light,
/// `crates/ifl/src/menus.rs`.) All of the engine's reckoning goes by these numbers, the picture itself has the screen's points (`map_points`).
fn map_picture([w, h]: [i32; 2], share: f32, width: f32) -> [i32; 2] {
    let shown = share * width;
    let round = |x: f32, most: f32| ((x as i32 + 7) & !7).clamp(8, (most as i32 + 7) & !7);
    [round(shown, width), round(h as f32 * shown / w.max(1) as f32, 1080.0)]
}
/// The same in points, on a screen of so many lines.
fn map_points(units: [i32; 2], lines: u32) -> [i32; 2] {
    units.map(|n| ((n as i64 * lines as i64 + 1079) / 1080 + 7) as i32 & !7)
}
/// The map's targets as they are, with their size in points: what draws into them goes by this one (their own says units, for all that lays the map out).
struct Bound(std::cell::UnsafeCell<[u8; 0x78c]>);
// SAFETY: written on the engine's main thread before the frame's lists are begun, read while they are made.
unsafe impl Sync for Bound {}
static BOUND: Bound = Bound(std::cell::UnsafeCell::new([0; 0x78c]));
for_game! {
    /// Drawing into the map's picture begins (0x5a6260).
    fn map_pass(o: usize, context: usize) {
        // (All it has of the object is its targets.)
        own::map_pass()(if o == host::at(0x7f8e900) { BOUND.0.get() as usize - 0x2058 } else { o }, context);
    }
    /// The map's picture is made ready for this frame (0x5a6100).
    fn map_begins(o: usize) {
        // (Once a frame, on the game's main thread, whatever is open.)
        crate::hud::look();
        let map: usize = get(o + 0x2028);
        let width = get::<i32>(host::at(0x1d0ccc0)) as f32;
        let units = if map != 0 { map_picture(get(map + 0x5ec), get(map + 0x5f4), width) } else { [width as i32 & !7, 1080] };
        let points = map_points(units, crate::graphics::size::wished().0.1);
        // SAFETY: the engine's own object: how large its picture is.
        unsafe { ((o + 0x27e4) as *mut [i32; 2]).write_unaligned(units) };
        let (wishes, others) = ([0x11u32, 0x0500_0012], [host::at(0xe68a78)]);
        theirs::free_targets()(o + 0x2058);
        theirs::make_targets()(o + 0x2058, points[0], points[1], 2, wishes.as_ptr(), 0x2f, others.as_ptr(), host::at(0xe68ac4) + get::<i32>(host::at(0xe691d4)) as usize * 0xd0, 1, 1);
        // SAFETY: the targets just made.
        unsafe {
            std::ptr::copy_nonoverlapping((o + 0x2058) as *const u8, BOUND.0.get() as *mut u8, 0x78c);
            ((o + 0x2058) as *mut [i32; 2]).write_unaligned(units);
        }
    }
}

// ---------------------------------------------------------------------------
// For tests

/// For a test: every thing of the engine's lists by class, `from` to `to`: which class, where, its name, what it hangs on, where it stands, how many texts it
/// has and what they say. Reads carefully: what isn't there is told.
pub fn things(name: &str, from: usize, to: usize) {
    let peek = |a: usize| {
        let mut b = [0u8; 8];
        sys::memory::peek(a, &mut b).then(|| usize::from_le_bytes(b))
    };
    let name_at = |o: usize| peek(o + at::ABOUT).filter(|a| *a != 0).and_then(|a| peek(a + 0x18)).unwrap_or(0);
    let mut t = String::new();
    for class in from..to {
        let mut o = peek(host::at(at::OBJECTS) + at::BY_CLASS + class * 16);
        let mut n = 0;
        while let Some(a) = o.filter(|a| *a != 0 && n < 20_000) {
            n += 1;
            let words = |a: usize| peek(a).map_or([f32::NAN; 2], |v| [f32::from_bits(v as u32), f32::from_bits((v >> 32) as u32)]);
            let (at, strength) = (words(a + 0x190), words(a + at::STRENGTH)[0]);
            let on = peek(a + at::ON).unwrap_or(0);
            t += &format!("{class:x} {a:x} {:016x} on {:016x} at {:.0} {:.0} strength {strength:.2}", name_at(a), if on == 0 { 0 } else { name_at(on) }, at[0], at[1]);
            let (mut part, mut k) = (peek(a + at::PARTS), 0);
            while let Some(p) = part.filter(|p| *p != 0 && k < 200) {
                k += 1;
                if peek(p).and_then(|v| peek(v + 0x28)) == Some(host::at(at::IS_TEXT)) {
                    t += &format!(" | text {:x} colour {:08x} {:?}", peek(p + 0x1a0).unwrap_or(0), peek(p + 0x1dc).unwrap_or(0) as u32, self::words(p));
                }
                part = peek(p + 0x40);
            }
            // (Its joints, 64 bytes each: where they stand on what they hang on.)
            let (first, count) = (peek(a + 0x288).unwrap_or(0), peek(a + 0x290).unwrap_or(0) as i32);
            // (What it hangs on by which joint, whether it goes with that, and where it stands on it.)
            t += &format!(" | joint {} {} there {:.1?}", peek(a + 0xec).unwrap_or(0) as i32, peek(a + 0xf0).unwrap_or(0) as u8, words(a + 0x120));
            if (2..40).contains(&count) {
                t += &format!(" | joints {}", (0..count as usize).map(|j| words(first + j * 64 + 48)).map(|p| format!("{:.1},{:.1}", p[0], p[1])).collect::<Vec<_>>().join(" "));
            }
            t += "\n";
            o = peek(a + at::NEXT);
        }
        if o.is_none() {
            t += &format!("{class:x}: a thing that can't be read\n");
        }
    }
    let _ = std::fs::write(crate::places::get().own.join(format!("{name}.txt")), t);
    crate::say!("the things are in {name}");
}
/// What a text says: by its number, in the player's language, or in words of its own.
pub fn words(text: usize) -> String {
    let number: u64 = get(text + 0x1a0);
    if number == u64::MAX {
        let own: usize = get(text + 0x1a8);
        // SAFETY: a text of the engine's kind, behind the count of who holds it, with its end.
        return if own == 0 { String::new() } else { unsafe { std::ffi::CStr::from_ptr((own + 2) as *const std::ffi::c_char) }.to_string_lossy().into_owned() };
    }
    by_number(number).unwrap_or_default()
}
/// The words of one of the game's texts by its name, in the player's language.
pub fn named(name: &str) -> Option<String> {
    by_number(crate::probe::number(name)).filter(|t| !t.is_empty())
}
fn by_number(number: u64) -> Option<String> {
    let e = theirs::look_up()(host::at(0x7f78be0), number, 0);
    if e == 0 {
        return None;
    }
    // SAFETY: the engine's own texts, with their ends: at 8 the name and, behind that one's end, the words.
    unsafe {
        let text = |p: usize| std::ffi::CStr::from_ptr(p as *const std::ffi::c_char);
        let name: usize = get(e + 8);
        Some(text(name + text(name).to_bytes().len() + 1).to_string_lossy().into_owned())
    }
}

/// For a test: writes down every shape the next frame draws on the screen, and the open menu's items.
pub static TELL: AtomicBool = AtomicBool::new(false);
static TOLD: Mutex<String> = Mutex::new(String::new());
pub fn tell(name: &str) {
    TOLD.lock().unwrap().clear();
    TELL.store(true, Relaxed);
    std::thread::sleep(std::time::Duration::from_millis(120));
    TELL.store(false, Relaxed);
    let mut t = std::mem::take(&mut *TOLD.lock().unwrap());
    let m = top();
    if m != 0 {
        t += &format!("menu {m:x} name {:016x}: in focus {:x}\n", name_of(m), get::<i64>(m + at::FOCUS));
        for i in 0..get::<i32>(m + at::COUNT).clamp(0, 200) as usize {
            let (id, thing): (i64, usize) = (get(get::<usize>(m + at::ITEMS) + 16 * i), get(get::<usize>(m + at::ITEMS) + 16 * i + 8));
            t += &format!("  item {id:x}: {thing:x} name {:016x}\n", name_of(thing));
        }
    }
    let _ = std::fs::write(crate::places::get().own.join(format!("{name}.txt")), t);
    crate::say!("the menus' shapes are in {name}");
}
pub fn name_of(thing: usize) -> u64 {
    let about: usize = if thing == 0 { 0 } else { get(thing + at::ABOUT) };
    if about == 0 { 0 } else { get(about + 0x18) }
}

for_game! {
    /// Draws shapes `what[3]` (from, to) of the view `what[1]`.
    fn draw(step: usize, what: *const [usize; 4]) {
        stretch(step, unsafe { *what });
        other_prompt(step, unsafe { *what });
        let mut part = unsafe { *what };
        // (0x20: things of the HUD that stand in the world. Where one is left out the engine draws what lies before it, then what lies behind.)
        if get::<i32>(step + at::PASS) == 0x20 {
            for i in other_deeds(part) {
                let from = part[3] as u32 as usize;
                if i > from {
                    own::draw()(step, &[part[0], part[1], part[2], from | i << 32]);
                }
                part[3] = i + 1 | part[3] >> 32 << 32;
            }
        }
        let what = unsafe { *what };
        if part[3] == what[3] || (part[3] as u32 as usize) < part[3] >> 32 {
            own::draw()(step, &part);
        }
        if get::<i32>(step + at::PASS) == 0x22 {
            crate::graphics::marks::shapes(what[1], what[3]);
        }
        if TELL.load(Relaxed) {
            note(step, what);
        }
        if POINTER.lock().unwrap().is_some() && open() {
            gather(step, what);
        }
    }
    /// The end of an object's update for a frame: its joints are in their places.
    fn joints(o: usize) {
        own::joints()(o);
        if open() {
            crate::pointer::placed(o);
        }
        put_out(o);
    }
    /// The menu on top is worked, once a frame.
    fn work(menu: usize) {
        if !crate::pages::open() && !crate::pointer::look(menu) {
            let on = look(menu);
            // (A click on nothing is over.)
            if crate::pointer::clicked() && on {
                crate::pads::tap(&[crate::pads::confirm()]);
            }
        }
        own::work()(menu);
    }
}
// Some menus' scripts put the things on them where they want them on the screen (the pause menu's cards, each frame while they move). They mean the menu's own
// units, so in a menu of another size what they say goes through its size, and what they are told of such a place comes back out of it.
#[allow(improper_ctypes_definitions)]
mod places {
    use super::*;
    use crate::moves::{Four, floats, four};
    /// The size, for a thing that goes with a menu it hangs on. (The menu itself stands where it says.)
    #[inline]
    fn by(o: usize) -> f32 {
        if size() == 1.0 || !is_theirs(o) || get::<usize>(o + at::ON) == 0 || get::<u8>(o + at::GOES_WITH) == 0 { 1.0 } else { size_of(o) }
    }
    fn times(p: Four, by: f32) -> Four {
        let [x, y, z, w] = floats(p);
        four([x * by, y * by, z, w])
    }
    for_game! {
        /// Where an object is in the world, or on the screen.
        fn place(o: usize) -> Four {
            let (p, by) = (own::place()(o), by(o));
            if by == 1.0 { p } else { times(p, 1.0 / by) }
        }
        /// An object is put there.
        fn put(o: usize, p: Four) {
            let by = by(o);
            own::put()(o, if by == 1.0 { p } else { times(p, by) })
        }
    }
    ours! {
        place(also): 0x5acc80, fn(usize) -> Four, place;
        put(also): 0x5ac180, fn(usize, Four), put;
    }
}
pub fn places() -> Vec<host::Replace> {
    places::table()
}
for_game! {
    /// Which buttons an enemy's lines are for.
    fn lines(player: usize, to: *mut u32) {
        own::lines()(player, to);
        // SAFETY: what the engine has just written: twice a button and, behind it, a text's number.
        *LINES.lock().unwrap() = [0, 4].map(|i| unsafe { (*to.add(i), to.add(i + 2).cast::<u64>().read_unaligned()) });
    }
}
ours! {
    lines(also): 0x210e90, fn(usize, *mut u32), lines;
    draw(also): 0x561810, fn(usize, *const [usize; 4]), draw;
    work(also): 0x27f060, fn(usize), work;
    joints(also): 0x47a170, fn(usize), joints;
    map_begins: 0x5a6100, fn(usize), map_begins;
    map_pass(also): 0x5a6260, fn(usize, usize), map_pass;
}
theirs! {
    free_targets: 0x2ffdf0, fn(usize);
    make_targets: 0x2ffeb0, fn(usize, i32, i32, i32, *const u32, u32, *const usize, usize, u32, u32);
    /// An entry of the texts by its number.
    look_up: 0x535fa0, fn(usize, u64, usize) -> usize;
    /// Another item gets the focus: the menu, the item's id.
    focus: 0x27e4d0, fn(usize, i64);
    /// The menu makes one of its sounds.
    sounds: 0x482f30, fn(usize, *const *const [u32; 2], u64);
    /// Where a thing or a part of one stands on the screen; how strong a thing is drawn with all it hangs on (a joint of it).
    stands: 0x5ab1f0, fn(*mut [[f32; 4]; 4], usize) -> usize;
    strong: 0x562850, fn(usize, i32) -> f32;
    /// A button's letter among the signs.
    sign_of: 0x1cb720, fn(u32) -> u32;
}
fn note(step: usize, [_, view, _, range]: [usize; 4]) {
    let mut t = format!("step {step:x} pass {:x} bones {} places {}, shapes {} to {}\n", get::<i32>(step + at::PASS), get::<u8>(get::<usize>(step + 0xf0) + 7) >> 5 & 1, get::<i32>(step + 0x11c), range as u32, range >> 32);
    let (shapes, order): (usize, usize) = (get(view + at::SHAPES), get(view + at::ORDER));
    for i in range as u32 as usize..range >> 32 {
        let e = shapes + get::<u16>(order + 8 * i) as usize * 0x80;
        let (part, shape): (usize, usize) = (get(e + 0x10), get(e + 0x18));
        let (head, owner): (usize, usize) = (get(shape), get(part + 0x88));
        let on: usize = get(owner + at::ON);
        t += &format!(
            "  {owner:x} name {:016x} on {on:x} name {:016x}; box {:.1?} {:.1?} middle {:.1?} times {:.4}; joints {:x}; {:.3?}\n",
            name_of(owner),
            name_of(on),
            get::<[f32; 3]>(head + 0x20),
            get::<[f32; 3]>(head + 0x2c),
            get::<[f32; 3]>(head + 0x38),
            get::<f32>(head + 0x44),
            get::<u32>(shape + 0x18),
            get::<[[f32; 4]; 4]>(e + 0x40)
        );
    }
    TOLD.lock().unwrap().push_str(&t);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_map_is_as_large_as_it_is_shown() {
        // The PS4's own (1888 by 1080), and the same map at 32:9; its points at 1080, 1440 and 2160 lines.
        assert_eq!(map_picture([1393, 798], 0.981_907_9, 1920.0), [1888, 1080]);
        assert_eq!(map_picture([1393, 798], 0.490_953_95, 3840.0), [1888, 1080]);
        assert_eq!(map_picture([1, 1], 0.0, 1920.0), [8, 8]);
        assert_eq!([1080, 1440, 2160].map(|l| map_points([1888, 1080], l)), [[1888, 1080], [2520, 1440], [3776, 2160]]);
    }
    #[test]
    fn pages_wait_outside() {
        // On the PS4's shape, or a narrower one, nothing moves.
        for x in [0.0, 500.0, 1200.0, -2420.0] {
            assert_eq!([farther(x, 960.0, 1.0), farther(x, 864.0, 1.0)], [0.0; 2]);
        }
        // At 32:9 a page that waits at 2420 (as wide as the PS4's screen at most) is out of sight, to both sides.
        for s in [1.0, -1.0] {
            assert!((2420.0 * s + farther(2420.0 * s, 1920.0, 1.0)).abs() - PS4 >= 1920.0);
            assert_eq!(farther(900.0 * s, 1920.0, 1.0), 0.0);
            // In a menu of seven tenths of its size too, on every shape: as far beyond the edge as it was, seven tenths of that.
            for half in [864.0f32, 960.0, 1920.0] {
                let x = 2420.0 * 0.7 * s;
                let beyond = (x + farther(x, half, 0.7)).abs() - PS4 * 0.7 - half;
                assert!((beyond - 500.0 * 0.7).abs() < 0.1, "{beyond}");
            }
        }
    }
    #[test]
    fn whole_widths_only() {
        let whole = |low, high, half| wider(low, high, PS4, half, 1.0);
        assert_eq!([whole(-1200.0, 1200.0, 1920.0), whole(-960.0, 960.0, 1290.0)], [1.6, 1290.0 / 960.0]);
        assert_eq!([whole(-1200.0, 1200.0, 960.0), whole(-900.0, 1200.0, 1920.0), whole(-1920.0, 1920.0, 1920.0)], [1.0; 3]);
        // In a smaller menu: as far as in one of the game's own size, to the sides and in height; what never covered the screen stays small.
        assert_eq!([960.0, 1920.0].map(|half| 1200.0 * 0.8 * wider(-1200.0 * 0.8, 1200.0 * 0.8, PS4, half, 0.8)), [1200.0, 1920.0]);
        assert!((675.0 * 0.7 * wider(-675.0 * 0.7, 675.0 * 0.7, HIGH, HIGH, 0.7) - 675.0).abs() < 0.01);
        assert_eq!([wider(-914.0 * 0.8, 914.0 * 0.8, PS4, 960.0, 0.8), wider(-264_260.0, 260_054.0, PS4, 960.0, 0.8)], [1.0; 2]);
    }
    #[test]
    fn bands_reach_the_edge() {
        let ends = |[a, _, b, _]: [f32; 4], [by, more]: [f32; 2]| [a * by + more, b * by + more];
        // At 32:9, on the left and on the right; in a smaller menu on a screen like the PS4's.
        let left = [-1428.0, -456.0, -560.0, -400.0];
        assert_eq!(ends(left, drawn_out(left, 1920.0, 1.0).unwrap()).map(f32::round), [-1920.0, -560.0]);
        let right = [684.0, -456.0, 1184.0, -400.0];
        assert_eq!(ends(right, drawn_out(right, 1920.0, 1.0).unwrap()).map(f32::round), [684.0, 1920.0]);
        let small = right.map(|v| v * 0.7);
        assert!((ends(small, drawn_out(small, 960.0, 0.7).unwrap())[1] - 960.0).abs() < 0.01);
        // One that gets there as it is; one within the screen; a panel; one from edge to edge.
        assert_eq!([right, [-300.0, 0.0, 300.0, 50.0], [-1428.0, -400.0, 0.0, 400.0], [-1200.0, 0.0, 1200.0, 50.0]].map(|r| drawn_out(r, 960.0, 1.0)), [None; 4]);
    }
    #[test]
    fn a_shape_takes_its_rectangle() {
        // A button of 400 by 60 about its own middle (packed: 200 to one), at 300 right and 100 below the middle of the screen, half as large.
        let m = [[100.0, 0.0, 0.0, 0.0], [0.0, 100.0, 0.0, 0.0], [0.0, 0.0, 100.0, 0.0], [300.0, -100.0, 0.0, 1.0]];
        let r = rectangle([-190.0, -30.0, 0.0], [210.0, 30.0, 0.0], [10.0, 0.0, 0.0], 200.0, &m);
        assert_eq!(r, [200.0, -115.0, 400.0, -85.0]);
    }
    #[test]
    fn the_smallest_under_the_pointer() {
        let l = [Some([-500.0, -500.0, 500.0, 500.0]), Some([-100.0, 0.0, 100.0, 50.0]), None];
        assert_eq!((under([0.0, 20.0], &l), under([0.0, -20.0], &l), under([700.0, 0.0], &l)), (Some(1), Some(0), None));
    }
}
