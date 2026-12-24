//! The menus' and the HUD's shapes and letters in the pictures between two frames.
//!
//! A sign that hangs on something in the world ("Open Door", a mission's star) gets its place on the screen from the engine with every update. Left where the
//! frame had it, it hopped against the world behind it in every second picture as soon as the camera turned. A shape is an entry of the list all views share
//! (`poses`), so the next frame's place for it is known as early as everything else's, and it stands on the way there: whatever slides or grows on the HUD goes as
//! evenly. Letters are written corner by corner; those of a sign go with the sign (0x56c1c0 puts it in its place).
//!
//! (That such signs have to go along: the owner's Bloodborne port, `native/marks.rs`.)

use super::calls::rd;
use super::camera::{Camera, V3};
use super::core;
use super::poses::{Part, bits};
use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::Ordering::Relaxed;

/// A sign: the thing of the world it hangs on, one or the other; where it stands on the screen; what itself hangs on.
const HANGS_ON: [usize; 2] = [0x5d0, 0x5d8];
const PLACE: usize = 0x190;
const ON: usize = 0x38;
/// A text: whose it is.
const WHOSE: usize = 0x88;
/// Further than this from one frame to the next (in the menus' units, 1080 to the screen's height) something was put somewhere else.
const FAR: f32 = 300.0;

/// Where the signs stand, by the last update, and which frame it is that one behind (`between::number`).
#[derive(Default)]
struct Signs {
    number: u64,
    places: HashMap<usize, [f32; 2]>,
}
static SIGNS: std::sync::LazyLock<Mutex<Signs>> = std::sync::LazyLock::new(Default::default);
/// What of them is drawn in the frame at hand.
#[derive(Default)]
pub struct Drawn {
    /// Shapes: their four rows, and by which names they are found again.
    pub shapes: HashMap<[u32; 12], Part>,
    /// Letters: where their corners lie, how many numbers, and which sign they belong to.
    pub letters: Vec<(u64, usize, usize)>,
    /// The same of letters that stand at a place in the world.
    pub in_world: Vec<(u64, usize, V3)>,
    places: HashMap<usize, [f32; 2]>,
}
static DRAWN: Mutex<Option<Drawn>> = Mutex::new(None);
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
/// Letters were written: `n` of them from `at` on, of the thing `owner`.
pub fn letters(at: usize, n: usize, owner: usize) {
    if n > 0 && core().keeping.load(Relaxed) && let Some(s) = sign_of(owner) {
        drawn(|d| d.letters.push((at as u64, n * 28, s)));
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

/// What was drawn in the frame that is handed over now.
pub fn of_this() -> Drawn {
    let mut d = DRAWN.lock().unwrap().take().unwrap_or_default();
    if !d.letters.is_empty() {
        d.places = SIGNS.lock().unwrap().places.clone();
    }
    d
}
impl Drawn {
    /// How far the sign of some letters goes on to the frame behind `number`.
    pub fn way(&self, sign: usize, number: u64) -> Option<[f32; 2]> {
        let s = SIGNS.lock().unwrap();
        let (now, next) = (self.places.get(&sign)?, s.places.get(&sign).filter(|_| s.number == number)?);
        let d = [next[0] - now[0], next[1] - now[1]];
        (d.iter().all(|x| x.abs() < FAR) && d != [0.0; 2]).then_some(d)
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
