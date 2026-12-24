//! The overlay: how many pictures a second, the slowest of them, and how much the graphics card and the processor do.
//!
//! Counted are the pictures that are shown, the game's own and those between, by the moments they go to the window at. The slowest hundredth is told as a rate
//! too: that is what a hitch feels like. The card's share is the time it worked, by its own clock; the processor's that of all its cores.
//! (After the owner's First Light port, `crates/ifl/src/meter.rs`.)

use pages::draw::Colour;
use pages::{Draw, Rect, Style};
use std::collections::VecDeque;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

/// 0 nothing, 1 the rate alone, 2 all of it.
static SHOWS: AtomicU8 = AtomicU8::new(0);
pub fn set(what: &str) {
    SHOWS.store(match what { "rate" => 1, "all" => 2, _ => 0 }, Relaxed);
}

/// Whether the card's work is to be timed.
pub fn wants() -> bool {
    SHOWS.load(Relaxed) == 2
}
/// The card has worked so long on a frame or on a picture between (all of it, in microseconds).
static WORKED: AtomicU64 = AtomicU64::new(0);
pub fn worked(milliseconds: f64) {
    WORKED.fetch_add((milliseconds * 1e3) as u64, Relaxed);
}

/// Over so long the slowest pictures are looked for; over so long the rate is taken.
const LONG: Duration = Duration::from_secs(10);
const SHORT: Duration = Duration::from_secs(1);
#[derive(Default)]
struct Meter {
    /// When pictures were shown, the last at the back.
    shown: VecDeque<Instant>,
    /// What the card and the processor's cores had worked in all, how many frames there had been, when that was asked.
    last: Option<(u64, Duration, u64, Instant)>,
    text: Vec<String>,
    made: Option<Instant>,
}
static METER: Mutex<Option<Meter>> = Mutex::new(None);

/// A picture goes to the window at that moment.
pub fn picture(at: Instant) {
    if SHOWS.load(Relaxed) == 0 {
        return;
    }
    let mut m = METER.lock().unwrap();
    let l = &mut m.get_or_insert_default().shown;
    // (One between two frames has its moment after them; those that came late have it all the same.)
    if l.back().is_none_or(|b| at > *b) {
        l.push_back(at);
    }
    while l.front().is_some_and(|f| at.saturating_duration_since(*f) > LONG) {
        l.pop_front();
    }
}
/// Pictures a second over the last while, and the rate of the slowest hundredth of the steps between them.
fn rates(shown: &VecDeque<Instant>, now: Instant) -> Option<(f64, f64)> {
    let last = shown.back().copied()?;
    let of_late = shown.iter().filter(|t| last.saturating_duration_since(**t) <= SHORT).count();
    let first = shown.iter().find(|t| last.saturating_duration_since(**t) <= SHORT)?;
    if of_late < 2 || now.saturating_duration_since(last) > SHORT {
        return None;
    }
    let rate = (of_late - 1) as f64 / (last - *first).as_secs_f64();
    let mut steps: Vec<f64> = shown.iter().zip(shown.iter().skip(1)).map(|(a, b)| (*b - *a).as_secs_f64()).collect();
    steps.sort_by(|a, b| b.total_cmp(a));
    let slowest = &steps[..steps.len().div_ceil(100)];
    Some((rate, slowest.len() as f64 / slowest.iter().sum::<f64>()))
}

fn lines(m: &mut Meter, all: bool, now: Instant) -> Vec<String> {
    let Some((rate, low)) = rates(&m.shown, now) else { return Vec::new() };
    let mut l = vec![format!("{rate:.0} FPS")];
    if all {
        l.push(format!("1%  {low:.0} FPS"));
        let now_all = (WORKED.load(Relaxed), sys::worked().unwrap_or_default(), crate::display::SHOWN.load(Relaxed), now);
        if let Some((card, cores, frames, at)) = m.last.replace(now_all) {
            let (span, frames) = ((now - at).as_secs_f64().max(1e-3), (now_all.2 - frames).max(1) as f64);
            let card = (now_all.0 - card) as f64 / 1e6;
            let cores = now_all.1.saturating_sub(cores).as_secs_f64() / std::thread::available_parallelism().map_or(1, |n| n.get()) as f64;
            l.push(format!("GPU  {:.0} %  {:.1} ms", 100.0 * (card / span).min(1.0), 1e3 * card / frames));
            l.push(format!("CPU  {:.0} %", 100.0 * (cores / span).min(1.0)));
            // (How much of the card's memory the port uses, and what the system leaves it: less while other programs want some.)
            if let Some((most, used)) = crate::graphics::core().g.memory_budget() {
                let gb = |b: u64| b as f64 / (1u64 << 30) as f64;
                l.push(format!("VRAM  {:.1} / {:.1} GB", gb(used), gb(most)));
            }
        }
    }
    l
}
/// The overlay's part of the picture.
pub fn draw() -> Vec<Draw> {
    let what = SHOWS.load(Relaxed);
    if what == 0 {
        return Vec::new();
    }
    let now = Instant::now();
    let mut m = METER.lock().unwrap();
    let m = m.get_or_insert_default();
    // (Four times a second: numbers that change with each frame can't be read.)
    if m.made.is_none_or(|t| now - t > Duration::from_millis(250)) {
        let new = lines(m, what == 2, now);
        (m.text, m.made) = (new, Some(now));
    }
    const STYLE: Style = Style { font: 0, size: 22.0 };
    const WHITE: Colour = [1.0, 1.0, 1.0, 0.95];
    let half = crate::menus::wide() as f32 * 0.5;
    let all = Rect::new(-half, -540.0, half, 540.0);
    let (left, top, step) = (-half + 12.0, 540.0 - 8.0, 23.0);
    let mut l = Vec::new();
    if !m.text.is_empty() {
        let high = m.text.len() as f32 * step;
        let wide = if what == 2 { 190.0 } else { 80.0 };
        l.push(Draw::Box { at: Rect::new(left - 8.0, top - high - 4.0, left + wide, top + 4.0), colour: [0.0, 0.0, 0.0, 0.55], clip: all });
        l.extend(m.text.iter().enumerate().map(|(i, t)| Draw::Text { x: left, y: top - (i as f32 + 0.5) * step, style: STYLE, colour: WHITE, text: t.clone(), clip: all }));
    }
    l
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_slowest_pictures_show_in_the_low() {
        let began = Instant::now();
        // 100 a second for ten seconds, one step in a hundred five times as long.
        let (mut t, mut l) = (0.0, VecDeque::new());
        for i in 0..1000 {
            t += if i % 100 == 50 { 0.05 } else { 0.01 };
            l.push_back(began + Duration::from_secs_f64(t));
        }
        let (rate, low) = rates(&l, *l.back().unwrap()).unwrap();
        assert!((rate - 100.0).abs() < 5.0 && (low - 20.0).abs() < 1.0, "{rate} {low}");
        assert!(rates(&l, *l.back().unwrap() + SHORT * 2).is_none());
    }
}
