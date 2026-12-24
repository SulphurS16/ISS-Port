//! How wide the cameras see, and how far the player's stands away.
//!
//! All cameras get their angle, from top to bottom, through 0x580580. The player's camera (0x14ddd0) hands on its own there, once a frame while it is the one in
//! charge, zoom and all, and reads nothing back; so what the player wants wider (or narrower) is made so there, on the way to the picture: where the camera
//! stands and how far aiming draws near stay the game's. Scenes, the map and menus keep the game's angle.
//!
//! Where that camera stands comes from a curve by its pitch (0x1459a0): so far behind, beside and above him. The player's distance makes that way longer or shorter
//! right there; what keeps the camera out of walls comes after it.
//! (After the owner's First Light port, `crates/ifl/src/lens.rs`.)

use host::{for_game, ours};
use std::cell::Cell;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::time::Instant;

/// What the game has from side to side on a screen of 16:9, in degrees.
pub const ITS: f32 = 70.0;
/// Of a camera: whether it was put somewhere else this frame.
const PUT_ELSEWHERE: usize = 0x694;

/// How much wider than the game's the player wants it, at the picture's edge (a number's bits).
static WIDER: AtomicU32 = AtomicU32::new(1f32.to_bits());
/// From side to side on a screen of 16:9, in degrees; other shapes see more or less at their sides.
pub fn set(degrees: f32) {
    let half = |d: f32| (d.to_radians() * 0.5).tan();
    WIDER.store((half(degrees) / half(ITS)).to_bits(), Relaxed);
}
/// Where it is on its way there: the game's own when another camera was in charge just before, the player's a moment later.
struct Way {
    now: f32,
    frame: u64,
    at: Instant,
}
static WAY: Mutex<Option<Way>> = Mutex::new(None);
/// How long that takes, for most of it.
const SECONDS: f32 = 0.12;
fn step(way: Option<&Way>, to: f32, frame: u64, cut: bool, seconds: f32) -> f32 {
    match way {
        _ if cut => to,
        Some(w) if w.frame + 1 >= frame => {
            let n = w.now + (to - w.now) * (1.0 - (-seconds / SECONDS).exp());
            if (n - to).abs() < 1e-4 { to } else { n }
        }
        _ => 1.0,
    }
}
fn wider(angle: f32, by: f32) -> f32 {
    if by == 1.0 { angle } else { 2.0 * ((angle * 0.5).tan() * by).atan() }
}

/// How far the camera stands away, of what the game has (a number's bits).
static FARTHER: AtomicU32 = AtomicU32::new(1f32.to_bits());
pub fn distance(percent: u32) {
    FARTHER.store((percent as f32 / 100.0).to_bits(), Relaxed);
}
/// A place `offset` away along those axes, as much farther.
fn farther(place: &mut [f32; 4], offset: &[f32; 4], axes: &[[f32; 4]; 4], by: f32) {
    for c in 0..3 {
        place[c] += (by - 1.0) * (0..3).map(|r| offset[r] * axes[r][c]).sum::<f32>();
    }
}

thread_local! {
    static PLAYERS: Cell<bool> = const { Cell::new(false) };
}
for_game! {
    /// The player's camera goes through its frame.
    fn player_camera(camera: usize) {
        PLAYERS.set(true);
        own::player_camera()(camera);
        PLAYERS.set(false);
    }
    /// Where the player's camera is to stand: how far off by its curve, along which axes, and the place itself.
    fn stands(pitch_and_heading: f64, camera: usize, params: usize, offset: *mut [f32; 4], turn: usize, axes: *mut [[f32; 4]; 4], place: *mut [f32; 4]) {
        own::stands()(pitch_and_heading, camera, params, offset, turn, axes, place);
        let by = f32::from_bits(FARTHER.load(Relaxed));
        if by != 1.0 && PLAYERS.get() {
            // SAFETY: the engine's own room for each, if it wants it.
            if let (Some(o), Some(a), Some(p)) = unsafe { (offset.as_ref(), axes.as_ref(), place.as_mut()) } {
                farther(p, o, a, by);
            }
        }
    }
    /// A camera gets its angle.
    fn angle(a: f32, view: usize) {
        if !PLAYERS.get() {
            return own::angle()(a, view);
        }
        static TOLD: std::sync::Once = std::sync::Once::new();
        TOLD.call_once(|| crate::say!("the player's camera sees {:.2} degrees from top to bottom", a.to_degrees()));
        let to = f32::from_bits(WIDER.load(Relaxed));
        let mut way = WAY.lock().unwrap();
        let (frame, at) = (crate::display::SHOWN.load(Relaxed), Instant::now());
        // SAFETY: a field of the engine's own view.
        let cut = unsafe { *((view + PUT_ELSEWHERE) as *const i32) } != 0;
        let now = step(way.as_ref(), to, frame, cut, way.as_ref().map_or(0.0, |w| (at - w.at).as_secs_f32()));
        *way = Some(Way { now, frame, at });
        own::angle()(wider(a, now), view)
    }
}
ours! {
    player_camera(also): 0x14ddd0, fn(usize), player_camera;
    stands(also): 0x1459a0, fn(f64, usize, usize, *mut [f32; 4], usize, *mut [[f32; 4]; 4], *mut [f32; 4]), stands;
    angle(also): 0x580580, fn(f32, usize), angle;
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_players_angle_comes_softly_after_another_camera() {
        let way = |now, frame| Way { now, frame, at: Instant::now() };
        assert_eq!(step(None, 1.4, 10, false, 0.0), 1.0);
        assert_eq!(step(None, 1.4, 10, true, 0.0), 1.4);
        // While it is in charge it gets there, as far in as much time at any rate.
        let (mut slow, mut fast) = (1.0, 1.0);
        for i in 0..6 {
            slow = step(Some(&way(slow, i)), 1.4, i + 1, false, 1.0 / 30.0);
        }
        for i in 0..48 {
            fast = step(Some(&way(fast, i)), 1.4, i + 1, false, 1.0 / 240.0);
        }
        assert!((slow - fast).abs() < 1e-4 && slow > 1.3, "{slow} {fast}");
        assert_eq!(step(Some(&way(1.4, 5)), 1.4, 6, false, 0.01), 1.4);
        // Another one had it for some frames.
        assert_eq!(step(Some(&way(1.4, 5)), 1.4, 9, false, 0.05), 1.0);
    }
    #[test]
    fn farther_goes_on_the_same_way() {
        // Turned a quarter: behind is along the second axis. From 400 behind and 50 beside to half as far again.
        let axes = [[0.0, 1.0, 0.0, 0.0], [-1.0, 0.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0; 4]];
        let mut p = [1000.0 - 50.0, 2000.0 - 400.0, 150.0 + 20.0, 1.0];
        farther(&mut p, &[-400.0, 50.0, 20.0, 0.0], &axes, 1.5);
        assert_eq!(p, [1000.0 - 75.0, 2000.0 - 600.0, 150.0 + 30.0, 1.0]);
    }
    #[test]
    fn wider_is_as_wide_as_asked_for() {
        // The game's 42.97 degrees from top to bottom are 70 across at 16:9; 90 across are 58.7.
        let half = |d: f32| (d.to_radians() * 0.5).tan();
        let up = wider(2.0 * (half(ITS) * 9.0 / 16.0).atan(), half(90.0) / half(ITS));
        assert!((up.to_degrees() - 58.716).abs() < 0.01, "{}", up.to_degrees());
        assert_eq!(wider(0.75, 1.0), 0.75);
    }
}
