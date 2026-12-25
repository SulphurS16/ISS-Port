//! The camera's shake after shots, explosions and falls.
//!
//! One of its kinds goes from one random place to the next (0x246800, kind 1). The engine takes a new one whenever a frame begins 0.02 s or more after the last, and two things
//! were wrong with that:
//!
//! * **Its speed went by the frame rate.** At 30 frames a second every frame has a new place, at 60 every other: 30 a second, as on a PS4 (and on a PS4 Pro). At 120 they were 40,
//!   at 240 already 48. Here they are 30 at every rate, counted by the clock itself, and what lies between two of them is drawn too.
//! * **Two places in one frame** (the game's own slip): it asks several times a frame. The first to ask gets a part of the way to the new place, all later ones the old. How far
//!   the camera went since the frame before is taken from the first (0x581240), the picture is drawn with the last. So what moves by itself on the screen was told wrong in such
//!   a frame, by a few centimetres of the camera's way: for the edges smoothed over two frames, the blur, an upscaler, and a picture between showed all that stands still twice.

use host::{for_game, ours, theirs};

/// Of a shake: which kind it is; when it set out for the place it is on the way to; that place and the one before, each with a turn behind it; how strong both are.
const KIND: usize = 0xc;
const SINCE: usize = 0x1e0;
const FROM: usize = 0x1f0;
const TO: usize = 0x210;
const STRONG: usize = 0xd0;
/// The game's clock, and what its random numbers come from.
const CLOCK: u32 = 0xe16294;
const RANDOM: u32 = 0x7f92020;
/// A thirtieth of a second by that clock.
const LASTS: i32 = 1440 / 30;

type Both = [[f32; 4]; 2];
/// How long ago it set out by now, and whether for a new place. (Not since the last place, but so many steps of a thirtieth later: frames don't end where they do.)
fn on(since: i32, now: i32) -> (i32, bool) {
    match now.wrapping_sub(since) {
        t if (0..LASTS).contains(&t) => (t, false),
        t if (LASTS..2 * LASTS).contains(&t) => (t - LASTS, true),
        // (It has only begun, or a frame took longer than that.)
        _ => (0, true),
    }
}
/// Where it is between two places, so many ticks and what the clock has left over (in parts of one) after it set out: slow at both, as the engine's own curve (0x5bb280) has it
/// without a speed at its ends.
fn part(t: i32, over: f64) -> f32 {
    let s = ((t as f32 + over as f32) / LASTS as f32).clamp(0.0, 1.0);
    s * s * (3.0 - 2.0 * s)
}

theirs! {
    random: 0x612110, fn(usize) -> u32;
}
for_game! {
    /// What a shake adds to the camera's place and to its turn now.
    fn swing(shake: usize, view: usize, place: *mut [f32; 4], turn: *mut [f32; 4]) {
        // SAFETY: the engine's own shake, on the thread that works with it, and two places for the answer.
        unsafe {
            if *((shake + KIND) as *const i32) != 1 {
                return own::swing()(shake, view, place, turn);
            }
            let (since, from, to) = ((shake + SINCE) as *mut i32, (shake + FROM) as *mut Both, (shake + TO) as *mut Both);
            let now = *(host::at(CLOCK) as *const i32);
            let (t, new) = on(*since, now);
            if new {
                *from = *to;
                let any = || theirs::random()(host::at(RANDOM)) as f32 / (1u64 << 32) as f32 - 0.5;
                *to = std::array::from_fn(|_| [any(), any(), any(), 0.0]);
                *since = now.wrapping_sub(t);
            }
            let (from, to, strong, s) = (*from, *to, *((shake + STRONG) as *const Both), part(t, crate::ticks::over()));
            let is = |w: usize| std::array::from_fn(|k| if k < 3 { (from[w][k] + (to[w][k] - from[w][k]) * s) * strong[w][k] } else { 0.0 });
            *place = is(0);
            *turn = is(1);
        }
    }
}
ours! {
    swing(also): 0x246800, fn(usize, usize, *mut [f32; 4], *mut [f32; 4]), swing;
}

#[cfg(test)]
mod tests {
    use super::*;
    /// So many new places in ten seconds, frame by frame, and whether a second question in the same frame gets the same answer.
    fn places(rate: f64) -> (usize, bool) {
        let (mut since, mut n, mut same) = (-1_000_000, 0, true);
        for i in 0..(10.0 * rate) as i64 {
            let now = (i as f64 * 1440.0 / rate) as i32;
            let (t, new) = on(since, now);
            if new {
                since = now - t;
                n += 1;
            }
            same &= on(since, now) == (t, false);
        }
        (n, same)
    }
    #[test]
    fn thirty_places_a_second_at_every_rate() {
        for rate in [30.0, 45.0, 60.0, 90.0, 120.0, 144.0, 165.0, 240.0, 450.0] {
            let (n, same) = places(rate);
            assert!((299..=301).contains(&n) && same, "{n} at {rate}, {same}");
        }
        // (Slower than that: one a frame, as the game has it.)
        assert_eq!(places(20.0), (200, true));
        assert_eq!((part(0, -0.4), part(LASTS / 2, 0.0), part(LASTS - 1, 0.5) < 1.0, part(LASTS, 0.0)), (0.0, 0.5, true, 1.0));
    }
}
