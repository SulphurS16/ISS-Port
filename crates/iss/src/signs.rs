//! The buttons' signs in the game's texts, for what the player has in hand: the console's own, or the player's keys, or an Xbox controller's buttons.
//!
//! The game writes a button as a letter of its own (U+F080 on: `docs/ENGINE.md`, "Letters and signs"), in every text. Two of the engine's functions are enough
//! to put something else there: where it measures a text letter by letter (0x1ce120), and where it writes the corners of the letters it draws (0x1cf4e0). What
//! a sign stands for is asked anew whenever the player takes something else in hand, or sets another key: then every text of the menus is measured again.
//! (After the owner's First Light port, `crates/ifl/src/signs.rs`.)

use crate::pads::{self, Hand, button};
use crate::graphics::marks;
use crate::paper;
use host::{for_game, ours};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

/// What stands in a sign's place.
#[derive(Clone, PartialEq, Debug)]
pub enum Cap {
    /// The cap of a key, as wide as what is written on it.
    Key(String),
    /// A round button with a letter.
    Round(&'static str),
}
/// The console's button a sign stands for.
pub fn button_of(code: u32) -> Option<u32> {
    Some(match code {
        0xf080 => button::CIRCLE,
        0xf081 => button::SQUARE,
        0xf082 => button::TRIANGLE,
        0xf083 => button::CROSS,
        0xf084 | 0xf0e0 => button::L1,
        0xf085 | 0xf0e1 => button::L2,
        0xf086 | 0xf0e2 => button::R1,
        0xf087 | 0xf0e3 => button::R2,
        0xf088 | 0xf089 | 0xf0e6 => button::OPTIONS,
        0xf08b | 0xf0e4 => button::L3,
        0xf08d | 0xf0e5 => button::R3,
        0xf091 => button::RIGHT,
        0xf092 => button::UP,
        0xf093 => button::LEFT,
        0xf094 => button::DOWN,
        0xf098 => button::TOUCHPAD,
        _ => return None,
    })
}
/// What is to stand where the game has the sign `code`. None: that sign.
pub fn cap(code: u32) -> Option<Cap> {
    cap_in(code, crate::menus::keys())
}
/// The same for the keys that count in menus, or for those while playing.
pub fn cap_in(code: u32, menu: bool) -> Option<Cap> {
    match pads::shown() {
        Hand::PlayStation => None,
        Hand::Xbox => {
            let key = |t: &str| Some(Cap::Key(t.into()));
            // (The sticks, moved.)
            match code {
                0xf08a => return Some(Cap::Round("L")),
                0xf08c => return Some(Cap::Round("R")),
                _ => {}
            }
            match button_of(code)? {
                button::CROSS => Some(Cap::Round("A")),
                button::CIRCLE => Some(Cap::Round("B")),
                button::SQUARE => Some(Cap::Round("X")),
                button::TRIANGLE => Some(Cap::Round("Y")),
                button::L1 => key("LB"),
                button::R1 => key("RB"),
                button::L2 => key("LT"),
                button::R2 => key("RT"),
                button::L3 => key("LS"),
                button::R3 => key("RS"),
                button::OPTIONS => key("MENU"),
                button::TOUCHPAD => key("VIEW"),
                _ => None,
            }
        }
        Hand::Keys => match code {
            0xf08a => Some(Cap::Key(pads::moving())),
            0xf08c => Some(Cap::Key(config::texts::say("Mouse").into())),
            _ => pads::key_for(button_of(code)?, menu).map(Cap::Key),
        },
    }
}

/// What the engine measures of a letter: its number, which one of its font it is (the topmost bit: the font of signs), how far on the next one stands.
#[repr(C)]
struct Measured {
    code: u16,
    letter: u16,
    on: f32,
}
for_game! {
    fn measure(size: f32, letters: f32, fonts: usize, code: u32, next: u32, to: *mut Measured) {
        own::measure()(size, letters, fonts, code, next, to);
        // SAFETY: the engine's own, just written.
        let m = unsafe { &mut *to };
        if m.letter & 0x8000 != 0 && pads::shown() != Hand::PlayStation && let Some(on) = paper::cap_on(fonts, m.letter & 0x7fff, size) {
            m.on = on;
        }
    }
    fn corners(writer: usize, batch: usize, text: usize, window: usize, matrix: usize, across: i32, down: i32, colours: usize) {
        let from = paper::written(writer);
        own::corners()(writer, batch, text, window, matrix, across, down, colours);
        if pads::shown() != Hand::PlayStation {
            paper::caps(writer, batch, text, from);
        }
    }
    /// Writes a text of the menus or the HUD (`text`), whole.
    fn text(writer: usize, a: usize, text: usize, b: usize, c: usize, d: usize, e: usize, f: u32, how: i32) {
        let from = paper::written(writer);
        own::text()(writer, a, text, b, c, d, e, f, how);
        // (Its letters have come behind the ones before, if it was written at once.)
        let n = paper::written(writer) - from;
        if n > 0 {
            marks::letters(paper::letters_at(writer, from), n as usize, marks::owner(text));
        }
    }
}
ours! {
    measure(also): 0x1ce120, fn(f32, f32, usize, u32, u32, *mut Measured), measure;
    corners(also): 0x1cf4e0, fn(usize, usize, usize, usize, usize, i32, i32, usize), corners;
    text(also): 0x1cfb50, fn(usize, usize, usize, usize, usize, usize, usize, u32, i32), text;
}

/// Once a frame, before the menus' things are drawn: when other signs are to be shown than before, every text is measured again.
pub fn look() {
    static SHOWN: AtomicU64 = AtomicU64::new(0);
    let choosing = crate::menus::choosing();
    pads::CHOOSING.store(choosing, Relaxed);
    let now = pads::shown() as u64 | (crate::menus::keys() as u64) << 8 | (choosing as u64) << 9 | (crate::settings::get().changes() as u64) << 16;
    if SHOWN.swap(now, Relaxed) != now {
        crate::menus::measure_again();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_button_of_the_console_has_a_sign() {
        let all: u32 = (0xf080..0xf0f0).filter_map(button_of).fold(0, |a, b| a | b);
        assert_eq!(all, 0x10_fffe & !1, "{all:x}");
    }
}
