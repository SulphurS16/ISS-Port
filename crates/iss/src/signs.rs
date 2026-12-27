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
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{LazyLock, RwLock};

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
/// What is to stand where the game has the sign `code`, in the text with this number. None: that sign.
pub fn cap(code: u32, text: u64) -> Option<Cap> {
    cap_in(code, crate::menus::keys() && !of_play(text))
}
/// How the names of texts begin that say how to play, wherever they stand (222 texts of this game have signs in them). The rest are a menu's own buttons.
/// (On the page of powers each stood there with the menu's keys until 2026-12-27: "Press E to ...", which is the way to the next page there. Found by the owner's First Light port, ecb6602.)
const OF_PLAY: [&str; 12] =
    ["u_powerk_desc_", "u_protip_", "u_brief_", "u_hint_", "u_trainer_", "u_trnrhnt_", "u_ui_trainer_", "u_banner_vdi_", "u_options_val_photo_", "u_pt", "u_signal_", "u_prompt_spray_"];
/// The numbers of the texts looked up so far, and whether each is one of those.
static LOOKED_UP: LazyLock<RwLock<HashMap<u64, bool>>> = LazyLock::new(Default::default);
fn of_play(text: u64) -> bool {
    LOOKED_UP.read().unwrap().get(&text).copied().unwrap_or(false)
}
/// A text was looked up (`texts`): its name.
pub fn note(number: u64, name: impl FnOnce() -> String) {
    if !LOOKED_UP.read().unwrap().contains_key(&number) {
        let name = name();
        LOOKED_UP.write().unwrap().insert(number, OF_PLAY.iter().any(|p| name.starts_with(p)));
    }
}
thread_local! {
    /// The text that is being laid out on this thread.
    static LAID_OUT: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    /// The text's box whose letters are being written on this thread, and which of the two ways.
    static WRITTEN: std::cell::Cell<(usize, usize)> = const { std::cell::Cell::new((0, 0)) };
}
/// Of a text box: its number, and where its layout begins, which is all that whoever writes its corners gets.
const NUMBER: usize = 0x1a0;
const LAYOUT: usize = 0x140;
/// The number of the text a layout is of. (One that is of no text box has something else there, which no text's number is like.)
pub fn number_of(layout: usize) -> u64 {
    // SAFETY: the engine's own object, or what lies behind one.
    unsafe { ((layout - LAYOUT + NUMBER) as *const u64).read_unaligned() }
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
        if m.letter & 0x8000 != 0 && pads::shown() != Hand::PlayStation && let Some(on) = paper::cap_on(fonts, m.letter & 0x7fff, size, LAID_OUT.get()) {
            m.on = on;
        }
    }
    /// A text box is laid out: every letter of it is measured on the way.
    fn lay_out(text: usize) {
        // SAFETY: the engine's own text box.
        LAID_OUT.set(unsafe { ((text + NUMBER) as *const u64).read_unaligned() });
        own::lay_out()(text);
        LAID_OUT.set(0);
    }
    fn corners(writer: usize, batch: usize, text: usize, window: usize, matrix: usize, across: i32, down: i32, colours: usize) {
        let from = paper::written(writer);
        own::corners()(writer, batch, text, window, matrix, across, down, colours);
        if pads::shown() != Hand::PlayStation {
            paper::caps(writer, batch, text, from);
        }
        let (n, (whose, way)) = (paper::written(writer) - from, WRITTEN.get());
        if n > 0 && whose == text - LAYOUT {
            marks::letters(paper::letters_at(writer, from), n as usize, marks::owner(whose), Some((whose, marks::SHIFTED[way], matrix)));
        }
    }
    /// The two ways a text's box is drawn, in the menus and on the HUD.
    fn text(strength: f32, text: usize, how: usize) {
        // SAFETY: the engine's own text box.
        crate::inhand::drawn(unsafe { ((text + NUMBER) as *const u64).read_unaligned() }, strength);
        WRITTEN.set((text, 0));
        own::text()(strength, text, how);
        WRITTEN.set((0, 0));
    }
    fn plain(strength: f32, text: usize) {
        WRITTEN.set((text, 1));
        own::plain()(strength, text);
        WRITTEN.set((0, 0));
    }
}
ours! {
    lay_out(also): 0x538df0, fn(usize), lay_out;
    measure(also): 0x1ce120, fn(f32, f32, usize, u32, u32, *mut Measured), measure;
    corners(also): 0x1cf4e0, fn(usize, usize, usize, usize, usize, i32, i32, usize), corners;
    text(also): 0x539090, fn(f32, usize, usize), text;
    plain(also): 0x539950, fn(f32, usize), plain;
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
