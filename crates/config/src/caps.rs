//! What keys and mouse buttons are called for the player: in their language, and by the sign that stands on the key of their own keyboard. (The settings keep the names of `keys`, which go
//! by a key's place and are the same everywhere: W is where an American keyboard has it, and on a French one it says Z there.)

use crate::texts::{fill, say};
use keys::{Bound, Input};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU8, Ordering::Relaxed};

/// The sign on a key of the player's keyboard, by the key's place (USB's number), as the system knows it: said once by whoever has a window.
pub static SIGN: OnceLock<fn(u16) -> Option<String>> = OnceLock::new();

/// Names that are words: as `keys` has them, as the player reads them (`say`).
const WORDS: [(&str, &str); 35] = [
    ("Space", "Space"), ("Enter", "Enter"), ("Backspace", "Backspace"), ("Escape", "Esc"), ("CapsLock", "Caps Lock"), ("PrintScreen", "Print Screen"),
    ("ScrollLock", "Scroll Lock"), ("Insert", "Insert"), ("Home", "Home"), ("PageUp", "Page Up"), ("Delete", "Delete"), ("End", "End"), ("PageDown", "Page Down"),
    ("Right", "Right Arrow"), ("Left", "Left Arrow"), ("Down", "Down Arrow"), ("Up", "Up Arrow"), ("NumLock", "Num Lock"), ("Menu", "Menu Key"),
    ("LeftCtrl", "Left Ctrl"), ("LeftShift", "Left Shift"), ("LeftAlt", "Left Alt"), ("RightCtrl", "Right Ctrl"), ("RightShift", "Right Shift"), ("RightAlt", "Right Alt"),
    ("Shift", "Shift"), ("Ctrl", "Ctrl"), ("Alt", "Alt"),
    ("Mouse1", "Left Mouse Button"), ("Mouse2", "Right Mouse Button"), ("Mouse3", "Middle Mouse Button"), ("Mouse4", "Mouse Button 4"), ("Mouse5", "Mouse Button 5"),
    ("WheelUp", "Wheel Up"), ("WheelDown", "Wheel Down"),
];
/// The same where there is little room: on the cap in front of a prompt.
const SHORT: [(&str, &str); 9] = [
    ("Mouse1", "LMB"), ("Mouse2", "RMB"), ("Mouse3", "MMB"), ("LeftCtrl", "Ctrl"), ("LeftShift", "Shift"), ("LeftAlt", "Alt"), ("RightCtrl", "Ctrl"), ("RightShift", "Shift"),
    ("RightAlt", "Alt"),
];
/// Signs, where the system says nothing.
const SIGNS: [(&str, &str); 17] = [
    ("Minus", "-"), ("Equals", "="), ("LeftBracket", "["), ("RightBracket", "]"), ("Backslash", "\\"), ("Hash", "#"), ("Semicolon", ";"), ("Quote", "'"), ("Grave", "`"), ("Comma", ","),
    ("Period", "."), ("Slash", "/"), ("OtherBackslash", "\\"), ("NumpadSlash", "Numpad/"), ("NumpadStar", "Numpad*"), ("NumpadMinus", "Numpad-"), ("NumpadPlus", "Numpad+"),
];

/// One key or mouse button, without what is held with it. `short`: for a cap.
fn one(i: Input, short: bool, stands: impl Fn(u16) -> Option<String>) -> String {
    let name = Bound { with: 0, input: i }.to_string();
    let word = |l: &[(&str, &'static str)]| l.iter().find(|w| w.0 == name).map(|w| w.1);
    if let Some(w) = word(&SHORT).filter(|_| short).or(word(&WORDS)) {
        return say(w).into();
    }
    // (Letters, digits and the like: what the player's own keyboard has there. Function keys, Tab and the number pad are the same everywhere.)
    let plain = name.chars().count() == 1 || word(&SIGNS).is_some_and(|s| s.chars().count() == 1);
    if let Input::Key(place) = i
        && plain
        && let Some(s) = stands(place).filter(|s| s.chars().count() == 1 && !s.contains(|c: char| c.is_control() || c.is_whitespace()))
    {
        return s.to_uppercase();
    }
    let sign = word(&SIGNS).map_or(name.clone(), String::from);
    match sign.strip_prefix("Numpad") {
        Some("Enter") => fill("Numpad {}", &[say("Enter")]),
        Some("Period") => fill("Numpad {}", &["."]),
        Some(n) => fill("Numpad {}", &[n]),
        None => sign,
    }
}
fn whole(b: &Bound, short: bool) -> String {
    let held = [(keys::SHIFT, "Shift"), (keys::CTRL, "Ctrl"), (keys::ALT, "Alt")].into_iter().filter(|h| b.with & h.0 != 0).map(|h| say(h.1).to_string());
    held.chain([one(b.input, short, |p| SIGN.get().and_then(|f| f(p)))]).collect::<Vec<_>>().join("+")
}
/// A setting's keys, mouse buttons or controller's buttons as the player reads them, by the setting's name.
pub fn of(setting: &str, now: &str) -> String {
    if setting.starts_with("keys.") {
        return read(now);
    }
    let theirs = CONTROLLER.load(Relaxed);
    now.split(", ").map(|b| button(b, theirs)).collect::<Vec<_>>().join(", ")
}
/// The controller in the player's hand: 4 and 5 for those of the PS4 and the PS5, else one with Xbox's names.
pub static CONTROLLER: AtomicU8 = AtomicU8::new(0);
/// A controller's button as the player reads it: by the sign it bears (the same everywhere), or by a word where the sign is a shape. The settings keep Xbox's names.
fn button(b: &str, whose: u8) -> &str {
    let playstation = matches!(whose, 4 | 5);
    const CROSS: [(&str, &str); 4] = [("Up", "D-pad Up"), ("Down", "D-pad Down"), ("Left", "D-pad Left"), ("Right", "D-pad Right")];
    const SHAPES: [(&str, &str); 4] = [("A", "Cross"), ("B", "Circle"), ("X", "Square"), ("Y", "Triangle")];
    const PLAYSTATIONS: [(&str, &str); 8] = [("LB", "L1"), ("RB", "R1"), ("LT", "L2"), ("RT", "R2"), ("LS", "L3"), ("RS", "R3"), ("Start", "Options"), ("Guide", "PS")];
    const XBOXS: [(&str, &str); 2] = [("Start", "Menu"), ("Back", "View")];
    let find = |l: &[(&str, &'static str)]| l.iter().find(|c| c.0 == b).map(|c| c.1);
    if playstation && b == "Back" {
        return if whose == 4 { "Share" } else { "Create" };
    }
    if let Some(w) = find(&CROSS).or(if playstation { find(&SHAPES) } else { None }) {
        return say(w);
    }
    find(if playstation { &PLAYSTATIONS } else { &XBOXS }).unwrap_or(b)
}
/// A key as it is written on its cap.
pub fn cap(b: &Bound) -> String {
    whole(b, true)
}
/// A control's keys as the player reads them: what the setting holds (`Shift+Mouse2, WheelUp`), in their words. What isn't one stays as it is.
pub fn read(text: &str) -> String {
    match keys::bound(text) {
        Ok(l) if !l.is_empty() => l.iter().map(|b| whole(b, false)).collect::<Vec<_>>().join(", "),
        _ => text.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_have_names_players_read() {
        // (In English here: nobody has said which language.)
        assert_eq!(read("Shift+Mouse2, WheelUp"), "Shift+Right Mouse Button, Wheel Up");
        assert_eq!(read("Up, Numpad7, NumpadEnter, NumpadPlus, F5, Tab, W, Comma"), "Up Arrow, Numpad 7, Numpad Enter, Numpad +, F5, Tab, W, ,");
        assert_eq!((read(""), read("LB, Paddle1")), ("".into(), "LB, Paddle1".into()));
        assert_eq!((of("keys.jump", "Up"), of("controller.jump", "Up, A")), ("Up Arrow".into(), "D-pad Up, A".into()));
        // (Each controller's own names; "Back" is a button here, no way back.)
        let all = |whose| keys::PAD.map(|b| button(b, whose)).join(" ");
        assert_eq!(button("Back", 4), "Share");
        assert_eq!(all(0), "A B X Y View Guide Menu LS RS LB RB D-pad Up D-pad Down D-pad Left D-pad Right Share Paddle1 Paddle2 Paddle3 Paddle4 Touchpad LT RT");
        assert_eq!(all(5), "Cross Circle Square Triangle Create PS Options L3 R3 L1 R1 D-pad Up D-pad Down D-pad Left D-pad Right Share Paddle1 Paddle2 Paddle3 Paddle4 Touchpad L2 R2");
        assert_eq!(keys::bound("Ctrl+Mouse1, LeftShift, Escape").unwrap().iter().map(cap).collect::<Vec<_>>(), ["Ctrl+LMB", "Shift", "Esc"]);
    }
    /// On a French keyboard the keys for walking say Z, Q, S, D; words, function keys and Tab stay.
    #[test]
    fn the_players_own_keyboard_counts() {
        let french = |p: u16| match p { 26 => Some("z".into()), 4 => Some("q".into()), 53 => Some("²".into()), 44 => Some(" ".into()), 40 => Some("Return".into()), _ => None };
        let l = keys::bound("W, A, S, D, Grave, Space, Enter, F1, Tab, Comma").unwrap();
        assert_eq!(l.iter().map(|b| one(b.input, true, french)).collect::<Vec<_>>(), ["Z", "Q", "S", "D", "²", "Space", "Enter", "F1", "Tab", ","]);
    }
    /// Every key has a name that is a word of the list, a sign, or the same everywhere.
    #[test]
    fn every_word_is_on_the_list() {
        let known: Vec<&str> = include_str!("words/en.txt").lines().collect();
        assert!(["D-pad Up", "D-pad Down", "D-pad Left", "D-pad Right", "Cross", "Circle", "Square", "Triangle"].iter().all(|w| known.contains(w)));
        let missing: Vec<_> = WORDS.iter().chain(&SHORT).map(|w| w.1).filter(|w| !known.contains(w)).collect();
        assert!(missing.is_empty(), "{missing:?}");
        for (name, _) in WORDS.iter().chain(&SHORT).chain(&SIGNS) {
            assert!(keys::bound(name).is_ok_and(|l| l[0].to_string() == *name), "{name}");
        }
    }
}
