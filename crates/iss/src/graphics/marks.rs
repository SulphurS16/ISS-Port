//! The menus' and the HUD's shapes and letters in the pictures between two frames.
//!
//! A sign that hangs on something in the world ("Open Door", a mission's star) gets its place on the screen from the engine with every update. Left where the
//! frame had it, it hopped against the world behind it in every second picture as soon as the camera turned. A shape is an entry of the list all views share
//! (`poses`), so the next frame's place for it is known as early as everything else's, and it stands on the way there: whatever slides or grows on the HUD goes as
//! evenly. Letters are written corner by corner; those of a sign go with the sign (0x56c1c0 puts it in its place), all others with the box their text stands in: until 2026-12-27 they
//! stood still, and the opening's words went up in steps of the game's own rate, a menu's letters behind the box around them.
//!
//! (That such signs have to go along: the owner's Bloodborne port, `native/marks.rs`.)

use super::calls::rd;
use super::camera::{Camera, V3};
use super::core;
use super::poses::{Part, bits};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::sync::atomic::Ordering::Relaxed;

/// A sign: the thing of the world it hangs on, one or the other; where it stands on the screen; what itself hangs on.
const HANGS_ON: [usize; 2] = [0x5d0, 0x5d8];
const PLACE: usize = 0x190;
const ON: usize = 0x38;
/// A text: whose it is.
const WHOSE: usize = 0x88;
/// A text's box: the text's number, how it stands (1: in space, 2: flat on the screen, 0: like what it hangs on), and of that whether it stands in space.
const NUMBER: usize = 0x1a0;
const STANDS: usize = 0x24c;
const IN_SPACE: usize = 0x586;
/// Further than this from one frame to the next (in the menus' units, 1080 to the screen's height) something was put somewhere else.
const FAR: f32 = 300.0;

/// Where the signs stand, by the last update, and which frame it is that one behind (`between::number`).
#[derive(Default)]
struct Signs {
    number: u64,
    places: HashMap<usize, [f32; 2]>,
}
/// (Of the last two updates, one in each place: the pictures in front of a frame may still be made when the game is at the next one's.)
static SIGNS: std::sync::LazyLock<Mutex<[Signs; 2]>> = std::sync::LazyLock::new(Default::default);
fn newest(l: &[Signs; 2]) -> &Signs {
    &l[(l[1].number > l[0].number) as usize]
}
/// What of them is drawn in the frame at hand.
#[derive(Default)]
pub struct Drawn {
    /// Shapes: their four rows, and by which names they are found again.
    pub shapes: HashMap<[u32; 12], Part>,
    /// Letters: where their corners lie, how many numbers, and which sign they belong to.
    pub letters: Vec<(u64, usize, usize)>,
    /// The same of letters that hang on no sign: whose box they are.
    pub texts: Arc<Vec<(u64, usize, Text)>>,
    /// The same of letters that stand at a place in the world.
    pub in_world: Vec<(u64, usize, V3)>,
    places: HashMap<usize, [f32; 2]>,
}
static DRAWN: Mutex<Option<Drawn>> = Mutex::new(None);
/// How far a text is shifted in its box, across and down (the opening's words and the credits go up so): where the box says it to each of the two ways it is drawn.
pub const SHIFTED: [[usize; 2]; 2] = [[0x1f0, 0x1f4], [0x214, 0x220]];
/// A text's box, and what where its letters stand goes by: what it is (its class, its text's number, what it hangs on); where it stands on the screen; how far its text is shifted in it, and
/// the two rows that turn such a shift into one on the screen.
#[derive(Clone)]
pub struct Text {
    at: usize,
    shifted: [usize; 2],
    is: [u64; 3],
    place: [f32; 2],
    shift: [f32; 2],
    rows: [[f32; 2]; 2],
}
/// Of anything that hangs on something: its place on that, by which of its joints it hangs (if by one: a byte), and where the joints of that lie (four rows each, the first behind another one).
/// The engine puts the two together when it draws (0x5ab1f0).
const HERE: usize = 0x120;
const JOINT: usize = 0xec;
const BY_JOINT: usize = 0xf0;
const JOINTS: usize = 0x288;
impl Text {
    /// The box at `at` as it is now. (Asked of the system: once its frame is over it may have gone, and its memory with it.)
    fn of(at: usize, shifted: [usize; 2]) -> Option<Text> {
        fn bytes<const N: usize>(at: usize) -> Option<[u8; N]> {
            let mut b = [0; N];
            sys::memory::peek(at, &mut b).then_some(b)
        }
        let word = |b: &[u8], at: usize| u64::from_le_bytes(b[at..at + 8].try_into().unwrap());
        let floats = |b: &[u8], at: [usize; 2]| at.map(|a| f32::from_le_bytes(b[a..a + 4].try_into().unwrap()));
        let b: [u8; SHIFTED[1][1] + 4] = bytes(at)?;
        let (on, here) = (word(&b, ON), floats(&b, [HERE, HERE + 4]));
        let place = if on != 0 && b[BY_JOINT] != 0 {
            let joints = u64::from_le_bytes(bytes(on as usize + JOINTS)?) as usize;
            let j: [u8; 0x40] = bytes(joints + 0x40 + (word(&b, JOINT) as u32 as i32).max(0) as usize * 0x40)?;
            let (across, down, own) = (floats(&j, [0, 4]), floats(&j, [0x10, 0x14]), floats(&j, [0x30, 0x34]));
            [0, 1].map(|k| here[0] * across[k] + here[1] * down[k] + own[k])
        } else {
            here
        };
        Some(Text { at, shifted, is: [word(&b, 0), word(&b, NUMBER), on], place, shift: floats(&b, shifted), rows: [[0.0; 2]; 2] })
    }
    /// The one that is being written with this matrix, if it stands flat on the screen.
    fn flat(at: usize, shifted: [usize; 2], matrix: usize) -> Option<Text> {
        // SAFETY: the engine's own box, whose letters it is writing just now, and four rows it has made for that.
        let (flat, m) = unsafe {
            let flat = match (rd::<i32>(at + STANDS), rd::<usize>(at + ON)) {
                (0, on) => on == 0 || rd::<u8>(on + IN_SPACE) == 0,
                (how, _) => how == 2,
            };
            (flat, rd::<[f32; 8]>(matrix))
        };
        flat.then(|| Some(Text { rows: [[m[0], m[1]], [m[4], m[5]]], ..Text::of(at, shifted)? })).flatten()
    }
    /// How far it goes on to the next frame, once the engine has put it there.
    pub fn way(&self) -> Option<[f32; 2]> {
        let next = Text::of(self.at, self.shifted).filter(|t| t.is == self.is)?;
        let shift = [0, 1].map(|k| next.shift[k] - self.shift[k]);
        way(self.place, [0, 1].map(|k| next.place[k] + shift[0] * self.rows[0][k] + shift[1] * self.rows[1][k]))
    }
}
/// From one place to the next, if it goes anywhere and isn't put somewhere else.
fn way(now: [f32; 2], next: [f32; 2]) -> Option<[f32; 2]> {
    let d = [next[0] - now[0], next[1] - now[1]];
    (d.iter().all(|x| x.abs() < FAR) && d != [0.0; 2]).then_some(d)
}
fn drawn(f: impl FnOnce(&mut Drawn)) {
    f(DRAWN.lock().unwrap().get_or_insert_default());
}

/// Shapes `range` (from, to) of a view's list are drawn on the screen.
pub fn shapes(view: usize, range: usize) {
    if !core().keeping.load(Relaxed) {
        return;
    }
    // SAFETY: the engine's own list, whole while it is drawn from.
    unsafe {
        let (entries, order) = (rd::<usize>(view + 0x4db8), rd::<usize>(view + 0x4dc0));
        drawn(|d| {
            for i in range as u32 as usize..range >> 32 {
                let e = entries + rd::<u16>(order + 8 * i) as usize * 0x80;
                d.shapes.insert(bits(&rd::<[f32; 16]>(e + 0x40)), (rd(e + 0x10), rd(e + 0x18)));
            }
        });
    }
}
/// The sign a thing of the HUD is, or hangs on. (A text can also belong to something in the world, a screen or a wall. What stands in such a one at the same place is no
/// other thing: followed all the same, the game stopped in the Paper Trail's fifth mission.)
fn sign_of(mut thing: usize) -> Option<usize> {
    let s = SIGNS.lock().unwrap();
    let s = newest(&s);
    for _ in 0..8 {
        if thing == 0 || s.places.is_empty() {
            return None;
        }
        if s.places.contains_key(&thing) {
            return Some(thing);
        }
        if !crate::menus::is_a_thing(thing) {
            return None;
        }
        // SAFETY: the engine's own things, which are drawn now.
        thing = unsafe { rd(thing + ON) };
    }
    None
}
/// Letters were written: `n` of them from `at` on, of the thing `owner`, of the text in the box `text`, whose shift it says there, by a matrix (none: they are the port's own).
pub fn letters(at: usize, n: usize, owner: usize, text: Option<(usize, [usize; 2], usize)>) {
    if n == 0 || !core().keeping.load(Relaxed) {
        return;
    }
    if let Some(s) = sign_of(owner) {
        drawn(|d| d.letters.push((at as u64, n * 28, s)));
    } else if let Some(t) = text.and_then(|(t, s, m)| Text::flat(t, s, m)) {
        drawn(|d| Arc::make_mut(&mut d.texts).push((at as u64, n * 28, t)));
    }
}
/// The same at a place in the world.
pub fn letters_in_world(at: usize, n: usize, place: V3) {
    if n > 0 && core().keeping.load(Relaxed) {
        drawn(|d| d.in_world.push((at as u64, n * 28, place)));
    }
}
/// By how much a place in the world goes on over the screen, in the menus' units, from one camera to the next.
pub fn way_in_world(place: V3, now: &Camera, next: &Camera) -> Option<[f32; 2]> {
    let on = |c: &Camera| c.sees(std::array::from_fn(|k| place[k] - c.place[k]));
    let (a, b) = (on(now)?, on(next)?);
    let half = [crate::menus::wide() as f64 * 0.5, 540.0];
    let d: [f32; 2] = std::array::from_fn(|k| ((b[k] - a[k]) * half[k]) as f32);
    d.iter().all(|x| x.abs() < FAR).then_some(d)
}
/// The thing a text belongs to.
pub fn owner(text: usize) -> usize {
    // SAFETY: the engine's own text, which is being written.
    unsafe { rd(text + WHOSE) }
}

/// How far the texts of a frame went on to the one behind it, read as that one was handed over; and the last frame's texts. By the frames' numbers.
static WENT_ON: Mutex<(u64, Vec<Option<[f32; 2]>>)> = Mutex::new((0, Vec::new()));
static TEXTS: Mutex<Option<(u64, Arc<Vec<(u64, usize, Text)>>)>> = Mutex::new(None);
/// What was drawn in the frame that is handed over now, of that number. `goes`: the game goes on to its next frame before the pictures in front of this one are made, and moves the texts in it: so how far
/// those of the frame before went is read now.
pub fn of_this(number: u64, goes: bool) -> Drawn {
    let mut d = DRAWN.lock().unwrap().take().unwrap_or_default();
    if !d.letters.is_empty() {
        d.places = newest(&SIGNS.lock().unwrap()).places.clone();
    }
    let last = std::mem::replace(&mut *TEXTS.lock().unwrap(), goes.then(|| (number, d.texts.clone())));
    if let Some((n, l)) = last.filter(|l| goes && l.0 + 1 == number) {
        *WENT_ON.lock().unwrap() = (n, l.iter().map(|t| t.2.way()).collect());
    }
    d
}
impl Drawn {
    /// How far the sign of some letters goes on to the frame behind `number`.
    pub fn way(&self, sign: usize, number: u64) -> Option<[f32; 2]> {
        let s = SIGNS.lock().unwrap();
        let s = &s[number as usize % 2];
        let (now, next) = (self.places.get(&sign)?, s.places.get(&sign).filter(|_| s.number == number)?);
        way(*now, *next)
    }
    /// How far each of its texts goes on to the frame behind `number`: as it was read when that one was handed over, or where they are now, as long as it wasn't.
    pub fn texts_go(&self, number: u64) -> Vec<Option<[f32; 2]>> {
        let read = || Some(WENT_ON.lock().unwrap()).filter(|w| w.0 == number).map(|w| w.1.clone());
        read().unwrap_or_else(|| {
            let l = self.texts.iter().map(|t| t.2.way()).collect();
            // (It may have been handed over meanwhile, and the game be on its way.)
            read().unwrap_or(l)
        })
    }
}

/// What a shape is drawn with a part `f` of the way from where it is (`now`) to where the next frame has it. `drawn`: what it is drawn with now, its rows and
/// then the screen's own scale. None: it stays.
pub fn shape(now: &[f32; 16], next: &[f32; 16], drawn: &[f32], f: f32) -> Option<[f32; 16]> {
    if now == next || (0..2).any(|k| !((next[12 + k] - now[12 + k]).abs() < FAR)) {
        return None;
    }
    // (By whichever row says most of it.)
    let scale = |k: usize| {
        let r = (0..3).max_by(|a, b| now[4 * a + k].abs().total_cmp(&now[4 * b + k].abs()))?;
        (now[4 * r + k].abs() > 1e-6).then(|| drawn[4 * r + k] / now[4 * r + k])
    };
    let s = [scale(0)?, scale(1)?];
    let mut m: [f32; 16] = drawn.get(..16)?.try_into().ok()?;
    for r in 0..4 {
        for k in 0..2 {
            m[4 * r + k] += f * (next[4 * r + k] - now[4 * r + k]) * s[k];
        }
    }
    Some(m)
}

host::for_game! {
    /// A sign's update.
    fn sign(o: usize) -> u64 {
        let r = own::sign()(o);
        // SAFETY: the engine's own.
        unsafe {
            if HANGS_ON.iter().any(|h| rd::<usize>(o + h) != 0) && core().keeping.load(Relaxed) {
                let number = super::between::number();
                let mut s = SIGNS.lock().unwrap();
                let s = &mut s[number as usize % 2];
                if s.number != number {
                    s.number = number;
                    s.places.clear();
                }
                s.places.insert(o, rd(o + PLACE));
            }
        }
        r
    }
}
host::ours! {
    sign(also): 0x56c1c0, fn(usize) -> u64, sign;
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_shape_on_its_way() {
        // Twice as large as its mesh, at (100, -50) of a screen of 1920 x 1080; next it is three times as large and further to the right.
        let at = |size: f32, x: f32| -> [f32; 16] { [size, 0.0, 0.0, 0.0, 0.0, size, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, x, -50.0, 0.0, 1.0] };
        let on = |m: [f32; 16]| -> [f32; 16] { std::array::from_fn(|i| m[i] * match i % 4 { 0 => 1.0 / 960.0, 1 => 1.0 / 540.0, _ => 1.0 }) };
        let m = shape(&at(2.0, 100.0), &at(3.0, 160.0), &on(at(2.0, 100.0)), 0.5).unwrap();
        assert!(m.iter().zip(&on(at(2.5, 130.0))).all(|(a, b)| (a - b).abs() < 1e-6), "{m:?}");
        assert_eq!(shape(&at(2.0, 100.0), &at(2.0, 100.0), &on(at(2.0, 100.0)), 0.5), None);
        assert_eq!(shape(&at(2.0, 100.0), &at(2.0, 900.0), &on(at(2.0, 100.0)), 0.5), None);
    }
}
