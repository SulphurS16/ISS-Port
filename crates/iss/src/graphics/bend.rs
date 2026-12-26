//! How bright the picture is on its way to the window.
//!
//! **The player's "Brightness" in the game's own options** is a curve of the PS4's video output, which the engine hands the option times 2.2/2.4 (1 in the middle), and a
//! factor on the scene (0x1a67d0: light times 5.62 to the power of 1/that - 1). Both together keep the middle where it is, 5.62 being one over the grey in the middle:
//! above 1 the curve lifts what is dark, by one over that number, and the factor takes back what that does to the middle. The factor is the game's own work; the curve is
//! drawn here. (Until 2026-12-24 it was drawn the wrong way round, so that the option did the reverse. Read together by the owner's First Light port, 61753aa.) In HDR
//! the PS4 leaves the curve out, and the option does the reverse there of what it says; here it counts then, too.
//!
//! **In HDR** the game's white is at about 108 nits, made for a dark room. The player has it as bright as the rest of the desktop, or any share of the PS4's
//! (`display.hdr_brightness`).

use super::core;
use super::resolve::Ours;
use gnm::gpu::{Access, Commands, Format, Image, Region};
use gnm::own::Own;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

pub(super) static BEND: Own = Own::new("the display's gamma", include_bytes!("../../programs/bend.spv"));
static GAMMA: AtomicU32 = AtomicU32::new(0x3f80_0000);
pub fn set(gamma: f32) {
    if gamma.is_finite() && gamma > 0.0 {
        GAMMA.store(gamma.clamp(0.1, 4.0).to_bits(), Relaxed);
    }
}
/// In percent of the PS4's in HDR; nought: with white where the system has it on that screen.
static BRIGHT: AtomicU32 = AtomicU32::new(0);
pub fn bright(percent: u32) {
    BRIGHT.store(percent, Relaxed);
}
/// Where the system has ordinary white on the screen the window is on, and the brightest that shows, in nits.
static SCREEN: Mutex<(f32, f32)> = Mutex::new((80.0, 80.0));
pub fn screen(white: f32, most: f32) {
    *SCREEN.lock().unwrap() = (white, most);
}
/// White in the game's texts and movies in HDR, in nits; the brightest a screen is taken to show that doesn't say.
const WHITE: f32 = 108.0;
const MOST: f32 = 1000.0;

/// What is done to the picture: every colour to a power; in HDR (`scale` above nought) about 100 nits, then so many times its light, and no more nits than the screen has.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Light {
    pub power: f32,
    pub scale: f32,
    pub peak: f32,
}
/// None: pictures are shown as they are.
pub fn now() -> Option<Light> {
    if !super::hdr::on() {
        return light(f32::from_bits(GAMMA.load(Relaxed)), None);
    }
    // (The engine hands the display nothing then: the option itself.)
    // SAFETY: a number of the engine's data.
    let gamma = unsafe { *(host::at(OPTION) as *const f32) } * (2.2 / 2.4);
    light(if (0.1..4.0).contains(&gamma) { gamma } else { 1.0 }, Some((BRIGHT.load(Relaxed), *SCREEN.lock().unwrap())))
}
/// Where the engine keeps the option: 2.4/2.2 in the middle.
const OPTION: u32 = 0xefb3f0;
fn light(gamma: f32, hdr: Option<(u32, (f32, f32))>) -> Option<Light> {
    let power = if (gamma - 1.0).abs() > 0.004 { 1.0 / gamma } else { 1.0 };
    let l = match hdr {
        None => Light { power, scale: 0.0, peak: 0.0 },
        Some((percent, (white, most))) => {
            let scale = if percent == 0 { (white / WHITE).clamp(1.0, 4.0) } else { percent as f32 / 100.0 };
            Light { power, scale, peak: if most > 250.0 { most } else { MOST } }
        }
    };
    (power != 1.0 || hdr.is_some() && (l.scale - 1.0).abs() > 0.004).then_some(l)
}
impl Light {
    /// The program's own reckoning (`bend.comp`), for test runs' pictures: light in nits.
    pub fn brighter(&self, nits: [f32; 3]) -> [f32; 3] {
        let m = nits.into_iter().fold(0.0, f32::max);
        if m <= 0.0 {
            return nits;
        }
        let (mut to, from) = (100.0 * (m / 100.0).powf(self.power) * self.scale, 0.5 * self.peak);
        if to > from {
            to = from + (self.peak - from) * (1.0 - ((from - to) / (self.peak - from)).exp());
        }
        nits.map(|n| n * to / m)
    }
}

/// The picture as it is and as it is shown, two for each of the window's pictures: with one of those the card is done when it comes round again.
static OURS: Mutex<Vec<Option<[Ours; 2]>>> = Mutex::new(Vec::new());
/// Sends a picture for the window's `turn`th one through it and hands on what is to be shown instead.
pub fn through(k: &mut Commands, p: &Image, turn: usize, light: Light, on: impl FnOnce(&mut Commands, &Image)) -> Result<(), String> {
    let (w, h) = (p.desc.width, p.desc.height);
    // (Ten bits a colour in HDR.)
    let format = if light.scale > 0.0 { Format(24) } else { Format::RGBA8 };
    let mut all = OURS.lock().unwrap();
    if all.len() <= turn {
        all.resize_with(turn + 1, || None);
    }
    let new = all[turn].as_ref().is_none_or(|o| (o[0].image.desc.width, o[0].image.desc.height, o[0].image.desc.format) != (w, h, format));
    if new {
        all[turn] = Some([Ours::new(format, (w, h))?, Ours::new(format, (w, h))?]);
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
    k.compute(bend, &[w, h, from.slots.first, to.slots.first, light.power.to_bits(), light.scale.to_bits(), light.peak.to_bits()], w.div_ceil(8), h.div_ceil(8), 1);
    k.buffers(Access::Storage, Access::CopyFrom);
    k.barriers();
    on(k, &to.image);
    Ok(())
}
/// The same for a picture read back (test runs' pictures show what the display does): four bytes a pixel, the last one left as it is.
pub fn bent(px: &mut [u8], light: Light) {
    let to: [u8; 256] = std::array::from_fn(|i| ((i as f32 / 255.0).powf(light.power) * 255.0 + 0.5) as u8);
    px.as_chunks_mut::<4>().0.iter_mut().for_each(|p| p[..3].iter_mut().for_each(|c| *c = to[*c as usize]));
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_option_lifts_the_dark_and_keeps_the_middle() {
        assert_eq!((light(1.0, None), light(1.0, Some((100, (80.0, 80.0))))), (None, None));
        // At a tenth more than the middle: with the engine's factor on the scene the grey in the middle (18 % of the light) stays, what is darker gets brighter.
        let l = light(1.1, None).unwrap();
        let shown = |x: f32| ((x * 5.620_332f32.powf(1.0 / 1.1 - 1.0)).powf(1.0 / 2.2)).powf(l.power).powf(2.2);
        assert!((shown(0.178) / 0.178 - 1.0).abs() < 0.02 && shown(0.01) > 0.0115 && shown(0.9) < 0.9, "{} {} {}", shown(0.178), shown(0.01), shown(0.9));
    }
    #[test]
    fn as_bright_as_the_desktop() {
        // White of the game's at the desktop's 216 nits; nothing beyond the screen's brightest, everything still in its order.
        let l = light(1.0, Some((0, (216.0, 800.0)))).unwrap();
        assert_eq!(l, Light { power: 1.0, scale: 2.0, peak: 800.0 });
        assert!((l.brighter([108.0, 54.0, 0.0])[0] - 216.0).abs() < 0.1 && (l.brighter([108.0, 54.0, 0.0])[1] - 108.0).abs() < 0.1);
        let b = [150.0, 300.0, 600.0, 4000.0].map(|n| l.brighter([n; 3])[0]);
        assert!(b.windows(2).all(|w| w[0] < w[1]) && b[3] <= 800.0 && (b[0] - 300.0).abs() < 0.1, "{b:?}");
        // A screen that doesn't say how bright it can be; a dim desktop makes nothing darker than the PS4's.
        assert_eq!(light(1.0, Some((150, (80.0, 80.0)))).unwrap().peak, 1000.0);
        assert_eq!(light(1.0, Some((0, (80.0, 400.0)))), None);
    }
}
