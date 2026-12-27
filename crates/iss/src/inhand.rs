//! The game's page of options shows the PS4's controller, with a line from each of its parts to what that does. With something else in hand a list stands in its
//! place: what the game calls each of its controls, in the player's language, and the key or the button that is set for it.
//! (After the owner's First Light port, `crates/ifl/src/inhand.rs`.)

use crate::pages::{ACCENT, HELP, panel};
use crate::paper::{PLAYING, Theirs};
use crate::{menus, pads};
use crate::graphics::frame::handed_over;
use pages::{Draw, Letters, Rect, Style};
use std::sync::LazyLock;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

/// The game's texts for what its controls do, and the sign of the button each one is on.
const CONTROLS: [(&str, char); 12] = [
    ("u_controls_move", '\u{f08a}'),
    ("u_controls_turn", '\u{f08c}'),
    ("u_controls_jump", '\u{f083}'),
    ("u_controls_dash", '\u{f080}'),
    ("u_controls_melee", '\u{f081}'),
    ("u_controls_subdue", '\u{f082}'),
    ("u_controls_zoom", '\u{f085}'),
    ("u_controls_main", '\u{f087}'),
    ("u_controls_heavy", '\u{f086}'),
    ("u_controls_special", '\u{f084}'),
    ("u_controls_karmabomb", '\u{f094}'),
    ("u_controls_touchinteract", '\u{f098}'),
];
/// Where its title and its rows stand: the letters begin so far from the panel's left, end so far from its right.
const BESIDE: f32 = 42.0;
const TITLE: f32 = HELP.top - 60.0;
const FIRST: f32 = HELP.top - 124.0;
const STEP: f32 = 48.5;

/// How strongly the game drew the first of those texts last, and in which frame. The list stands before the game's controller as long as that is there: until 2026-12-27 it went with the menu, and with
/// a keyboard in hand the controller was seen on the way out.
static DRAWN: AtomicU64 = AtomicU64::new(0);
/// A text with this number is drawn (`signs`).
pub fn drawn(number: u64, strength: f32) {
    static MOVE: LazyLock<u64> = LazyLock::new(|| crate::probe::number(CONTROLS[0].0));
    if number == *MOVE {
        DRAWN.store(handed_over() << 32 | strength.to_bits() as u64, Relaxed);
    }
}

pub fn draw() -> Vec<Draw> {
    let d = DRAWN.load(Relaxed);
    let strength = f32::from_bits(d as u32);
    if d == 0 || (handed_over() as u32).wrapping_sub((d >> 32) as u32) > 1 || strength < 0.01 || pads::shown() == pads::Hand::PlayStation {
        return Vec::new();
    }
    let mut l = Vec::new();
    panel(HELP, strength, 1.0, &mut l);
    let (left, right, clip) = (HELP.left + BESIDE, HELP.right - BESIDE, HELP);
    let (title, body, keys) = (Style { font: 1, size: 46.0 }, Style { font: 0, size: 34.0 }, Style { font: 0, size: 41.0 });
    let (yellow, white) = ([ACCENT[0], ACCENT[1], ACCENT[2], strength], [0.93, 0.93, 0.93, strength]);
    l.push(Draw::Text { x: left, y: TITLE, style: title, colour: yellow, text: menus::named("u_options_cat_controller").unwrap_or_default(), clip });
    l.push(Draw::Box { at: Rect::new(left, TITLE - 29.0, right, TITLE - 27.0), colour: yellow, clip });
    for (i, (name, sign)) in CONTROLS.iter().enumerate() {
        // (What counts while playing: a menu is open now, and has other keys for some of them.)
        let (y, sign) = (FIRST - i as f32 * STEP, char::from_u32(*sign as u32 + PLAYING).unwrap_or(*sign).to_string());
        l.push(Draw::Text { x: left, y, style: body, colour: white, text: menus::named(name).unwrap_or_default(), clip });
        l.push(Draw::Text { x: right - Theirs.width(keys, &sign), y, style: keys, colour: white, text: sign, clip });
    }
    let size = menus::size();
    l.into_iter().map(|d| d.sized(size)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_control_has_a_button_of_its_own() {
        let mut l: Vec<char> = CONTROLS.iter().map(|c| c.1).collect();
        l.sort();
        l.dedup();
        assert_eq!(l.len(), CONTROLS.len());
        assert!(CONTROLS.iter().all(|c| ['\u{f08a}', '\u{f08c}'].contains(&c.1) || crate::signs::button_of(c.1 as u32).is_some()));
        // (The last one still stands on the panel.)
        assert!(FIRST - (CONTROLS.len() - 1) as f32 * STEP - STEP * 0.5 > HELP.bottom);
    }
}
