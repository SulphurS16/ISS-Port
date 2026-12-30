//! The numbers of submissions, and which of them the device has finished, where it works on several queues: the numbers go up in one
//! row over all, and each queue finishes its own in their order.

use parking_lot::Mutex;
use std::collections::VecDeque;
use std::ops::RangeInclusive;

/// Drawing's queue, the one beside it, and the one that only copies.
pub(crate) const MAIN: usize = 0;
pub(crate) const BESIDE: usize = 1;
pub(crate) const COPIES: usize = 2;
pub(crate) const QUEUES: usize = 3;

#[derive(Default)]
pub(crate) struct Open(Mutex<Rows>);
#[derive(Default)]
struct Rows {
    last: u64,
    /// Not finished as far as is known.
    open: [VecDeque<u64>; QUEUES],
}

impl Open {
    /// The next numbers, for work about to go to a queue (whose lock the caller holds: they get there in this order). They are given
    /// out and open at once: with a moment in between, whoever asks in it is told that they are finished, and what they use is
    /// used again before the device has even begun with them.
    pub fn next(&self, queue: usize, count: u64) -> RangeInclusive<u64> {
        let mut r = self.0.lock();
        let l = r.last + 1..=r.last + count;
        r.last += count;
        r.open[queue].extend(l.clone());
        l
    }
    /// The last number given out.
    pub fn last(&self) -> u64 {
        self.0.lock().last
    }
    /// The last one before which all are finished, when each queue has finished so far.
    pub fn finished(&self, done: [u64; QUEUES]) -> u64 {
        let mut r = self.0.lock();
        for (l, done) in r.open.iter_mut().zip(done) {
            while l.front().is_some_and(|&n| n <= done) {
                l.pop_front();
            }
        }
        r.open.iter().filter_map(|l| l.front()).min().map_or(r.last, |first| first - 1)
    }
    /// For the log: which are open on each queue.
    pub fn told(&self) -> String {
        let r = self.0.lock();
        let l = |q: &VecDeque<u64>| if q.is_empty() { "none".to_string() } else { format!("{} from {} to {}", q.len(), q[0], q[q.len() - 1]) };
        format!("open for drawing {}, beside {}, copies {}", l(&r.open[MAIN]), l(&r.open[BESIDE]), l(&r.open[COPIES]))
    }
    /// The queue a number is open on, if it is.
    pub fn on(&self, n: u64) -> Option<usize> {
        self.0.lock().open.iter().position(|l| l.contains(&n))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::*};

    #[test]
    fn all_before_the_first_open_one_are_finished() {
        let o = Open::default();
        assert_eq!((o.next(MAIN, 2), o.next(BESIDE, 1), o.next(MAIN, 1)), (1..=2, 3..=3, 4..=4));
        assert_eq!((o.finished([0, 0, 0]), o.finished([1, 0, 0]), o.finished([4, 0, 0])), (0, 1, 2));
        assert_eq!((o.on(3), o.on(4), o.last()), (Some(BESIDE), None, 4));
        assert_eq!(o.finished([4, 3, 0]), 4);
        assert_eq!((o.next(COPIES, 1), o.next(MAIN, 1), o.finished([6, 3, 0]), o.on(5)), (5..=5, 6..=6, 4, Some(COPIES)));
        assert_eq!(o.finished([6, 3, 5]), 6);
    }

    /// Whoever asks while numbers are given out never hears of one as finished that the device hasn't had.
    #[test]
    fn none_is_finished_before_it_is_done() {
        let (o, done, seen, over) = (Open::default(), AtomicU64::new(0), AtomicU64::new(0), AtomicBool::new(false));
        std::thread::scope(|s| {
            for _ in 0..3 {
                s.spawn(|| {
                    while !over.load(Relaxed) {
                        seen.fetch_max(o.finished([done.load(Acquire), 0, 0]), AcqRel);
                    }
                });
            }
            let mut early = 0;
            for _ in 0..200_000 {
                let n = *o.next(MAIN, 1).start();
                early += (seen.load(Acquire) >= n) as u32;
                done.store(n, Release);
            }
            over.store(true, Relaxed);
            assert_eq!(early, 0);
        });
    }
}
