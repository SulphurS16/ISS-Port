//! The game's own HDR. The engine has it whole: other targets for what is shown (ten bits a colour, in HDR10's curve and colours), other programs for the step
//! that brings the scene's light to the display, a brightness of its own for the interface. It asks the PS4 whether the display can, the player's option in
//! the game says whether it shall, and at the beginning of a frame it goes over, back to a PS4's sizes with it. Here the display is the window's: whether that one
//! is set to HDR is asked again every second or two, and the change is made in front of the engine's own, at the sizes there are (`size`).
//!
//! **Only the system knows whether a display is set to HDR**: NVIDIA's driver offers it for every one that could, also while Windows has it off, and the game would come
//! up half as bright on an ordinary desktop. (Found by First Light, 61753aa: the owner's own screen.) So both have to say so.
//! (After the owner's First Light port, `crates/ifl/src/display.rs` and `crates/screen`; this engine's option is the game's own.)

use super::size;
use crate::say;
use host::{for_game, ours};
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering::Relaxed};

/// The window's display takes HDR10 pictures now (`screen` asks it).
static TAKEN: AtomicBool = AtomicBool::new(false);
/// A test run: whatever mode the display is in at that moment, pictures are to compare with those of other runs. (Another program may switch it any time.)
pub static PLAIN: AtomicBool = AtomicBool::new(false);
/// The system has the display the window is on set to HDR.
static SET: AtomicBool = AtomicBool::new(false);
/// Whether the system has said so.
static ASKED: AtomicBool = AtomicBool::new(false);
pub fn of_the_screen() -> Option<bool> {
    ASKED.load(Relaxed).then(|| SET.load(Relaxed))
}
/// The player wants HDR where the screen has it (the switch in PC Settings and in the launcher; the game's own option goes with it).
static WISHED: AtomicBool = AtomicBool::new(true);
pub fn wish(on: bool) {
    WISHED.store(on, Relaxed);
}
/// What the system says of that display: whether it is set to HDR, ordinary white there and the brightest it shows, in nits. (For the window's thread.)
pub fn system(set: bool, (white, most): (f32, f32)) {
    static LAST: std::sync::Mutex<Option<(bool, f32, f32)>> = std::sync::Mutex::new(None);
    let mut last = LAST.lock().unwrap();
    if *last != Some((set, white, most)) {
        *last = Some((set, white, most));
        SET.store(set, Relaxed);
        ASKED.store(true, Relaxed);
        super::bend::screen(white, most);
        say!("the screen is {}, ordinary white at {white:.0} nits, its brightest {most:.0}", if set { "set to HDR" } else { "an ordinary one" });
    }
}
/// `offered`: whether the graphics driver offers it. It is asked only for a display that is set to HDR: the question goes to the driver's part in the system, takes the frame that asks a moment, and
/// stood still for ten seconds with it when the driver did (2026-12-26, `local/run/gl14`).
pub fn taken(offered: impl FnOnce() -> bool) {
    TAKEN.store(SET.load(Relaxed) && !PLAIN.load(Relaxed) && offered(), Relaxed);
}
/// Whether pictures for the window are to be of that kind.
pub fn wide() -> bool {
    on() && TAKEN.load(Relaxed)
}
/// What is shown is in HDR.
static ON: AtomicBool = AtomicBool::new(false);
pub fn on() -> bool {
    ON.load(Relaxed)
}
/// (`ISS_HDR=1`, for tests: on any display, whatever the option says.)
fn anyway() -> bool {
    static A: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| std::env::var("ISS_HDR").is_ok_and(|v| v == "1"));
    *A
}

/// In the engine's renderer: how many things keep it from changing now; HDR is wished for, and is there (it asks for both); the display can; the option.
const HELD: usize = 0xdf0f00;
const IS: [usize; 2] = [0xdf0f07, 0xdf0f08];
const CAN: usize = 0xdf0f09;
const CHOSEN: usize = 0xdf0f0c;

for_game! {
    /// The engine begins a frame: it compares what is with what shall be here, and changes it.
    fn begins(renderer: usize, frame: u32) {
        // SAFETY: the engine's renderer, on its main thread between two frames.
        unsafe {
            let can = TAKEN.load(Relaxed) || anyway();
            ((renderer + CAN) as *mut u8).write(can as u8);
            let is = ((renderer + IS[0]) as *const u8).read() != 0;
            // (Two switches for one thing. Where the game's own turns while its list of options is open, the player has turned it, and it counts here too; else it goes with the port's.)
            static WAS: AtomicI32 = AtomicI32::new(-1);
            let theirs = (renderer + CHOSEN) as *mut i32;
            let (now, was) = ((theirs.read() != 0) as i32, WAS.load(Relaxed));
            if was >= 0 && now != was && crate::menus::is_options(crate::menus::top_name()) {
                let _ = crate::settings::set("display.hdr", if now != 0 { "on" } else { "off" });
            }
            let wished = WISHED.load(Relaxed) as i32;
            if now != wished {
                theirs.write(wished);
            }
            WAS.store(wished, Relaxed);
            let shall = can && (anyway() || WISHED.load(Relaxed));
            if ((renderer + HELD) as *const i32).read() < 1 && is != shall {
                IS.iter().for_each(|h| ((renderer + h) as *mut u8).write(shall as u8));
                ON.store(shall, Relaxed);
                size::anew();
                say!("{}", if shall { "the picture is in HDR from now on" } else { "the picture is no longer in HDR" });
            }
        }
        super::contexts::made_ready(renderer, || own::begins()(renderer, frame));
        size::begins();
    }
}
ours! {
    begins(also): 0x1f0be0, fn(usize, u32), begins;
}

/// A picture in HDR10's terms as an ordinary display would show it, white at 200 nits: four bytes a pixel, the last one left as it is. (For test runs' pictures.)
/// `as_shown`: what is done to it on its way to the window.
pub fn plain(px: &mut [u8], as_shown: Option<super::bend::Light>) {
    const WHITE: f32 = 200.0;
    let light: Vec<f32> = (0..256).map(|i| nits(i as f32 / 255.0)).collect();
    let shown: Vec<u8> = (0..4096).map(|i| ((i as f32 / 4095.0).powf(1.0 / 2.2) * 255.0 + 0.5) as u8).collect();
    // (From its wide colours to an ordinary display's.)
    const TO: [[f32; 3]; 3] = [[1.6605, -0.5876, -0.0728], [-0.1246, 1.1329, -0.0083], [-0.0182, -0.1006, 1.1187]];
    for p in px.as_chunks_mut::<4>().0 {
        let c = [0, 1, 2].map(|i| light[p[i] as usize]);
        let c = as_shown.map_or(c, |l| l.brighter(c)).map(|v| v / WHITE);
        let out = TO.map(|k| shown[((k[0] * c[0] + k[1] * c[1] + k[2] * c[2]).clamp(0.0, 1.0) * 4095.0 + 0.5) as usize]);
        p[..3].copy_from_slice(&out);
    }
}
/// How bright a number is in HDR10's curve (SMPTE ST 2084).
fn nits(v: f32) -> f32 {
    let p = v.powf(1.0 / 78.843_75);
    10_000.0 * ((p - 0.835_937_5).max(0.0) / (18.851_562_5 - 18.6875 * p)).powf(1.0 / 0.159_301_76)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hdr10s_curve() {
        assert!((nits(0.508) - 100.0).abs() < 1.0 && (nits(0.5806) - 203.0).abs() < 1.5 && (nits(1.0) - 10_000.0).abs() < 1.0 && nits(0.0) == 0.0);
        // White at 200 nits and above is white, black is black.
        let mut p = [148, 148, 148, 7, 0, 0, 0, 255, 255, 255, 255, 255];
        plain(&mut p, None);
        assert!(p[..3].iter().all(|c| *c >= 253) && p[3] == 7 && p[4..7] == [0; 3] && p[8..11] == [255; 3], "{p:?}");
    }
}
