//! Pictures in line for the display, and what a frame waits for with V-Sync before it begins.
//!
//! Where a game makes pictures faster than the display takes them, each stands behind three or four others, and what the player does is seen as
//! many of the display's steps later: 70 ms at 60 a second. So a frame begins only once the one two before it is on the screen: its work and
//! the display's step have two steps, and one picture stands ready. Where there are pictures between two frames, it begins once the one before it is
//! on the screen: they lie on the way to its camera, so it has to begin before the first of them.
//!
//! Where that is too tight (a slower PC; a window that the desktop puts together with others, which takes a step more) pictures would come late:
//! then a frame begins one picture earlier, until there is room again. And where the pictures don't come at the display's pace at all, because the game or the
//! card takes longer than that, none stand in line and nothing waits: a frame that waited for the one before it would only come later.
//!
//! (From the owner's First Light port, `crates/screen/src/line.rs`, there after their Bloodborne port.)

use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// A picture's place among all that are shown: its frame; 0 for the frame itself, 1 and so on for those between it and the next.
pub type Place = (u64, u32);

#[derive(Default)]
pub(crate) struct Line {
    /// Handed to the display and not yet known to be on the screen: each one's number there, its place, when it was handed over.
    pub on_the_way: VecDeque<(u64, Place, Instant)>,
    /// The last one that came onto the screen, and when.
    pub seen: Place,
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
    /// A frame begins one picture earlier, since then; for how many seconds at least the next time.
    early: Option<Instant>,
    hold: u32,
    /// Half of them come late even so: nothing waits.
    slower: bool,
}
impl Default for Pace {
    fn default() -> Pace {
        Pace { of: 0, late: 0, early: None, hold: 5, slower: false }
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
        if self.of < 60 {
            return;
        }
        let late = self.late;
        (self.of, self.late) = (0, 0);
        self.slower = self.early.is_some() && late >= if self.slower { 6 } else { 30 };
        match self.early {
            // One in ten late: earlier. Tried again without after a while, a longer one each time that it doesn't do.
            None if late >= 6 => {
                self.early = Some(now);
                self.hold = (self.hold * 2).min(120);
            }
            None if late <= 1 => self.hold = (self.hold / 2).max(5),
            // (They don't come at each step either way: there is nothing to win by waiting.)
            Some(_) if late >= 6 => self.early = Some(now),
            Some(t) if now.saturating_duration_since(t) >= Duration::from_secs(self.hold as u64) => self.early = None,
            _ => {}
        }
    }
}

impl Line {
    pub fn new() -> Line {
        Line { quiet: true, ..Line::default() }
    }
    /// The first of those on the way came onto the screen.
    pub fn came(&mut self, now: Instant, step: Duration) {
        let Some((_, place, _)) = self.on_the_way.pop_front() else { return };
        self.seen = place;
        self.quiet = false;
        if place.1 == 0 && self.came.len() < 1000 {
            self.came.push((place.0, now));
        }
        if let Some(t) = self.at.replace(now) {
            self.pace.picture(now, now.saturating_duration_since(t), step);
        }
    }
    /// None of them did, for long: the display takes nothing, or says nothing.
    pub fn given_up(&mut self) {
        self.on_the_way.clear();
        (self.quiet, self.at) = (true, None);
    }
    /// The picture that has to be on the screen before `frame` begins; `pictures`: shown from one frame to the next.
    pub fn before(&self, frame: u64, pictures: u32) -> Place {
        if self.pace.slower {
            return (0, 0);
        }
        match (pictures > 1, self.pace.early.is_some()) {
            (false, false) => (frame.saturating_sub(2), 0),
            (false, true) => (frame.saturating_sub(3), 0),
            (true, false) => (frame.saturating_sub(1), 0),
            (true, true) => (frame.saturating_sub(2), pictures - 1),
        }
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
                l.on_the_way.push_back((n, (n, 0), now));
                l.came(now, step);
            }
        };
        // One at each step: the frame two before. (Looked at after every sixty.)
        run(&mut l, 181, &|_| 1);
        assert_eq!((l.before(10, 1), l.before(10, 2), l.seen), ((8, 0), (9, 0), (181, 0)));
        // One in six at the second step: one picture earlier, for as long as that goes on.
        run(&mut l, 6000, &|i| 1 + (i % 6 == 0) as u32);
        assert_eq!((l.before(10, 1), l.before(10, 2), l.before(10, 3)), ((7, 0), (8, 1), (8, 2)));
        // All at the second step: a slower game; it waits for none, until they come at each step again (looked at after sixty).
        run(&mut l, 120, &|_| 2);
        assert_eq!((l.before(10, 1), l.before(10, 3)), ((0, 0), (0, 0)));
        run(&mut l, 60, &|_| 1);
        assert_eq!(l.before(10, 1), (7, 0));
        // At each step again: ten seconds later the frame two before.
        run(&mut l, 480, &|_| 1);
        assert_eq!(l.before(10, 1), (7, 0));
        run(&mut l, 60, &|_| 1);
        assert_eq!((l.before(10, 1), l.pace.hold), ((8, 0), 10));
        // It doesn't do at once: twice as long this time. Then it does, and what was learned fades.
        run(&mut l, 60, &|_| 2);
        run(&mut l, 1140, &|_| 1);
        assert_eq!((l.before(10, 1), l.pace.hold), ((7, 0), 20));
        run(&mut l, 240, &|_| 1);
        assert_eq!((l.before(10, 1), l.pace.hold), ((8, 0), 5));
        // A loading screen between two frames is no late one.
        run(&mut l, 590, &|i| if i % 5 == 0 { 400 } else { 1 });
        assert_eq!(l.before(10, 1), (8, 0));
    }
}
