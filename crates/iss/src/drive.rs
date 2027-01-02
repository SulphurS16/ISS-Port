//! Drives the game in test runs: commands from a text file, which may grow while the game runs. One to a line:
//!
//!   wait <seconds>             frames <n>                 press <buttons> [<seconds>]      hold <buttons>       release
//!   until <seconds at most> <text> (goes on once the log has a line with it, after the one waited for before)
//!   turn <x> <y> <z> <degrees> (how the controller is held: turned about an axis from lying flat)    shake <seconds>
//!   aim <right> <up> [<seconds>] (points the controller as it is held so many degrees that way, over that time)
//!   paint <seconds at most> <text> (R2 held, up and down a stencil in lines until the log has a line with it)
//!   stick left|right <x> <y> [<seconds>]                  say <text>                       limit <frames a second>
//!   watch <program's hash> [<runs>] [<words>] (what it is given the next times it runs goes into the log)
//!   samplers (all the game's so far, into the log)
//!   scripts <name> (all the game's script threads and what each waits for: <own folder>/<name>.txt)
//!   catch [watch] (the hero's body in the physics: its last steps once its place goes wild; with watch every write to it)
//!   follow <n> (the hero's place into the log, every so many frames; 0: no more)
//!   bullets on|off (every bullet's place after its update each frame into the log)
//!   moves objects|<place>|off (every move of those characters into the log, `moved <object>: <how it went> <x> <y> <height>`: of what the
//!     last `objects` found, of the object at the place; no more)
//!   calls on ... calls <name> (which of the game's functions its scripts called in between: <own folder>/<name>.txt)
//!   peek <place> [<kind>] [<how many>]   poke <place> <kind> <values>   call <function> <arguments>   (the game's numbers and functions:
//!   places, kinds and arguments as `probe` says)        track <every frames> <place> [<kind>] [<how many>] (into the log; 0: no more)
//!   tasks <name> (the game's missions and checkpoints with their state: <own folder>/<name>.txt)
//!   profile <name> [<seconds>] (where all threads are, a thousand times a second: <own folder>/<name>.txt, for tools/profile.py)
//!   times <name> [<frames>] (how long the card takes for each part of a frame: <own folder>/<name>.txt)
//!   census <name> (what memory one frame's steps reach for: <own folder>/<name>.txt; with ISS_CENSUS=1 also what came from files)
//!   pick <name> <x> <y> (which draws of one frame leave something at that pixel, and what they are given: <own folder>/<name>.txt)
//!   targets <name> [<address>...] (a folder with pictures of all the engine's targets at a frame's end; with addresses only
//!   those, in full size)
//!   look <name> [<pass>...] (a folder with small pictures of what every pass and compute step of one frame leaves; of passes
//!   named by their number only those, in full size; 12@3095de0000: only that target of pass 12)
//!   steps <name> [<low> <high>] (what goes on by the frame instead of by time, at two pretended rates: <own folder>/<name>.txt)
//!   find start|fell|rose|same|changed (a number found by how it changes: all floats, then those that did so since; into the log)
//!   objects <table> [<place>...] (every object of a class, by the offset of its table of functions: where it is, those places;
//!   the nearest to the hero first, `object<n>` in a place is the nth)
//!   goto <place> [<ahead> [<up>]] (puts the hero so many centimetres in front of an object along its forward axis and higher, facing it;
//!   from a power source of `sources`, towards where he stands)
//!   holds <place> [<within>] (which fixed places of the program's data hold that address, or one up to so many bytes behind it)
//!   sources [<element>] (every power source in the world, of that element only (1 smoke), nearest to the hero first: what it holds,
//!   where; `source<n>` in a place is the nth)
//!   pretend <frames a second> (each frame lasts so long for the game's clock however long it takes; 0: as long as it takes;
//!   meanwhile every time in seconds here, `wait`, `press` and `stick` included, is the game's)
//!   film <name> [<frames>] [<width>] (every frame shown from now on, at most so wide: <own folder>/<name>/, with times.txt)
//!   render <percent> (the scene at so much of what is shown, each way)      size <width> <height> (what is shown; both as far as ISS_MOST has room)
//!   fight <seconds> [alive] (aims, shoots and answers the game's help texts, `fighter`; alive: hit points and smoke never run out)
//!   words on|off (every text of the menus and the HUD into the log as it changes)
//!   formats|even|ahead on|off (pipelines for the buffers' own formats, even steps of the game's clock, frames handed over before the card is done with the last: to
//!   compare)
//!   window <name> (the next picture just as the window gets it, behind the port's last step: <own folder>/<name>.png)      television on|off (that step as the console's video output, or not)
//!   shot <name> (a picture: <own folder>/<name>.png)      trace <name> [values] [<frames>] [meanwhile] (what so many frames do, two if not said: <own folder>/<name>.txt; the list goes on meanwhile)    end
//!
//! Buttons by name, several with + between them: cross, circle, square, triangle, up, down, left, right, l1, r1, l2, r2, l3, r3,
//! options, touchpad.

use crate::graphics::frame;
use crate::hand::{after, up};
use crate::pads::{Held, button, hold};
use crate::{display, say};
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};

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

struct Driver {
    buttons: u32,
    sticks: [f32; 4],
    /// How the controller is held (x, y, z, w), and where it points from there, in degrees right and up.
    turned: [f32; 4],
    aim: [f32; 2],
    /// How wide `paint`'s lines are, how far up the first is, how many there are.
    strokes: (f32, f32, i32),
}
impl Default for Driver {
    fn default() -> Self {
        Driver { buttons: 0, sticks: [0.0; 4], turned: [0.0, 0.0, 0.0, 1.0], aim: [0.0; 2], strokes: (30.0, 10.0, 12) }
    }
}
impl Driver {
    fn show(&self) {
        self.moved([0.0; 3]);
    }
    /// The same, pulled by so much (in g) besides.
    fn moved(&self, by: [f32; 3]) {
        let full = |b| if self.buttons & b != 0 { 1.0 } else { 0.0 };
        // (Right is about the axis that points up, up about the one that points right.)
        let [(rs, rc), (us, uc)] = self.aim.map(|a| (a.to_radians() / 2.0).sin_cos());
        let turned = after([0.0, -rs, 0.0, rc], after([us, 0.0, 0.0, uc], self.turned));
        let u = up(turned);
        hold(Held { buttons: self.buttons, sticks: self.sticks, triggers: [full(button::L2), full(button::R2)], turned, pulled: std::array::from_fn(|i| u[i] + by[i]), ..Held::NOTHING });
    }
    fn go(&mut self, line: &str) -> Result<(), String> {
        let (what, rest) = line.split_once(' ').unwrap_or((line, ""));
        let w: Vec<&str> = rest.split_whitespace().collect();
        let number = |i: usize, or: Option<f32>| w.get(i).map_or(or.ok_or("a number is missing".to_string()), |v| v.parse().map_err(|_| format!("{v} isn't a number")));
        // (While a rate is pretended, seconds of the game's time: so many frames. Holding a button for real seconds would hold it for
        // a different time at each rate.)
        let wait = |s: f32| match crate::steps::pretended() {
            Some(rate) => {
                let until = display::SHOWN.load(Relaxed) + (s.max(0.0) * rate).round().max(1.0) as u64;
                while display::SHOWN.load(Relaxed) < until {
                    std::thread::sleep(Duration::from_millis(1));
                }
            }
            None => std::thread::sleep(Duration::from_secs_f32(s.max(0.0))),
        };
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
                // (Until the game has seen it, however long a frame takes. What a player presses between two frames is kept for the next: `pads`.)
                let seen = |t: f32| {
                    let (from, until) = (crate::pads::READS.load(Relaxed), Instant::now() + Duration::from_secs(5));
                    wait(t);
                    while crate::pads::READS.load(Relaxed).wrapping_sub(from) < 2 && Instant::now() < until {
                        std::thread::sleep(Duration::from_millis(2));
                    }
                };
                seen(number(1, Some(0.12))?);
                self.buttons &= !b;
                self.show();
                // (Long enough for it to see that nothing is held.)
                seen(0.12);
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
            // On foot to a place (`walk <x>,<y> [<within so many cm> [<seconds at most>]]`): the left stick towards it as the camera stands, the camera turned
            // along; a jump whenever he hasn't come nearer for a second.
            "walk" => {
                let to: Vec<f32> = w.first().ok_or("where to?")?.split(',').filter_map(|n| n.parse().ok()).collect();
                let &[x, y, ..] = to.as_slice() else { return Err("where to? (x,y)".into()) };
                let (within, most) = (number(1, Some(150.0))?, number(2, Some(30.0))?);
                let began = Instant::now();
                let (mut nearest, mut since) = (f32::MAX, began);
                let left = loop {
                    let hero = crate::scripts::hero() as usize;
                    let at = if hero == 0 { None } else { crate::probe::in_world(hero).ok() };
                    if let (Some(p), Some([round, _])) = (at, crate::graphics::between::faces()) {
                        let (dx, dy) = (x - p[0], y - p[1]);
                        let far = dx.hypot(dy);
                        if far < within {
                            break 0.0;
                        }
                        if began.elapsed().as_secs_f32() > most {
                            break far;
                        }
                        // (How far to the right of where the camera looks, in radians.)
                        let right = (round.to_radians() as f32 - dy.atan2(dx) + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI;
                        self.sticks = [right.sin(), -right.cos(), if right.abs() > 0.15 { (right * 0.9).clamp(-0.8, 0.8) } else { 0.0 }, 0.0];
                        if far < nearest - 60.0 {
                            (nearest, since) = (far, Instant::now());
                        } else if since.elapsed().as_secs_f32() > 1.0 {
                            self.buttons |= button::CROSS;
                            self.show();
                            wait(0.25);
                            self.buttons &= !button::CROSS;
                            since = Instant::now();
                        }
                        self.show();
                    } else if began.elapsed().as_secs_f32() > most {
                        break f32::MAX;
                    }
                    wait(0.03);
                };
                self.sticks = [0.0; 4];
                self.show();
                say!("walk: {} after {:.1} s", if left == 0.0 { "there".into() } else { format!("still {:.1} m away", left / 100.0) }, began.elapsed().as_secs_f32());
            }
            "eases" => crate::ticks::set_whole(rest != "off"),
            "since" => crate::ticks::since(&w),
            "dice" => crate::dice::step(w.first().unwrap_or(&"on"))?,
            "pieces" => crate::pieces::look()?,
            "about" => crate::often::TOLD.store(rest != "off", Relaxed),
            "often" => crate::often::set(rest != "off"),
            "obstacles" => crate::obstacles::set(rest != "off"),
            "eye" => crate::graphics::eye::step(&w)?,
            "boom" => crate::boom::set(rest != "off"),
            "shutter" => crate::graphics::shutter::set(rest != "off"),
            // The camera turned by the right stick until it looks that way round the axis up (`heading <degrees> [<seconds at most>]`).
            "heading" => {
                let (to, most, began) = (number(0, None)? as f64, number(1, Some(15.0))?, Instant::now());
                let left = loop {
                    let Some([round, _]) = crate::graphics::between::faces() else { break f64::NAN };
                    let left = (to - round + 180.0).rem_euclid(360.0) - 180.0;
                    if left.abs() < 1.0 || began.elapsed().as_secs_f32() > most {
                        break left;
                    }
                    // (To the right is less.)
                    self.sticks[2] = -(left.signum() * (left.abs() / 60.0).clamp(0.22, 1.0)) as f32;
                    self.show();
                    wait(0.02);
                };
                self.sticks[2] = 0.0;
                self.show();
                say!("heading: {left:.1} degrees off");
            }
            "limit" => display::limit_to(number(0, None)? as f64),
            // (A limit from outside, as RivaTuner's; 0: no more. `outside off`: it isn't learned, to compare.)
            "limiter" => crate::graphics::outside::test(number(0, None)? as f64),
            "outside" => crate::graphics::outside::LEARNS.store(rest != "off", Relaxed),
            // (Keys and the mouse, as the window would tell them.)
            "key" | "keydown" | "keyup" => {
                let b = keys::bound(w.first().ok_or("which key?")?)?;
                let Some(keys::Input::Key(k) | keys::Input::Either(k, _)) = b.first().map(|b| b.input) else { return Err("a key by its name".into()) };
                if what != "keyup" {
                    crate::pads::key(k as u32, true);
                }
                if what == "key" {
                    wait(number(1, Some(0.1))?);
                }
                if what != "keydown" {
                    crate::pads::key(k as u32, false);
                }
            }
            "clickdown" | "clickup" => {
                let n = match number(0, Some(1.0))? as u8 { 2 => 3, 3 => 2, n => n };
                crate::pads::mouse_button(n, what == "clickdown");
            }
            "click" => {
                // (1 left, 2 right, 3 the middle one, as the settings name them; the window numbers them as SDL does.)
                let n = match number(0, Some(1.0))? as u8 { 2 => 3, 3 => 2, n => n };
                crate::pads::mouse_button(n, true);
                wait(number(1, Some(0.1))?);
                crate::pads::mouse_button(n, false);
            }
            // (What the system would tell the window: that it is in front or not, the mouse's movement (as `mouse`), its left button.)
            "front" => crate::AS_TOLD.lock().unwrap().push(window::Event::Front(rest != "off")),
            "told" if w.first() == Some(&"mouse") => {
                let (x, y, s) = (number(1, None)?, number(2, Some(0.0))?, number(3, Some(0.1))?);
                let n = (s * 60.0).max(1.0) as u32;
                for _ in 0..n {
                    crate::AS_TOLD.lock().unwrap().push(window::Event::Mouse { at: (0.0, 0.0), by: (x as f32 / n as f32, y as f32 / n as f32) });
                    wait(s / n as f32);
                }
            }
            "told" => crate::AS_TOLD.lock().unwrap().push(window::Event::Button { number: 1, down: rest != "up" }),
            "mouse" if w.first() == Some(&"hand") => crate::mouse::by_hand(number(1, Some(5.0))?, number(2, Some(1.0))?),
            "mouse" if w.first() == Some(&"even") => {
                crate::mouse::even(number(1, None)? as f64, number(2, None)? as f64, number(3, None)? as f64, number(4, Some(125.0))? as f64)
            }
            "mouse" => {
                // (So many counts sideways and down, all at once or evenly over some seconds.)
                let (x, y, s) = (number(0, None)?, number(1, Some(0.0))?, number(2, Some(0.0))?);
                let n = (s * 250.0).max(1.0) as u32;
                for _ in 0..n {
                    crate::mouse::moved(x as f64 / n as f64, y as f64 / n as f64);
                    if n > 1 {
                        wait(s / n as f32);
                    }
                }
            }
            "set" => crate::settings::set(w.first().ok_or("which setting?")?, w.get(1..).unwrap_or_default().join(" ").as_str())?,
            "hand" => crate::pads::BY_HAND.store(rest != "off", Relaxed),
            // (The pointer, in parts of the picture from its upper left corner; `point off`.)
            "point" if rest == "off" => crate::menus::point(None),
            "point" => {
                let (w, h) = crate::graphics::size::wished().0;
                let (x, y) = (number(0, None)?, number(1, None)?);
                crate::menus::point(Some([(x - 0.5) * w as f32 / h as f32, 0.5 - y]));
            }
            "menus" => crate::menus::tell(w.first().unwrap_or(&"menus")),
            "things" => {
                let hex = |i: usize, or: usize| w.get(i).and_then(|h| usize::from_str_radix(h, 16).ok()).unwrap_or(or);
                crate::menus::things(w.first().unwrap_or(&"things"), hex(1, 0x2a), hex(2, 0x3c))
            }
            "faces" => say!("the camera faces {:?}", crate::graphics::between::faces().map(|a| a.map(|v| (v * 100.0).round() / 100.0))),
            "cores" => say!("{}", sys::cores::settle(sys::cores::Plan::parse(rest).ok_or("all, home, split or near")?)),
            "page" => {
                if let Err(e) = crate::pages::show(Some(rest).filter(|n| *n != "off")) {
                    say!("page {rest}: {e}");
                }
            }
            "notch" => crate::pads::wheel(number(0, Some(1.0))?),
            // (A fault in the port's own code, on this thread or on the game's main one, to see what is said of it.)
            // (In a library of the system's, called through the game's code: as a graphics driver may.)
            "fault" if rest == "library" => crate::probe::soon(|| say!("{}", unsafe { clib::string(16 as *const u8) })),
            "fault" => crate::pages::fault(rest == "main"),
            "asks" => crate::scripts::TELL.store(number(0, Some(100.0))? as u32, Relaxed),
            "chart" => say!("the chart: {:?}; {}", [0xc16f_5c13_b8d4_43ca, 0x7507_68b6_cad8_115f].map(|n| crate::menus::thing_on(crate::menus::top(), n).map(crate::menus::place_of)), crate::pointer::chart()),
            "map" => match crate::menus::map_on(crate::menus::top()) {
                // SAFETY: the engine's map, as `pointer` reads it.
                Some(m) => say!("the map: middle {:?}, half as wide {:?}, turned {:?}, size {:?}", unsafe { ((m + 0x5c0) as *const [f32; 2]).read_unaligned() }, unsafe { ((m + 0x5d0) as *const f32).read_unaligned() }, unsafe { ((m + 0x5d4) as *const f32).read_unaligned() }, unsafe { ((m + 0x5ec) as *const [i32; 2]).read_unaligned() }),
                None => say!("no map is there"),
            },
            // (As if the display took no pictures: `asleep on`.)
            "asleep" => crate::graphics::screen::ASLEEP.store(rest != "off", Relaxed),
            "surface" => crate::graphics::screen::lose(),
            "letters" => crate::paper::TRIAL.store((rest != "off") as u32, Relaxed),
            "sounds" if rest == "places" => crate::sounds::check(true),
            "sounds" => {
                crate::sounds::check(false);
                crate::sounds::TELL.store(rest != "off", Relaxed);
            }
            "say" => {}
            "turn" => {
                let a = [number(0, None)?, number(1, None)?, number(2, None)?];
                let n = a.iter().map(|v| v * v).sum::<f32>().sqrt().max(1e-6);
                let (s, c) = (number(3, None)?.to_radians() / 2.0).sin_cos();
                let (from, to) = (self.turned, [a[0] / n * s, a[1] / n * s, a[2] / n * s, c]);
                // (As fast as a hand does it: at once would count as a shake.)
                let (begin, long) = (std::time::Instant::now(), 0.35);
                while begin.elapsed().as_secs_f32() < long {
                    let t = begin.elapsed().as_secs_f32() / long;
                    let t = t * t * (3.0 - 2.0 * t);
                    let same = if from.iter().zip(to).map(|(a, b)| a * b).sum::<f32>() < 0.0 { -1.0 } else { 1.0 };
                    let v: [f32; 4] = std::array::from_fn(|i| from[i] * (1.0 - t) * same + to[i] * t);
                    let l = v.iter().map(|v| v * v).sum::<f32>().sqrt().max(1e-6);
                    self.turned = v.map(|v| v / l);
                    self.show();
                    wait(0.004);
                }
                self.turned = to;
                self.show();
            }
            "aim" => {
                let (from, to) = (self.aim, [number(0, None)?, number(1, None)?]);
                let (begin, long) = (std::time::Instant::now(), number(2, Some(0.2))?.max(0.01));
                while begin.elapsed().as_secs_f32() < long {
                    let t = begin.elapsed().as_secs_f32() / long;
                    self.aim = [0, 1].map(|i| from[i] + (to[i] - from[i]) * t);
                    self.show();
                    wait(0.004);
                }
                self.aim = to;
                self.show();
            }
            // (How wide the lines are that `paint` paints, how far up the first is, both in degrees, and how many there are, two degrees apart.)
            "strokes" => self.strokes = (number(0, Some(30.0))?, number(1, Some(10.0))?, number(2, Some(12.0))? as i32),
            "paint" => {
                let text = rest.split_once(' ').ok_or("a text is missing")?.1;
                let (begin, most) = (std::time::Instant::now(), number(0, None)?);
                // (While a rate is pretended, the game's time, counted in frames, as for `wait`.)
                let (rate, first) = (crate::steps::pretended(), display::SHOWN.load(Relaxed));
                let elapsed = || match rate {
                    Some(r) => (display::SHOWN.load(Relaxed) - first) as f32 / r,
                    None => begin.elapsed().as_secs_f32(),
                };
                self.buttons |= button::R2;
                let mut there = false;
                while !there && elapsed() < most {
                    let t = elapsed();
                    // (A line of 30 degrees in 1.2 seconds, 12 lines of two degrees, then from the top again, between those before.)
                    let (wide, top, lines) = self.strokes;
                    let (line, along) = ((t / 1.2) as i32, ((t / 1.2).fract() - 0.5) * wide);
                    self.aim = [if line % 2 == 0 { along } else { -along }, top - (line % lines) as f32 * 2.0 - [0.0, 1.0, 0.5, 1.5][(line / lines) as usize % 4]];
                    self.show();
                    match rate {
                        Some(_) => {
                            let shown = display::SHOWN.load(Relaxed);
                            while display::SHOWN.load(Relaxed) == shown {
                                std::thread::sleep(Duration::from_millis(1));
                            }
                        }
                        None => wait(0.004),
                    }
                    there = crate::log::until(text, Duration::ZERO);
                }
                self.buttons &= !button::R2;
                self.aim = [0.0; 2];
                self.show();
                say!("painted for {:.2} s{}{}", elapsed(), if rate.is_some() { " of the game's" } else { "" }, if there { "" } else { ", in vain" });
            }
            "shake" => {
                // (Along its own long side, six times a second, hard enough for a hand.)
                let (begin, long) = (std::time::Instant::now(), number(0, None)?);
                while begin.elapsed().as_secs_f32() < long {
                    self.moved([3.0 * (begin.elapsed().as_secs_f32() * 6.0 * std::f32::consts::TAU).sin(), 0.0, 0.0]);
                    wait(0.004);
                }
                self.show();
            }
            // (Goes on when the film under way has all its pictures, and they are on the disk.)
            "filmed" => frame::filmed_all(Duration::from_secs_f32(number(0, Some(90.0))?)),
            "until" => {
                let text = rest.split_once(' ').ok_or("a text is missing")?.1;
                if !crate::log::until(text, Duration::from_secs_f32(number(0, None)?)) {
                    say!("waited in vain for: {text}");
                }
            }
            "watch" => {
                let name = w.first().ok_or("a program is missing")?;
                gnm::watch::ask(name, number(1, Some(1.0))? as u32, number(2, Some(64.0))? as u32);
            }
            "samplers" => {
                for w in crate::graphics::pictures::samplers() {
                    say!("sampler {w:08x?}");
                }
            }
            // (Each goes on when what it asked for is written.)
            "scripts" => done(&format!("scripts in {rest}"), 30, || crate::scripts::list(rest)),
            "catch" => {
                crate::scripts::CATCH.store(true, Relaxed);
                crate::scripts::WATCHING.store(rest == "watch", Relaxed);
                crate::scripts::WATCH_SPEED.store(rest == "speed", Relaxed);
                crate::scripts::NUDGE.store(rest == "nudge", Relaxed);
                crate::scripts::WATCH_READS.store(rest.strip_prefix("reads ").and_then(|h| u64::from_str_radix(h.trim(), 16).ok()).unwrap_or(0), Relaxed);
            }
            "peek" => crate::probe::peek(w.first().ok_or("which place?")?, w.get(1).unwrap_or(&"x"), number(2, Some(1.0))? as u32)?,
            "poke" => crate::probe::poke(w.first().ok_or("which place?")?, w.get(1).ok_or("which kind?")?, w.get(2..).unwrap_or_default())?,
            "call" => crate::probe::call(w.first().ok_or("which function?")?, w.get(1..).unwrap_or_default())?,
            "goto" => crate::probe::goto(w.first().ok_or("which place?")?, number(1, Some(200.0))? as f32, number(2, Some(0.0))? as f32, w.get(3).map(|r| r.parse()).transpose().map_err(|_| "from where?")?)?,
            "writes" => crate::probe::writes(w.first().ok_or("which place?")?, w.get(1) == Some(&"rise"))?,
            "track" => crate::probe::track(number(0, None)? as u32, w.get(1).unwrap_or(&""), w.get(2).unwrap_or(&"x"), number(3, Some(1.0))? as u32),
            // (The script goes on meanwhile.)
            "long" => long(w.first().ok_or("which name?")?, number(1, Some(10.0))?, number(2, Some(10.0))?, w.get(3..).unwrap_or_default()),
            "profile" => profile(w.first().ok_or("which name?")?, number(1, Some(5.0))?),
            "times" => done(&format!("times in {}", w.first().unwrap_or(&"")), 60, || {
                // (`times <name> <frames> alone`: every compute program by itself.)
                gnm::trail::ALONE.store(w.get(2) == Some(&"alone"), Relaxed);
                frame::times(w.first().unwrap_or(&"times"), number(1, Some(20.0)).unwrap_or(20.0) as u32)
            }),
            // (For the list of programs in use that comes with the port: what is used from here on counts as in another place.)
            "visit" => crate::graphics::core().programs.uses.visit(),
            "counts" => crate::graphics::particles::set(rest),
            "lose" => crate::graphics::both::LOSES.store(rest != "off", Relaxed),
            // (`until 90 cloths in <name>` waits for its end.)
            "cloth" if w.first() == Some(&"film") => crate::cloth::film(w.get(1).unwrap_or(&"cloth"), number(2, Some(5.0))? as f32, w.get(3).and_then(|s| u32::from_str_radix(s, 16).ok())),
            "cloth" => crate::cloth::set(rest)?,
            "rests" => crate::physics::set(rest)?,
            // (Whether every solid thing near can say where its faces look, and what blasts found so far.)
            "solids" => crate::blasts::solids(),
            "scenes" => crate::scenes::set(rest)?,
            "voices" => crate::scenes::VOICES.store(rest != "off", Relaxed),
            "cuts" if matches!(rest, "told" | "untold") => crate::scenes::cuts(rest == "told"),
            "loads" => crate::packages::set(rest)?,
            // (`until 90 the way <name>` waits for its end.)
            "hero" if w.first() == Some(&"film") => crate::bodies::way(w.get(1).unwrap_or(&"hero"), number(2, Some(5.0))? as f32),
            "bodies" if rest == "list" => crate::bodies::list(),
            "bodies" if w.first() == Some(&"break") => crate::bodies::break_all(number(1, Some(30.0))? as f32),
            "bodies" if w.first() == Some(&"push") => crate::bodies::push(number(1, Some(6.0))? as f32, number(2, Some(1.0))? as f32, number(3, Some(40.0))? as f32),
            // (`until 90 bodies in <name>`.)
            "bodies" => crate::bodies::film(w.get(1).ok_or("film <name> [<seconds>]")?, number(2, Some(5.0))? as f32),
            "card" => done(&format!("the card's memory in {}", w.first().unwrap_or(&"")), 30, || frame::card(w.first().unwrap_or(&"card"), number(1, Some(65536.0)).unwrap_or(65536.0) as u64, w.get(2).unwrap_or(&""))),
            "effects" => crate::probe::effects(w.first().unwrap_or(&"effects"))?,
            // (Nothing is drawn, only told: what the processor needs, whatever keeps the card.)
            "bare" => gnm::tape::BARE.store(rest != "off", Relaxed),
            "whole" => frame::FRAMES_APART.store(rest != "off", Relaxed),
            "apart" => frame::SEND_APART.store(rest != "off", Relaxed),
            "fetch" => crate::graphics::placement::FETCHED.store(rest != "off", Relaxed),
            "lap" => crate::display::lap(rest),
            "formats" => gnm::sets::FORMATS.store(rest != "off", Relaxed),
            "fed" if w.first() == Some(&"tell") => crate::graphics::resolve::STRONG.store(number(1, None)? as u32, Relaxed),
            "finer" => crate::graphics::resolve::FINER.store(number(0, None)? as u32, Relaxed),
            "fed" => crate::graphics::resolve::INSTEAD.store(match rest { "mask" => 1, "picture" => 2, _ => 0 }, Relaxed),
            "shoot" => {
                use crate::fighter::Mark;
                let at = w.first().ok_or("at which place? (x,y,z)")?;
                let p: Vec<f32> = at.split(',').filter_map(|n| n.parse().ok()).collect();
                let at = if at.contains(',') { Mark::Place(p.try_into().map_err(|_| "at which place? (x,y,z)")?) } else { Mark::Thing(crate::probe::place(at)?) };
                crate::fighter::shoot(at, number(1, Some(4.0))?);
                *self = Driver::default();
                self.show();
            }
            "fight" => {
                use crate::fighter::Way;
                let way = if w.contains(&"still") { Way::Still } else if w.contains(&"close") { Way::Close } else { Way::Fires };
                let high = w.iter().skip(1).find_map(|x| x.parse::<f64>().ok()).unwrap_or(25.0);
                crate::fighter::fight(number(0, Some(30.0))?, w.contains(&"alive"), way, high, w.contains(&"hold"));
                *self = Driver::default();
                self.show();
            }
            "words" => crate::fighter::tell_words(rest != "off"),
            "tongue" => crate::speak(rest.trim())?,
            "ahead" => frame::AHEAD.store(rest != "off", Relaxed),
            "slowed" => crate::slowed::set(rest.trim()),
            "slow" => frame::HELD_UP.store(rest.trim().parse().unwrap_or(0), Relaxed),
            "burden" => crate::display::BURDEN.store((number(0, Some(0.0))? * 1000.0) as u32, Relaxed),
            "beside" => frame::COPIED_BESIDE.store(rest != "off", Relaxed),
            "places" => crate::sounds::BY_BLOCKS.store(rest != "each", Relaxed),
            "looks" => crate::graphics::looks::KEEP.store(rest != "anew", Relaxed),
            "share" => crate::jobs::SHARES.store(rest != "off", Relaxed),
            "awake" => sync::awake_for(rest.trim().parse().map_err(|_| "so many microseconds a thread waits awake at most")?),
            "leave" => gnm::programs::LEAVE.store(rest.trim().parse().unwrap_or(2), Relaxed),
            "join" => gnm::tape::JOIN.store(rest != "off", Relaxed),
            "strands" => gnm::context::OWN_STRANDS.store(rest != "off", Relaxed),
            "blocks" => gnm::own::BLOCKS.store(rest != "off", Relaxed),
            "rooms" => crate::graphics::placement::rooms(number(0, Some(1.0))? as f32),
            "cuts" => crate::graphics::calls::CUTS_RUNS.store(rest != "off", Relaxed),
            "early" => crate::begins::EARLY.store(rest != "off", Relaxed),
            "copies" => gnm::COPIES_APART.store(rest != "beside", Relaxed),
            "steps_beside" => gnm::tape::IDLE_BESIDE.store(rest == "off", Relaxed),
            "lookouts" => sync::lookouts((rest != "off") as u32),
            "leads" => crate::jobs::LEADS.store(rest != "off", Relaxed),
            "bounds" => gnm::context::BOUNDS.store(rest != "off", Relaxed),
            // (Programs of the game's that ours stand in for: `off` as they are translated.)
            "by_hand" => gnm::own::BY_HAND.store(rest != "off", Relaxed),
            // (`without <pixel program>`: no draw with it, to see what it costs; `without` alone: all again.)
            "without" => gnm::context::WITHOUT.store(u64::from_str_radix(rest.trim(), 16).unwrap_or(0), Relaxed),
            "only" => gnm::context::ONLY.store(u64::from_str_radix(rest.trim(), 16).unwrap_or(0), Relaxed),
            "each" => crate::graphics::calls::each::ON.store(rest != "off", Relaxed),
            "stops" => gnm::gpu::WHOLE_STOPS.store(rest == "whole", Relaxed),
            "helpers" => crate::jobs::help(crate::jobs::many(rest).ok_or("so many beside the game's threads + so many beside the port's, eight at most")?),
            "spans" => crate::stages::note(w.first().unwrap_or(&"frames"), number(1, Some(8.0))? as u64),
            "even" => crate::even::ON.store(rest != "off", Relaxed),
            "window" => crate::graphics::screen::seen(w.first().ok_or("which name?")?),
            "finished" => crate::graphics::screen::FINISHED.store(rest != "off", Relaxed),
            "television" => crate::graphics::bend::TELEVISION.store(rest != "off", Relaxed),
            "trial" => crate::trial::set(rest),
            "turns" => crate::graphics::screen::TURNS.store(rest != "off", Relaxed),
            "split" => frame::SPLIT.store(number(0, None)? as u32, Relaxed),
            "planes" => gnm::context::PLANES.store(rest != "off", Relaxed),
            "trophy" => crate::trophies::as_if(number(0, None)? as u32),
            "points" => gnm::context::POINTS.store(rest != "off", Relaxed),
            "lost" => crate::graphics::core().g.as_if_lost(),
            "deaf" => display::DEAF.store(true, Relaxed),
            "glares" => gnm::trail::COUNTS.store(number(0, Some(120.0))? as u32, Relaxed),
            "casters" => {
                gnm::trail::GIVEN_TO.store(w.get(1).and_then(|h| u64::from_str_radix(h, 16).ok()).unwrap_or(0x5af3_cf10_d1d6_c3e6), Relaxed);
                crate::graphics::casts::ALSO.lock().unwrap().splice(.., w.iter().skip(2).filter_map(|h| u64::from_str_radix(h, 16).ok()));
                gnm::trail::CASTERS.store(w.first() != Some(&"off"), Relaxed)
            }
            "late" => {
                display::LATE[1].store(number(0, None)? as u32, Relaxed);
                display::LATE[0].store(number(1, Some(1.0))? as u32, Relaxed);
            }
            "heap" => say!("the port's heap: {}", crate::heap::sizes()),
            "work" => done(&format!("work {rest}:"), 60, || frame::work(rest)),
            "compare" => done(&format!("compared in {rest}"), 60, || frame::compare(rest)),
            "fleeting" => done(&format!("handed over: {rest}"), 60, || frame::fleeting(rest)),
            "census" => done(&format!("stretches in {rest}"), 60, || frame::census(rest)),
            "constants" => done(&format!("the constants of two frames in {rest}"), 60, || frame::constants(rest)),
            "again" => {
                let name = w.first().ok_or("which name?")?;
                done(&format!("a frame drawn again: {name}"), 60, || crate::graphics::between::again(name, w.get(1) == Some(&"looks")));
            }
            "between" => crate::graphics::between::set(number(0, None)? as u32),
            "upscale" => crate::graphics::resolve::choose(upscale::Method::parse(rest).ok_or("off, dlss, fsr or xess")?),
            "marks" => done(&format!("what two frames give their programs in {rest}"), 60, || crate::graphics::between::marks(rest)),
            "pick" => {
                let (x, y) = (number(1, None)? as u32, number(2, None)? as u32);
                done(&format!("looked at for {}", w.first().unwrap_or(&"")), 60, || frame::pick(w.first().unwrap_or(&"pick"), x, y));
            }
            // (What the card holds in pictures: by kind, then the largest.)
            "held" => {
                // (An image with several looks at it counts once.)
                let (mut l, mut seen) = (vec![], std::collections::HashSet::new());
                crate::graphics::core().textures.each(|_, t| if seen.insert(std::sync::Arc::as_ptr(&t.image)) { l.push(t.clone()) });
                let size = |t: &gnm::textures::Texture| t.image.bytes() + t.beside.as_ref().map_or(0, |b| b.bytes());
                let mut by: std::collections::BTreeMap<String, (usize, u64)> = Default::default();
                for t in &l {
                    let e = by.entry(format!("{:?}{}", t.use_, if t.is_depth() && t.format.0 == 20 { " with a stencil" } else { "" })).or_default();
                    *e = (e.0 + 1, e.1 + size(t));
                }
                by.iter().for_each(|(k, v)| say!("held: {} MB in {} pictures: {k}", v.1 >> 20, v.0));
                let c = crate::graphics::core();
                c.g.memory_told().iter().for_each(|l| say!("held: {l}"));
                say!("held: {} of {} MB in use, all told; {} MB beside our own blocks", c.g.memory_used().0 >> 20, c.g.memory_used().1 >> 20, c.g.beside().unwrap_or(0) >> 20);
                let mut l: Vec<_> = l.iter().map(|t| (size(t), format!("{} {}x{}x{} format {}", t.name, t.image.desc.width, t.image.desc.height, t.image.desc.layers.max(t.image.desc.depth), t.format.0))).collect();
                l.sort_by(|a, b| b.cmp(a));
                let text: String = l.iter().map(|(n, w)| format!("{:9.2} MB {w}\n", *n as f64 / 1048576.0)).collect();
                std::fs::write(crate::places::get().own.join(format!("{}.txt", w.first().unwrap_or(&"held"))), text).map_err(|e| e.to_string())?;
            }
            "mapped" => crate::probe::list_map(&crate::places::get().own.join(format!("{}.txt", w.first().unwrap_or(&"mapped"))))?,
            "task" => crate::probe::set_task(w.first().ok_or("which task?")?, number(1, Some(2.0))? as u8)?,
            "tasks" => crate::probe::list_tasks(&crate::places::get().own.join(format!("{rest}.txt")))?,
            "follow" => crate::scripts::FOLLOW.store(number(0, None)? as u32, Relaxed),
            "bullets" => crate::scripts::BULLETS.store(rest == "on", Relaxed),
            "hits" => crate::scripts::HITS.store(rest == "on", Relaxed),
            "moves" => {
                let mut l = crate::scripts::MOVES_OF.lock().unwrap();
                match rest {
                    "off" => l.clear(),
                    "objects" => l.extend(crate::steps::FOUND.lock().unwrap().iter()),
                    _ => l.push(crate::probe::place(rest)? as u64),
                }
            }
            "calls" if rest == "on" => crate::scripts::count(),
            "calls" => crate::scripts::told(rest),
            "look" => done(&format!("pictures in {}", w.first().unwrap_or(&"")), 120, || frame::look(w.first().unwrap_or(&"look"), w.get(1..).unwrap_or_default())),
            "betweens" => frame::shoot_between(w.first().ok_or("which name?")?, number(1, Some(8.0))? as u32, w.get(2..).unwrap_or_default()),
            "targets" => done(&format!("pictures in {}", w.first().unwrap_or(&"")), 120, || frame::shoot_targets(w.first().unwrap_or(&"targets"), w.get(1..).unwrap_or_default())),
            "trace" => {
                gnm::trail::VALUES.store(w.contains(&"values"), Relaxed);
                let frames = w.iter().skip(1).find_map(|n| n.parse().ok()).unwrap_or(2);
                let ask = || frame::trace(w.first().unwrap_or(&"trace"), frames);
                if w.contains(&"meanwhile") { ask() } else { done(&format!("steps in {}", w.first().unwrap_or(&"")), 30, ask) }
            }
            "shot" => done(&format!("picture {rest}"), 30, || frame::shoot(rest)),
            "steps" => crate::steps::search(w.first().unwrap_or(&"steps"), number(1, Some(30.0))? as u32, number(2, Some(120.0))? as u32)?,
            "pretend" if rest == "uneven" => crate::steps::uneven(),
            "pretend" => crate::steps::pretend(number(0, None)? as u32),
            "find" => crate::steps::find(rest)?,
            "around" => {
                let n = w.first().ok_or("which number?")?;
                let n = match n.strip_prefix('#') {
                    Some(n) => crate::probe::number(n),
                    None => u64::from_str_radix(n, 16).map_err(|e| e.to_string())?,
                };
                crate::steps::around(n, number(1, Some(1024.0))? as usize & !7)?
            }
            "objects" => crate::steps::objects(rest)?,
            "people" => crate::probe::people(number(0, Some(60.0))? as f32)?,
            "alive" => crate::fighter::ALIVE.store(rest != "off", Relaxed),
            "thinks" => crate::often::thinks(crate::probe::place(w.first().ok_or("who?")?)?)?,
            "weaken" => crate::fighter::weaken(number(0, Some(0.0)).unwrap_or(0.0) as f32),
            "face" => {
                let p: Vec<f32> = w.first().unwrap_or(&"").split(',').filter_map(|n| n.parse().ok()).collect();
                crate::fighter::face(p.try_into().map_err(|_| "at which place? (x,y,z)")?, number(1, Some(0.0))? as f32)?
            }
            "holds" => crate::probe::holds(w.first().ok_or("which place?")?, number(1, Some(0.0))? as u64)?,
            "sources" => crate::probe::sources(w.first().map(|x| x.parse::<i32>()).transpose().map_err(|e| e.to_string())?)?,
            "render" => drop(crate::graphics::size::scene(number(0, None)? as f64)),
            "size" => drop(crate::graphics::size::show((number(0, None)? as u32, number(1, None)? as u32))),
            "film" => frame::film(w.first().unwrap_or(&"film"), number(1, Some(300.0))? as u32, number(2, Some(960.0))? as u32, w.get(3..).unwrap_or_default()),
            "end" => {
                frame::film_done();
                // (As a player's end does.)
                crate::close("the script ends the game")
            }
            _ => return Err("it means nothing here".into()),
        }
        Ok(())
    }
}

/// One line of a script, carried out by whoever calls this.
pub fn once(line: &str) -> Result<(), String> {
    Driver::default().go(line)
}

/// Looks where the threads are for so many seconds: a line for each way through the code, the places from the innermost out; the
/// game's own as its offsets.
fn profile(name: &str, seconds: f32) {
    let begin = display::SHOWN.load(Relaxed);
    let (looks, found) = sys::sample::run(Duration::from_secs_f32(seconds), Duration::from_millis(1), &["Main", "JobWorker1"], code());
    let frames = display::SHOWN.load(Relaxed) - begin;
    let mut names = Names::default();
    let mut out = format!("{looks} looks, {frames} frames, {seconds} s\n");
    for f in &found {
        out += &format!("{}|{}|{}|{}\n", f.thread, if f.running { "runs" } else { "waits" }, f.times, names.line(&f.places));
    }
    // (The innermost places as they are, beside one that is known, for those who look at single instructions of ours.)
    let exact: String = found.iter().filter(|f| f.running).filter_map(|f| Some(format!("{}|{}|{:x}\n", f.thread, f.times, f.places.first()?))).collect();
    let _ = std::fs::write(crate::places::get().own.join(format!("{name}-exact.txt")), format!("{:x} is iss::drive::code\n{exact}", code as fn() -> (u64, u64) as usize));
    match std::fs::write(crate::places::get().own.join(format!("{name}.txt")), out) {
        Ok(()) => say!("{looks} looks at the threads in {name}, {frames} frames"),
        Err(e) => say!("{name} can't be written: {e}"),
    }
}
/// Where the game's code lies.
fn code() -> (u64, u64) {
    (host::base() as u64, host::base() as u64 + 0x900_0000)
}
/// Places in code by their names, each looked up once.
#[derive(Default)]
struct Names(std::collections::HashMap<u64, String>);
impl Names {
    /// A way through the code, from the innermost place out.
    fn line(&mut self, places: &[u64]) -> String {
        let code = code();
        let mut l = vec![];
        for (i, &p) in places.iter().enumerate() {
            // (All but the innermost are places to go back to: what called is right before.)
            let p = p - (i > 0) as u64;
            l.push(self.0.entry(p).or_insert_with(|| if (code.0..code.1).contains(&p) { format!("g:{:x}", p - code.0) } else { sys::sample::called(p).unwrap_or(format!("?{p:x}")) }).replace(';', ","));
        }
        l.join(";")
    }
}
/// What the main thread does (and others by their names) in frames in which it works longer than so many milliseconds, for so many seconds, from the script's side at once: `<name>-long.txt`, for `tools/longframes.py`.
fn long(name: &str, ms: f32, seconds: f32, threads: &[&str]) {
    let (name, mut threads) = (name.to_string(), threads.iter().map(|t| t.to_string()).collect::<Vec<_>>());
    threads.insert(0, "Main".into());
    std::thread::spawn(move || {
        sys::cores::mine(sys::cores::Side::Beside);
        let t: Vec<&str> = threads.iter().map(String::as_str).collect();
        let began = crate::log::seconds();
        let l = sys::sample::frames(Duration::from_secs_f32(seconds), Duration::from_micros(200), Duration::from_secs_f32(ms / 1e3), &t, code(), &|| display::SHOWN.load(Relaxed) as u64);
        let mut names = Names::default();
        let mut out = String::new();
        for f in &l {
            out += &format!("== frame {} at {:.3} s, {:.2} ms, at work {:.2}\n", f.number, began + f.began.as_secs_f64(), f.took.as_secs_f64() * 1e3, f.ran.as_secs_f64() * 1e3);
            for x in &f.looks {
                out += &format!("{}|{}|{:.0}|{}\n", x.thread, if x.running { "runs" } else { "waits" }, x.at.as_secs_f64() * 1e6, names.line(&x.places));
            }
        }
        match std::fs::write(crate::places::get().own.join(format!("{name}-long.txt")), out) {
            Ok(()) => say!("long frames in {name}: {} with {ms} ms of work and more in {seconds} s", l.len()),
            Err(e) => say!("{name}-long can't be written: {e}"),
        }
    });
}

/// Asks for something and waits for the log to say that it's there.
fn done(text: &str, most: u64, ask: impl FnOnce()) {
    if !crate::log::wait_for(text, Duration::from_secs(most), ask) {
        say!("waited in vain for: {text}");
    }
}

/// The step the script is at, since when, and what it says.
static AT: Mutex<Option<(u32, f64, String)>> = Mutex::new(None);
pub fn now() -> String {
    AT.lock().unwrap().as_ref().map_or("no script".into(), |(n, since, l)| format!("step {n}, {:.1} s into `{l}`", crate::log::seconds() - since))
}

/// Whether a script drives this run: a test.
pub fn driven() -> bool {
    DRIVEN.load(Relaxed)
}
pub static DRIVEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
pub fn start(file: PathBuf) {
    crate::log::keep();
    // (It learns how fast the processor's ticks go, for a twentieth of a second: not within the first frame that is timed.)
    std::thread::spawn(sys::time::of_this_thread);
    crate::files::KEEP.store(std::env::var("ISS_CENSUS").is_ok_and(|v| v == "1"), Relaxed);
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
            {
                let mut a = AT.lock().unwrap();
                *a = Some((a.as_ref().map_or(1, |x| x.0 + 1), crate::log::seconds(), line.clone()));
            }
            if let Err(e) = d.go(&line) {
                say!("{line}: {e}");
            }
        }
    };
    if let Err(e) = std::thread::Builder::new().name("drive".into()).spawn(run) {
        say!("the script can't be run: {e}");
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_turned_controller_feels_the_ground() {
        let s = std::f32::consts::FRAC_1_SQRT_2;
        let near = |a: [f32; 3], b: [f32; 3]| a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-5);
        assert!(near(super::up([0.0, 0.0, 0.0, 1.0]), [0.0, 1.0, 0.0]));
        // A quarter about the axis towards the player: one of its short sides points up.
        assert!(near(super::up([0.0, 0.0, s, s]), [1.0, 0.0, 0.0]));
        // A quarter and another quarter about the same axis: upside down.
        let h = super::after([0.0, 0.0, s, s], [0.0, 0.0, s, s]);
        assert!(near(super::up(h), [0.0, -1.0, 0.0]));
        // A quarter about its long side: the far edge.
        assert!(near(super::up([s, 0.0, 0.0, s]), [0.0, 0.0, -1.0]));
    }
}
