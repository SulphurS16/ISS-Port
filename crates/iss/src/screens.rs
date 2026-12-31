//! Which screens there are, and how the window lies on them (`display.window`, `display.monitor`, `display.refresh_rate`). All of it is the program's first
//! thread's work, which has the window; what others ask for here was noted by it.
//!
//! (After the owner's First Light port, `crates/ifl/src/window.rs`.)

use crate::{graphics, say, settings};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::{Duration, Instant};
use window::{How, Mode, Screen, Window};

/// The screens there are, each with what it can be set to, the system's main one first.
static SCREENS: Mutex<Vec<(Screen, Vec<Mode>)>> = Mutex::new(Vec::new());
/// The window is to lie as the settings have it now.
pub static PLACE: AtomicBool = AtomicBool::new(false);
/// How large the window is, as it was last told.
static SIZE: Mutex<Option<[u32; 2]>> = Mutex::new(None);
/// Since when it has been pulled to another size: the picture follows once it rests.
static PULLED: Mutex<Option<Instant>> = Mutex::new(None);

/// Looks which there are: at the start, and now and then.
pub fn look() {
    let now = window::screens();
    let mut l = SCREENS.lock().unwrap();
    if now.iter().map(|s| &s.0).eq(l.iter().map(|s| &s.0)) {
        return;
    }
    *l = now;
    for ((s, modes), name) in l.iter().zip(names(&l)) {
        let d = s.desktop;
        say!("a screen: {name}, {}x{} at {:.2}{}, {} modes", d.size[0], d.size[1], d.rate, if s.first { ", the main one" } else { "" }, modes.len());
    }
    // (One came or went: the window may have to go to another.)
    PLACE.store(true, Relaxed);
}
/// What they are called, each otherwise.
fn names(l: &[(Screen, Vec<Mode>)]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for (i, (s, _)) in l.iter().enumerate() {
        let name = if s.name.is_empty() { format!("{}", i + 1) } else { s.name.clone() };
        let same = l[..i].iter().filter(|o| o.0.name == s.name).count();
        out.push(if same > 0 { format!("{name} ({})", same + 1) } else { name });
    }
    out
}
/// Which of them a name means, or a part of one; the main one if none.
fn chosen(names: &[String], wanted: &str) -> usize {
    let w = wanted.trim().to_lowercase();
    let by = |f: &dyn Fn(&str) -> bool| names.iter().position(|n| f(&n.to_lowercase()));
    if w.is_empty() { 0 } else { by(&|n| n == w).or_else(|| by(&|n| n.contains(&w))).unwrap_or(0) }
}
/// The screen the settings choose.
fn screen() -> Option<(Screen, Vec<Mode>)> {
    let l = SCREENS.lock().unwrap();
    if l.is_empty() {
        return None;
    }
    l.get(chosen(&names(&l), &settings::get().get("display.monitor"))).cloned()
}
/// Whether the window has a frame of the system's round it.
pub fn framed() -> bool {
    settings::get().get("display.window") == "windowed"
}
/// How large the picture is where the player leaves it to the port: as the screen, or as the window in its frame.
pub fn own_size() -> Option<[u32; 2]> {
    let s = screen()?.0.desktop.size;
    let w = SIZE.lock().unwrap().filter(|w| framed() && w[0] >= 320 && w[1] >= 200);
    Some(w.unwrap_or(s).map(|n| n / 2 * 2))
}
/// What the chosen screen can be set to, for the settings' page.
pub struct Here;
impl config::shown::Here for Here {
    fn sizes(&self) -> Vec<[u32; 2]> {
        let mut l: Vec<_> = screen().map_or(Vec::new(), |s| s.1.iter().map(|m| m.size).collect());
        l.sort_by_key(|s| (s[0] * s[1], s[0]));
        l.dedup();
        l
    }
    fn rates(&self) -> Vec<u32> {
        let mut l: Vec<_> = screen().map_or(Vec::new(), |s| s.1.iter().map(|m| m.rate.round() as u32).collect());
        l.sort();
        l.dedup();
        l
    }
    fn screens(&self) -> Vec<String> {
        names(&SCREENS.lock().unwrap())
    }
    fn sounds(&self) -> Vec<String> {
        audio::devices()
    }
    fn can(&self, key: &str, value: &str) -> bool {
        match key {
            // (DLSS without NVIDIA's file for it, too: the page offers to fetch that.)
            // (And one the device couldn't be made with this time: the page asks whether the next start is to try it again.)
            "graphics.upscaling" => value == "off" || upscale::Method::parse(value).is_some_and(|m| upscale::available(m).is_ok() || upscale::lack(m).is_some()),
            "display.low_latency" => match value {
                "reflex" | "boost" => crate::graphics::core().g.caps.reflex,
                "antilag" => crate::graphics::core().g.caps.anti_lag,
                _ => true,
            },
            "game.language" => value == "auto" || crate::system::has(value),
            k if k.starts_with("graphics.ray_traced") => crate::graphics::rays::can(),
            _ => true,
        }
    }
    fn own_size(&self) -> Option<[u32; 2]> {
        own_size()
    }
    fn framed(&self) -> bool {
        framed()
    }
    fn rate(&self) -> u32 {
        settings::screen_rate()
    }
    fn hdr(&self) -> Option<bool> {
        graphics::hdr::of_the_screen()
    }
}
/// How the window is to lie. A screen of its own gets the picture's size if it can show that, else keeps the desktop's; at the rate that is wished for, or the
/// desktop's, or in another size the quickest.
fn way(how: &str, size: [u32; 2], rate: Option<u32>, desktop: Mode, modes: &[Mode]) -> How {
    match how {
        "windowed" => How::Framed(size),
        "exclusive" => {
            let size = if modes.iter().any(|m| m.size == size) { size } else { desktop.size };
            let there = modes.iter().filter(|m| m.size == size);
            let near = |to: f32| move |a: &&Mode, b: &&Mode| (a.rate - to).abs().total_cmp(&(b.rate - to).abs());
            let m = match rate {
                Some(r) => there.min_by(near(r as f32)),
                None if size == desktop.size => there.min_by(near(desktop.rate)),
                None => there.max_by(|a, b| a.rate.total_cmp(&b.rate)),
            };
            m.map_or(How::Over, |m| How::Alone(*m))
        }
        _ => How::Over,
    }
}
/// Puts the window there, if it isn't. (Never in a test run, whose window stays behind all others.)
pub fn place(w: &Window) {
    if !PLACE.swap(false, Relaxed) || settings::TEST.load(Relaxed) {
        return;
    }
    let Some((s, modes)) = screen() else { return };
    let set = settings::get();
    settings::sizes_again();
    let size = if framed() { set.size("display.resolution").unwrap_or([s.desktop.size[0] * 2 / 3, s.desktop.size[1] * 2 / 3]) } else { settings::sizes().0.into() };
    let how = way(&set.get("display.window"), size, set.number("display.refresh_rate").map(|n| n as u32), s.desktop, &modes);
    static LAST: Mutex<Option<(Screen, How)>> = Mutex::new(None);
    let mut last = LAST.lock().unwrap();
    if last.as_ref().is_some_and(|l| l.0 == s && l.1 == how) {
        return;
    }
    let r = w.put(&s, how);
    say!("the window: {how:?} on {}{}", s.name, r.as_ref().err().map_or(String::new(), |e| format!(" can't be: {e}")));
    if r.is_err() && how != How::Over {
        let _ = w.put(&s, How::Over);
    }
    *last = Some((s, how));
}
/// The window has another size.
pub fn sized(w: u32, h: u32) {
    graphics::screen::sized(w, h);
    *SIZE.lock().unwrap() = Some([w, h]);
    *PULLED.lock().unwrap() = Some(Instant::now());
}
/// It has rested for a moment: the picture goes along where the player leaves its size to the port.
pub fn rests() {
    let mut p = PULLED.lock().unwrap();
    if p.is_some_and(|t| t.elapsed() > Duration::from_millis(300)) {
        *p = None;
        drop(p);
        settings::sizes_again();
    }
}
/// Alt and Enter, F11: out of the whole screen, and back to it the way it was.
pub fn full_or_framed() {
    static FULL: Mutex<Option<String>> = Mutex::new(None);
    let now = settings::get().get("display.window");
    let to = if now == "windowed" { FULL.lock().unwrap().clone().unwrap_or("borderless".into()) } else { "windowed".into() };
    if now != "windowed" {
        *FULL.lock().unwrap() = Some(now);
    }
    if let Err(e) = settings::set("display.window", &to) {
        say!("the window: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const fn mode(w: u32, h: u32, rate: f32) -> Mode {
        Mode { size: [w, h], rate }
    }
    const DESKTOP: Mode = mode(2560, 1440, 164.96);
    const MODES: [Mode; 6] = [DESKTOP, mode(2560, 1440, 120.0), mode(2560, 1440, 59.95), mode(1920, 1080, 119.88), mode(1920, 1080, 60.0), mode(1920, 1080, 59.94)];
    #[test]
    fn a_window_lies_as_it_is_wished() {
        let way = |how, size, rate| way(how, size, rate, DESKTOP, &MODES);
        assert_eq!(way("windowed", [1920, 1080], None), How::Framed([1920, 1080]));
        assert_eq!(way("borderless", [1920, 1080], Some(60)), How::Over);
        // The desktop's own size: its rate. Another one: the quickest. A rate: the nearest there is.
        assert_eq!(way("exclusive", [2560, 1440], None), How::Alone(DESKTOP));
        assert_eq!(way("exclusive", [1920, 1080], None), How::Alone(MODES[3]));
        assert_eq!(way("exclusive", [1920, 1080], Some(60)), How::Alone(MODES[4]));
        assert_eq!(way("exclusive", [2560, 1440], Some(144)), How::Alone(DESKTOP));
        // A size the screen hasn't got keeps the desktop's.
        assert_eq!(way("exclusive", [3840, 1600], Some(120)), How::Alone(MODES[1]));
        assert_eq!(super::way("exclusive", [1920, 1080], None, DESKTOP, &[]), How::Over);
    }
    #[test]
    fn a_screen_is_found_by_its_name() {
        let n = ["DELL S2721DGF", "LG TV", "LG TV (2)"].map(String::from);
        assert_eq!([chosen(&n, ""), chosen(&n, "lg tv"), chosen(&n, "LG TV (2)"), chosen(&n, "dell"), chosen(&n, "gone")], [0, 1, 2, 0, 0]);
    }
}
