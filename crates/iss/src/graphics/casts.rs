//! The maps of shadows in the pictures between two frames.
//!
//! Whoever moves stands a little further on in such a picture. With the maps left as the frame had them he stood partly in his own shadow of a moment before: a back
//! went dark in every second picture. So a map is drawn again with the frame. Bones, and the corners the engine puts in their places by them, are the picture's
//! own by then; a thing's way into the map is made anew from where it is (`camera::Casts`).
//!
//! The engine draws each map by a job (0x442ba0; long ones with the help of others, 0x443030): a lamp's, one of the sun's rounds from near to far, or the rain's
//! (from above: where it is dry). The sun's far round, some 3,000 draws with points wider than anybody's step, is kept from the frame (`between::keep_apart`).
//!
//! (That they have to be drawn again: the owner's First Light port, `crates/ifl/src/between.rs`, and his Demon's Souls port, `render/between.rs`.)

use super::calls::{self, rd};
use super::camera::Light;
use super::core;
use std::sync::Mutex;
use std::sync::atomic::Ordering::Relaxed;

/// A job's context: what it was given; first in that, the light's own part of the engine.
const GIVEN: usize = 0xdea0;
/// There: the set of rounds it is one of (nothing: a lamp's), which of them; the view it sees the world with.
const SET: usize = 0xf0;
const ROUND: usize = 0xf8;
const VIEW: usize = 0x8d0;
/// The sun's set. (Two more look from above.)
const SUN: u32 = 0x7d45120;
/// These of its rounds are drawn again: 0 for faces in scenes (2 m wide), 1 near (19 m), 2 middle (70 m).
const NEAR: i32 = 3;

/// The lights whose maps are drawn again with the frame at hand.
static LIGHTS: Mutex<Vec<Light>> = Mutex::new(Vec::new());
pub fn lights() -> Vec<Light> {
    std::mem::take(&mut *LIGHTS.lock().unwrap())
}
/// The same, left there.
pub fn known() -> Vec<Light> {
    LIGHTS.lock().unwrap().clone()
}

/// (`ISS_CASTS=0`, to compare: the maps stay as the frame had them.)
static ON: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| !std::env::var("ISS_CASTS").is_ok_and(|v| v == "0"));

fn drawn(context: usize, its: host::game_fn!(fn(usize)), begins: bool) {
    let mut again = core().keeping.load(Relaxed) && *ON;
    if again {
        // SAFETY: the engine's own job, with a light's part in front of what it is given.
        unsafe {
            let light = rd::<usize>(rd::<usize>(context + GIVEN));
            let set = rd::<usize>(light + SET);
            again = set == 0 || set == host::at(SUN) && rd::<i32>(light + ROUND) < NEAR;
            if again && begins && let Some(l) = Light::of(std::slice::from_raw_parts(rd::<usize>(light + VIEW) as *const f32, Light::NUMBERS)) {
                LIGHTS.lock().unwrap().push(l);
            }
        }
    }
    if again {
        calls::repeat(context, true);
    }
    its(context);
    if again {
        calls::repeat(context, false);
    }
}
host::for_game! {
    fn map(context: usize) {
        drawn(context, own::map(), true)
    }
    fn rest(context: usize) {
        drawn(context, own::rest(), false)
    }
}
host::ours! {
    map(also): 0x442ba0, fn(usize), map;
    rest(also): 0x443030, fn(usize), rest;
}
