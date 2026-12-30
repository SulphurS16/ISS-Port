//! What the engine does once a frame without asking how long the frame was, held to as often as the console usually does it: 40 times a second. (Without its limit of 30 the game
//! made 35 to 45 frames a second on the PS4 as a rule, measured by Digital Foundry in 2014.) Below that rate it stays once a frame.
//!
//! **New cars** (0x545fc0 on the object at 0x7f78ed8, once a frame while the game's time goes on): for each of nine kinds it knows how many are wanted (+0xf0, 0x20 apart) and counts
//! how many are about (+0xf4). While there are fewer, it tries to put one somewhere: some street, some lane, some place on it, all by chance, and most tries come to nothing (too near, in
//! sight, another car in the way). So streets filled up as many times faster as there were more frames. In the frames between, the engine's own hold on new cars (+0x364: above nothing,
//! none is wanted) is one higher; all else it does there goes on.
//!
//! **What people and enemies make up their minds to do** (0xae640, for each of them once a frame, from 0x2c810): their behaviours stand in a tree, and which one is the right one now is worked out from
//! its top each time, with all that each asks for. What they are doing goes on in each frame apart from that (0xadc30 calls it right behind). At 240 frames a second they changed their minds up to 240
//! times a second, for some 4 % of the main thread's time in a busy street. Here each does so 60 times a second, as on a PS4 at its fastest, not all in the same frame; one that does nothing yet is
//! asked every time (2026-12-26). **What they are at has to be right in every frame all the same**: it goes on right behind the question and takes for granted what its conditions made sure of, an
//! opponent that is there for one. Without that the first fight that was fought to its end ended the game (`local/run/win1`: whoever circled round Delsin had no group any more).
//!
//! **Ways through the city** (0x3814b0 on the object at 0x1d2e6c0, once a frame): whoever wants to go somewhere asks for a way, and one after the other is looked for until 1.67 ms are over, a twentieth
//! of one of the console's frames of 30 a second (0x2f99f0). Many ask again in every frame, those who find none above all, so at 200 frames a second it took 0.3 ms of each in Queen Anne, and up to
//! a third of a frame where many are about. Here each wish has its turn 60 times a second as well: of those that wait as many a frame as that needs, the oldest first as the engine has it, and one that
//! comes after a while without any at once. No search is any shorter: one that is cut off isn't gone on with later, it takes the way that came nearest (2026-12-30).
//!
//! `ISS_OFTEN=0`: once a frame, as the engine has it (to compare). (After the owner's First Light port, `crates/ifl/src/often.rs`, c48a7e5, which found it by counting who throws the
//! game's dice: `dice.rs`.)

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, Ordering::Relaxed};

const EVERY: f32 = 1.0 / 40.0;
/// (`often on|off` in a list of steps.)
static OURS: AtomicBool = AtomicBool::new(true);
pub fn set(on: bool) {
    OURS.store(on, Relaxed);
}
pub fn start() {
    set(!std::env::var("ISS_OFTEN").is_ok_and(|v| v == "0"));
}

/// Something done so often: how long ago the last time was (the bits of a float in seconds).
pub struct Often(AtomicU32);
impl Often {
    pub const fn new() -> Often {
        Often(AtomicU32::new(0))
    }
    /// Whether it is time for it in a frame of so many seconds.
    pub fn now(&self, frame: f32) -> bool {
        let (now, since) = due(frame, f32::from_bits(self.0.load(Relaxed)));
        self.0.store(since.to_bits(), Relaxed);
        now || !OURS.load(Relaxed)
    }
}
fn due(frame: f32, since: f32) -> (bool, f32) {
    let since = since + frame;
    // (No other frame is nearer to the time.)
    if since >= EVERY - frame / 2.0 { (true, (since - EVERY).clamp(-EVERY, EVERY / 2.0)) } else { (false, since) }
}

/// How long the last frame was, whatever slow motion makes of it; the game's time in ticks.
const FRAME: u32 = 0xe162a8;
const NOW: u32 = 0xe16294;
const HOLD: usize = 0x364;
const WANTED: usize = 0xf0;
const ABOUT: usize = 0xf4;
/// For tests: each second how many cars are about (`about on|off` in a list of steps).
pub static TOLD: AtomicBool = AtomicBool::new(false);

/// A sixtieth of a second in ticks, and the time of the clock slow motion doesn't slow.
const MIND: i32 = 24;
const PLAIN: u32 = 0xe162a4;
/// The object that finds ways: how many wishes were looked at, and how many there are; how much time is left for them in this frame (0: the rest waits).
const WAYS: u32 = 0x1d2e6c0;
const WISHES: usize = 0x288;
const TIME_LEFT: u32 = 0x1d2ec60;
/// The clock of `rdtsc`, ticks a second.
const TICKS: u32 = 0x7f91f88;
/// Wishes that may be looked at now, and parts of one (the bits of a float); since this was last told: how many there were, how many were looked at, and frames.
static MAY: AtomicU32 = AtomicU32::new(0);
static LOOKED: [AtomicU32; 3] = [const { AtomicU32::new(0) }; 3];
/// How many of so many wishes may be looked at in a frame of so many seconds, if so many could have been before it: each has its turn sixty times a second.
fn turns(may: f32, wishes: u32, frame: f32) -> f32 {
    let n = wishes.max(1) as f32;
    // (What is over of one stays for the next frame, or a single wish at 165 frames a second had 55.)
    (may + n * (frame * 60.0).clamp(0.0, 1.0)).min(n + 0.999)
}

/// Of a tree of behaviours: the one that is on now; whose it is, and what of them the conditions go by.
const IS_ON: usize = 0x108;
const WHOSE: usize = 0x118;
const GOES_BY: usize = 0x360;
/// Of a behaviour: the one it is part of.
const PART_OF: usize = 0x40;
host::theirs! {
    // Whether a behaviour can be on now.
    can_be: 0xac380, fn(usize, usize) -> u8;
}
/// Whether what is on can go on: everything it is part of first, from the top.
fn still(tree: usize, is_on: usize) -> bool {
    // SAFETY: the engine's own tree, on the thread its people think on.
    let get = |at: usize| unsafe { *(at as *const usize) };
    let whose = get(tree + WHOSE);
    let by = if whose == 0 { 0 } else { whose + GOES_BY };
    let mut way = [0usize; 32];
    let mut n = 0;
    let mut one = is_on;
    while one != 0 {
        if n == way.len() {
            return false;
        }
        way[n] = one;
        n += 1;
        one = get(one + PART_OF);
    }
    way[..n].iter().rev().all(|b| theirs::can_be()(*b, by) != 0)
}
/// When each mind is to be made up next.
#[derive(Default)]
struct Minds {
    due: HashMap<usize, i32>,
    looked: i32,
}
impl Minds {
    /// Whether it is time for one.
    fn now(&mut self, who: usize, now: i32) -> bool {
        // (Those that are gone: nobody has asked for them for ten seconds.)
        if (now - self.looked).abs() > 10 * 1440 {
            self.looked = now;
            self.due.retain(|_, due| (now - *due).abs() < 10 * 1440);
        }
        match self.due.get_mut(&who) {
            Some(due) if now < *due && *due - now <= MIND => false,
            Some(due) => {
                // (On from when it was due, so that it comes out at sixty a second at any rate; late by more than one turn, from now on.)
                *due = if (0..MIND).contains(&(now - *due)) { *due + MIND } else { now + MIND };
                true
            }
            None => {
                // (Those who come together don't think together.)
                self.due.insert(who, now + 1 + (who >> 5) as i32 % MIND);
                true
            }
        }
    }
}
thread_local! {
    static MINDS: RefCell<Minds> = RefCell::default();
}
/// How often minds were made up, and how often they stayed as they were, since this was last asked.
static MADE_UP: [AtomicU32; 2] = [const { AtomicU32::new(0) }; 2];
pub fn told() -> Option<String> {
    let [made, stayed] = MADE_UP.each_ref().map(|n| n.swap(0, Relaxed));
    let [asked, looked, frames] = LOOKED.each_ref().map(|n| n.swap(0, Relaxed));
    let a_frame = |n: u32| n as f64 / frames.max(1) as f64;
    (made + stayed > 0).then(|| format!("  minds were made up {made} times and stayed as they were {stayed} times; {:.1} wishes for a way a frame, {:.1} looked at", a_frame(asked), a_frame(looked)))
}

/// For tests: whose tree is which, since `thinks` asked for the first time.
static TREES: Mutex<Option<HashMap<usize, usize>>> = Mutex::new(None);
static ASKED: AtomicBool = AtomicBool::new(false);
/// `thinks <who>`: what somebody is at, from the top of their tree down: each behaviour's place in the tree, its class's table and the first words of its definition.
pub fn thinks(who: usize) -> Result<(), String> {
    if !ASKED.swap(true, Relaxed) {
        *TREES.lock().unwrap() = Some(HashMap::new());
        std::thread::sleep(std::time::Duration::from_secs(2));
    }
    // SAFETY: the engine's own tree, read while its owner is in the world (a test).
    let get = |at: usize| unsafe { *(at as *const usize) };
    // (A tree belongs to a part of theirs, which names them somewhere in its first words.)
    let l = TREES.lock().unwrap().clone().unwrap_or_default();
    let of = |whose: usize| whose == who || whose.wrapping_sub(who) < 0x4000 || (0..0x60).any(|k| get(whose + 8 * k) == who);
    let Some((whose, tree)) = l.into_iter().filter(|(w, _)| *w != 0).find(|(w, _)| of(*w)) else { return Err("nothing is known of what they think".into()) };
    let half = |at: usize| unsafe { *(at as *const u32) };
    let (all, n) = (get(tree + 0xf0), half(tree + 0xf8) as usize);
    crate::say!("{who:x} thinks with {tree:x}, {n} behaviours, traits {:x} {:x}", half(whose + GOES_BY), half(whose + GOES_BY + 4));
    let (mut one, mut depth) = (get(tree + IS_ON), 0);
    while one != 0 && depth < 32 {
        let i = (0..n).find(|i| get(all + 8 * i) == one).map_or(-1, |i| i as i64);
        let d = get(one + 0x28);
        let words: Vec<String> = (0..14).map(|k| format!("{:x}", half(d + 4 * k))).collect();
        crate::say!("  {depth} up: number {i}, table +{:x}, {}", get(one).wrapping_sub(host::base()), words.join(" "));
        one = get(one + PART_OF);
        depth += 1;
    }
    Ok(())
}
host::for_game! {
    fn mind(tree: usize) -> usize {
        if ASKED.load(Relaxed) {
            // SAFETY: as below.
            let whose = unsafe { *((tree + WHOSE) as *const usize) };
            if let Some(t) = TREES.lock().unwrap().as_mut() {
                t.insert(whose, tree);
            }
        }
        // SAFETY: the engine's tree and its clock, on the thread its people think on.
        let (is_on, now) = unsafe { (*((tree + IS_ON) as *const usize), *(host::at(PLAIN) as *const i32)) };
        let time = MINDS.with_borrow_mut(|m| m.now(tree, now));
        let stays = is_on != 0 && !time && OURS.load(Relaxed) && still(tree, is_on);
        MADE_UP[stays as usize].fetch_add(1, Relaxed);
        if stays { is_on } else { own::mind()(tree) }
    }
    /// The time for ways in this frame, as the engine has it.
    fn time_for_ways(left: *mut i64) {
        // SAFETY: the engine's own numbers, on its main thread.
        unsafe {
            *left = ((*(host::at(TICKS) as *const i64) / 30) as f32 * 0.05) as i64;
            let [done, all] = *((host::at(WAYS) + WISHES) as *const [i32; 2]);
            let n = (all - done).max(0) as u32;
            let may = if OURS.load(Relaxed) { turns(f32::from_bits(MAY.load(Relaxed)), n, *(host::at(FRAME) as *const f32)) } else { n as f32 };
            MAY.store(may.to_bits(), Relaxed);
            LOOKED[0].fetch_add(n, Relaxed);
            LOOKED[2].fetch_add(1, Relaxed);
        }
    }
    /// One of them is looked for.
    fn way(o: usize, wish: usize) -> u8 {
        // (Who works through them goes on while there is time. One that wasn't looked at waits with the rest, as where the time was over.)
        let may = f32::from_bits(MAY.load(Relaxed));
        let mut found = 0;
        if may > 0.999 {
            found = own::way()(o, wish);
            LOOKED[1].fetch_add(1, Relaxed);
            MAY.store((may - 1.0).to_bits(), Relaxed);
        }
        if may < 1.999 {
            // SAFETY: as above.
            unsafe { *(host::at(TIME_LEFT) as *mut i64) = 0 };
        }
        found
    }
    fn cars(o: usize) {
        static PACE: Often = Often::new();
        // SAFETY: the game's clock; the engine's own object, on its main thread, which alone counts that hold up and down.
        unsafe {
            let hold = (o + HOLD) as *mut i32;
            let wait = !PACE.now(*(host::at(FRAME) as *const f32)) as i32;
            *hold += wait;
            own::cars()(o);
            *hold -= wait;
            if TOLD.load(Relaxed) {
                static LAST: AtomicI32 = AtomicI32::new(0);
                let second = *(host::at(NOW) as *const i32) / 1440;
                if LAST.swap(second, Relaxed) != second {
                    let sum = |at: usize| (0..9).map(|i| *((o + at + i * 0x20) as *const i32)).sum::<i32>();
                    crate::say!("about: {} of {} cars at {second} s", sum(ABOUT), sum(WANTED));
                }
            }
        }
    }
}
host::ours! {
    time_for_ways: 0x2f99f0, fn(*mut i64), time_for_ways;
    way(also): 0x38a7b0, fn(usize, usize) -> u8, way;
    cars(also): 0x545fc0, fn(usize), cars;
    mind(also): 0xae640, fn(usize) -> usize, mind;
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn each_wish_has_its_turn_sixty_times_a_second() {
        // (After a while without any the first is looked at when it comes.)
        let l = [turns(1.0, 0, 0.005), turns(1.9, 0, 0.005), turns(0.0, 10, 1.0 / 60.0), turns(3.0, 10, 0.2)];
        assert_eq!(l.map(|n| n as u32), [1, 1, 10, 10], "{l:?}");
        // Some who ask again at once: how long each waits at most, and how many are looked at.
        for (rate, all) in [30.0f32, 60.0, 165.0, 300.0].into_iter().flat_map(|r| [(r, 1), (r, 3), (r, 10)]) {
            let mut waits = vec![0u32; all];
            let (mut longest, mut may, mut looked) = (0, 1.0, 0);
            for _ in 0..(20.0 * rate) as u32 {
                let mut l: Vec<usize> = (0..all).collect();
                l.sort_by_key(|i| std::cmp::Reverse(waits[*i]));
                waits.iter_mut().for_each(|w| *w += 1);
                may = turns(may, all as u32, 1.0 / rate);
                for i in l {
                    if may <= 0.999 {
                        break;
                    }
                    may -= 1.0;
                    looked += 1;
                    waits[i] = 0;
                }
                longest = longest.max(*waits.iter().max().unwrap());
            }
            assert!(longest as f32 / rate <= 1.0 / 60.0 + 1.0 / rate + 1e-3, "{all} at {rate}: {longest}");
            let most = all as f32 * rate.min(60.0);
            assert!((looked as f32 / 20.0 - most).abs() <= most * 0.02 + 1.0, "{all} at {rate}: {looked}");
        }
    }
    #[test]
    fn minds_are_made_up_sixty_times_a_second() {
        for rate in [30.0f64, 60.0, 90.0, 165.0, 240.0, 450.0] {
            let mut m = Minds::default();
            let who: Vec<usize> = (0..50).map(|i| 0x2000_0000 + i * 0x140).collect();
            let (mut n, mut most) = (0, 0);
            for f in 0..(10.0 * rate) as u32 {
                let now = 5000 + (f as f64 * 1440.0 / rate) as i32;
                let k = who.iter().filter(|w| m.now(**w, now)).count();
                n += k;
                if f > 100 {
                    most = most.max(k);
                }
            }
            let each = n as f64 / 50.0 / 10.0;
            assert!((each - rate.min(60.0)).abs() < 1.0, "{rate}: {each} times a second");
            // (Spread over the frames there are.)
            assert!(rate < 200.0 || most < 30, "{rate}: {most} of 50 in one frame");
        }
        // The clock went back (another place), or stood still for long.
        let mut m = Minds::default();
        assert!(m.now(1, 100_000) && m.now(1, 50) && m.now(1, 51) && !m.now(1, 52) && m.now(1, 90_000));
    }
    #[test]
    fn as_often_as_on_the_console() {
        for (rate, want) in [(20.0f32, 20.0), (30.0, 30.0), (40.0, 40.0), (45.0, 40.0), (60.0, 40.0), (90.0, 40.0), (165.0, 40.0), (240.0, 40.0), (450.0, 40.0), (1000.0, 40.0)] {
            let (mut since, mut n) = (0.0, 0);
            for _ in 0..(10.0 * rate) as u32 {
                let (now, s) = due(1.0 / rate, since);
                (since, n) = (s, n + now as u32);
            }
            assert!((n as f32 / 10.0 - want).abs() <= 1.0, "{rate}: {n} in 10 s");
        }
        // (A rate that jumps about: a long frame counts once, as one of the console's.)
        let (mut since, mut n, mut t) = (0.0, 0, 0.0);
        while t < 10.0 {
            for f in [1.0 / 500.0, 1.0 / 500.0, 1.0 / 500.0, 1.0 / 20.0] {
                let (now, s) = due(f, since);
                (since, n, t) = (s, n + now as u32, t + f);
            }
        }
        assert!((150..=400).contains(&n), "{n}");
    }
}
