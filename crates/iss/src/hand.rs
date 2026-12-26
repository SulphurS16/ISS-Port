//! The controller as a hand would hold it, for who has none that feels how it is held: keyboard and mouse, an Xbox controller; and the finger on its touchpad,
//! for who has no touchpad (`thumb`).
//!
//! Only the graffiti ask for how it is held. The PS4 has the controller laid on its side, shaken like a can, and pointed like one while R2 sprays. Which of the three is
//! wanted the engine says by the texts it shows (`asked`). Here the controller lies on its side by itself, the mouse moved fast or the attack button held
//! shakes it, and the mouse (or the right stick) points it.

use crate::pads::{Held, button};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// The texts' numbers: `u_stencil_sideways_controller`, `u_stencil_shake`, `u_stencil_spray`.
const TEXTS: [u64; 3] = [0xad4c_0a39_1966_a285, 0x2e60_f73b_0ce3_07e1, 0x2e60_f73b_0d63_6e54];
/// A text is looked up again and again while it is shown: after so long without it, it is gone. (The one for spraying goes with the first spray, long
/// before the picture is painted: from then on the can is pointed until another text comes or the player walks on. Nothing else in the game asks how
/// the controller is held.)
const GONE: Duration = Duration::from_millis(1500);
/// How long the hand takes to turn the controller, in seconds. (At once would count as a shake.)
const TURNS: f32 = 0.35;
/// Degrees the can is pointed for a count of the mouse, and in a second by the stick; how far to each side it reaches: as far as the game looks (0x24b790:
/// 0.35 and 0.25 radians to each side of a middle, from there to the spot on the wall in a straight line. Pointed further, the middle is dragged along).
const COUNT: f32 = 0.03;
const STICK: f32 = 45.0;
const REACH: [f32; 2] = [20.054, 14.324];

struct Hand {
    /// When each of the texts was last asked for.
    texts: [Option<Instant>; 3],
    /// How far on its side it lies, 0 to 1; whether it is pointed, and where to, in degrees to the right and up.
    lies: f32,
    pointed: bool,
    /// Looks at it that are still to find it pointed to one end, then to the other: after that the game's middle is ours, wherever it was before.
    swings: u8,
    points: [f32; 2],
    /// What the mouse moved since the last look; how long it goes on shaking.
    mouse: [f32; 2],
    shakes: Option<Instant>,
    last: Option<Instant>,
}
static HAND: Mutex<Hand> = Mutex::new(Hand { texts: [None; 3], lies: 0.0, pointed: false, swings: 0, points: [0.0; 2], mouse: [0.0; 2], shakes: None, last: None });

/// The game looks a text up.
pub fn asked(number: u64) {
    if let Some(i) = TEXTS.iter().position(|t| *t == number) {
        HAND.lock().unwrap().texts[i] = Some(Instant::now());
    }
}
/// The mouse moved so many counts.
pub fn moved(dx: f64, dy: f64) {
    let mut h = HAND.lock().unwrap();
    h.mouse[0] += dx as f32;
    h.mouse[1] += dy as f32;
}

/// One turn after another (x, y, z, w).
pub fn after(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    let ([ax, ay, az, aw], [bx, by, bz, bw]) = (a, b);
    [aw * bx + ax * bw + ay * bz - az * by, aw * by - ax * bz + ay * bw + az * bx, aw * bz + ax * by - ay * bx + az * bw, aw * bw - ax * bx - ay * by - az * bz]
}
/// Which way is up for something turned so.
pub fn up([x, y, z, w]: [f32; 4]) -> [f32; 3] {
    [2.0 * (x * y + w * z), w * w - x * x + y * y - z * z, 2.0 * (y * z - w * x)]
}
/// How a controller is held that lies so far on its side and points so many degrees to the right and up.
fn held(lies: f32, points: [f32; 2]) -> [f32; 4] {
    let half = |degrees: f32| (degrees.to_radians() / 2.0).sin_cos();
    let ((ls, lc), (rs, rc), (us, uc)) = (half(90.0 * lies), half(points[0]), half(points[1]));
    // (Right is about the axis that points up, up about the one that points right.)
    after([0.0, -rs, 0.0, rc], after([us, 0.0, 0.0, uc], [0.0, 0.0, ls, lc]))
}

impl Hand {
    /// `h`: what is held, without anything that tells how.
    fn hold(&mut self, h: &mut Held, now: Instant) {
        let s = self.last.replace(now).map_or(0.0, |l| (now - l).as_secs_f32().min(0.1));
        let [mx, my] = std::mem::take(&mut self.mouse);
        // The step the last text asked for.
        let step = self.texts.iter().enumerate().filter_map(|(i, t)| t.filter(|t| now.saturating_duration_since(*t) < GONE).map(|t| (t, i))).max().map(|x| x.1);
        let before = self.pointed;
        self.pointed = match step {
            Some(i) => i == 2,
            None => self.pointed && h.sticks[0].hypot(h.sticks[1]) < 0.5,
        };
        if self.pointed && !before {
            self.swings = 2;
        }
        let shake = step == Some(1);
        self.lies = (self.lies + if step.is_some() || self.pointed { s / TURNS } else { -s / TURNS }).clamp(0.0, 1.0);
        if self.pointed {
            let by = [mx * COUNT + h.sticks[2] * STICK * s, -my * COUNT - h.sticks[3] * STICK * s];
            self.points = std::array::from_fn(|i| (self.points[i] + by[i]).clamp(-REACH[i], REACH[i]));
        } else {
            self.points = [0.0; 2];
        }
        if self.lies == 0.0 {
            return;
        }
        // (Only lying on its side it points where it should.)
        let points = match self.swings {
            n @ 1..=2 if self.lies == 1.0 => {
                self.swings -= 1;
                REACH.map(|r| if n == 2 { r } else { -r })
            }
            _ => self.points,
        };
        h.turned = held(self.lies, points);
        h.pulled = up(h.turned);
        // A mouse thrown to and fro, or the button that will spray.
        if shake && (mx.hypot(my) > 1500.0 * s.max(0.004) || h.buttons & (button::R2 | button::CROSS) != 0) {
            self.shakes = Some(now + Duration::from_millis(200));
        }
        if shake && self.shakes.is_some_and(|t| t > now) {
            // (Along its own long side, six times a second.)
            let t = now.duration_since(*BEGAN).as_secs_f32();
            h.pulled[0] += 3.0 * (t * 6.0 * std::f32::consts::TAU).sin();
        }
    }
}
static BEGAN: std::sync::LazyLock<Instant> = std::sync::LazyLock::new(Instant::now);
/// Says how a controller is held that can't tell itself.
pub fn hold(h: &mut Held) {
    std::sync::LazyLock::force(&BEGAN);
    HAND.lock().unwrap().hold(h, Instant::now());
}

// --- The finger on the touchpad -----------------------------------------------------------------------------------------------------------

/// What the prompt on the screen wants of the touchpad: its button (with one thumb or both), a finger drawn over it (a door), or one drawn up and left there while something else is
/// done (the core of a mobile command centre: "Lift and Hold", then R2, `Stay` while he holds it). `menus` reads it off the prompt.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Wants {
    Press,
    BothThumbs,
    Stroke,
    Lift,
    Stay,
}
static WANTS: Mutex<Option<(Wants, Instant)>> = Mutex::new(None);
/// A prompt is on the screen: said again with every picture of it.
pub fn prompted(what: Wants) {
    *WANTS.lock().unwrap() = Some((what, Instant::now()));
}
/// After so long without its picture a prompt is gone.
const SEEN: Duration = Duration::from_millis(250);
/// A stroke: so long under way, then so long at its end, and so long off the pad before the next one, in seconds. (The game measures from the first look at the
/// finger to the last, so its end must be there at 30 pictures a second too, and a new one begins only after a look at an empty pad.)
const GOES: f32 = 0.2;
const STAYS: f32 = 0.12;
const RESTS: f32 = 0.1;
/// A finger that went up and is still asked to after so long wasn't noticed (somebody has just hit him): off the pad and once more.
const AGAIN: f32 = 0.7;
/// To the right, to the left, up and down: which one is wanted only the game's script knows. It follows the finger as it goes (an arrow fills up), and a stroke
/// another way does nothing.
const WAYS: [[f32; 2]; 4] = [[1.0, 0.0], [-1.0, 0.0], [0.0, -1.0], [0.0, 1.0]];

/// The finger of who has no touchpad: while its button is held a finger lies on it, as a thumb that presses it does; where the game wants a finger drawn over
/// it, one is drawn instead, one way after another until the button is let go (one that has begun is finished: a tap is enough for it).
struct Thumb {
    began: Option<Instant>,
    /// Which way comes next, and when the game last wanted one.
    way: usize,
    wanted: Option<Instant>,
    /// Since when it goes up and stays there.
    lifts: Option<Instant>,
}
static THUMB: Mutex<Thumb> = Mutex::new(Thumb { began: None, way: 0, wanted: None, lifts: None });
impl Thumb {
    fn lay(&mut self, h: &mut Held, wants: Option<Wants>, now: Instant) {
        // (A touchpad of the player's own has a finger on it.)
        if h.fingers[0].is_some() {
            self.began = None;
            return;
        }
        let pressed = h.buttons & button::TOUCHPAD != 0;
        // (As long as the button is held the finger stays up there, unless the game goes on asking for it.)
        if pressed && (matches!(wants, Some(Wants::Lift | Wants::Stay)) || self.lifts.is_some()) {
            let mut from = *self.lifts.get_or_insert(now);
            if wants == Some(Wants::Lift) && now.saturating_duration_since(from).as_secs_f32() > AGAIN {
                from = now + Duration::from_secs_f32(RESTS);
                self.lifts = Some(from);
            }
            h.buttons &= !button::TOUCHPAD;
            h.fingers[0] = now.checked_duration_since(from).map(|t| (1, 0.5, 0.96 - 0.92 * (t.as_secs_f32() / GOES).min(1.0)));
            self.began = None;
            return;
        }
        self.lifts = None;
        if wants == Some(Wants::Stroke) {
            if self.wanted.is_none_or(|t| now.saturating_duration_since(t) > Duration::from_secs(2)) {
                self.way = 0;
            }
            self.wanted = Some(now);
            if pressed && self.began.is_none() {
                self.began = Some(now);
            }
        }
        if let Some(b) = self.began {
            // (The button itself isn't pressed meanwhile: a finger that glides doesn't.)
            h.buttons &= !button::TOUCHPAD;
            let t = now.saturating_duration_since(b).as_secs_f32() / std::env::var("ISS_SLOW").ok().and_then(|v| v.parse().ok()).unwrap_or(1.0f32);
            if t < GOES + STAYS {
                let along = 0.04 + 0.92 * (t / GOES).min(1.0);
                let [x, y] = WAYS[self.way % 4].map(|d| if d == 0.0 { 0.5 } else if d > 0.0 { along } else { 1.0 - along });
                h.fingers[0] = Some((1, x, y));
            } else if t >= GOES + STAYS + RESTS {
                self.began = None;
                self.way += 1;
            }
        } else if pressed {
            h.fingers = if wants == Some(Wants::BothThumbs) { [Some((1, 0.25, 0.5)), Some((2, 0.75, 0.5))] } else { [Some((1, 0.5, 0.5)), None] };
        }
    }
}
/// Puts it where it belongs, in what the player holds.
pub fn thumb(h: &mut Held) {
    let now = Instant::now();
    let wants = WANTS.lock().unwrap().filter(|w| now.saturating_duration_since(w.1) < SEEN).map(|w| w.0);
    THUMB.lock().unwrap().lay(h, wants, now);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_finger_is_drawn_over_the_pad_where_the_game_wants_one() {
        let mut thumb = Thumb { began: None, way: 0, wanted: None, lifts: None };
        let t = Instant::now();
        let mut look = |ms: u64, buttons: u32, wants: Option<Wants>| {
            let mut h = Held { buttons, ..Held::NOTHING };
            thumb.lay(&mut h, wants, t + Duration::from_millis(ms));
            (h.buttons, h.fingers)
        };
        // In play: a thumb presses the pad, or two.
        assert_eq!(look(0, 0, None), (0, [None; 2]));
        assert_eq!(look(10, button::TOUCHPAD, Some(Wants::Press)), (button::TOUCHPAD, [Some((1, 0.5, 0.5)), None]));
        assert_eq!(look(20, button::TOUCHPAD, Some(Wants::BothThumbs)).1.iter().flatten().count(), 2);
        assert_eq!(look(30, 0, None).1, [None; 2]);
        // At a door, at 30 pictures a second: a tap draws one stroke to its end, and the button isn't pressed by it.
        let l: Vec<_> = (0..12).map(|i| look(100 + 33 * i, if i < 2 { button::TOUCHPAD } else { 0 }, Some(Wants::Stroke))).collect();
        assert!(l.iter().all(|x| x.0 == 0));
        let x: Vec<f32> = l.iter().map_while(|x| x.1[0].map(|f| f.1)).collect();
        assert!(x.windows(2).all(|w| w[1] >= w[0]) && x[0] < 0.05 && *x.last().unwrap() > 0.95 && x.len() < 11, "{x:?}");
        // Held on: the next ways, each from an empty pad.
        let l: Vec<_> = (0..60).map(|i| look(600 + 20 * i, button::TOUCHPAD, Some(Wants::Stroke)).1[0]).collect();
        let strokes: Vec<_> = l.split(|f| f.is_none()).filter(|s| !s.is_empty()).map(|s| (s[0].unwrap(), s.last().unwrap().unwrap())).collect();
        let went: Vec<[f32; 2]> = strokes.iter().map(|(a, b)| [(b.1 - a.1).round(), (b.2 - a.2).round()]).collect();
        assert_eq!(went, [[-1.0, 0.0], [0.0, -1.0], [0.0, 1.0]]);
        // At a core: up, and there it stays while the button is held and he holds the core, or nothing is asked for a moment; the button itself isn't pressed.
        let asks = |i: u64| if i < 15 { Some(Wants::Lift) } else { Some(Wants::Stay).filter(|_| i % 7 != 6) };
        let l: Vec<_> = (0..100).map(|i| look(3000 + 20 * i, button::TOUCHPAD | button::R2, asks(i))).collect();
        assert!(l.iter().all(|x| x.0 == button::R2));
        let y: Vec<f32> = l.iter().map(|x| x.1[0].unwrap().2).collect();
        assert!(y[0] > 0.9 && y.windows(2).all(|w| w[1] <= w[0]) && y[15..].iter().all(|y| *y < 0.05), "{y:?}");
        // He was hit and has let go: the game asks again, and the finger goes up again and again, each time from an empty pad.
        let l: Vec<_> = (0..100).map(|i| look(5000 + 20 * i, button::TOUCHPAD, Some(Wants::Lift)).1[0]).collect();
        let strokes: Vec<_> = l.split(|f| f.is_none()).filter(|s| !s.is_empty()).map(|s| (s[0].unwrap().2, s.last().unwrap().unwrap().2)).collect();
        assert!(strokes.len() >= 3 && strokes[1..strokes.len() - 1].iter().all(|(a, b)| *a > 0.85 && *b < 0.05), "{strokes:?}");
        assert_eq!(look(7100, 0, Some(Wants::Lift)).1, [None; 2]);
        assert_eq!(look(7200, button::TOUCHPAD, Some(Wants::Press)), (button::TOUCHPAD, [Some((1, 0.5, 0.5)), None]));
    }

    #[test]
    fn a_can_is_turned_shaken_and_pointed() {
        std::sync::LazyLock::force(&BEGAN);
        let mut hand = Hand { texts: [None; 3], lies: 0.0, pointed: false, swings: 0, points: [0.0; 2], mouse: [0.0; 2], shakes: None, last: None };
        let t = Instant::now();
        let at = |ms: u64| t + Duration::from_millis(ms);
        let look = |hand: &mut Hand, ms: u64, buttons: u32| {
            let mut h = Held { buttons, ..Held::NOTHING };
            hand.hold(&mut h, at(ms));
            h
        };
        // In play: held level, whatever the mouse does.
        hand.mouse = [500.0, 100.0];
        assert_eq!((look(&mut hand, 0, 0).turned, look(&mut hand, 10, button::R2).pulled), (Held::NOTHING.turned, Held::NOTHING.pulled));
        // On its side, by and by.
        hand.texts[0] = Some(at(10));
        let l: Vec<f32> = (1..=40).map(|i| look(&mut hand, 10 + 10 * i, 0).pulled[0].abs()).collect();
        assert!(l[0] < 0.1 && l.windows(2).all(|w| w[1] >= w[0] - 1e-6 && w[1] - w[0] < 0.08) && (l[39] - 1.0).abs() < 1e-3, "{l:?}");
        // Shaken only when that is asked for.
        let most = |hand: &mut Hand, from: u64| (0..30).map(|i| (look(hand, from + 10 * i, button::R2).pulled[0].abs() - 1.0).abs()).fold(0.0, f32::max);
        assert!(most(&mut hand, 420) < 1e-3);
        hand.texts[1] = Some(at(720));
        assert!(most(&mut hand, 720) > 2.0);
        // Pointed: 200 counts to the right and 100 up are 6 and 3 degrees.
        hand.texts = [None, None, Some(at(1020))];
        let ends = [0, 1, 2].map(|i| look(&mut hand, 1021 + i, 0).turned);
        assert_eq!(ends, [held(1.0, REACH), held(1.0, REACH.map(|r| -r)), held(1.0, [0.0; 2])]);
        hand.mouse = [200.0, -100.0];
        look(&mut hand, 1030, button::R2);
        assert!((hand.points[0] - 6.0).abs() < 1e-3 && (hand.points[1] - 3.0).abs() < 1e-3);
        // The text goes with the first spray, the can stays pointed and follows the mouse.
        hand.mouse = [100.0, 0.0];
        look(&mut hand, 9000, button::R2);
        assert!((hand.points[0] - 9.0).abs() < 1e-3 && hand.lies == 1.0);
        // The player walks on: back in the hand as it was.
        for i in 0..60 {
            let mut h = Held { sticks: [0.0, 1.0, 0.0, 0.0], ..Held::NOTHING };
            hand.hold(&mut h, at(9010 + 10 * i));
        }
        assert_eq!((hand.lies, hand.points), (0.0, [0.0; 2]));
    }
}
