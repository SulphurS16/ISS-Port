//! The controller as a hand would hold it, for who has none that feels how it is held: keyboard and mouse, an Xbox controller; and the finger on its touchpad,
//! for who has no touchpad (`thumb`).
//!
//! Only the graffiti ask for how it is held. The PS4 has the controller laid on its side, shaken like a can, and pointed like one while R2 sprays. What is wanted the game's scripts
//! say themselves, by what they ask the controller at every moment: which way its own second axis looks, as long as it is to be laid down (`GYRO_Y_AXIS`), whether it was shaken
//! (`IS_BTNK_PRESSED`, 0x16), and where it points, as long as he paints (`GYRO_RETICLE_POS`). Here the controller lies on its side by itself, the mouse moved fast or the attack button held
//! shakes it, and the mouse (or the right stick) points it.
//!
//! (Until 2026-12-26 the texts on the screen were the sign, as looked up while they are shown. After a new game's films each is looked up once and never again: whoever took longer than a second
//! and a half, because they had left the window, could never shake the can. And whoever pressed a walking key while painting had it out of the hand for good.)

use crate::moves::Four;
use crate::pads::{Held, button};
use host::{for_game, ours};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// The scripts ask with every tick: after so long without it, it isn't wanted any more, or the game is halted. (Long enough for a PC that manages five frames a second.)
const GONE: Duration = Duration::from_millis(1000);
/// Where the game keeps what counts as straight ahead for its own controller, sideways and up, in radians (0x24b790 drags it along when the controller points further than it looks).
const MIDDLE: u32 = 0x1d1_c3f0 + 0x920;
/// How long the hand takes to turn the controller, in seconds. (At once would count as a shake.)
const TURNS: f32 = 0.35;
/// Degrees the can is pointed for a count of the mouse, and in a second by the stick; how far to each side it reaches: as far as the game looks (0x24b790:
/// 0.35 and 0.25 radians to each side of a middle, from there to the spot on the wall in a straight line. Pointed further, the middle is dragged along).
const COUNT: f32 = 0.03;
const STICK: f32 = 45.0;
const REACH: [f32; 2] = [20.054, 14.324];

struct Hand {
    /// When the game last asked how it lies, whether it was shaken, and where it points.
    how: Option<Instant>,
    shaken: Option<Instant>,
    whereto: Option<Instant>,
    /// How far on its side it lies, 0 to 1, and where it points, in degrees to the right and up.
    lies: f32,
    points: [f32; 2],
    /// What the mouse moved since the last look; how long it goes on shaking.
    mouse: [f32; 2],
    shakes: Option<Instant>,
    last: Option<Instant>,
}
static HAND: Mutex<Hand> = Mutex::new(Hand::LEVEL);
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
    const LEVEL: Hand = Hand { how: None, shaken: None, whereto: None, lies: 0.0, points: [0.0; 2], mouse: [0.0; 2], shakes: None, last: None };
    /// `h`: what is held, without anything that tells how.
    fn hold(&mut self, h: &mut Held, now: Instant) {
        let s = self.last.replace(now).map_or(0.0, |l| (now - l).as_secs_f32().min(0.1));
        let [mx, my] = std::mem::take(&mut self.mouse);
        let asked = |t: Option<Instant>| t.is_some_and(|t| now.saturating_duration_since(t) < GONE);
        let pointed = asked(self.whereto);
        let shake = asked(self.shaken) && !pointed;
        self.lies = (self.lies + if asked(self.how) || shake || pointed { s / TURNS } else { -s / TURNS }).clamp(0.0, 1.0);
        if pointed {
            let [sx, sy] = crate::pads::past_dead(h.sticks[2], h.sticks[3], 1);
            let by = [mx * COUNT + sx * STICK * s, -my * COUNT - sy * STICK * s];
            self.points = std::array::from_fn(|i| (self.points[i] + by[i]).clamp(-REACH[i], REACH[i]));
        } else if shake {
            // (Each spray begins in the middle. Halted while he paints, the can points where it did afterwards.)
            self.points = [0.0; 2];
        }
        if self.lies == 0.0 {
            return;
        }
        h.turned = held(self.lies, self.points);
        h.pulled = up(h.turned);
        // A mouse thrown to and fro, or the button that will spray.
        if shake && (mx.hypot(my) > 1500.0 * s.max(0.004) || h.buttons & (button::R2 | button::CROSS) != 0) {
            self.shakes = Some(now + Duration::from_millis(200));
        }
        if shake && self.shakes.is_some_and(|t| t > now) {
            // (Along its own long side, six times a second.)
            let t = now.duration_since(*BEGAN).as_secs_f32();
            h.pulled[0] += 3.0 * (t * 6.0 * std::f32::consts::TAU).sin();
            // (And it turns a little with that: of one that rests the game takes what pulls at it for the earth, and would find it upside down where the shake pulls the other way.)
            h.turning[0] = 1.0;
        }
    }
}
static BEGAN: std::sync::LazyLock<Instant> = std::sync::LazyLock::new(Instant::now);
/// Says how a controller is held that can't tell itself.
pub fn hold(h: &mut Held) {
    std::sync::LazyLock::force(&BEGAN);
    let mut hand = HAND.lock().unwrap();
    hand.hold(h, Instant::now());
    if hand.lies == 1.0 {
        // (Straight ahead is where our own middle is.)
        // SAFETY: two numbers of the game's own controller, which this thread is just reading.
        unsafe { (host::at(MIDDLE) as *mut [f32; 2]).write([0.0; 2]) };
    }
}
/// Which buttons each kind of them stands for, a word each (`IS_BTNK_PRESSED` and its like go by it), and those that stand for a shake: a strong pull, and one while it lies on its side.
const KINDS: u32 = 0xe17220;
const SHAKES: u32 = 0x180_0000;
for_game! {
    fn kind_pressed(within: f32, pad: usize, kind: i32) -> u64 {
        // SAFETY: the engine's own table, as its function reads it.
        if kind > 0 && unsafe { (host::at(KINDS) as *const u32).add(kind as usize).read() } & SHAKES != 0 {
            HAND.lock().unwrap().shaken = Some(Instant::now());
        }
        own::kind_pressed()(within, pad, kind)
    }
    #[allow(improper_ctypes_definitions)]
    fn second_axis(pad: usize) -> Four {
        HAND.lock().unwrap().how = Some(Instant::now());
        own::second_axis()(pad)
    }
    #[allow(improper_ctypes_definitions)]
    fn reticle(pad: usize) -> Four {
        HAND.lock().unwrap().whereto = Some(Instant::now());
        own::reticle()(pad)
    }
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

/// Where a finger lies that nobody asked to be anywhere. (Not in the very middle: so it can be told by what measure a script counts, `within`.)
const LIES: [f32; 2] = [0.45, 0.6];
/// How fast it goes to a place a script looks for it at: so much of the pad a second.
const SEEKS: f32 = 1.6;
/// Where he stands at something that waits for a finger and shows no sign for it, one lies down by itself after so long, and for so long: until the script says where it wants it. (For who has no
/// touchpad: nothing there says that the touchpad's key is wanted once more.)
const WAITS: Duration = Duration::from_millis(1800);
const LAID: Duration = Duration::from_millis(300);

/// The finger of who has no touchpad: while its button is held a finger lies on it, as a thumb that presses it does; where the game wants a finger drawn over
/// it, one is drawn instead, one way after another until the button is let go (one that has begun is finished: a tap is enough for it). Where a script looks whether the finger lies in a certain place,
/// it goes there: the D.U.P.'s scanning stations want it on the fingertip of the hand they show, and say so by nothing but a red ring.
///
/// **Both thumbs** lie on it where the game wants them: a prompt says so, or a script asks for the button with both of them on it (`button_down`). The car that lies on Reggie asks by its script
/// alone: "Move Car" goes away as Delsin puts his hands to it, and the script then waits for the button and both thumbs. (Until 2026-12-31 only the prompt was the sign. With its picture the second
/// thumb went too, the car never moved, and nobody without a touchpad got past the first mission: the first report on 0.1.0.)
struct Thumb {
    /// Where it lies, and where a script looks for it, across and down: the middle of what it takes, and when it last looked.
    at: [f32; 2],
    spot: [Option<(f32, Instant)>; 2],
    last: Option<Instant>,
    /// Since when a script waits for a finger, and when it last looked; when one lay down by itself.
    waits: Option<[Instant; 2]>,
    laid: Option<Instant>,
    began: Option<Instant>,
    /// Which way comes next, and when the game last wanted one.
    way: usize,
    wanted: Option<Instant>,
    /// Since when it goes up and stays there.
    lifts: Option<Instant>,
    /// When a script last asked for the button with both thumbs on the pad; both lie there, for as long as the button is held.
    asked: Option<Instant>,
    both: bool,
}
static THUMB: Mutex<Thumb> = Mutex::new(Thumb::NEW);
impl Thumb {
    const NEW: Thumb = Thumb { at: LIES, spot: [None; 2], last: None, waits: None, laid: None, began: None, way: 0, wanted: None, lifts: None, asked: None, both: false };
    /// `alone`: the player has no touchpad.
    fn lay(&mut self, h: &mut Held, wants: Option<Wants>, alone: bool, now: Instant) {
        // (A touchpad of the player's own has a finger on it.)
        if h.fingers[0].is_some() {
            self.began = None;
            return;
        }
        let pressed = h.buttons & button::TOUCHPAD != 0;
        self.both = pressed && (self.both || wants == Some(Wants::BothThumbs) || self.asked.is_some_and(|t| now.saturating_duration_since(t) < SEEN));
        let step = self.last.replace(now).map_or(0.0, |l| now.saturating_duration_since(l).as_secs_f32().min(0.1)) * SEEKS;
        let spot = self.spot.map(|s| s.filter(|s| now.saturating_duration_since(s.1) < SEEN).map(|s| s.0));
        if alone && wants.is_none() && self.waits.is_some_and(|[from, last]| now.saturating_duration_since(last) < SEEN && last.saturating_duration_since(from) > WAITS) {
            (self.waits, self.laid) = (None, Some(now));
        }
        self.laid = self.laid.filter(|t| now.saturating_duration_since(*t) < LAID);
        let sought = self.laid.is_some() || spot.iter().any(Option::is_some);
        if !pressed && !sought {
            (self.at, self.spot) = (LIES, [None; 2]);
        }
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
        } else if self.both {
            h.fingers = [Some((1, 0.25, 0.5)), Some((2, 0.75, 0.5))];
        } else if pressed || sought {
            // (On its way it glides, whether the button is still held or not: a tap is enough here too.)
            if sought {
                h.buttons &= !button::TOUCHPAD;
            }
            self.at = std::array::from_fn(|i| self.at[i] + spot[i].map_or(0.0, |to| (to - self.at[i]).clamp(-step, step)));
            h.fingers = [Some((1, self.at[0], self.at[1])), None];
        }
    }
    /// A script looks how many fingers there are while he stands at something.
    fn counted(&mut self, any: bool, now: Instant) {
        self.waits = match self.waits {
            _ if any => None,
            Some([from, last]) if now.saturating_duration_since(last) < SEEN => Some([from, now]),
            _ => Some([now; 2]),
        };
    }
    /// A script looks whether the finger is between these two, across (0) or down (1), and was told that it is at `told`. (By its own measure: the engine's goes from -1 to 1, to the right and up.
    /// Which it is shows by where the finger lies.)
    fn within(&mut self, i: usize, [from, to]: [f32; 2], told: f32, now: Instant) {
        const MEASURES: [(f32, f32); 4] = [(2.0, -1.0), (-2.0, 1.0), (1.0, 0.0), (-1.0, 1.0)];
        let off = |(by, from): &(f32, f32)| (by * self.at[i] + from - told).abs();
        let (by, zero) = *MEASURES.iter().min_by(|a, b| off(a).total_cmp(&off(b))).unwrap();
        if off(&(by, zero)) < 0.05 {
            self.spot[i] = Some(((((from + to) / 2.0 - zero) / by).clamp(0.02, 0.98), now));
        }
    }
}
/// Which of the finger's two places a script was told last, and what.
static TOLD: Mutex<Option<(usize, f32)>> = Mutex::new(None);
/// The hero, what he does there, and that he stands at something he uses: a scanning station, a core.
const HERO: u32 = 0x1d0cfe0;
const DOES: usize = 0x17b8;
const USES: i32 = 11;
/// The engine's mark for the touchpad's button with both thumbs on the pad. (Its button has a mark of its own, 0x40000, which stands beside this one.)
const BOTH: u32 = 0x2_0000;
for_game! {
    /// A script asks whether one of these buttons is held.
    fn button_down(pad: usize, which: u32) -> u64 {
        if which & BOTH != 0 {
            THUMB.lock().unwrap().asked = Some(Instant::now());
        }
        own::button_down()(pad, which)
    }
    fn touches(pad: usize) -> i32 {
        let n = own::touches()(pad);
        // SAFETY: the engine's own pointer to him; nothing without him.
        let hero = unsafe { (host::at(HERO) as *const usize).read() };
        // SAFETY: his own object.
        if hero != 0 && unsafe { ((hero + DOES) as *const i32).read() } == USES {
            THUMB.lock().unwrap().counted(n > 0, Instant::now());
        }
        n
    }
    fn touch_x(pad: usize) -> f32 {
        let v = own::touch_x()(pad);
        *TOLD.lock().unwrap() = Some((0, v));
        v
    }
    fn touch_y(pad: usize) -> f32 {
        let v = own::touch_y()(pad);
        *TOLD.lock().unwrap() = Some((1, v));
        v
    }
    /// A script asks whether a number lies between two others: at +0x10 of what it gives, and the number at +0x20.
    fn between(q: usize, a: *mut f32) {
        // SAFETY: the interpreter's own arguments, in the way it lays them out.
        let [from, to, v] = [4, 5, 8].map(|i| unsafe { a.add(i).read() });
        own::between()(q, a);
        if let Some((i, told)) = *TOLD.lock().unwrap()
            && told.to_bits() == v.to_bits()
        {
            THUMB.lock().unwrap().within(i, [from, to], told, Instant::now());
        }
    }
}
ours! {
    reticle(also): 0x24e020, fn(usize) -> Four, reticle;
    second_axis(also): 0x24e060, fn(usize) -> Four, second_axis;
    kind_pressed(also): 0x24dde0, fn(f32, usize, i32) -> u64, kind_pressed;
    button_down(also): 0x24ddc0, fn(usize, u32) -> u64, button_down;
    touches(also): 0x24dfe0, fn(usize) -> i32, touches;
    touch_x(also): 0x24df60, fn(usize) -> f32, touch_x;
    touch_y(also): 0x24df80, fn(usize) -> f32, touch_y;
    between(also): 0x29e820, fn(usize, *mut f32), between;
}
/// Puts it where it belongs, in what the player holds.
pub fn thumb(h: &mut Held, alone: bool) {
    let now = Instant::now();
    let wants = WANTS.lock().unwrap().filter(|w| now.saturating_duration_since(w.1) < SEEN).map(|w| w.0);
    THUMB.lock().unwrap().lay(h, wants, alone, now);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_finger_is_drawn_over_the_pad_where_the_game_wants_one() {
        let mut thumb = Thumb::NEW;
        let t = Instant::now();
        let mut look = |ms: u64, buttons: u32, wants: Option<Wants>| {
            let mut h = Held { buttons, ..Held::NOTHING };
            thumb.lay(&mut h, wants, true, t + Duration::from_millis(ms));
            (h.buttons, h.fingers)
        };
        // In play: a thumb presses the pad, or two.
        assert_eq!(look(0, 0, None), (0, [None; 2]));
        assert_eq!(look(10, button::TOUCHPAD, Some(Wants::Press)), (button::TOUCHPAD, [Some((1, LIES[0], LIES[1])), None]));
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
        assert_eq!(look(7200, button::TOUCHPAD, Some(Wants::Press)), (button::TOUCHPAD, [Some((1, LIES[0], LIES[1])), None]));
    }

    /// The car on Reggie: "Move Car" wants both thumbs, goes away as Delsin puts his hands to the car, and his script goes on asking for them.
    #[test]
    fn both_thumbs_stay_where_a_script_asks_for_them() {
        let mut thumb = Thumb::NEW;
        let t = Instant::now();
        let mut look = |ms: u64, buttons: u32, wants: Option<Wants>, asks: bool| {
            let now = t + Duration::from_millis(ms);
            if asks {
                thumb.asked = Some(now);
            }
            let mut h = Held { buttons, ..Held::NOTHING };
            thumb.lay(&mut h, wants, true, now);
            (h.buttons, h.fingers.iter().flatten().count())
        };
        let (held, both) = (button::TOUCHPAD, Some(Wants::BothThumbs));
        assert_eq!(look(0, held, both, false), (held, 2));
        // The prompt is gone and nobody has asked yet: whoever holds the button on doesn't lift a thumb. Then the script asks with every tick.
        assert!((1..60).all(|i| look(16 * i, held, None, i > 40) == (held, 2)));
        // Let go, and pressed anew while it asks.
        assert_eq!(look(1000, 0, None, true), (0, 0));
        assert!((0..60).all(|i| look(1100 + 16 * i, held, None, true) == (held, 2)));
        // Nobody asks any more: one thumb with the next press.
        assert_eq!(look(3000, 0, None, false), (0, 0));
        assert_eq!(look(3100, held, Some(Wants::Press), false), (held, 1));
    }

    #[test]
    fn a_finger_goes_where_a_script_looks_for_it() {
        // As a scanning station does it: a finger at all, then how far across, and only where that is right how far down, from -1 to 1, up is more.
        let (across, down) = ([-0.58, -0.39], [0.52, 0.73]);
        let mut thumb = Thumb::NEW;
        let t = Instant::now();
        let mut done = None;
        for i in 0..60u64 {
            let now = t + Duration::from_millis(33 * i);
            // (A tap of three pictures.)
            let mut h = Held { buttons: if i < 3 { button::TOUCHPAD } else { 0 }, ..Held::NOTHING };
            thumb.lay(&mut h, None, true, now);
            let Some((_, x, y)) = h.fingers[0] else {
                assert!(done.is_some_and(|d| i > d), "let go of at {i}");
                continue;
            };
            assert!(i == 0 || h.buttons == 0);
            if done.is_some() {
                continue;
            }
            let (x, y) = (2.0 * x - 1.0, 1.0 - 2.0 * y);
            thumb.within(0, across, x, now);
            if (across[0]..=across[1]).contains(&x) {
                thumb.within(1, down, y, now);
                if (down[0]..=down[1]).contains(&y) {
                    done = Some(i);
                }
            }
        }
        assert!(done.is_some_and(|d| d < 25), "{done:?}");
        // Nobody looks any more: the finger is off the pad, and lies where it did when the button is pressed next.
        let mut h = Held { buttons: button::TOUCHPAD, ..Held::NOTHING };
        thumb.lay(&mut h, None, true, t + Duration::from_secs(9));
        assert_eq!((h.buttons, h.fingers), (button::TOUCHPAD, [Some((1, LIES[0], LIES[1])), None]));
        // Nobody presses anything: after a while a finger lies down by itself, unless the player has a touchpad.
        for alone in [true, false] {
            let from = t + Duration::from_secs(if alone { 10 } else { 20 });
            let first = (0..90u64).find(|i| {
                let now = from + Duration::from_millis(33 * i);
                let mut h = Held::NOTHING;
                thumb.lay(&mut h, None, alone, now);
                thumb.counted(h.fingers[0].is_some(), now);
                h.fingers[0].is_some()
            });
            assert!(if alone { first.is_some_and(|i| (50..65).contains(&i)) } else { first.is_none() }, "{first:?}");
        }
    }
    #[test]
    fn a_can_is_turned_shaken_and_pointed() {
        std::sync::LazyLock::force(&BEGAN);
        let mut hand = Hand::LEVEL;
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
        // On its side, by and by, once a script asks how it lies.
        hand.how = Some(at(10));
        let l: Vec<f32> = (1..=40).map(|i| look(&mut hand, 10 + 10 * i, 0).pulled[0].abs()).collect();
        assert!(l[0] < 0.1 && l.windows(2).all(|w| w[1] >= w[0] - 1e-6 && w[1] - w[0] < 0.08) && (l[39] - 1.0).abs() < 1e-3, "{l:?}");
        // Shaken by the button once that is asked for and as long as it is, also after minutes; never taken for a rest on its other side.
        let most = |hand: &mut Hand, from: u64, buttons: u32| {
            let l: Vec<Held> = (0..45).map(|i| look(hand, from + 10 * i, buttons)).collect();
            assert!(l.iter().all(|h| h.turning[0] > 0.05 || (h.pulled[0].abs() - 1.0).abs() < 1e-3));
            l.iter().map(|h| (h.pulled[0].abs() - 1.0).abs()).fold(0.0, f32::max)
        };
        hand.how = Some(at(420));
        assert!(most(&mut hand, 421, button::R2) < 1e-3);
        for i in 0..5 {
            hand.shaken = Some(at(300_000 + 100 * i));
            look(&mut hand, 300_001 + 100 * i, 0);
        }
        hand.shaken = Some(at(300_800));
        assert!(most(&mut hand, 300_801, 0) < 1e-3);
        hand.shaken = Some(at(301_250));
        assert!(hand.lies == 1.0 && most(&mut hand, 301_251, button::R2) > 2.0);
        // Pointed once a script asks where to: 200 counts to the right and 100 up are 6 and 3 degrees, whatever else is pressed. (How it lies is still asked now and then.)
        let point = |hand: &mut Hand, ms: u64, mouse: [f32; 2], sticks: [f32; 4]| {
            hand.whereto = Some(at(ms));
            hand.mouse = mouse;
            let mut h = Held { buttons: button::R2, sticks, ..Held::NOTHING };
            hand.hold(&mut h, at(ms + 1));
            h.pulled[0]
        };
        hand.how = Some(at(301_700));
        assert!((point(&mut hand, 301_700, [200.0, -100.0], [0.0; 4]).abs() - 1.0).abs() < 1e-2);
        assert!((hand.points[0] - 6.0).abs() < 1e-3 && (hand.points[1] - 3.0).abs() < 1e-3);
        point(&mut hand, 301_710, [100.0, 0.0], [0.0, 1.0, 0.0, 0.0]);
        assert!((hand.points[0] - 9.0).abs() < 1e-3 && hand.lies == 1.0);
        // Halted for a while: back in the hand as it was, and afterwards where it pointed before.
        for i in 0..200 {
            look(&mut hand, 301_720 + 10 * i, 0);
        }
        assert_eq!(look(&mut hand, 304_000, 0).turned, Held::NOTHING.turned);
        for i in 0..40 {
            point(&mut hand, 304_010 + 10 * i, [0.0; 2], [0.0; 4]);
        }
        assert!((hand.points[0] - 9.0).abs() < 1e-3 && hand.lies == 1.0);
        // The next colour: shaken again, and the spray begins in the middle.
        hand.shaken = Some(at(306_000));
        look(&mut hand, 306_010, 0);
        assert_eq!(hand.points, [0.0; 2]);
    }
}
