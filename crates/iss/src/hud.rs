//! The HUD's size, its distance from the screen's edges, and on wide screens how far out it lies.
//!
//! What the HUD is made of hangs on things pegged to the screen's edges and corners (`ENGINE.md`, "Menus and HUD"). One function of the engine works out where
//! such a thing is (0x564cf0), and all that hangs on it follows; the player's wishes are added right behind it: as much larger or smaller about the corner it is
//! pegged to, and as much further in. What stands in the middle (the reticle, the texts) stays as it is. The menus have a size of their own (`menus`): that same
//! function makes them smaller where a screen is too narrow for them, and here they are made as small as the player wants them.
//!
//! The engine asks that function only when something of a thing has changed, so after a change of the wishes every pegged thing is told that it has (`look`). (After the owner's First Light port, `crates/ifl/src/hud.rs`.)

use crate::menus;
use host::{for_game, ours};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};

/// In hundredths: how large it is; how much of the picture's height lies between it and the edges besides the engine's own margin; how far out it lies on a wide
/// screen, nought as on a screen of 16:9, a hundred at the screen's own edges.
static SIZE: AtomicU32 = AtomicU32::new(100);
static EDGES: AtomicU32 = AtomicU32::new(0);
static WIDTH: AtomicU32 = AtomicU32::new(100);
static CHANGED: AtomicBool = AtomicBool::new(false);
/// One of the settings, if it is one of these.
pub fn set(key: &str, hundredths: u32) -> bool {
    let to = match key {
        "game.hud_size" => &SIZE,
        "game.hud_edges" => &EDGES,
        "game.hud_width" => &WIDTH,
        "game.menu_size" => {
            menus::set_size(hundredths);
            return true;
        }
        _ => return false,
    };
    if to.swap(hundredths, Relaxed) != hundredths {
        CHANGED.store(true, Relaxed);
    }
    true
}
/// The screen has another shape, or the menus another size: everything that goes by that has to go to its place anew.
pub fn again() {
    CHANGED.store(true, Relaxed);
}

/// Which edges a thing is pegged to; that it goes by what it hangs on instead.
const LEFT: u32 = 1;
const RIGHT: u32 = 2;
const TOP: u32 = 4;
const BOTTOM: u32 = 8;
const ITS_THING: u32 = 0x10;
/// The engine's own margin, in the menus' units (of which 1080 are the screen's height).
const MARGIN: f32 = 16.0;
mod at {
    pub const ON: usize = 0x38;
    pub const PEGS: usize = 0x4f4;
    pub const IN_WORLD: usize = 0x586;
    /// Of a thing's functions: it has changed.
    pub const HAS_CHANGED: usize = 0x118;
}
type Place = [[f32; 4]; 4];

/// How a thing pegged so is put: by how much it grows, about which point, and how far it goes besides.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Put {
    by: f32,
    about: [f32; 2],
    on: [f32; 2],
}
/// None: it isn't pegged to one of the screen's edges or corners, or stays as it is. `wide`: the screen's width in the menus' units.
fn put(pegs: u32, wide: f32, [size, edges, width]: [u32; 3]) -> Option<Put> {
    let side = |less: u32, more: u32| match (pegs & less != 0, pegs & more != 0) {
        (true, false) => -1.0,
        (false, true) => 1.0,
        _ => 0.0,
    };
    let at = [side(LEFT, RIGHT), side(BOTTOM, TOP)];
    if pegs & ITS_THING != 0 || at == [0.0; 2] {
        return None;
    }
    let edge = edges as f32 / 100.0 * 1080.0;
    // (On a screen of 16:9 or narrower there is nothing further out.)
    let out = (wide * 0.5 - 960.0).max(0.0) * (1.0 - width.min(100) as f32 / 100.0);
    let p = Put { by: size as f32 / 100.0, about: [at[0] * (wide * 0.5 - MARGIN), at[1] * (540.0 - MARGIN)], on: [-at[0] * (edge + out), -at[1] * edge] };
    (p.by != 1.0 || p.on.iter().any(|x| *x != 0.0)).then_some(p)
}
impl Put {
    /// A place on the screen: rows of its axes, then where it is.
    fn of(&self, m: &mut Place) {
        for r in &mut m[..3] {
            (r[0], r[1]) = (r[0] * self.by, r[1] * self.by);
        }
        for c in 0..2 {
            m[3][c] = self.about[c] + (m[3][c] - self.about[c]) * self.by + self.on[c];
        }
    }
}
fn wishes() -> [u32; 3] {
    [&SIZE, &EDGES, &WIDTH].map(|a| a.load(Relaxed))
}
/// Whether a thing is one of the HUD's own pieces: pegged, not in the world, and hanging on nothing of the menus' (a part of those goes with what it hangs on).
///
/// # Safety
/// One of the engine's things of the menus and the HUD.
unsafe fn pegs_of(o: usize) -> Option<u32> {
    // SAFETY: the caller's promise.
    let (pegs, on, in_world) = unsafe { (*((o + at::PEGS) as *const u32), *((o + at::ON) as *const usize), *((o + at::IN_WORLD) as *const u8)) };
    (pegs & 0xf != 0 && in_world == 0 && (on == 0 || !menus::is_theirs(on))).then_some(pegs)
}

/// Between two frames, on the game's main thread: after a change all of them are told, and get their places anew.
pub fn look() {
    if !CHANGED.swap(false, Relaxed) {
        return;
    }
    let mut l = Vec::new();
    menus::each(|o| {
        // SAFETY: from the engine's own lists.
        if unsafe { pegs_of(o) }.is_some() || menus::sized(o) {
            l.push(o);
        }
    });
    for o in l {
        // SAFETY: the engine's own function of the thing, as its own setter of pegs calls it (0x5652f0).
        unsafe {
            let f = *((*(o as *const usize) + at::HAS_CHANGED) as *const usize);
            std::mem::transmute::<usize, host::game_fn!(fn(usize, i32))>(f)(o, 1);
        }
    }
}

for_game! {
    /// Where a thing of the menus' and the HUD's is on the screen: its axes, then its place (0x564cf0).
    fn pegged(to: *mut Place, o: usize) -> *mut Place {
        let r = own::pegged()(to, o);
        let (w, size) = (wishes(), menus::size());
        if size != 1.0 && menus::sized(o) {
            // SAFETY: the place the engine has just worked out for one of its menus.
            unsafe { Put { by: size, about: [0.0; 2], on: [0.0; 2] }.of(&mut *to) };
        }
        if w != [100, 0, 100] {
            // SAFETY: the engine's own thing, and the place it has just worked out for it.
            unsafe {
                if let Some(p) = pegs_of(o).and_then(|pegs| put(pegs, menus::wide() as f32, w)) {
                    p.of(&mut *to);
                }
            }
        }
        r
    }
}
ours! {
    pegged(also): 0x564cf0, fn(*mut Place, usize) -> *mut Place, pegged;
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn corners_stay_corners() {
        // At the lower right, half as large: what was 100 from the corner's margin is 50 from it.
        let p = put(RIGHT | BOTTOM, 1920.0, [50, 0, 100]).unwrap();
        assert_eq!(p.about, [944.0, -524.0]);
        let mut m = [[2.0, 0.0, 0.0, 0.0], [0.0, 2.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [844.0, -424.0, 5.0, 1.0]];
        p.of(&mut m);
        assert_eq!((m[0][0], m[1][1], m[2][2], m[3]), (1.0, 1.0, 1.0, [894.0, -474.0, 5.0, 1.0]));
        // A tenth of the height further in, at the upper left.
        assert_eq!(put(LEFT | TOP, 1920.0, [100, 10, 100]).unwrap().on, [108.0, -108.0]);
        // 21:9 is 2580 units wide: at 16:9's edges, and half way out.
        assert_eq!([0, 50].map(|w| put(RIGHT, 2580.0, [100, 0, w]).unwrap().on), [[-330.0, 0.0], [-165.0, 0.0]]);
        // As the game has it; on 16:9 there is nothing further out; from edge to edge, in the middle, or by another thing: left alone.
        assert_eq!([put(RIGHT, 2580.0, [100, 0, 100]), put(RIGHT, 1920.0, [100, 0, 0])], [None, None]);
        assert_eq!([put(LEFT | RIGHT, 1920.0, [50, 0, 100]), put(0, 1920.0, [50, 0, 100]), put(RIGHT | ITS_THING, 1920.0, [50, 0, 100])], [None; 3]);
    }
}
