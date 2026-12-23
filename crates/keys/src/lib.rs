//! Keys, mouse buttons and controllers' buttons by name, and which of them do what in a game.
//!
//! A control of the game's has any number of them, as text: `Space, Enter`, `Shift+Mouse2, Mouse4`, `LB, Paddle1`. A key is meant by its
//! place (USB's numbers, named as on an American keyboard), so what lies under the fingers stays there on every keyboard; what is written on
//! it is the system's to say.
//!
//! **A key together with Shift, Ctrl or Alt** goes before the same key alone: with `Shift+Mouse2` bound to one control and `Mouse2` to
//! another, Mouse2 while Shift is held is the first one's. Where nothing is bound with it, a held Shift changes nothing (it may be the key for
//! running).
//!
//! **Nothing quick is lost** (`Held`): a game looks once a frame, and a click or a turn of the wheel can be over by then. What went down since
//! the last look counts as held for one look; each notch of the wheel is a press of its own, with a look between two of them.
//!
//! (After the owner's Bloodborne port, `crates/runtime/src/input.rs`: the names and the grammar.)

/// Something a hand can press on a keyboard or a mouse.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Input {
    /// A key by its place (USB's number).
    Key(u16),
    /// Either of two alike: the two Shift keys, say.
    Either(u16, u16),
    /// A mouse button: 1 left, 2 right, 3 the middle one, 4 and 5 at the side (as games count them).
    Mouse(u8),
    /// A notch of the wheel: up, or down.
    Wheel(bool),
}
/// One of them, with what has to be held for it (`SHIFT`, `CTRL`, `ALT`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bound {
    pub with: u8,
    pub input: Input,
}
pub const SHIFT: u8 = 1;
pub const CTRL: u8 = 2;
pub const ALT: u8 = 4;
/// Left and right: Shift, Ctrl, Alt.
const HELD_WITH: [(&str, u8, [u16; 2]); 3] = [("Shift", SHIFT, [225, 229]), ("Ctrl", CTRL, [224, 228]), ("Alt", ALT, [226, 230])];

/// Keys by place. (Letters, digits and F keys are worked out.)
const KEYS: [(&str, u16); 58] = [
    ("Enter", 40), ("Escape", 41), ("Backspace", 42), ("Tab", 43), ("Space", 44), ("Minus", 45), ("Equals", 46), ("LeftBracket", 47), ("RightBracket", 48),
    ("Backslash", 49), ("Hash", 50), ("Semicolon", 51), ("Quote", 52), ("Grave", 53), ("Comma", 54), ("Period", 55), ("Slash", 56), ("CapsLock", 57),
    ("PrintScreen", 70), ("ScrollLock", 71), ("Pause", 72), ("Insert", 73), ("Home", 74), ("PageUp", 75), ("Delete", 76), ("End", 77), ("PageDown", 78),
    ("Right", 79), ("Left", 80), ("Down", 81), ("Up", 82), ("NumLock", 83), ("NumpadSlash", 84), ("NumpadStar", 85), ("NumpadMinus", 86), ("NumpadPlus", 87),
    ("NumpadEnter", 88), ("Numpad1", 89), ("Numpad2", 90), ("Numpad3", 91), ("Numpad4", 92), ("Numpad5", 93), ("Numpad6", 94), ("Numpad7", 95),
    ("Numpad8", 96), ("Numpad9", 97), ("Numpad0", 98), ("NumpadPeriod", 99), ("OtherBackslash", 100), ("Menu", 101),
    ("LeftCtrl", 224), ("LeftShift", 225), ("LeftAlt", 226), ("LeftWin", 227), ("RightCtrl", 228), ("RightShift", 229), ("RightAlt", 230), ("RightWin", 231),
];
/// Other words for them.
const ALSO: [(&str, &str); 8] =
    [("Return", "Enter"), ("Esc", "Escape"), ("Control", "Ctrl"), ("Del", "Delete"), ("PgUp", "PageUp"), ("PgDn", "PageDown"), ("Plus", "Equals"), ("MiddleMouse", "Mouse3")];

/// A key's place by its name.
fn key(name: &str) -> Option<u16> {
    let b = name.as_bytes();
    match b {
        [c] if c.is_ascii_alphabetic() => return Some(4 + (c.to_ascii_uppercase() - b'A') as u16),
        [b'0'] => return Some(39),
        [c @ b'1'..=b'9'] => return Some(30 + (c - b'1') as u16),
        [b'F' | b'f', n @ ..] => match std::str::from_utf8(n).ok().and_then(|n| n.parse::<u16>().ok()) {
            Some(n @ 1..=12) => return Some(57 + n),
            Some(n @ 13..=24) => return Some(91 + n),
            _ => {}
        },
        _ => {}
    }
    KEYS.iter().find(|k| k.0.eq_ignore_ascii_case(name)).map(|k| k.1)
}
/// And its name by the place.
pub fn key_name(place: u16) -> Option<String> {
    Some(match place {
        4..=29 => ((b'A' + (place - 4) as u8) as char).to_string(),
        30..=38 => (place - 29).to_string(),
        39 => "0".into(),
        58..=69 => format!("F{}", place - 57),
        104..=115 => format!("F{}", place - 91),
        p => KEYS.iter().find(|k| k.1 == p)?.0.into(),
    })
}
impl Input {
    fn named(name: &str) -> Option<Input> {
        let name = ALSO.iter().find(|a| a.0.eq_ignore_ascii_case(name)).map_or(name, |a| a.1);
        if let Some((_, _, [l, r])) = HELD_WITH.iter().find(|h| h.0.eq_ignore_ascii_case(name)) {
            return Some(Input::Either(*l, *r));
        }
        let lower = name.to_ascii_lowercase();
        match lower.as_str() {
            "wheelup" => return Some(Input::Wheel(true)),
            "wheeldown" => return Some(Input::Wheel(false)),
            m => {
                if let Some(n) = m.strip_prefix("mouse").and_then(|n| n.parse::<u8>().ok()) {
                    return (1..=5).contains(&n).then_some(Input::Mouse(n));
                }
            }
        }
        key(name).map(Input::Key)
    }
}
impl std::fmt::Display for Bound {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        for (n, bit, _) in HELD_WITH {
            if self.with & bit != 0 {
                write!(f, "{n}+")?;
            }
        }
        match self.input {
            Input::Key(k) => f.write_str(&key_name(k).unwrap_or_default()),
            Input::Either(l, _) => f.write_str(HELD_WITH.iter().find(|h| h.2[0] == l).map_or("", |h| h.0)),
            Input::Mouse(n) => write!(f, "Mouse{n}"),
            Input::Wheel(up) => f.write_str(if up { "WheelUp" } else { "WheelDown" }),
        }
    }
}
/// The keys and mouse buttons a text names (none for an empty one).
pub fn bound(text: &str) -> Result<Vec<Bound>, String> {
    let mut l: Vec<Bound> = Vec::new();
    for one in text.split(',').map(str::trim).filter(|t| !t.is_empty()) {
        let mut parts: Vec<&str> = one.split('+').map(str::trim).collect();
        let last = parts.pop().unwrap_or("");
        let mut with = 0;
        for p in parts {
            let p = if p.eq_ignore_ascii_case("Control") { "Ctrl" } else { p };
            with |= HELD_WITH.iter().find(|h| h.0.eq_ignore_ascii_case(p)).map(|h| h.1).ok_or_else(|| format!("only Shift, Ctrl and Alt can stand before a +, not \"{p}\""))?;
        }
        let input = Input::named(last).ok_or_else(|| format!("there is no key called \"{last}\""))?;
        let b = Bound { with, input };
        if !l.contains(&b) {
            l.push(b);
        }
    }
    Ok(l)
}
/// The same as it is written down: names as they are here, between commas.
pub fn text(l: &[Bound]) -> String {
    l.iter().map(Bound::to_string).collect::<Vec<_>>().join(", ")
}
/// A setting's text, checked and written the same way every time.
pub fn fit(value: &str) -> Result<String, String> {
    bound(value).map(|l| text(&l))
}

/// A controller's buttons by their places, as they are called on an Xbox controller, in SDL's order; the triggers behind them.
pub const PAD: [&str; 23] = [
    "A", "B", "X", "Y", "Back", "Guide", "Start", "LS", "RS", "LB", "RB", "Up", "Down", "Left", "Right", "Share", "Paddle1", "Paddle2", "Paddle3", "Paddle4", "Touchpad", "LT", "RT",
];
/// A controller's buttons a text names: their numbers in `PAD`.
pub fn pad(text: &str) -> Result<Vec<u8>, String> {
    let mut l = Vec::new();
    for one in text.split(',').map(str::trim).filter(|t| !t.is_empty()) {
        let n = PAD.iter().position(|p| p.eq_ignore_ascii_case(one)).ok_or_else(|| format!("a controller has no \"{one}\": it has {}", PAD.join(", ")))? as u8;
        if !l.contains(&n) {
            l.push(n);
        }
    }
    Ok(l)
}
pub fn fit_pad(value: &str) -> Result<String, String> {
    pad(value).map(|l| l.iter().map(|n| PAD[*n as usize]).collect::<Vec<_>>().join(", "))
}

/// What is held on keyboard and mouse, and what went down since somebody last looked.
#[derive(Clone, Default)]
pub struct Held {
    keys: Vec<u16>,
    mouse: u8,
    new_keys: Vec<u16>,
    new_mouse: u8,
    /// Notches of the wheel that wait for their look, and whether the last look had one.
    notches: std::collections::VecDeque<bool>,
    turned: bool,
}
/// So many notches at most wait: more turns of the wheel than the game can take in a moment are over by then.
const NOTCHES: usize = 8;
impl Held {
    pub const NOTHING: Held = Held { keys: Vec::new(), mouse: 0, new_keys: Vec::new(), new_mouse: 0, notches: std::collections::VecDeque::new(), turned: false };
    pub fn key(&mut self, place: u16, down: bool) {
        self.keys.retain(|k| *k != place);
        if down {
            self.keys.push(place);
            self.new_keys.push(place);
        }
    }
    /// A mouse button, numbered as in `Input::Mouse`.
    pub fn button(&mut self, number: u8, down: bool) {
        match (number, down) {
            (1..=5, true) => (self.mouse, self.new_mouse) = (self.mouse | 1 << number, self.new_mouse | 1 << number),
            (1..=5, false) => self.mouse &= !(1 << number),
            _ => {}
        }
    }
    pub fn wheel(&mut self, up: bool) {
        if self.notches.len() < NOTCHES {
            self.notches.push_back(up);
        }
    }
    /// What counts for one look, and what went down since the last one is taken with it.
    pub fn look(&mut self) -> Look {
        let mut keys = std::mem::take(&mut self.new_keys);
        keys.extend(&self.keys);
        // (Between two notches a look without one: two presses, not a long one.)
        let notch = if self.turned { None } else { self.notches.pop_front() };
        self.turned = notch.is_some();
        Look { keys, mouse: self.mouse | std::mem::take(&mut self.new_mouse), notch }
    }
}
/// What is held for one look.
#[derive(Clone, Default, Debug)]
pub struct Look {
    keys: Vec<u16>,
    mouse: u8,
    notch: Option<bool>,
}
impl Look {
    pub fn is_empty(&self) -> bool {
        self.keys.is_empty() && self.mouse == 0 && self.notch.is_none()
    }
    /// As if this key weren't held.
    pub fn without(&mut self, place: u16) {
        self.keys.retain(|k| *k != place);
    }
    pub fn has(&self, i: Input) -> bool {
        match i {
            Input::Key(k) => self.keys.contains(&k),
            Input::Either(a, b) => self.keys.contains(&a) || self.keys.contains(&b),
            Input::Mouse(n) => self.mouse >> n & 1 != 0,
            Input::Wheel(up) => self.notch == Some(up),
        }
    }
    /// Shift, Ctrl and Alt that are held.
    fn with(&self) -> u8 {
        HELD_WITH.iter().filter(|h| h.2.iter().any(|k| self.keys.contains(k))).fold(0, |a, h| a | h.1)
    }
    /// Which of these controls are pressed, bit by bit (at most 64 of them).
    pub fn pressed(&self, controls: &[Vec<Bound>]) -> u64 {
        if self.is_empty() {
            return 0;
        }
        let with = self.with();
        let counts = |b: &Bound| b.with & !with == 0 && self.has(b.input);
        // (Bound with more that is held goes first: that one's control has the key then.)
        let most = |i: Input| controls.iter().flatten().filter(|b| b.input == i && counts(b)).map(|b| b.with.count_ones()).max().unwrap_or(0);
        controls.iter().enumerate().take(64).filter(|(_, l)| l.iter().any(|b| counts(b) && b.with.count_ones() == most(b.input))).fold(0, |a, (n, _)| a | 1 << n)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_go_there_and_back() {
        for place in (4..=101).chain(104..=115).chain(224..=231) {
            let Some(n) = key_name(place) else { panic!("{place} has no name") };
            assert_eq!(key(&n), Some(place), "{n}");
        }
        assert_eq!(fit("space, RETURN , w,f13,0").as_deref(), Ok("Space, Enter, W, F13, 0"));
        assert_eq!(fit("shift+mouse2, Control + alt+F, wheelup, Shift, Space, space").as_deref(), Ok("Shift+Mouse2, Ctrl+Alt+F, WheelUp, Shift, Space"));
        assert_eq!(fit("").as_deref(), Ok(""));
        assert!(fit("jump").is_err() && fit("W+E").is_err() && fit("Mouse9").is_err() && fit("Shift+").is_err());
        assert_eq!(fit_pad("a, dpad").is_err(), true);
        assert_eq!((pad("a, LT ,Paddle4").unwrap(), fit_pad("rt,A").unwrap().as_str()), (vec![0, 21, 19], "RT, A"));
    }

    #[test]
    fn with_shift_goes_before_without() {
        let c: Vec<Vec<Bound>> = ["Mouse2", "Shift+Mouse2", "Shift", "W", "Ctrl+Shift+W"].iter().map(|t| bound(t).unwrap()).collect();
        let press = |keys: &[u16], mouse: &[u8]| {
            let mut h = Held::default();
            keys.iter().for_each(|k| h.key(*k, true));
            mouse.iter().for_each(|b| h.button(*b, true));
            h.look().pressed(&c)
        };
        assert_eq!(press(&[], &[2]), 0b1);
        assert_eq!(press(&[225], &[2]), 0b110);
        assert_eq!(press(&[229, 26], &[]), 0b1100);
        assert_eq!(press(&[225, 224, 26], &[]), 0b10100);
        assert_eq!(press(&[], &[]), 0);
    }

    #[test]
    fn nothing_quick_is_lost() {
        let c: Vec<Vec<Bound>> = ["Space", "Mouse1", "WheelDown", "WheelUp"].iter().map(|t| bound(t).unwrap()).collect();
        let mut h = Held::default();
        h.key(44, true);
        h.key(44, false);
        h.button(1, true);
        h.button(1, false);
        h.wheel(false);
        h.wheel(false);
        h.wheel(true);
        let looks: Vec<u64> = (0..7).map(|_| h.look().pressed(&c)).collect();
        assert_eq!(looks, [0b111, 0, 0b100, 0, 0b1000, 0, 0]);
        // Held on, it stays.
        h.key(44, true);
        assert_eq!((h.look().pressed(&c), h.look().pressed(&c)), (1, 1));
        h.key(44, false);
        assert!(h.look().is_empty());
    }
}
