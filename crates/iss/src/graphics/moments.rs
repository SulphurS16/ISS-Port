//! When a picture is shown, where the display doesn't pace it: as long after the moment it shows as nearly all of the last ones needed.
//!
//! What a picture shows belongs to one moment: for a frame of the game's where its step of the clock begins (`even::time_of`), for one between two frames a part of the way to the next. It is
//! ready some milliseconds later, now more, now fewer. Shown as soon as they are ready, pictures come unevenly though what they show goes on evenly, and a display that waits for its pictures
//! (G-SYNC, FreeSync) shows just that. So each is held until the same time after its moment. One that needs longer is late by itself and leaves the others where they are.
//!
//! (After `Even` in the owner's First Light port, `crates/screen/src/even.rs`, there after their Bloodborne port's `pace.rs`: those hold a limit's frames by their beginnings. Here every picture has
//! its own moment, those between frames too, with a limit and without. How long one may wait: `crates/screen/src/moments.rs` there, 0d8fccd.)

use std::time::{Duration, Instant};

/// What the last pictures needed, in microseconds.
pub(super) struct Moments {
    needed: [u32; LAST],
    n: usize,
    after: f64,
}
const LAST: usize = 64;
/// So many of them may have needed longer.
const LATE: usize = 2;

impl Moments {
    pub const fn new() -> Moments {
        Moments { needed: [0; LAST], n: 0, after: 0.0 }
    }
    /// How long after its moment to show a picture that was ready after `needed`, where one comes every `step` and `pictures` of them from one of the game's frames to the next.
    pub fn turn(&mut self, needed: Duration, step: Duration, pictures: u32) -> Duration {
        let (us, step) = (needed.as_secs_f64() * 1e6, step.as_secs_f64() * 1e6);
        // (Something was loaded: no measure for the next ones.)
        if us > (step * 6.0).max(60_000.0) || step > 100_000.0 {
            return needed;
        }
        self.needed[self.n % LAST] = us as u32;
        self.n += 1;
        let n = self.n.min(LAST);
        let mut l = self.needed;
        l[..n].sort_unstable();
        let most = l[(n - 1).saturating_sub(LATE)] as f64;
        // (It moves slowly, or would be uneven itself.)
        self.after = if self.n <= LATE { most } else { self.after + (most - self.after).clamp(step * -0.003, step * 0.03) };
        // (No picture waits longer than from one of the game's frames to the next. Those between two frames can only be made once the next one is known, which is ready soon after them and has to wait until all of
        // them have had their turn. Until 2026-12-29 the bound was one step. In First Light, where all of them are judged as they are drawn, three or four then came two close together and none for a while. Here
        // they came evenly all the same, for each is only looked at once the one before it is shown (`screen::run`): 6.04 ms apart at 165 either way, `local/run/tn1` to `tn6`.)
        Duration::from_secs_f64(self.after.clamp(us, us + step * pictures.max(1) as f64) / 1e6)
    }
}

/// How evenly pictures came: how far each step from one to the next on the display was from the step of what they show.
#[derive(Default)]
pub(super) struct Evenly {
    last: Option<(Instant, Instant)>,
    /// How many, the sum of that in microseconds, how many were off by more than `SEEN`.
    count: [u64; 3],
    /// The film on show and which of its pictures, since when; how many went by, their times in all, how many stayed more than a frame of 165 a second too long or too short, how many never came.
    film: Option<((usize, i64), Instant)>,
    films: [u64; 4],
}
const SEEN: Duration = Duration::from_micros(2500);
/// How long a film's picture lasts (29.97 a second).
const FILMS: f64 = 1.0 / 29.97;
impl Evenly {
    /// A picture of this moment was shown at that one.
    pub fn picture(&mut self, moment: Instant, at: Instant, film: Option<(usize, i64)>) {
        if let Some((m, a)) = self.last.replace((moment, at)) {
            let (shows, comes) = (moment.saturating_duration_since(m), at.saturating_duration_since(a));
            // (Something was loaded, or the game stood still.)
            if shows < Duration::from_millis(100) && comes < Duration::from_millis(100) {
                let off = shows.abs_diff(comes);
                self.count[0] += 1;
                self.count[1] += off.as_micros() as u64;
                self.count[2] += (off > SEEN) as u64;
            }
        }
        match (&mut self.film, film) {
            (Some((f, since)), Some(now)) if f.0 == now.0 && f.1 != now.1 => {
                let stayed = at.saturating_duration_since(*since).as_secs_f64();
                if now.1 > f.1 && stayed < 0.5 {
                    self.films[0] += 1;
                    self.films[1] += (stayed * 1e6) as u64;
                    self.films[2] += ((stayed - FILMS).abs() > 0.0065) as u64;
                    self.films[3] += (now.1 - f.1 - 1) as u64;
                }
                self.film = Some((now, at));
            }
            (Some((f, _)), Some(now)) if *f == now => {}
            (_, now) => self.film = now.map(|n| (n, at)),
        }
    }
    /// For the log, since this was last asked.
    pub fn told(&mut self) -> String {
        let ([n, sum, seen], [films, long, off, out]) = (std::mem::take(&mut self.count), std::mem::take(&mut self.films));
        let mut s = String::new();
        if n > 0 {
            s = format!(", {:.2} ms off what they show from one to the next, {seen} of {n} by more than 2.5", sum as f64 / n as f64 / 1e3);
        }
        if films > 0 {
            s += &format!("; {films} pictures of films, each on for {:.1} ms, {off} of them a step too long or too short, {out} left out", long as f64 / films as f64 / 1e3);
        }
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const STEP: Duration = Duration::from_micros(16_667);

    #[test]
    fn pictures_that_need_uneven_times_are_shown_evenly() {
        let mut m = Moments::new();
        let l: Vec<f64> = (0..600u64).map(|i| m.turn(Duration::from_micros(4_000 + i * 7919 % 3_000), STEP, 1).as_secs_f64() * 1e3).collect();
        let last = &l[200..];
        let uneven = last.windows(2).filter(|w| (w[1] - w[0]).abs() > 0.15).count();
        assert!(uneven < 40, "{uneven} of {} steps", last.len());
        assert!(last.iter().all(|x| (4.0..7.3).contains(x)));
    }
    #[test]
    fn pictures_between_and_frames_have_one_time() {
        // Frames are ready after 16 ms, those between them after 11 (spaced 6): both are shown after 16.
        let mut m = Moments::new();
        let step = Duration::from_micros(6_060);
        let l: Vec<f64> = (0..200).map(|i| m.turn(Duration::from_micros(if i % 2 == 0 { 16_000 } else { 11_000 }), step, 2).as_secs_f64() * 1e3).collect();
        assert!(l[100..].iter().all(|x| (x - 16.0).abs() < 0.05), "{:?}", &l[190..]);
    }
    #[test]
    fn three_between_two_frames_come_evenly_too() {
        // One of the game's frames every 24.24 ms, ready after 8; the three before it are made once it is known, so all four are ready at nearly the same time. They have their moments 6.06 apart.
        let (mut m, step) = (Moments::new(), 6_060.0);
        let mut shown = Vec::new();
        for frame in 0..200u32 {
            let begins = frame as f64 * 4.0 * step;
            for (i, ready) in [(1.0, 32_300.0), (2.0, 32_600.0), (3.0, 32_900.0), (4.0, 4.0 * step + 8_000.0)] {
                let needed = ready - i * step;
                shown.push(begins + i * step + m.turn(Duration::from_secs_f64(needed / 1e6), Duration::from_secs_f64(step / 1e6), 4).as_secs_f64() * 1e6);
            }
        }
        let apart: Vec<f64> = shown[600..].windows(2).map(|w| w[1] - w[0]).collect();
        assert!(apart.iter().all(|a| (a - step).abs() < 100.0), "{:?}", &apart[..12]);
    }
    #[test]
    fn a_late_one_stays_alone() {
        let mut m = Moments::new();
        (0..100).for_each(|_| _ = m.turn(Duration::from_millis(5), STEP, 1));
        assert_eq!(m.turn(Duration::from_millis(12), STEP, 1), Duration::from_millis(12));
        assert!(m.turn(Duration::from_millis(5), STEP, 1) < Duration::from_micros(5_700));
        // (Something was loaded.)
        assert_eq!(m.turn(Duration::from_millis(300), STEP, 1), Duration::from_millis(300));
        assert!(m.turn(Duration::from_millis(5), STEP, 1) < Duration::from_micros(5_700));
    }
    #[test]
    fn unevenness_is_told() {
        let (mut e, t) = (Evenly::default(), Instant::now());
        let ms = |x: f64| t + Duration::from_secs_f64(x / 1e3);
        (0..100).for_each(|i| e.picture(ms(6.0 * i as f64), ms(6.0 * i as f64 + 9.0), None));
        assert!(e.told().starts_with(", 0.00 ms off") );
        // Two close together, then none: as the logos were.
        (0..100).for_each(|i| e.picture(ms(1000.0 + 6.0 * i as f64), ms(1009.0 + 12.0 * (i / 2) as f64 + (i % 2) as f64), None));
        assert!(e.told().contains("99 of 99"));
        // A film's thirty pictures a second at 165: five or six steps each. Then every fourth of them only, as from 2026-12-25 on.
        let film = |e: &mut Evenly, from: f64, every: i64| (0..990).for_each(|i| { let at = from + i as f64 / 0.165; e.picture(ms(at), ms(at), Some((1, (at - from) as i64 * 30 / 1000 / every * every))) });
        film(&mut e, 3000.0, 1);
        let s = e.told();
        assert!(s.contains("; 179 pictures of films, each on for 33.") && s.ends_with("0 of them a step too long or too short, 0 left out"), "{s}");
        film(&mut e, 10_000.0, 4);
        let s = e.told();
        assert!(s.contains("; 44 pictures of films, each on for 13") && s.ends_with("44 of them a step too long or too short, 132 left out"), "{s}");
    }
}
