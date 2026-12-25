//! The camera hangs on a boom behind Delsin, which gets shorter where something stands in its way (0x146aa0, once a frame): a thick feeler along it tells how much of it there may be
//! (0x146080: where a ball around the camera first touches), a thin one whether the camera's middle is inside something already (0x13e7c0: it must hurry). It gets shorter at one of two
//! paces, a gentle one between the two places, some 14 cm, and a fast one behind the second.
//!
//! The engine asks once a frame and takes what it hears for the whole frame. So the pace changed from frame to frame where Delsin ran at the camera with a wall behind it (at high rates four
//! gentle frames, one fast one, and so on: the camera's speed jumped between 50 and 480 cm/s), and a long frame ended nearer to the wall's edge than a short one, 4 to 8 cm on and back again
//! (measured 2026-12-25 with frames of 2 to 40 ms, `boom2`; the same run ended up to 16 cm apart at 30 and at 450 frames a second). Here both places move on within a frame as Delsin does, a millisecond at a time, and the camera goes by the same paces between
//! them: it never leaves the gentle stretch by more than the fast pace leaves it behind.

use crate::moves::Four;
use host::{at, for_game};
use std::cell::Cell;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

/// Of the camera: the view it moves, how much of the boom there is, whether it was at work in the last frame.
mod camera {
    pub const VIEW: usize = 0x2e8;
    pub const PART: usize = 0x520;
    pub const GOES_ON: usize = 0x540;
}
/// Of the view: whether it is put somewhere new in this frame.
const PUT: usize = 0x694;
/// The paces for the camera at hand (the fastest, that at the goal, how long it takes from one to the other): towards Delsin gently, away from him, towards him fast.
mod paces {
    pub const GENTLE: usize = 0x20;
    pub const FAST: usize = 0x40;
}
/// What the feelers hit: where the list is, how many; of each: whether it counts (0), at which part of the boom, how it faces (into something: below 0), its marks.
mod hits {
    pub const LIST: usize = 0xab0;
    pub const COUNT: usize = 0xab8;
    pub const EACH: usize = 0x70;
    pub const PART: usize = 4;
    pub const FACES: usize = 8;
    pub const MARKS: usize = 0x18;
    /// It holds a camera up.
    pub const HOLDS: u32 = 0x18;
}
/// How long the frame lasts for the camera, and its clock.
const STEP: u32 = 0xe162a8;
const CLOCK: u32 = 0xe162a4;
/// A frame's way is taken in pieces of this many seconds at most.
const PIECE: f32 = 0.001;
/// The console takes what holds at a frame's end for all of the frame: at its 60 frames a second it knows what comes half a frame ahead on the mean. So much ahead of the way the wall comes
/// (no faster than Delsin dashes, cm/s, and by what so many seconds say of its speed) the camera goes here at every rate.
const AHEAD: f32 = 0.5 / 60.0;
const FASTEST: f32 = 1600.0;
const CALM: f32 = 0.025;

/// Of the last frame: how much of the whole boom there was before, how much there may be, whether it must hurry, how much there is now, its line: where it begins and where it would end (each
/// with its part of the whole). For test runs.
#[derive(Clone, Copy, Default)]
pub struct Boom {
    pub was: f32,
    pub may: f32,
    pub hurries: bool,
    pub is: f32,
    pub from: [f32; 4],
    pub to: [f32; 4],
}
thread_local! {
    static LAST: Cell<Boom> = const { Cell::new(Boom { was: 0.0, may: 0.0, hurries: false, is: 0.0, from: [0.0; 4], to: [0.0; 4] }) };
    static PACES: Cell<usize> = const { Cell::new(0) };
    /// Where the thin feeler goes into something, if the camera stands behind that place.
    static EDGE: Cell<Option<f32>> = const { Cell::new(None) };
    /// Which camera asked last, when, and how much there might be.
    static BEFORE: Cell<(usize, i32, f32)> = const { Cell::new((0, 0, 1.0)) };
    /// How fast what is in the way comes, in parts of the boom a second (below 0: towards Delsin).
    static COMES: Cell<f32> = const { Cell::new(0.0) };
}
pub fn last() -> Boom {
    LAST.get()
}
static ON: AtomicBool = AtomicBool::new(true);
/// `boom off` in a test's script: once a frame, as the game has it.
pub fn set(on: bool) {
    ON.store(on, Relaxed);
}

fn rd<T: Copy>(at: usize) -> T {
    // SAFETY: the engine's own objects, on its main thread.
    unsafe { (at as *const T).read_unaligned() }
}

/// How much of the boom there is after a frame: from `was`, where it may be `may[0]` at the frame's begin and `may[1]` at its end, the thin feeler's place `behind` it if that counts, by the
/// two paces (`gentle`, `fast`: from a place to another in so much time).
fn after(was: f32, may: [f32; 2], behind: Option<f32>, long: f32, gentle: impl Fn(f32, f32, f32) -> f32, fast: impl Fn(f32, f32, f32) -> f32) -> f32 {
    let n = (long / PIECE).ceil().clamp(1.0, 250.0);
    let piece = long / n;
    (1..=n as u32).fold(was, |is, k| {
        let may = may[0] + (may[1] - may[0]) * k as f32 / n;
        if is <= may {
            return is;
        }
        let softly = gentle(is, may, piece);
        match behind {
            // (Inside something: fast, but no further than to where the gentle pace is enough again.)
            Some(b) if softly > may + b => fast(is, may, piece).max(may + b).min(softly),
            _ => softly,
        }
    })
}

host::ours! {
    boom(also): 0x146aa0, fn(Four, Four, Four, usize, usize, usize) -> Four, boom;
    look(also): 0x146080, fn(f32, f32, f32, usize, usize, *mut f32, *mut u8), look;
    judge(also): 0x13e7c0, fn(f32, f32, usize, usize, *mut f32, *mut u8), judge;
}
host::theirs! {
    // From one value to another at a pace, for so many seconds; how fast it goes then.
    ease: 0x610dd0, fn(f32, f32, f32, Four, *mut f32) -> f32;
}
for_game! {
    #[allow(improper_ctypes_definitions)]
    fn boom(from: Four, to: Four, ahead: Four, camera: usize, a: usize, paces: usize) -> Four {
        PACES.set(paces);
        let place = own::boom()(from, to, ahead, camera, a, paces);
        PACES.set(0);
        place
    }
    /// What the hits come to: how much of the boom there may be, and whether a camera at `was` must hurry.
    fn judge(was: f32, whole: f32, hits: usize, a: usize, may: *mut f32, hurries: *mut u8) {
        own::judge()(was, whole, hits, a, may, hurries);
        // SAFETY: the engine's room for both answers.
        let (goal, inside) = unsafe { (*may, *hurries != 0) };
        EDGE.set((inside && goal < was).then(|| {
            // (The first hit behind the goal from which on it must hurry.)
            let (list, n) = (rd::<usize>(hits + hits::LIST), rd::<i32>(hits + hits::COUNT).max(0) as usize);
            let mut l: Vec<f32> = (0..n)
                .map(|i| list + i * hits::EACH)
                .filter(|h| rd::<f32>(h + hits::FACES) < 0.0 && rd::<u32>(h + hits::MARKS) & hits::HOLDS != 0)
                .map(|h| rd::<f32>(h + hits::PART))
                .filter(|p| (goal..was).contains(p))
                .collect();
            l.sort_unstable_by(f32::total_cmp);
            let from = |p: f32| {
                let (mut m, mut h) = (0.0f32, 0u8);
                own::judge()((p + 1e-5).min(was), whole, hits, a, &mut m, &mut h);
                h != 0
            };
            l.into_iter().take(8).find(|p| from(*p)).unwrap_or(goal)
        }));
    }
    /// What stands in the boom's way: how thick the camera is, how much of the boom there is, how much there would be, the camera, the boom's points, then how much there may be and whether it
    /// must hurry.
    fn look(wide: f32, was: f32, whole: f32, camera: usize, line: usize, may: *mut f32, hurries: *mut u8) {
        EDGE.set(None);
        own::look()(wide, was, whole, camera, line, may, hurries);
        // SAFETY: the engine's own: its room for the answers, and its list of points (where, how many).
        let (goal, inside, at_, n) = unsafe { (*may, *hurries != 0, *(line as *const usize) as *const [f32; 4], *((line + 8) as *const i32)) };
        let (now, long) = (rd::<i32>(at(CLOCK)), rd::<f32>(at(STEP)));
        let before = BEFORE.replace((camera, now, goal));
        let (paces, view) = (PACES.get(), rd::<usize>(camera + camera::VIEW));
        let goes_on = paces != 0 && view != 0 && rd::<i32>(view + PUT) == 0 && rd::<i32>(camera + camera::GOES_ON) != 0;
        let mut is = goal;
        let next = before.0 == camera && (now.wrapping_sub(before.1) as f32 / 1440.0 - long).abs() < 0.002;
        if !next || goal >= whole {
            COMES.set(0.0);
        }
        if ON.load(Relaxed) && goes_on && goal < was && long > 0.0 {
            let all = if n > 0 {
                // SAFETY: so many points stand there.
                let (from, to) = unsafe { (*at_, *at_.add(n as usize - 1)) };
                (0..3).map(|k| (to[k] - from[k]).powi(2)).sum::<f32>().sqrt().max(1.0)
            } else {
                f32::INFINITY
            };
            let start = if next { before.2 } else { goal };
            let comes = COMES.get() + (((goal - start) / long).clamp(-FASTEST / all, 0.0) - COMES.get()) * (1.0 - (-long / CALM).exp());
            COMES.set(comes);
            let ahead = comes * AHEAD;
            let goals = [start + ahead, goal + ahead];
            let pace = |which: usize| {
                let p = rd::<Four>(paces + which);
                move |is: f32, to: f32, long: f32| theirs::ease()(is, to, long, p, std::ptr::null_mut())
            };
            is = after(was, goals, EDGE.get().map(|e| e - goal), long, pace(paces::GENTLE), pace(paces::FAST));
            // (The engine finds itself there already, and works out the place by it.)
            // SAFETY: the camera's own number, and the room for the answer.
            unsafe {
                *((camera + camera::PART) as *mut f32) = is;
                *may = is;
            }
        }
        if n > 0 {
            // SAFETY: so many points stand there.
            let (from, to) = unsafe { (*at_, *at_.add(n as usize - 1)) };
            LAST.set(Boom { was, may: goal, hurries: inside, is, from, to });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Delsin runs at the camera, a wall behind it: whatever the frames' lengths, the camera is in the same place at the same time, and as far inside the wall as the paces allow.
    #[test]
    fn frames_of_any_length_come_to_the_same() {
        // (In parts of a boom of 4.7 m: Delsin at 8.9 m/s, a gentle pace of 3.8 m/s that slows down with what is left, a fast one of 19; the edge 14 cm behind.)
        let gentle = |is: f32, to: f32, s: f32| to + (is - to) * (-s * 6.0f32).exp().max(1.0 - 0.8 * s / (is - to).max(1e-6));
        let fast = |is: f32, to: f32, s: f32| to + (is - to - 4.0 * s).max(0.0);
        let wall = |t: f32| (1.0 - 1.9 * t).max(0.2);
        let run = |frames: &[f32]| {
            let (mut t, mut is, mut l) = (0.0f32, 1.0f32, vec![]);
            for f in frames.iter().cycle() {
                if t + f > 0.36 {
                    return l;
                }
                is = after(is, [wall(t), wall(t + f)], Some(0.03), *f, gentle, fast);
                t += f;
                l.push((t, is));
            }
            l
        };
        let even = run(&[0.002]);
        let place = |t: f32| {
            let i = even.partition_point(|x| x.0 < t).clamp(1, even.len() - 1);
            let (a, b) = (even[i - 1], even[i]);
            a.1 + (b.1 - a.1) * (t - a.0) / (b.0 - a.0)
        };
        for frames in [&[1.0 / 60.0][..], &[1.0 / 30.0], &[1.0 / 450.0], &[0.0022, 0.012, 0.003, 0.033, 0.006, 0.017, 0.040]] {
            for (t, is) in run(frames) {
                assert!((is - place(t)).abs() < 0.003, "{frames:?} at {t}: {is} and {}", place(t));
                assert!(is <= wall(t) + 0.0305, "{is} at {t}");
            }
        }
    }
    /// Nothing in the way any more, or a goal further out: the engine's own pace does that.
    #[test]
    fn outwards_is_left_to_the_engine() {
        assert_eq!(after(0.5, [0.6, 0.7], None, 0.016, |_, _, _| panic!(), |_, _, _| panic!()), 0.5);
    }
}
