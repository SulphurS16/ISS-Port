//! Mouse look: the mouse turns the game's own camera, raw: no curve, no smoothing, no acceleration and no limit of speed, and the same
//! at every frame rate.
//!
//! Each frame 0x14d6f0 turns the player camera's heading and pitch (docs/ENGINE.md, "The camera as the player turns it"): it works out the turning speeds from
//! the stick, turns the angles by them, and hands both back to its one caller (0x14ddd0), which keeps them at +0x330 and +0x340 of the
//! camera's object. Ours lets the game do all of that, then adds to the angles it hands back what the mouse moved since, at so many
//! radians a count: the stick works as before, and the mouse turns the camera by exactly its movement, however long the frames last.
//! The pitch stays within what the game's camera allows.
//!
//! The game's scripts ask where the right stick is (`X2`, `Y2`, `U2` of a pad), and the mouse turns the view past it. They are told the stick that would have turned it as fast: the very
//! first hint of the game, "Use the mouse to look around", goes by that, and every later one waits until it is gone.
//!
//! Test runs never read the real mouse: a script's `mouse <dx> <dy>` moves it.
//! (After the owner's First Light port, `crates/ifl/src/mouse.rs`.)

use host::ours;
use std::f64::consts::{PI, TAU};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// What the mouse moved since the camera last took it, in its own counts (right and down are more), and when that was, by the clock and in the game's frames.
static MOVED: Mutex<(f64, f64, Option<(Instant, u64)>)> = Mutex::new((0.0, 0.0, None));
/// While a menu is open or a scene plays the camera takes nothing: what the mouse did then is over, and doesn't turn it at once afterwards. That is so once both have gone by: by the
/// time alone every movement during a frame that took longer was lost (2026-12-26, on a PC with four other games running).
const OVER: (Duration, u64) = (Duration::from_millis(250), 3);
fn over(time: Duration, frames: u64) -> bool {
    time >= OVER.0 && frames >= OVER.1
}
/// Radians a count of the mouse turns the camera, sideways and up and down; less than nought: the other way round. (The settings' 100 is 0.0012.)
static RADIANS: Mutex<[f64; 2]> = Mutex::new([RADIANS_A_COUNT; 2]);
const RADIANS_A_COUNT: f64 = 0.0012;
/// How much of that the player wants, sideways and up and down.
pub fn sensitivity(shares: [f64; 2]) {
    *RADIANS.lock().unwrap() = shares.map(|s| s * RADIANS_A_COUNT);
}
/// How far the mouse has turned the camera since the start: its heading (to the left is more) and how far up it looks, in radians. (For how far that is blurred: `graphics::shutter`.)
static TURNED: Mutex<[f64; 2]> = Mutex::new([0.0; 2]);
pub fn turned() -> [f64; 2] {
    *TURNED.lock().unwrap()
}
/// The pitch the game's camera reaches with the stick, in radians of its own angle (+0x334 of its object: less looks up). (First Light's, -83.2 to 87.5
/// degrees; held against this game's own by `local/run/pitch.txt`.)
const PITCH: [f32; 2] = [-1.4526, 1.5277];

/// The mouse moved so many counts (from the window, or from a script in test runs).
pub fn moved(dx: f64, dy: f64) {
    crate::hand::moved(dx, dy);
    let mut m = MOVED.lock().unwrap();
    m.0 += dx;
    m.1 += dy;
}
/// For test runs: a mouse that goes on evenly by the game's time, however long its frames are, and tells its way so many times a second: counts a second, seconds left, how often it
/// tells, how much of the way to the next time has gone.
static EVEN: Mutex<Option<[f64; 5]>> = Mutex::new(None);
/// `mouse even <x> <y> <seconds> [<times a second>]`: so many counts a second.
pub fn even(x: f64, y: f64, seconds: f64, often: f64) {
    *EVEN.lock().unwrap() = Some([x, y, seconds, often.max(1.0), 0.0]);
}
/// `mouse hand <seconds> [<how wildly>]`, for test runs: a mouse as a hand moves it, beside whatever else the script does: it drifts, stops, is thrown round by up to a few thousand counts and
/// caught again, and tells its way about a thousand times a second, now and then a few reports late. The same each time.
pub fn by_hand(seconds: f32, wild: f32) {
    std::thread::spawn(move || {
        let mut seed = 0x9e37_79b9u32;
        let mut any = move || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            (seed >> 8) as f64 / (1u32 << 24) as f64
        };
        let (begin, mut last) = (Instant::now(), Instant::now());
        // Where the hand is going at how many counts a second, how fast it is now, until when.
        let (mut to, mut now, mut until) = ([0.0f64; 2], [0.0f64; 2], begin);
        while begin.elapsed().as_secs_f32() < seconds {
            let t = Instant::now();
            if t >= until {
                let kind = any();
                let (fast, long) = if kind < 0.25 { (0.0, 0.1 + 0.4 * any()) } else if kind < 0.7 { (900.0 * any(), 0.2 + 0.5 * any()) } else { (3000.0 + 9000.0 * any(), 0.05 + 0.13 * any()) };
                let way = if any() < 0.5 { -1.0 } else { 1.0 };
                to = [way * fast * wild as f64, (any() - 0.5) * 0.35 * fast * wild as f64];
                until = t + Duration::from_secs_f64(long);
            }
            std::thread::sleep(Duration::from_micros(if any() < 0.03 { 6000 } else { 1000 }));
            let step = last.elapsed().as_secs_f64();
            last = Instant::now();
            // (A hand has weight: it takes some hundredths of a second to be as fast as it means to be.)
            let share = 1.0 - (-step / 0.025).exp();
            now = std::array::from_fn(|i| now[i] + (to[i] - now[i]) * share);
            moved((now[0] * step).round(), (now[1] * step).round());
        }
    });
}
fn goes_evenly() {
    let mut l = EVEN.lock().unwrap();
    let Some([x, y, left, often, on]) = l.as_mut() else { return };
    // SAFETY: how long the frame lasts for the game.
    let step = unsafe { *(host::at(0xe16298) as *const f32) } as f64;
    let whole = *on + step.min(*left) * *often;
    (*on, *left) = (whole.fract(), *left - step);
    let (x, y, over) = (*x * whole.trunc() / *often, *y * whole.trunc() / *often, *left <= 0.0);
    if over {
        *l = None;
    }
    drop(l);
    moved(x, y);
}
/// What it moved since the last frame.
fn since() -> (f64, f64) {
    goes_evenly();
    let mut m = MOVED.lock().unwrap();
    let now = (Instant::now(), crate::graphics::screen::frame());
    let (dx, dy, last) = std::mem::replace(&mut *m, (0.0, 0.0, Some(now)));
    if last.is_some_and(|l| !over(now.0 - l.0, now.1 - l.1)) { (dx, dy) } else { (0.0, 0.0) }
}

/// How fast the mouse turns the view, by what it did lately: to the right and up, radians a second; and when that was said.
static TURNS: Mutex<([f64; 2], Option<(Instant, u64)>)> = Mutex::new(([0.0; 2], None));
/// Lately, in seconds; the speed that a stick pushed all the way stands for.
const LATELY: f64 = 0.1;
const WHOLE: f64 = 2.5;
fn turns(right: f64, up: f64) {
    // SAFETY: how long the frame lasts for the game.
    let step = (unsafe { *(host::at(0xe16298) as *const f32) } as f64).max(1e-4);
    let share = 1.0 - (-step / LATELY).exp();
    let mut t = TURNS.lock().unwrap();
    t.0 = std::array::from_fn(|i| t.0[i] + ([right, up][i] / step - t.0[i]) * share);
    t.1 = Some((Instant::now(), crate::graphics::screen::frame()));
}
/// The right stick that would do the same, to the right and up; nothing where the mouse doesn't turn the view (`OVER`).
fn as_stick() -> [f32; 2] {
    let t = TURNS.lock().unwrap();
    let still = t.1.is_none_or(|l| over(l.0.elapsed(), crate::graphics::screen::frame().saturating_sub(l.1)));
    if still { [0.0; 2] } else { stick_of(t.0) }
}
fn stick_of(speeds: [f64; 2]) -> [f32; 2] {
    let far = (speeds[0].hypot(speeds[1]) / WHOLE).max(1.0);
    speeds.map(|s| (s / WHOLE / far) as f32)
}

ours! {
    turn(also): 0x14d6f0, fn(u64, u64, u64, u64, *mut [f32; 2], *mut [f32; 2], f32, f32), turn_;
    right(also): 0x24dd20, fn(usize) -> f32, right;
    up(also): 0x24dd40, fn(usize) -> f32, up;
    far(also): 0x24dd60, fn(usize) -> f32, far;
}
host::for_game! {
    /// The right stick's place for a script: to the right, up, and how far it is pushed.
    fn right(pad: usize) -> f32 {
        (own::right()(pad) + as_stick()[0]).clamp(-1.0, 1.0)
    }
    fn up(pad: usize) -> f32 {
        (own::up()(pad) + as_stick()[1]).clamp(-1.0, 1.0)
    }
    fn far(pad: usize) -> f32 {
        let [x, y] = as_stick();
        own::far()(pad).max(x.hypot(y))
    }
    fn turn_(camera: u64, a: u64, b: u64, c: u64, angles: *mut [f32; 2], speeds: *mut [f32; 2], x: f32, y: f32) {
        turn(camera, a, b, c, angles, speeds, x, y)
    }
}
#[allow(clippy::too_many_arguments)]
fn turn(camera: u64, a: u64, b: u64, c: u64, angles: *mut [f32; 2], speeds: *mut [f32; 2], x: f32, y: f32) {
    own::turn()(camera, a, b, c, angles, speeds, x, y);
    let (dx, dy) = since();
    let [sideways, up] = *RADIANS.lock().unwrap();
    turns(dx * sideways, -dy * up);
    if (dx == 0.0 && dy == 0.0) || angles.is_null() {
        return;
    }
    // SAFETY: where the one caller of 0x14d6f0 takes the angles from, just written by the game's own function.
    let a = unsafe { &mut *angles };
    // (Right turns the heading down, as the stick does; up, less on the mouse's axis, looks up, less on the camera's.)
    let before = a[1];
    a[0] = ((a[0] as f64 - dx * sideways + PI).rem_euclid(TAU) - PI) as f32;
    a[1] = pitched(a[1], (dy * up) as f32);
    let mut t = TURNED.lock().unwrap();
    *t = [t[0] - dx * sideways, t[1] - (a[1] - before) as f64];
}
/// The pitch moved by the mouse: never past the camera's limits by it, nor pulled back from beyond them where the game put it.
fn pitched(p: f32, by: f32) -> f32 {
    let to = p + by;
    if by > 0.0 && to > PITCH[1] {
        p.max(PITCH[1])
    } else if by < 0.0 && to < PITCH[0] {
        p.min(PITCH[0])
    } else {
        to
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_long_frame_loses_nothing_but_a_menu_does() {
        let s = Duration::from_millis;
        // (A frame of half a second, two of them; a menu open for a moment at 240 frames a second, and for a while.)
        assert!(!over(s(500), 1) && !over(s(900), 2));
        assert!(!over(s(100), 24) && over(s(1000), 240));
    }
    #[test]
    fn a_fast_mouse_is_a_stick_pushed_all_the_way() {
        assert_eq!(stick_of([0.0, 0.0]), [0.0, 0.0]);
        assert_eq!(stick_of([1.25, 0.0]), [0.5, 0.0]);
        let [x, y] = stick_of([-30.0, 40.0]);
        assert!((x + 0.6).abs() < 1e-6 && (y - 0.8).abs() < 1e-6);
    }
    #[test]
    fn the_mouse_stops_at_the_pitchs_limits_and_pulls_nothing_back() {
        assert_eq!(pitched(0.0, 0.5), 0.5);
        assert_eq!(pitched(1.5, 0.5), PITCH[1]);
        assert_eq!(pitched(-1.4, -0.5), PITCH[0]);
        // (Beyond a limit where the game put it: the mouse doesn't pull it back, but may turn it inwards.)
        assert_eq!(pitched(1.6, 0.1), 1.6);
        assert_eq!(pitched(1.6, -0.2), 1.6 - 0.2);
    }
}
