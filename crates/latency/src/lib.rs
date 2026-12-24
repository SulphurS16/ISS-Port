//! Frames begun just in time. Where the graphics card is what holds a game up, its frames stand in line for the card, and what the player
//! does is seen that much later. So a frame begins later by as long as its work would have stood in line: the card has its next work just as
//! before, but the controls were read later.
//!
//! What a frame had to spare is known once the card has worked on it, by the card's own clock: how long its work was there before the card
//! was done with the work before, and how much later it had begun already. The next frame begins later by what the last ones had to spare,
//! nearly the least of them: a frame that comes too late costs the player a frame, one that comes too early only some of the gain.
//!
//! (From the owner's First Light port, `crates/latency`, there after their Bloodborne port, which learns from each frame alone.)

use std::collections::VecDeque;

/// Work of the card's, on the processor's steady clock.
#[derive(Clone, Copy, Debug, Default)]
pub struct Passed {
    pub frame: u64,
    /// A picture between this frame and the next.
    pub between: bool,
    /// When it was given to the card, when the card began it and was done with it.
    pub submitted: u64,
    pub begun: u64,
    pub ended: u64,
}

/// So many frames are looked back over.
const LOOK: usize = 24;
/// What the card's next work is to be there ahead by (milliseconds).
const AHEAD: f64 = 0.25;
const MOST: f64 = 100.0;

/// When frames begin: what was learned of the card, and how long it all takes.
pub struct Begins {
    /// Milliseconds of a tick of the clock.
    ms: f64,
    /// The last work of the card's.
    before: Option<Passed>,
    /// What each of the last frames had to spare (milliseconds; less than nothing: the card waited for it).
    spare: VecDeque<f64>,
    /// The last frames by number: which, when it began, how much later than it could have.
    begun: [(u64, u64, f64); 32],
    counted: Counted,
}
/// Since this was last asked, summed over `frames`, in milliseconds.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Counted {
    pub frames: u32,
    /// From a frame's beginning, when the controls are read, until the card was done with it.
    pub through: f64,
    pub longest: f64,
    /// How much later they began, and how long their work stood in line nevertheless.
    pub later: f64,
    pub in_line: f64,
    /// Frames the card waited for (for more than a tenth of a millisecond) that would have been there in time had they not begun later.
    pub missed: u32,
}

impl Begins {
    /// `per_second`: the clock's ticks.
    pub fn new(per_second: u64) -> Begins {
        Begins { ms: 1e3 / per_second.max(1) as f64, before: None, spare: VecDeque::new(), begun: [(u64::MAX, 0, 0.0); 32], counted: Counted::default() }
    }
    /// So much later the next frame begins than it could (milliseconds).
    pub fn later(&self) -> f64 {
        // (The last two weigh alone, too: where the card has less to do from one frame to the next, the frames that follow see to that at once.)
        let mut l: Vec<f64> = self.spare.iter().copied().collect();
        if l.len() < 4 {
            return 0.0;
        }
        l.sort_by(f64::total_cmp);
        let last = self.spare.iter().rev().take(2).copied().fold(f64::MIN, f64::max);
        (l[1].min(last) - AHEAD).clamp(0.0, MOST)
    }
    /// A frame begins now, so much later than it could have.
    pub fn begins(&mut self, frame: u64, now: u64, later: f64) {
        // (Something was loaded, or the game stood still: learned anew.)
        let last = self.begun[frame.wrapping_sub(1) as usize % 32];
        if last.0 != frame.wrapping_sub(1) || (now.saturating_sub(last.1)) as f64 * self.ms > 250.0 {
            self.spare.clear();
        }
        self.begun[frame as usize % 32] = (frame, now, later);
    }
    /// The card is done with some work, told in the order of its working.
    pub fn passed(&mut self, p: Passed) {
        let before = self.before.replace(p);
        if p.between {
            return;
        }
        let (frame, at, later) = self.begun[p.frame as usize % 32];
        if frame != p.frame {
            return;
        }
        let ms = |from: u64, to: u64| (to as f64 - from as f64) * self.ms;
        let through = ms(at, p.ended);
        if through < 1000.0 {
            self.counted.frames += 1;
            self.counted.through += through;
            self.counted.longest = self.counted.longest.max(through);
            self.counted.later += later;
        }
        let Some(before) = before else { return };
        let line = ms(p.submitted, before.ended);
        self.counted.in_line += line.max(0.0);
        self.counted.missed += (line < -0.1 && line + later > 0.0) as u32;
        // (Behind pictures between two frames it stood because of them. They need the frame's camera early: it can't begin later.)
        self.spare.push_back(if before.between { 0.0 } else { line + later });
        if self.spare.len() > LOOK {
            self.spare.pop_front();
        }
    }
    pub fn counted(&mut self) -> Counted {
        std::mem::take(&mut self.counted)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A game that is one frame ahead of the card at most: its frame's work, then the wait until the card is done with the frame before; the
    /// recording by another thread; the card. Gives frames a second, and how long they take from their beginning to the card's end.
    fn play(rule: bool, frames: u64, game: impl Fn(u64) -> f64, card: impl Fn(u64) -> f64) -> (f64, f64, f64) {
        const T: f64 = 10_000.0; // (ticks of a millisecond)
        let mut b = Begins::new(10_000_000);
        let (mut now, mut records, mut free) = (0.0f64, 0.0f64, 0.0f64);
        let mut ended: Vec<f64> = Vec::new();
        let mut told: VecDeque<Passed> = VecDeque::new();
        let mut half = (0.0, 0.0);
        for n in 0..frames {
            while told.front().is_some_and(|p| p.ended as f64 / T <= now) {
                b.passed(told.pop_front().unwrap());
            }
            if n == frames / 2 {
                b.counted();
                half = (now, 0.0);
            }
            let later = if rule { b.later() } else { 0.0 };
            now += later;
            b.begins(n, (now * T) as u64, later);
            now += game(n);
            let submitted = now.max(records) + 0.6;
            records = submitted;
            let begun = submitted.max(free);
            free = begun + card(n);
            ended.push(free);
            told.push_back(Passed { frame: n, between: false, submitted: (submitted * T) as u64, begun: (begun * T) as u64, ended: (free * T) as u64 });
            if n > 0 {
                now = now.max(ended[n as usize - 1]);
            }
        }
        half.1 = now;
        let c = b.counted();
        ((frames - frames / 2) as f64 * 1e3 / (half.1 - half.0), c.through / c.frames as f64, c.missed as f64 / c.frames as f64)
    }
    /// Numbers between -1 and 1 that look like chance.
    fn chance(n: u64, seed: u64) -> f64 {
        let x = (n * 2 + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15 ^ seed).rotate_left(29).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        (x >> 40) as f64 / (1u64 << 23) as f64 - 1.0
    }

    #[test]
    fn a_slow_card_is_waited_for_before_the_controls_are_read() {
        let (a, b) = (play(false, 2000, |_| 5.0, |_| 16.0), play(true, 2000, |_| 5.0, |_| 16.0));
        // Twice the card's time before; now the game's, the recording and the card's.
        assert!((a.1 - 32.0).abs() < 0.2 && b.1 < 22.2, "{a:?} {b:?}");
        assert!(b.0 > a.0 * 0.998, "{a:?} {b:?}");
    }
    #[test]
    fn uneven_frames_lose_next_to_nothing() {
        let game = |n| 5.0 + chance(n, 1) + if chance(n, 5) > 0.96 { 3.0 } else { 0.0 };
        let card = |n| 16.0 + 0.6 * chance(n, 2);
        let (a, b) = (play(false, 6000, game, card), play(true, 6000, game, card));
        assert!(b.0 > a.0 * 0.99 && b.1 < a.1 - 6.0, "{a:?} {b:?}");
        // A fast card, three hundred a second.
        let (game, card) = (|n| 2.0 + 0.3 * chance(n, 1), |n| 3.4 + 0.2 * chance(n, 2));
        let (a, b) = (play(false, 6000, game, card), play(true, 6000, game, card));
        assert!(b.0 > a.0 * 0.99 && b.1 <= a.1, "{a:?} {b:?}");
    }
    #[test]
    fn nothing_changes_where_the_game_takes_longer() {
        let (game, card) = (|n| 6.0 + chance(n, 1), |n| 3.0 + chance(n, 2));
        let (a, b) = (play(false, 3000, game, card), play(true, 3000, game, card));
        assert!((a.0 - b.0).abs() < 0.01 && (a.1 - b.1).abs() < 0.01, "{a:?} {b:?}");
    }
    #[test]
    fn soon_right_again_when_the_card_has_less_to_do() {
        // From 20 ms a frame to 8 and back, every hundred frames.
        let card = |n: u64| if n / 100 % 2 == 0 { 20.0 } else { 8.0 };
        let (a, b) = (play(false, 4000, |_| 5.0, card), play(true, 4000, |_| 5.0, card));
        assert!(b.0 > a.0 * 0.985 && b.1 < a.1 - 4.0, "{a:?} {b:?}");
    }
    #[test]
    fn behind_pictures_between_frames_nothing_waits() {
        let mut b = Begins::new(1000);
        for n in 0..40u64 {
            b.begins(n, n * 10, 0.0);
            b.passed(Passed { frame: n, between: false, submitted: n * 10, begun: n * 10 + 5, ended: n * 10 + 8 });
            b.passed(Passed { frame: n, between: true, submitted: n * 10, begun: n * 10 + 8, ended: n * 10 + 14 });
        }
        assert_eq!(b.later(), 0.0);
        assert_eq!(b.counted().frames, 40);
    }
}
