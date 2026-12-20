//! Drives the game in test runs: commands from a text file, which may grow while the game runs. One to a line:
//!
//!   wait <seconds>             frames <n>                 press <buttons> [<seconds>]      hold <buttons>       release
//!   stick left|right <x> <y> [<seconds>]                  say <text>                       limit <frames a second>          end
//!
//! Buttons by name, several with + between them: cross, circle, square, triangle, up, down, left, right, l1, r1, l2, r2, l3, r3,
//! options, touchpad.

use crate::pads::{Held, button, hold};
use crate::{display, say};
use std::path::PathBuf;
use std::sync::atomic::Ordering::Relaxed;
use std::time::Duration;

fn buttons(names: &str) -> Result<u32, String> {
    names.split('+').try_fold(0, |v, n| {
        Ok(v | match n {
            "cross" => button::CROSS,
            "circle" => button::CIRCLE,
            "square" => button::SQUARE,
            "triangle" => button::TRIANGLE,
            "up" => button::UP,
            "down" => button::DOWN,
            "left" => button::LEFT,
            "right" => button::RIGHT,
            "l1" => button::L1,
            "r1" => button::R1,
            "l2" => button::L2,
            "r2" => button::R2,
            "l3" => button::L3,
            "r3" => button::R3,
            "options" => button::OPTIONS,
            "touchpad" => button::TOUCHPAD,
            _ => return Err(format!("no button {n}")),
        })
    })
}

#[derive(Default)]
struct Driver {
    buttons: u32,
    sticks: [f32; 4],
}
impl Driver {
    fn show(&self) {
        let full = |b| if self.buttons & b != 0 { 1.0 } else { 0.0 };
        hold(Held { buttons: self.buttons, sticks: self.sticks, triggers: [full(button::L2), full(button::R2)], ..Held::NOTHING });
    }
    fn go(&mut self, line: &str) -> Result<(), String> {
        let (what, rest) = line.split_once(' ').unwrap_or((line, ""));
        let w: Vec<&str> = rest.split_whitespace().collect();
        let number = |i: usize, or: Option<f32>| w.get(i).map_or(or.ok_or("a number is missing".to_string()), |v| v.parse().map_err(|_| format!("{v} isn't a number")));
        let wait = |s: f32| std::thread::sleep(Duration::from_secs_f32(s.max(0.0)));
        match what {
            "wait" => wait(number(0, None)?),
            "frames" => {
                let until = display::SHOWN.load(Relaxed) + number(0, None)? as u64;
                while display::SHOWN.load(Relaxed) < until {
                    std::thread::sleep(Duration::from_millis(1));
                }
            }
            "press" => {
                let b = buttons(w.first().ok_or("which button?")?)?;
                self.buttons |= b;
                self.show();
                wait(number(1, Some(0.12))?);
                self.buttons &= !b;
                self.show();
                // (Long enough for the game to see that nothing is held.)
                wait(0.12);
            }
            "hold" => {
                self.buttons |= buttons(w.first().ok_or("which button?")?)?;
                self.show();
            }
            "release" => {
                *self = Driver::default();
                self.show();
            }
            "stick" => {
                let i = match w.first() {
                    Some(&"left") => 0,
                    Some(&"right") => 2,
                    _ => return Err("left or right?".into()),
                };
                (self.sticks[i], self.sticks[i + 1]) = (number(1, None)?, number(2, None)?);
                self.show();
                if w.len() > 3 {
                    wait(number(3, None)?);
                    (self.sticks[i], self.sticks[i + 1]) = (0.0, 0.0);
                    self.show();
                }
            }
            "limit" => display::LIMIT.store(number(0, None)? as u32, Relaxed),
            "say" => {}
            "end" => {
                say!("the script ends the game");
                audio::stop();
                sys::leave(0)
            }
            _ => return Err("it means nothing here".into()),
        }
        Ok(())
    }
}

pub fn start(file: PathBuf) {
    let run = move || {
        let (mut at, mut d) = (0, Driver::default());
        loop {
            let text = std::fs::read_to_string(&file).unwrap_or_default();
            // (Only whole lines: the last may still be growing.)
            let Some(n) = text.get(at..).and_then(|t| t.find('\n')) else {
                std::thread::sleep(Duration::from_millis(50));
                continue;
            };
            let line = text[at..at + n].trim().to_string();
            at += n + 1;
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            say!("> {line}");
            if let Err(e) = d.go(&line) {
                say!("{line}: {e}");
            }
        }
    };
    if let Err(e) = std::thread::Builder::new().name("drive".into()).spawn(run) {
        say!("the script can't be run: {e}");
    }
}
