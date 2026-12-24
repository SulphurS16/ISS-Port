//! The gamma the game asks of the display: the player's "Brightness" in the game's own options. The PS4 applies it to all that is shown, on its way to the
//! television; here it is a step on the way to the window, left out while there is nothing to do (in the middle of the option, and in HDR, where the game's own
//! last step goes by the option).
//!
//! The engine hands over the option times 2.2/2.4, 1 in the middle. That a colour comes out as itself to that power, and not to one over it, says the same option's
//! way in HDR (0x1a67d0): light times 5.62 to the power of 1/that - 1, darker above 1 as the power is.

use super::core;
use super::resolve::Ours;
use gnm::gpu::{Access, Commands, Format, Image, Region};
use gnm::own::Own;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

static BEND: Own = Own::new("the display's gamma", include_bytes!("../../programs/bend.spv"));
static GAMMA: AtomicU32 = AtomicU32::new(0x3f80_0000);
pub fn set(gamma: f32) {
    if gamma.is_finite() && gamma > 0.0 {
        GAMMA.store(gamma.clamp(0.1, 4.0).to_bits(), Relaxed);
    }
}
/// None: pictures are shown as they are.
pub fn now() -> Option<f32> {
    Some(f32::from_bits(GAMMA.load(Relaxed))).filter(|g| (g - 1.0).abs() > 0.004 && !super::hdr::on())
}

/// The picture as it is and as it is shown, two for each of the window's pictures: with one of those the card is done when it comes round again.
static OURS: Mutex<Vec<Option<[Ours; 2]>>> = Mutex::new(Vec::new());
/// Sends a picture for the window's `turn`th one through it and hands on what is to be shown instead.
pub fn through(k: &mut Commands, p: &Image, turn: usize, gamma: f32, on: impl FnOnce(&mut Commands, &Image)) -> Result<(), String> {
    let (w, h) = (p.desc.width, p.desc.height);
    let mut all = OURS.lock().unwrap();
    if all.len() <= turn {
        all.resize_with(turn + 1, || None);
    }
    let new = all[turn].as_ref().is_none_or(|o| (o[0].image.desc.width, o[0].image.desc.height) != (w, h));
    if new {
        all[turn] = Some([Ours::new(Format::RGBA8, (w, h))?, Ours::new(Format::RGBA8, (w, h))?]);
    }
    let (Some([from, to]), Some(bend)) = (all[turn].as_ref(), BEND.pipeline(core().g)) else { return Err("the port's own programs aren't there".into()) };
    if new {
        k.image(&from.image, Access::Nothing, Access::CopyTo);
        k.image(&to.image, Access::Nothing, Access::Storage);
        k.barriers();
    }
    let whole = Region { mip: 0, layer: 0, layers: 1, offset: [0; 3], size: [w, h, 1] };
    k.blit(p, &whole, &from.image, &whole, false);
    k.buffers(Access::CopyTo, Access::All);
    k.barriers();
    k.compute(bend, &[w, h, from.slots.first, to.slots.first, gamma.to_bits()], w.div_ceil(8), h.div_ceil(8), 1);
    k.buffers(Access::Storage, Access::CopyFrom);
    k.barriers();
    on(k, &to.image);
    Ok(())
}
/// The same for a picture read back (test runs' pictures show what the display does): four bytes a pixel, the last one left as it is.
pub fn bent(px: &mut [u8], gamma: f32) {
    let to: [u8; 256] = std::array::from_fn(|i| ((i as f32 / 255.0).powf(gamma) * 255.0 + 0.5) as u8);
    px.as_chunks_mut::<4>().0.iter_mut().for_each(|p| p[..3].iter_mut().for_each(|c| *c = to[*c as usize]));
}
