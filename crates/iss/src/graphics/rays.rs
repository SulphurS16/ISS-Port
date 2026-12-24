//! Ray tracing in the place of some of the game's own steps (`gnm::rays`), where the card can.
//!
//! **Ambient occlusion** (`graphics.ray_traced_occlusion`): how open each point is, asked of the triangles themselves instead of the picture. The game's step works at
//! half the picture's size, and its smoothing after that stays, as does its use of the result.
//!
//! **The sun's shadows** (`graphics.ray_traced_shadows`): the game draws what stands in the sun's way in three rounds, near, middle and far, and has a step behind
//! each that puts its share into one picture of what the sun sees. Rays take those steps' place; the maps are drawn all the same, as particles and hair look at them.
//! The far round has two thirds of all triangles and so costs as much of the work: on request (`near`) it stays the game's.
//! (After the owner's First Light port, `crates/ifl/src/rays.rs`.)

use super::core;
use gnm::Core;
use gnm::rays::{Given, Places};
use gnm::shaders::{SAMPLER_MASK, SAMPLER_SHIFT};

/// Whether the card can.
pub fn can() -> bool {
    core().g.caps.rays
}

/// Where a step's table of descriptions lies: in its registers 12 and 13.
fn table(r: &[u32]) -> u64 {
    r[12] as u64 | (r[13] as u64) << 32
}
/// The number of an image described at a word of the table.
fn image(c: &Core, r: &[u32], word: u64) -> Option<u32> {
    c.space.read(table(r) + (word + 7) * 4)
}
/// The card's address of the constants described there.
fn constants(c: &Core, r: &[u32], word: u64) -> Option<[u32; 2]> {
    let at = |k: u64| c.space.read(table(r) + (word + k) * 4);
    let (b, at) = c.space.find(at(0)? as u64 | (at(1)? as u64 & 0xFFF) << 32)?;
    let a = b.address + at;
    Some([a as u32, (a >> 32) as u32])
}

/// The occlusion's step: how far everything is (registers 0 to 7), the surfaces' directions, its own constants. What was drawn into the directions is what its
/// rays meet.
fn occlusion_given(c: &Core, r: &[u32]) -> Option<Given> {
    let normals = image(c, r, 0)?;
    let [lo, hi] = constants(c, r, 8)?;
    Some(Given { meets: normals, words: vec![r[7], normals, lo, hi] })
}
/// The sun's steps: the map (registers 0 to 7), how it is looked at (8 to 11), how far everything is, the surfaces' marks and directions, the view, the map's
/// place.
fn sun_given(c: &Core, r: &[u32]) -> Option<Given> {
    let ([v0, v1], [m0, m1]) = (constants(c, r, 28)?, constants(c, r, 36)?);
    Some(Given { meets: r[7], words: vec![image(c, r, 0)?, image(c, r, 8)?, image(c, r, 16)?, r[11] >> SAMPLER_SHIFT & SAMPLER_MASK, v0, v1, m0, m1] })
}
// (Sixteen neighbours' rays go into each point of the occlusion in the end.)
const OCCLUSION: Places = Places { steps: &[0xb8c7_dc10_ca57_c945], on_map: false, most: 1, program: include_bytes!("../../programs/occlusion.frag.spv"), rays: 8, given: occlusion_given };
/// The sun's rounds, near, middle and far.
const ROUNDS: usize = 3;
const SUN: Places = Places { steps: &[0x7a9a_51cf_c498_5032, 0x17db_fb6e_e9d6_47e4], on_map: true, most: ROUNDS, program: include_bytes!("../../programs/sun.frag.spv"), rays: 4, given: sun_given };

fn put(which: usize, places: Option<Places>) -> Result<(), String> {
    // (Without the card there is nothing to switch: tests of the settings alone.)
    let Some(c) = super::CORE.get() else { return Ok(()) };
    c.rays.send(c.g, which, places)
}
pub fn occlusion(on: bool) -> Result<(), String> {
    put(0, on.then_some(OCCLUSION))
}
pub fn shadows(how: &str) -> Result<(), String> {
    put(1, (how != "off").then_some(Places { most: if how == "near" { ROUNDS - 1 } else { ROUNDS }, ..SUN }))
}
