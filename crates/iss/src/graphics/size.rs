//! How large the picture is: the size that is shown, and the one the scene is drawn as.
//!
//! The engine works every other size out from these two (0x1eff00, on a PS4 1920x1080 for both): its thirteen kinds of targets, whole, half, quarter
//! and smaller, the tiles of the blur. The interface is laid out in a space of its own (1920x1080 at 0x1d0ccc0), so menus come out as they were, only
//! finer; for a screen of another shape that space becomes wider or higher, and every camera's view with it.

use crate::say;
use std::sync::Mutex;

/// What is shown, and what the scene is drawn as.
pub type Sizes = ((u32, u32), (u32, u32));
static WISHED: Mutex<Sizes> = Mutex::new(((1920, 1080), (1920, 1080)));

/// (`ISS_SIZE=2560x1440`; `ISS_RENDER=67`: the scene at so many percent of it each way; for tests, before the game begins.)
pub fn start() {
    let size = std::env::var("ISS_SIZE").ok().and_then(|v| v.split_once('x').and_then(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?))));
    let part = std::env::var("ISS_RENDER").ok().and_then(|v| v.parse::<f64>().ok());
    if size.is_none() && part.is_none() {
        return;
    }
    let shown: (u32, u32) = size.unwrap_or((1920, 1080));
    let part = part.unwrap_or(100.0).clamp(33.0, 200.0) / 100.0;
    // (To whole pairs of points.)
    let of = |n: u32| (n as f64 * part / 2.0).round() as u32 * 2;
    *WISHED.lock().unwrap() = (shown, (of(shown.0), of(shown.1)));
}
pub fn wished() -> Sizes {
    *WISHED.lock().unwrap()
}

/// The engine's thirteen sizes, in its order: what is shown; the scene, twice; half of it; a quarter (480x270 at least), and that halved four times;
/// the blur's tiles; the scene, twice; half of it.
fn kinds((shown, scene): Sizes) -> [(u32, u32); 13] {
    let half = (scene.0 >> 1, scene.1 >> 1);
    let quarter = ((scene.0 >> 2).max(480), (scene.1 >> 2).max(270));
    let less = |n: u32| (quarter.0 >> n, quarter.1 >> n);
    [shown, scene, scene, half, quarter, less(1), less(2), less(3), less(4), (half.0.div_ceil(20), half.1.div_ceil(20)), scene, scene, half]
}

/// The interface's space: its size, then how far it stays away from the edges.
const SPACE: u32 = 0x1d0ccc0;
/// That space for a picture: 1080 high at the least and 1920 wide at the least.
fn space((w, h): (u32, u32)) -> (i32, i32) {
    let shape = w as f64 / h as f64;
    if shape >= 16.0 / 9.0 { ((1080.0 * shape).round() as i32, 1080) } else { (1920, (1920.0 / shape).round() as i32) }
}

host::for_game! {
    /// The engine opens the display and settles its sizes.
    fn sizes(renderer: usize) {
        own::sizes()(renderer);
        let s = wished();
        let is = kinds(s);
        // SAFETY: the engine's renderer: the two sizes, the thirteen, and the largest each of them may become.
        unsafe {
            let first = (renderer as *const (u32, u32)).read();
            if s == (first, first) {
                return;
            }
            (renderer as *mut (u32, u32)).write(s.0);
            ((renderer + 0xc) as *mut (u32, u32)).write(s.1);
            ((renderer + 0xdf0f14) as *mut [(u32, u32); 13]).write(is);
            ((renderer + 0xdf0f7c) as *mut [(u32, u32); 13]).write(is);
            // (Its margins to the sides and above, sixteen points at least, stay what they are.)
            (host::at(SPACE) as *mut (i32, i32)).write(space(s.0));
        }
        say!("the picture is {}x{}, the scene {}x{}", s.0.0, s.0.1, s.1.0, s.1.1);
    }
}
host::ours! {
    sizes(also): 0x1eff00, fn(usize), sizes;
}

#[cfg(test)]
mod tests {
    use super::{kinds, space};
    /// As the engine works them out for a PS4.
    #[test]
    fn a_ps4s_sizes_come_out() {
        let p = (1920, 1080);
        assert_eq!(kinds((p, p)), [p, p, p, (960, 540), (480, 270), (240, 135), (120, 67), (60, 33), (30, 16), (48, 27), p, p, (960, 540)]);
        assert_eq!(kinds(((2560, 1440), (1280, 720)))[4], (480, 270));
    }
    #[test]
    fn the_interface_has_room_on_every_screen() {
        assert_eq!([(1920, 1080), (2560, 1440), (2560, 1080), (1280, 800)].map(space), [(1920, 1080), (1920, 1080), (2560, 1080), (1920, 1200)]);
    }
}
