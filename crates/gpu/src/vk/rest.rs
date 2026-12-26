//! What was let go, until nothing names it any more.
//!
//! A recording names buffers and images by bare handles and addresses, and it may be sent long after it was made: it waits for others before it, and those for
//! programs that are made for the first time. So what is dropped rests until every recording begun before that was sent, or thrown away, and the device is done with
//! them. One that may be sent more than once (`Gpu::commands_again`) counts until it is given back. (Until 2026-12-24 it rested for eight submissions more, a third of
//! a frame. While a world loaded more than that went by between a list's making and its sending: 120 MB of pixels were freed that the card then copied, and it was
//! lost, 11 MB into them.)
//!
//! (From the owner's Demon's Souls port, `crates/gpu/src/vk/rest.rs`, its commit 7ec81c55.)

use parking_lot::Mutex;
use std::collections::{BTreeMap, VecDeque};
use std::time::{Duration, Instant};

/// A recording that isn't sent for this long holds nothing back any more.
const LOST: Duration = Duration::from_secs(30);

pub struct Rest<G>(Mutex<Inner<G>>);

struct Inner<G> {
    /// Recordings begun, counted; those neither sent nor thrown away, and since when they are there.
    begun: u64,
    unsent: BTreeMap<u64, Instant>,
    /// Dropped while some of the first so many recordings weren't sent; the submission it stays for at least.
    waits: VecDeque<(u64, u64, G)>,
    /// All of those are sent: it goes once the device is done with that submission.
    goes: VecDeque<(u64, G)>,
}

/// What `due` found.
pub struct Due<G> {
    pub over: Vec<G>,
    /// A recording that is waited for no longer.
    pub lost: Option<u64>,
}

impl<G> Rest<G> {
    pub fn new() -> Rest<G> {
        Rest(Mutex::new(Inner { begun: 0, unsent: BTreeMap::new(), waits: VecDeque::new(), goes: VecDeque::new() }))
    }

    /// A recording is begun: its number.
    pub fn begin(&self) -> u64 {
        let mut i = self.0.lock();
        i.begun += 1;
        let n = i.begun;
        i.unsent.insert(n, Instant::now());
        n
    }

    /// It was sent (its submission is counted by now), or thrown away.
    pub fn end(&self, n: u64) {
        self.0.lock().unsent.remove(&n);
    }

    /// `g` is let go, and stays until submission `least` is over at least.
    pub fn put(&self, g: G, least: u64) {
        let mut i = self.0.lock();
        let begun = i.begun;
        i.waits.push_back((begun, least, g));
    }

    /// How much waits for recordings and for the device, and how many recordings are neither sent nor thrown away.
    pub fn count(&self) -> [usize; 3] {
        let i = self.0.lock();
        [i.waits.len(), i.goes.len(), i.unsent.len()]
    }

    /// What nothing names any more, the device being done with submission `finished` and all before it, of `submitted` in all (asked for when it is needed).
    pub fn due(&self, submitted: impl Fn() -> u64, finished: u64, now: Instant) -> Due<G> {
        let mut guard = self.0.lock();
        let i = &mut *guard;
        // (All that are too old at once. One after another, half a minute each, the fifty of one frame held everything back for 25 minutes. After the owner's Bloodborne port, db0dec4.)
        let mut lost = None;
        while !i.waits.is_empty()
            && let Some((&n, &since)) = i.unsent.first_key_value()
            && now.duration_since(since) > LOST
        {
            i.unsent.remove(&n);
            lost = Some(n);
        }
        let first = i.unsent.first_key_value().map(|x| *x.0);
        // (Read behind `unsent`: what isn't there any more has its number by now.)
        let sent = submitted();
        while i.waits.front().is_some_and(|w| first.is_none_or(|n| w.0 < n)) {
            let (_, least, g) = i.waits.pop_front().unwrap();
            i.goes.push_back((least.max(sent), g));
        }
        let mut over = Vec::new();
        while i.goes.front().is_some_and(|x| x.0 <= finished) {
            over.push(i.goes.pop_front().unwrap().1);
        }
        Due { over, lost }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_recording_not_sent_holds_what_it_names() {
        let (r, t) = (Rest::new(), Instant::now());
        let a = r.begin();
        r.put("named by a", 12);
        // Many submissions later it still isn't sent.
        let d = r.due(|| 500, 500, t);
        assert!(d.over.is_empty() && d.lost.is_none());
        // Sent as 501: over with that, not before.
        r.end(a);
        assert!(r.due(|| 501, 500, t).over.is_empty());
        assert_eq!(r.due(|| 501, 501, t).over, vec!["named by a"]);
    }

    #[test]
    fn what_no_recording_names_goes_after_its_rest() {
        let (r, t) = (Rest::new(), Instant::now());
        r.put(1, 8);
        r.put(2, 9);
        // (A recording begun behind can't name them.)
        let _b = r.begin();
        assert_eq!(r.due(|| 5, 7, t).over, Vec::<i32>::new());
        assert_eq!(r.due(|| 5, 8, t).over, vec![1]);
        assert_eq!(r.due(|| 5, 20, t).over, vec![2]);
    }

    #[test]
    fn a_recording_never_sent_is_given_up() {
        let (r, t) = (Rest::new(), Instant::now());
        let a = r.begin();
        r.put('x', 6);
        assert!(r.due(|| 5, 100, t).lost.is_none());
        assert!(r.due(|| 5, 100, t + Duration::from_secs(20)).over.is_empty());
        let d = r.due(|| 5, 100, t + Duration::from_secs(31));
        assert_eq!((d.lost, d.over), (Some(a), vec!['x']));
    }

    #[test]
    fn a_whole_frame_never_sent_is_given_up_at_once() {
        let (r, t) = (Rest::new(), Instant::now());
        let all: Vec<_> = (0..50).map(|_| r.begin()).collect();
        r.put('x', 6);
        let d = r.due(|| 5, 100, t + Duration::from_secs(31));
        assert_eq!((d.lost, d.over), (all.last().copied(), vec!['x']));
    }
}
