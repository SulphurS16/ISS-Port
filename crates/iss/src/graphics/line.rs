//! Pictures in line for the display, and what a frame waits for with V-Sync before it begins.
//!
//! Where a game makes pictures faster than the display takes them, each stands behind three or four others, and what the player does is seen as
//! many of the display's steps later: 70 ms at 60 a second. So a frame begins only once no more than one picture, the one before it, isn't on the screen yet: its work and
//! the display's step have two steps, and one picture stands ready. Where there are pictures between two frames, it begins once the one before it is
//! on the screen: they lie on the way to its camera, so it has to begin before the first of them.
//!
//! Where that is too tight (a slower PC; a window that the desktop puts together with others, which takes a step more) pictures would come late, and each late one is a
//! picture shown twice: then a frame begins one picture earlier, and another, until they come in time; and later again after a while in which none was late.
//!
//! But never earlier than there are so many in line (`most`). Where the display itself is what is slow (a desktop on a card that others keep busy took 65 a second on a screen of 165), waiting for nothing
//! let the line grow to all of the window's pictures, 110 ms behind the player's hand. (In the owner's log of 2026-12-26. Until then nobody waited once pictures came late all the time.)
//!
//! (After the owner's First Light port, `crates/screen/src/line.rs`, there after their Bloodborne port.)

use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// A picture's place among all that are shown: its frame; 0 for the frame itself, 1 and so on for those between it and the next.
pub type Place = (u64, u32);
/// One handed to the display: its number there, its place, when it was handed over, the moment it shows, the film's picture in it.
pub(crate) struct Handed {
    pub number: u64,
    pub of: Place,
    pub at: Instant,
    pub moment: Instant,
    pub film: Option<(usize, i64)>,
}

#[derive(Default)]
pub(crate) struct Line {
    /// Handed to the display and not yet known to be on the screen.
    pub on_the_way: VecDeque<Handed>,
    at: Option<Instant>,
    /// Somebody waited and nothing came: nobody waits until something does.
    pub quiet: bool,
    /// The game's own frames that came onto the screen, and when, until somebody asks.
    pub came: Vec<(u64, Instant)>,
    pace: Pace,
}
/// Whether pictures come at each of the display's steps.
struct Pace {
    /// Of the last ones, so many, and those that came more than a step and a half after the one before.
    of: u32,
    late: u32,
    /// Frames begin so many pictures earlier; since when; for how many seconds at least before that is less again.
    early: u32,
    since: Option<Instant>,
    hold: u32,
}
/// Looked at after so many; so many late ones are too many.
const OF: u32 = 180;
const TOO_MANY: u32 = 3;
impl Default for Pace {
    fn default() -> Pace {
        Pace { of: 0, late: 0, early: 0, since: None, hold: 5 }
    }
}
impl Pace {
    /// A picture came so long after the one before; `step`: the display's.
    fn picture(&mut self, now: Instant, apart: Duration, step: Duration) {
        // (Something was loaded.)
        if apart > step * 8 {
            (self.of, self.late) = (0, 0);
            return;
        }
        self.of += 1;
        self.late += (apart > step.mul_f32(1.5)) as u32;
        let since = self.since.map_or(Duration::MAX, |t| now.saturating_duration_since(t));
        if self.late >= TOO_MANY {
            // (Less was tried a moment ago and doesn't do: longer until the next time.)
            if self.early == 0 || since < Duration::from_secs(5) {
                self.hold = (self.hold * 2).min(120);
            }
            (self.early, self.since) = ((self.early + 1).min(EARLIEST), Some(now));
            (self.of, self.late) = (0, 0);
        } else if self.of >= OF {
            (self.of, self.late) = (0, 0);
            if self.early > 0 && since >= Duration::from_secs(self.hold as u64) {
                (self.early, self.since) = (self.early - 1, Some(now));
            } else if self.early == 0 {
                self.hold = (self.hold / 2).max(5);
            }
        }
    }
}
/// No frame begins more pictures earlier than that.
const EARLIEST: u32 = 4;

impl Line {
    pub fn new() -> Line {
        Line { quiet: true, ..Line::default() }
    }
    /// The first of those on the way came onto the screen.
    pub fn came(&mut self, now: Instant, step: Duration) -> Option<Handed> {
        let h = self.on_the_way.pop_front()?;
        self.quiet = false;
        if h.of.1 == 0 && self.came.len() < 1000 {
            self.came.push((h.of.0, now));
        }
        if let Some(t) = self.at.replace(now) {
            self.pace.picture(now, now.saturating_duration_since(t), step);
        }
        Some(h)
    }
    /// None of them did, for long: the display takes nothing, or says nothing.
    pub fn given_up(&mut self) {
        self.on_the_way.clear();
        (self.quiet, self.at) = (true, None);
    }
    /// Frames wait for it, and no longer line is let grow yet than there may be: the display holds them.
    pub fn holds(&self) -> bool {
        !self.quiet && self.pace.early < EARLIEST
    }
    /// So many pictures may stand in line when a frame begins; `pictures`: shown from one frame to the next.
    pub fn most(&self, pictures: u32) -> usize {
        ((pictures <= 1) as u32 + self.pace.early.min(pictures + 1)) as usize
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn earlier_where_pictures_come_late() {
        let (step, mut now) = (Duration::from_micros(16_667), Instant::now());
        let mut l = Line::default();
        let mut n = 0;
        let mut run = |l: &mut Line, many: u32, each: &dyn Fn(u32) -> u32| {
            for i in 0..many {
                now += step * each(i);
                n += 1;
                l.on_the_way.push_back(Handed { number: n, of: (n, 0), at: now, moment: now, film: None });
                assert!(l.came(now, step).is_some_and(|h| h.number == n));
            }
        };
        // One at each step: one in line, none where pictures lie between.
        run(&mut l, 181, &|_| 1);
        assert_eq!((l.most(1), l.most(2)), (1, 0));
        // One in twenty at the second step: one picture earlier, for as long as that goes on; and one more.
        run(&mut l, 80, &|i| 1 + (i % 20 == 0) as u32);
        assert_eq!((l.most(1), l.most(2), l.most(3)), (2, 1, 1));
        run(&mut l, 80, &|i| 1 + (i % 20 == 0) as u32);
        assert_eq!((l.most(1), l.most(2)), (3, 2));
        // All at the second step: a slower game. It never waits for less than the line may be long, but that long it may never get.
        run(&mut l, 6000, &|_| 2);
        assert_eq!((l.most(1), l.most(2), l.most(3)), (3, 3, 4));
        // At each step again: after a while one picture less, and so on.
        run(&mut l, 180, &|_| 1);
        assert_eq!(l.most(1), 3);
        run(&mut l, 60 * 900, &|_| 1);
        assert_eq!((l.most(1), l.most(2), l.pace.hold), (1, 0, 5));
        // A loading screen between two frames is no late one.
        run(&mut l, 590, &|i| if i % 5 == 0 { 400 } else { 1 });
        assert_eq!(l.most(1), 1);
        // One late picture now and then changes nothing.
        run(&mut l, 1800, &|i| 1 + (i % 100 == 0) as u32);
        assert_eq!(l.most(1), 1);
    }
}
