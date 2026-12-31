//! A word of the port's own over the picture, for a few seconds: what the player should know as the game starts or goes on, and nothing to decide.
//!
//! (From the owner's First Light port, `crates/ifl/src/notice.rs`, of 2026-12-31, there after their port of Shadow of the Colossus, `achievements::notice`.)

use pages::draw::Letters;
use pages::{Draw, Rect, Style};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// How long it stands there, and how long it takes to come and go.
const STANDS: Duration = Duration::from_secs(8);
const COMES: f32 = 0.3;
struct Word {
    lines: Vec<String>,
    /// When it came onto the picture. (Said as the game starts it waits until there is one, and nothing is being loaded.)
    since: Option<Instant>,
}
static WORD: Mutex<Option<Word>> = Mutex::new(None);
/// Says it: one line below the other.
pub fn say(lines: Vec<String>) {
    crate::say!("told the player: {}", lines.join(" "));
    *WORD.lock().unwrap() = Some(Word { lines, since: None });
}

/// How strongly it is there, so long after it came; None: it is over.
fn strength(since: Duration) -> Option<f32> {
    let (t, all) = (since.as_secs_f32(), STANDS.as_secs_f32());
    (t < all).then(|| (t / COMES).min((all - t) / COMES).clamp(0.0, 1.0))
}

/// Its part of the picture.
pub fn draw() -> Vec<Draw> {
    let mut w = WORD.lock().unwrap();
    let Some(word) = w.as_mut() else { return Vec::new() };
    if word.since.is_none() && (crate::display::SHOWN.load(std::sync::atomic::Ordering::Relaxed) < 60 || crate::packages::hurries()) {
        return Vec::new();
    }
    let since = *word.since.get_or_insert_with(Instant::now);
    let Some(strong) = strength(since.elapsed()) else {
        *w = None;
        return Vec::new();
    };
    // (As a trophy's note stands there, `trophies::draw`, below where that comes.)
    let (body, letters) = (Style { font: 0, size: 32.0 }, crate::paper::Theirs);
    const STEP: f32 = 40.0;
    let wide = word.lines.iter().map(|t| letters.width(body, t)).fold(0.0, f32::max) + 56.0;
    let left = crate::menus::wide() as f32 * -0.5 + 60.0 - (1.0 - strong) * 60.0;
    let (top, high) = (140.0, word.lines.len() as f32 * STEP + 24.0);
    let at = Rect::new(left, top - high, left + wide.max(300.0), top);
    let all = Rect::new(-4000.0, -540.0, 4000.0, 540.0);
    let mut l = vec![
        Draw::Box { at, colour: [0.03, 0.028, 0.028, 0.86 * strong], clip: all },
        Draw::Box { at: Rect::new(at.left, at.bottom, at.left + 6.0, at.top), colour: [0.96, 0.72, 0.06, strong], clip: all },
    ];
    let line = |(i, t): (usize, &String)| Draw::Text { x: at.left + 28.0, y: top - 12.0 - (i as f32 + 0.5) * STEP, style: body, colour: [1.0, 1.0, 1.0, 0.92 * strong], text: t.clone(), clip: all };
    l.extend(word.lines.iter().enumerate().map(line));
    l
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn it_comes_stands_and_goes() {
        let at = |ms: u64| strength(Duration::from_millis(ms));
        assert_eq!((at(0), at(4000), at(8000)), (Some(0.0), Some(1.0), None));
        assert!(at(150).is_some_and(|s| (0.4..0.6).contains(&s)) && at(7900).is_some_and(|s| (0.2..0.5).contains(&s)));
    }
}
