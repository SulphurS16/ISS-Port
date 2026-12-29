//! The picture on its way to the window: how large, how dark, how bright.
//!
//! **As the console sends it out.** The numbers the game's last step writes stand for light by the curve of computers' displays (sRGB); the PS4's video output sends them out by that of televisions
//! (BT.709): 32 of 255 as 17, 64 as 48, 128 as 115, 200 as 194, white as white. So the dark parts are darker there than the numbers say on a computer's display. (Found by the owner's First Light port,
//! 0d8fccd, against recordings of a PS4 and a PS4 Pro; the owner had this game's held against them too, 2026-12-29. Until then its dark parts were up to 1.4 times as light here.)
//!
//! **The player's "Brightness" in the game's own options** is a curve of the PS4's video output behind that, which the engine hands the option times 2.2/2.4 (1 in the middle), and a
//! factor on the scene (0x1a67d0: light times 5.62 to the power of 1/that - 1). Both together keep the middle where it is, 5.62 being one over the grey in the middle:
//! above 1 the curve lifts what is dark, by one over that number, and the factor takes back what that does to the middle. The factor is the game's own work; the curve is
//! drawn here. (Until 2026-12-24 it was drawn the wrong way round, so that the option did the reverse. Read together by the owner's First Light port, 61753aa.) In HDR
//! the PS4 leaves the curve out, and the option does the reverse there of what it says; here it counts then, too.
//!
//! **In HDR** the picture is in HDR10's terms already, and the game's white is at about 108 nits, made for a dark room. The player has it as bright as the rest of the desktop, or any share of the PS4's
//! (`display.hdr_brightness`).
//!
//! All of it is one draw into the window's image (`programs/show.frag`). (Until 2026-12-29 a picture was copied there, and went through a program between two more copies where something was to be done to it.)

use super::core;
use gnm::gpu::{Commands, Filter, Format, Image, Load, Pass, Pipeline, PipelineDesc, Rect, SamplerDesc, Slots, Topology, View, ViewDesc, ViewKind, Viewport, Wrap, usage};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::{LazyLock, Mutex};

/// Off, to compare (`television off` in a script, `ISS_TELEVISION=0`): the numbers go out as the game writes them.
pub static TELEVISION: LazyLock<AtomicBool> = LazyLock::new(|| AtomicBool::new(std::env::var("ISS_TELEVISION").map_or(true, |v| v != "0")));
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

/// What is done to the picture: sent out as to a television, then every colour to a power; in HDR (`scale` above nought) about 100 nits, then so many times its light, and no more nits than the screen has.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Light {
    pub television: bool,
    pub power: f32,
    pub scale: f32,
    pub peak: f32,
}
pub fn now() -> Light {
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
fn light(gamma: f32, hdr: Option<(u32, (f32, f32))>) -> Light {
    let power = if (gamma - 1.0).abs() > 0.004 { 1.0 / gamma } else { 1.0 };
    let Some((percent, (white, most))) = hdr else { return Light { television: TELEVISION.load(Relaxed), power, scale: 0.0, peak: 0.0 } };
    let scale = if percent == 0 { (white / WHITE).clamp(1.0, 4.0) } else { percent as f32 / 100.0 };
    // (Nothing to be done: the picture as it is.)
    let scale = if power == 1.0 && (scale - 1.0).abs() <= 0.004 { 0.0 } else { scale };
    Light { television: false, power, scale, peak: if most > 250.0 { most } else { MOST } }
}
/// What the console's video output makes of a number, from 0 to 1.
fn sent(v: f32) -> f32 {
    let l = if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
    if l < 0.018 { 4.5 * l } else { 1.099 * l.powf(0.45) - 0.099 }
}
impl Light {
    /// The program's own reckoning (`show.frag`), for test runs' pictures: light in nits.
    pub fn brighter(&self, nits: [f32; 3]) -> [f32; 3] {
        let m = nits.into_iter().fold(0.0, f32::max);
        if m <= 0.0 || self.scale == 0.0 {
            return nits;
        }
        let (mut to, from) = (100.0 * (m / 100.0).powf(self.power) * self.scale, 0.5 * self.peak);
        if to > from {
            to = from + (self.peak - from) * (1.0 - ((from - to) / (self.peak - from)).exp());
        }
        nits.map(|n| n * to / m)
    }
}

/// What each of the window's images was last drawn from, with its entry in the card's table: when the image comes round again the card is done with that.
static FROM: Mutex<Vec<Option<(Slots, View)>>> = Mutex::new(Vec::new());
/// How a picture gets into the window's `turn`th image: its number in the table, and what draws it there.
pub struct Way(u32, &'static Pipeline);
pub fn way(p: &Image, turn: usize, window: Format) -> Result<Way, String> {
    let g = core().g;
    let draws = draws(window).as_ref().map_err(|e| e.clone())?;
    let view = g.view(p, &ViewDesc { kind: ViewKind::D2, format: p.desc.format, mip: 0, mips: 1, layer: 0, layers: 1, stencil: false, swizzle: gnm::gpu::IDENTITY, usage: usage::SAMPLED })?;
    let mut all = FROM.lock().unwrap();
    if all.len() <= turn {
        all.resize_with(turn + 1, || None);
    }
    let slots = match all[turn].take() {
        Some((s, _)) => s,
        None => g.slots(1)?,
    };
    g.put(&[(slots.first, &view, false)]);
    let first = slots.first;
    all[turn] = Some((slots, view));
    Ok(Way(first, draws))
}
/// What draws into windows of a format. (Made at the start with the port's other programs.)
fn draws(window: Format) -> &'static Result<Pipeline, String> {
    static DRAWS: Mutex<Vec<(Format, &'static Result<Pipeline, String>)>> = Mutex::new(Vec::new());
    let mut l = DRAWS.lock().unwrap();
    if let Some(p) = l.iter().find(|x| x.0 == window) {
        return p.1;
    }
    let make = || {
        let g = core().g;
        let module = |b: &[u8]| g.module(&b.as_chunks::<4>().0.iter().map(|w| u32::from_le_bytes(*w)).collect::<Vec<_>>());
        let (v, f) = (module(include_bytes!("../../programs/over.vert.spv"))?, module(include_bytes!("../../programs/show.frag.spv"))?);
        let mut d = PipelineDesc { vertex: Some(&v), pixel: Some(&f), topology: Topology::Triangles, samples: 1, ..Default::default() };
        d.colors[0] = window;
        d.blend[0].mask = 15;
        g.graphics(&d)
    };
    l.push((window, Box::leak(Box::new(make()))));
    l[l.len() - 1].1
}
/// Ahead of the first picture, for the windows there are: ordinary ones of either kind, HDR's.
pub(super) fn draws_ahead() {
    [Format::BGRA8, Format::RGBA8, Format(24)].into_iter().for_each(|f| _ = draws(f));
}
/// Draws a picture of that size into the window's image (`to`, so large), from there on in it and as large as said, black around it. Outside of any pass, with both ready for it.
pub fn show(k: &mut Commands, way: &Way, size: (u32, u32), to: &View, window: (u32, u32), (from, shown): ([i32; 3], [u32; 3]), light: Light) {
    let smooth = SamplerDesc { min: Filter::Linear, mag: Filter::Linear, mip: Filter::Nearest, wrap: [Wrap::Clamp; 3], anisotropy: 1, compare: None, bias: 0, min_lod: 0, max_lod: 0f32.to_bits(), border: [0; 4] };
    // (There is always one: the table's first, if it should be full.)
    let smooth = core().g.sampler(&smooth).unwrap_or(0);
    let mut pass = Pass { colors: [const { None }; 8], depth: None, width: window.0, height: window.1, layers: 1 };
    pass.colors[0] = Some((to, Load::Clear([0.0, 0.0, 0.0, 1.0])));
    k.begin(&pass);
    k.pipeline(way.1);
    k.topology(Topology::Triangles);
    k.plain_state();
    let all = Viewport { x: 0.0, y: 0.0, width: window.0 as f32, height: window.1 as f32, min: 0.0, max: 1.0 };
    k.viewports(&[all], &[Rect { x: from[0], y: from[1], width: shown[0], height: shown[1] }]);
    k.words(0, &[size.0, size.1, from[0] as u32, from[1] as u32, shown[0], shown[1], way.0, smooth, light.television as u32, light.power.to_bits(), light.scale.to_bits(), light.peak.to_bits()]);
    k.draw(3, 1, 0, 0);
    k.end();
}
/// The same for a picture read back (test runs' pictures show what the display does): four bytes a pixel, the last one left as it is.
pub fn bent(px: &mut [u8], light: Light) {
    let to: [u8; 256] = std::array::from_fn(|i| {
        let v = i as f32 / 255.0;
        (if light.television { sent(v) } else { v }.powf(light.power) * 255.0 + 0.5) as u8
    });
    px.as_chunks_mut::<4>().0.iter_mut().for_each(|p| p[..3].iter_mut().for_each(|c| *c = to[*c as usize]));
}

#[cfg(test)]
mod tests {
    use super::*;
    /// What the PS4 sends out, as the First Light port read it from recordings.
    #[test]
    fn it_goes_out_as_to_a_television() {
        let l = Light { television: true, power: 1.0, scale: 0.0, peak: 0.0 };
        let shown = |v: u8| {
            let mut p = [v, v, v, 7];
            bent(&mut p, l);
            assert_eq!(p[3], 7);
            p[0]
        };
        assert_eq!([0, 32, 64, 128, 200, 255].map(shown), [0, 17, 48, 115, 194, 255]);
        assert!((1..=255).all(|v| shown(v) >= shown(v - 1) && shown(v) <= v));
        let mut p = [100, 100, 100, 0];
        bent(&mut p, Light { television: false, ..l });
        assert_eq!(p[0], 100);
    }
    #[test]
    fn the_option_lifts_the_dark_and_keeps_the_middle() {
        // (In the middle nothing is done: no power, and in HDR no more light.)
        assert_eq!((light(1.0, None).power, light(1.0, Some((100, (80.0, 80.0)))).scale), (1.0, 0.0));
        // At a tenth more than the middle: with the engine's factor on the scene the grey in the middle (18 % of the light) stays, what is darker gets brighter.
        let l = light(1.1, None);
        let shown = |x: f32| ((x * 5.620_332f32.powf(1.0 / 1.1 - 1.0)).powf(1.0 / 2.2)).powf(l.power).powf(2.2);
        assert!((shown(0.178) / 0.178 - 1.0).abs() < 0.02 && shown(0.01) > 0.0115 && shown(0.9) < 0.9, "{} {} {}", shown(0.178), shown(0.01), shown(0.9));
    }
    #[test]
    fn as_bright_as_the_desktop() {
        // White of the game's at the desktop's 216 nits; nothing beyond the screen's brightest, everything still in its order.
        let l = light(1.0, Some((0, (216.0, 800.0))));
        assert_eq!(l, Light { television: false, power: 1.0, scale: 2.0, peak: 800.0 });
        assert!((l.brighter([108.0, 54.0, 0.0])[0] - 216.0).abs() < 0.1 && (l.brighter([108.0, 54.0, 0.0])[1] - 108.0).abs() < 0.1);
        let b = [150.0, 300.0, 600.0, 4000.0].map(|n| l.brighter([n; 3])[0]);
        assert!(b.windows(2).all(|w| w[0] < w[1]) && b[3] <= 800.0 && (b[0] - 300.0).abs() < 0.1, "{b:?}");
        // A screen that doesn't say how bright it can be; a dim desktop makes nothing darker than the PS4's.
        assert_eq!(light(1.0, Some((150, (80.0, 80.0)))).peak, 1000.0);
        assert_eq!(light(1.0, Some((0, (80.0, 400.0)))).scale, 0.0);
    }
}
