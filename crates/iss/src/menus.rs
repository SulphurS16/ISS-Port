//! The game's menus, as far as the port has to know of them.
//!
//! A menu (class 0x2b) is worked once a frame (0x27f060) while it is on top: its items at +0x5d8 (an id and the thing, 16 bytes each), how many +0x5e0; its
//! actions at +0x5f0 (0x18 bytes each: a kind, 0 goes to an item; the buttons; from which item; to which), how many +0x5f8; the id in focus +0x608 (set by
//! 0x27e4d0); the controller +0x5c0. What menus and the HUD show are things with shapes, drawn by 0x561810 out of a view's list.
//!
//! **The mouse's pointer**: what a frame draws of each thing is noted with the rectangle it takes on the screen. Before the engine works its menu, the item
//! under the pointer gets the focus, as if one had gone there with the stick; a click on it is the button that confirms, the right button goes back
//! (`button`, for `pads`).

use host::{for_game, ours, theirs};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};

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
    pub const ABOUT: usize = 0x28;
    pub const STRENGTH: usize = 0x4fc;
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
pub const OPTIONS: u64 = 0xafd2_9c6e_627d_f6f4;
pub const TITLE: u64 = 0x002c_f6fa_4d5b_ea5b;
/// The name of the menu on top (nought: none is open).
pub fn top_name() -> u64 {
    name_of(top())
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

// ---------------------------------------------------------------------------
// The pointer

/// Where the pointer is, from the picture's middle in the menus' units: 1080 to its height, up is up. None: the mouse isn't in use.
static POINTER: Mutex<Option<[f32; 2]>> = Mutex::new(None);
/// It moved since the menu was last worked: only then does it take the focus from where keys or a controller put it.
static MOVED: AtomicBool = AtomicBool::new(false);
/// What is under it: 0 nothing, 1 an item of the menu; 2 the menu has no items (a question to go on, a page to look at).
static UNDER: AtomicU32 = AtomicU32::new(0);
/// `at`: in parts of the picture's height from its middle, right and up.
pub fn point(at: Option<[f32; 2]>) {
    let at = at.map(|a| a.map(|v| v * 1080.0));
    crate::pages::point(at);
    *POINTER.lock().unwrap() = at;
    MOVED.store(at.is_some(), Relaxed);
}
/// What a button of the mouse does in the menu that is open (1 left, 2 right): the controller's button it is, 0 for none.
pub fn button(number: u8) -> u32 {
    match number {
        1 if UNDER.load(Relaxed) != 0 => crate::pads::button::CROSS,
        2 => crate::pads::button::CIRCLE,
        _ => 0,
    }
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
/// Before the engine works its menu: what is under the pointer gets the focus.
fn look(menu: usize) {
    let Some(p) = *POINTER.lock().unwrap() else {
        return UNDER.store(0, Relaxed);
    };
    let (from, n): (usize, i32) = (get(menu + at::ITEMS), get(menu + at::COUNT));
    let items: Vec<(i64, usize)> = (0..n.clamp(0, 200) as usize).map(|i| (get(from + 16 * i), get(from + 16 * i + 8))).filter(|x: &(i64, usize)| x.1 != 0).collect();
    if items.is_empty() {
        return UNDER.store(2, Relaxed);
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
    UNDER.store(found.is_some() as u32, Relaxed);
    let Some(i) = found.filter(|_| MOVED.swap(false, Relaxed) && get::<i32>(menu + at::HELD_BACK) < 1) else { return };
    if get::<i64>(menu + at::FOCUS) != items[i].0 {
        theirs::focus()(menu, items[i].0);
        // (A text of the engine's kind with nothing in it, held by nobody.)
        static NOTHING: [u32; 2] = [0; 2];
        let nothing: *const [u32; 2] = &NOTHING;
        theirs::sounds()(menu, &nothing, get(menu + at::SOUND));
    }
}

// ---------------------------------------------------------------------------
// For tests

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
fn name_of(thing: usize) -> u64 {
    let about: usize = if thing == 0 { 0 } else { get(thing + at::ABOUT) };
    if about == 0 { 0 } else { get(about + 0x18) }
}

for_game! {
    /// Draws shapes `what[3]` (from, to) of the view `what[1]`.
    fn draw(step: usize, what: *const [usize; 4]) {
        own::draw()(step, what);
        let what = unsafe { *what };
        if TELL.load(Relaxed) {
            note(step, what);
        }
        if POINTER.lock().unwrap().is_some() && open() {
            gather(step, what);
        }
    }
    /// The menu on top is worked, once a frame.
    fn work(menu: usize) {
        if !crate::pages::open() {
            look(menu);
        }
        own::work()(menu);
    }
}
ours! {
    draw(also): 0x561810, fn(usize, *const [usize; 4]), draw;
    work(also): 0x27f060, fn(usize), work;
}
theirs! {
    /// Another item gets the focus: the menu, the item's id.
    focus: 0x27e4d0, fn(usize, i64);
    /// The menu makes one of its sounds.
    sounds: 0x482f30, fn(usize, *const *const [u32; 2], u64);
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
