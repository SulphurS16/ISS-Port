//! The mouse's pointer in the game's own menus.
//!
//! The engine's menus know items and a focus (`menus`), but most of this game's keep both in their scripts, which look at the pad. So the pointer works them by
//! what can be seen of them:
//!
//! * **What a button's sign stands on can be clicked** ("(X) Details", "(O) Back", the pages beside a page): every text of the open menu that has a sign in it is
//!   that button.
//! * **The list of options**: the row under the pointer becomes the chosen one (the yellow one) by as many "up"s or "down"s as lie between them. A click presses
//!   it, takes the next value, or sets a bar to where the pointer is.
//! * **The pause menu's three cards**: a click on one that lies behind brings it to the front, one on the front one opens it.
//!
//! Everything here runs on the game's main thread, before the engine works its menu. (After the owner's First Light port, `crates/ifl/src/pointer.rs`.)

use crate::menus;
use crate::pads::{self, button};
use host::theirs;
use pages::Rect;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

fn get<T: Copy>(at: usize) -> T {
    // SAFETY: a field of an object of the engine's, or a word of its data.
    unsafe { (at as *const T).read_unaligned() }
}
fn put<T>(at: usize, v: T) {
    // SAFETY: a field of an object of the engine's, on its main thread.
    unsafe { (at as *mut T).write_unaligned(v) }
}
// (`strong`: how strong a thing's part is drawn; `stands`: where a part stands.)
theirs! {
    strong: 0x562850, fn(usize, i32) -> f32;
    stands: 0x5ab1f0, fn(*mut [[f32; 4]; 4], usize) -> usize;
}

/// The list on the page of options, and its rows: one to press, one with values, one with a bar.
const LIST: u64 = 0xffbd_6b92_06f5_3740;
const ROWS: [(u64, Kind); 3] = [(0x8283_4ad6_9c0b_64b8, Kind::Press), (0x7dcc_9708_afae_190b, Kind::Values), (0x8283_4aff_fd33_5867, Kind::Bar)];
#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Press,
    Values,
    Bar,
}
/// The chosen row's letters.
const CHOSEN: u32 = 0xff00_c0f7;
/// Where the list can be seen; how far from a row's middle the pointer may be.
const LIST_AT: Rect = Rect::new(-638.0, -441.0, 97.0, 318.0);
const HALF: f32 = 17.5;
/// The bars: ten steps, over 296 units that end 24 right of the screen's middle.
const BAR: [f32; 2] = [-272.0, 24.0];
const BAR_STEPS: i32 = 10;
fn bar_step(x: f32) -> i32 {
    ((x - BAR[0]) / (BAR[1] - BAR[0]) * BAR_STEPS as f32).round().clamp(0.0, BAR_STEPS as f32) as i32
}

/// The cards of the pause menu. In front one stands here, the next one lies low on the right, the one before it high on the right (measured on a picture).
const CARDS: [u64; 3] = [0x2520_5594_45f4_8c1b, 0x2520_5594_45f3_0066, 0x2520_5594_45f5_54df];
const FRONT: Rect = Rect::new(-846.0, -447.0, 205.0, 440.0);
const NEXT: Rect = Rect::new(297.0, -312.0, 702.0, 90.0);
const BEFORE: Rect = Rect::new(252.0, -15.0, 588.0, 300.0);

/// The pointer: where, whether it moved since a row was last chosen by it, its button (went down just now; is down).
struct Pointer {
    at: Option<[f32; 2]>,
    moved: bool,
    click: bool,
    held: bool,
    /// The bar that is being pulled (its row's thing), and the step it was set to last.
    pulls: Option<(usize, i32)>,
}
static POINTER: Mutex<Pointer> = Mutex::new(Pointer { at: None, moved: false, click: false, held: false, pulls: None });
/// In the menus' units: 1080 to the picture's height, from its middle, up is up. None: the mouse isn't in use.
pub fn point(at: Option<[f32; 2]>) {
    let mut p = POINTER.lock().unwrap();
    p.moved |= at.is_some() && at != p.at;
    p.at = at;
    if at.is_none() {
        let_go();
    }
}
pub fn click(down: bool) {
    let mut p = POINTER.lock().unwrap();
    p.click |= down;
    p.held = down;
}

/// It was clicked, and nobody has taken that up yet.
pub fn clicked() -> bool {
    std::mem::take(&mut POINTER.lock().unwrap().click)
}

/// A text of the open menu that can be seen.
struct Seen {
    at: Rect,
    /// The console's button whose sign is in it; nothing but that sign.
    sign: Option<u32>,
    alone: bool,
}
/// All of them, on the menu `top` and what hangs on it.
fn seen(top: usize) -> Vec<Seen> {
    let mut out = Vec::new();
    menus::each_text(|o, text| {
        let lines: i32 = get(text + 0x170);
        if lines < 1 || !menus::hangs_on(o, top) || theirs::strong()(o, get(text + 0xec)) < 0.3 {
            return;
        }
        let mut m = [[0f32; 4]; 4];
        theirs::stands()(&mut m, text);
        let [left, low, right, high]: [f32; 4] = get(text + 0x214);
        let (wide, line): (f32, f32) = (get(text + 0x188), get(text + 0x190));
        let x = match get::<i32>(text + 0x1cc) {
            0 => left,
            1 => (left + right - wide) * 0.5,
            _ => right - wide,
        };
        let (tall, y) = ((line * lines as f32).max(high - low), (low + high) * 0.5);
        let words = menus::words(text);
        let signs: Vec<u32> = words.chars().map(|c| c as u32).filter(|c| (0xf080..0xf0f0).contains(c)).collect();
        let at = |p: [f32; 2]| [p[0] * m[0][0] + p[1] * m[1][0] + m[3][0], p[0] * m[0][1] + p[1] * m[1][1] + m[3][1]];
        let (a, b) = (at([x, y - tall * 0.5]), at([x + wide, y + tall * 0.5]));
        out.push(Seen {
            at: Rect::new(a[0].min(b[0]), a[1].min(b[1]), a[0].max(b[0]), a[1].max(b[1])),
            // (Two more letters stand for "yes" and "back", which change places in Japan.)
            sign: signs.first().and_then(|c| crate::signs::button_of(match c { 0xf08e => 0xf083, 0xf08f => 0xf080, c => *c })),
            alone: words.chars().filter(|c| !c.is_whitespace()).count() == signs.len(),
        });
    });
    out
}
/// The button whose sign's text is under `p`. (A sign that stands alone takes the text beside it on its line along.)
fn button_under(l: &[Seen], p: [f32; 2]) -> Option<u32> {
    let wider = |r: &Rect, by: f32| Rect::new(r.left - by, r.bottom, r.right + by, r.top);
    l.iter().filter_map(|t| t.sign.map(|b| (t, b))).find_map(|(t, b)| {
        let mut hit = wider(&t.at, 10.0).has(p);
        if t.alone && !hit {
            let middle = (t.at.top + t.at.bottom) * 0.5;
            let near = |o: &&Seen| o.sign.is_none() && (o.at.bottom..o.at.top).contains(&middle) && !wider(&t.at, 60.0).and(&o.at).is_empty();
            hit = l.iter().filter(near).any(|o| wider(&o.at, 10.0).has(p));
        }
        hit.then_some(b)
    })
}

// ---------------------------------------------------------------------------
// The list of options. Its script scrolls as the chosen row goes down, so under a pointer the rows would run away: choosing one moves the list, which puts another
// one under the pointer. While the pointer is in use the list stays where it is, and goes by the wheel; keys and a controller have it as it was.

struct Scroll {
    /// How far the list has gone up for the pointer. None: as the script has it.
    mine: Option<f32>,
    /// What the script wants, and what was put there last: of the list, and of the mark at its side that says how far down it is.
    list: [f32; 2],
    side: [f32; 2],
    /// How far it can go up.
    most: f32,
}
static SCROLL: Mutex<Scroll> = Mutex::new(Scroll { mine: None, list: [0.0; 2], side: [0.0; 2], most: 258.0 });
/// The mark at the side: where it is while the list is at its beginning, and by how much it goes down for each unit the list goes up (measured: 41 for 15.2).
const SIDE: [f32; 2] = [45.7, -2.697];
/// The last row stands so low when the list is all the way up.
const LOWEST: f32 = -412.0;
/// What the script wants, if somebody else than us has written it since.
fn wanted(now: f32, kept: &mut [f32; 2]) -> f32 {
    if now.to_bits() != kept[1].to_bits() {
        kept[0] = now;
    }
    kept[0]
}
/// An object of the menus has been brought up to date (every one of them, each frame): the list and the mark at its side are put where the pointer wants them.
/// (They are the second joints of the list and of its menu.)
pub fn placed(o: usize) {
    let name = menus::name_of(o);
    let (list, side) = (name == LIST, menus::is_options(name));
    if !(list || side) || get::<i32>(o + 0x290) < 2 || !menus::hangs_on(o, menus::top()) {
        return;
    }
    let mut s = SCROLL.lock().unwrap();
    let at = get::<usize>(o + 0x288) + 64 + 52;
    if list {
        let wants = wanted(get(at), &mut s.list);
        let to = s.mine.unwrap_or(wants);
        s.list[1] = to;
        put(at, to);
    } else {
        let wants = wanted(get(at), &mut s.side);
        let to = s.mine.map_or(wants, |m| SIDE[0] + m * SIDE[1]);
        s.side[1] = to;
        put(at, to);
    }
}
/// Whether the wheel is the list's: the pointer is in use on it.
pub fn scrolls() -> bool {
    menus::is_options(menus::top_name()) && SCROLL.lock().unwrap().mine.is_some()
}
/// The wheel over the list.
pub fn wheel(by: f32) {
    let mut s = SCROLL.lock().unwrap();
    if let Some(m) = s.mine {
        s.mine = Some((m - by * 70.0).clamp(0.0, s.most));
        // (Another row is under the pointer now.)
        MOVED.store(true, Relaxed);
    }
}
static MOVED: AtomicBool = AtomicBool::new(false);
/// Keys or a controller choose another row: the list is the script's again.
pub fn let_go() {
    SCROLL.lock().unwrap().mine = None;
}

/// So many "up"s or "down"s.
fn steps(from: usize, to: usize) -> Vec<u32> {
    vec![if to > from { button::DOWN } else { button::UP }; from.abs_diff(to)]
}
/// Before the engine works its menu. False: this menu isn't one of these.
pub fn look(menu: usize) -> bool {
    let mut p = POINTER.lock().unwrap();
    p.moved |= MOVED.swap(false, Relaxed);
    let Some(at) = p.at else { return true };
    let name = menus::top_name();
    let options = menus::is_options(name);
    // (Of any other menu only the signs, while it has no items of its own.)
    let click = std::mem::take(&mut p.click);
    if !(p.moved || click || p.held) {
        return true;
    }
    // (What was tapped for it is still under way.)
    if pads::taps() {
        p.click = click;
        return true;
    }
    if click {
        let l = seen(menu);
        if let Some(b) = button_under(&l, at) {
            pads::tap(&[b]);
            p.moved = false;
            return true;
        }
    }
    if name == menus::PAUSE {
        if click {
            // (While one is opened wide, none is where the front one stands.)
            let front = CARDS.iter().filter_map(|n| menus::thing_on(menu, *n)).any(|o| (menus::place_of(o)[0] + 398.0).abs() < 6.0);
            let b = [(FRONT, button::CROSS), (NEXT, button::R2), (BEFORE, button::L2)].into_iter().find(|(r, _)| r.has(at)).map(|x| x.1);
            if let Some(b) = b.filter(|_| front) {
                pads::tap(&[b]);
            }
        }
        p.moved = false;
        return true;
    }
    if !options {
        // (A menu that keeps its items itself, or one with nothing but its signs.)
        p.click = click;
        return false;
    }
    let mut rows: Vec<(usize, Kind, f32)> = ROWS.iter().flat_map(|(n, k)| menus::things_on(menu, *n).into_iter().map(|o| (o, *k, menus::place_of(o)[1]))).collect();
    rows.sort_by(|a, b| b.2.total_cmp(&a.2));
    // A bar that is pulled goes on wherever the pointer is.
    if let Some((o, was)) = p.pulls {
        if !p.held {
            p.pulls = None;
        } else if rows.iter().any(|r| r.0 == o) {
            let to = bar_step(at[0]);
            if to != was {
                p.pulls = Some((o, to));
                pads::tap(&vec![if to > was { button::RIGHT } else { button::LEFT }; to.abs_diff(was) as usize]);
            }
            return true;
        }
    }
    let chosen = rows.iter().position(|r| menus::texts_of(r.0).first().is_some_and(|t| get::<u32>(*t + 0x1dc) == CHOSEN));
    let (Some(now), true) = (chosen, LIST_AT.has(at)) else {
        p.moved = false;
        return true;
    };
    {
        let mut s = SCROLL.lock().unwrap();
        if p.moved && s.mine.is_none() {
            s.mine = Some(s.list[1]);
        }
        s.most = (LOWEST - (rows.last().unwrap().2 - s.list[1])).max(0.0);
    }
    let under = rows.iter().position(|r| (r.2 - at[1]).abs() <= HALF);
    let Some(to) = under else {
        p.moved = false;
        return true;
    };
    if to != now && (p.moved || click) {
        p.moved = false;
        p.click = click;
        pads::tap(&steps(now, to));
        return true;
    }
    p.moved = false;
    if click && to == now {
        match rows[now].1 {
            Kind::Press => pads::tap(&[button::CROSS]),
            Kind::Values => pads::tap(&[button::RIGHT]),
            Kind::Bar => {
                // (Where it is now nobody says: down to nothing, then up.)
                let to = bar_step(at[0]);
                let mut l = vec![button::LEFT; BAR_STEPS as usize];
                l.extend(vec![button::RIGHT; to as usize]);
                pads::tap(&l);
                p.pulls = Some((rows[now].0, to));
            }
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_sign_alone_takes_the_text_beside_it_along() {
        let t = |l: f32, r: f32, sign: Option<u32>, alone: bool| Seen { at: Rect::new(l, 480.0, r, 520.0), sign, alone };
        let l = [t(-900.0, -866.0, Some(button::L2), true), t(-840.0, -650.0, None, false), t(700.0, 760.0, Some(button::CIRCLE), false)];
        assert_eq!(button_under(&l, [-880.0, 500.0]), Some(button::L2));
        assert_eq!(button_under(&l, [-700.0, 500.0]), Some(button::L2));
        assert_eq!(button_under(&l, [-300.0, 500.0]), None);
        assert_eq!(button_under(&l, [730.0, 500.0]), Some(button::CIRCLE));
    }
    #[test]
    fn a_bar_has_eleven_places() {
        assert_eq!((bar_step(-500.0), bar_step(-272.0), bar_step(-124.0), bar_step(24.0), bar_step(90.0)), (0, 0, 5, 10, 10));
    }
    #[test]
    fn the_script_is_heard_again_when_it_writes_anew() {
        // The script wants 60; the pointer put 10 there; that isn't taken for the script's wish.
        let mut kept = [0.0, 0.0];
        assert_eq!(wanted(60.0, &mut kept), 60.0);
        kept[1] = 10.0;
        assert_eq!(wanted(10.0, &mut kept), 60.0);
        assert_eq!(wanted(136.0, &mut kept), 136.0);
    }
}
