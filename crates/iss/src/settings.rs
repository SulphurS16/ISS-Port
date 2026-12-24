//! The port's settings: which there are, what they do, and putting them into use. They lie in `settings.ini` in the port's own folder and may
//! be changed there while the game runs; the game's own options stay where they are, in the game.
//!
//! What is wished on the command line counts for that run alone. Test runs have a folder, and so settings, of their own; without a file there the port is as
//! tests have it: 1920x1080 at 60, nothing in between. (After the owner's First Light port, `crates/ifl/src/settings.rs`.)

use crate::{graphics, say};
use gnm::gpu::Present;
use settings::{Kind, Setting, Settings};
use std::path::Path;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::*};
use std::time::{Duration, Instant};

const fn now(key: &'static str, label: &'static str, kind: Kind, default: &'static str, help: &'static str) -> Setting {
    Setting { key, label, help, kind, default, next_start: false }
}
const fn later(key: &'static str, label: &'static str, kind: Kind, default: &'static str, help: &'static str) -> Setting {
    Setting { next_start: true, ..now(key, label, kind, default, help) }
}
static ALL: [Setting; 37] = [
    now(
        "display.mode",
        "Display mode",
        Kind::Choice(&["fullscreen", "window"]),
        "fullscreen",
        "Fullscreen: over the whole screen, without a frame; other programs come in front of it as usual. Alt and Enter, or F11, change between the two.",
    ),
    later("display.resolution", "Resolution", Kind::Size(&["display"]), "display", "How large the picture is: as large as the screen (display), or any size and shape."),
    now(
        "display.frame_limit",
        "Frame rate limit",
        Kind::Number(&["display", "none"], 20, 1000),
        "display",
        "The most pictures a second: as many as the screen shows (display), as many as the PC can make (none), or a number. The game keeps its speed at each.",
    ),
    now(
        "display.v_sync",
        "V-Sync",
        Kind::Choice(&["on", "fast", "off"]),
        "on",
        "On: pictures change in step with the screen, without tearing. Fast: at each step the newest picture, without tearing. Off: at once, with the least delay; it may tear.",
    ),
    now(
        "display.pictures_between",
        "Pictures between frames",
        Kind::Choice(&["off", "auto", "1", "2", "3"]),
        "off",
        "Between two of the game's frames the scene is drawn again for where the camera is by then, so that movement is smoother. Auto: as many as the graphics card has time for.",
    ),
    now(
        "display.overlay",
        "Performance overlay",
        Kind::Choice(&["off", "rate", "all"]),
        "off",
        "In the picture's upper left corner: pictures a second (rate), or besides the slowest hundredth of them and how much the graphics card and the processor do (all).",
    ),
    now(
        "graphics.field_of_view",
        "Field of view",
        Kind::Number(&[], 60, 110),
        "70",
        "How wide you see while playing, in degrees from side to side on a 16:9 screen (a wider screen sees more at its sides). 70 is the game's own.",
    ),
    now("graphics.camera_distance", "Camera distance", Kind::Number(&[], 50, 200), "100", "How far the camera stays away while playing, in percent of the game's own distance."),
    now(
        "graphics.render_scale",
        "Render scale",
        Kind::Number(&[], 33, 200),
        "100",
        "How large the scene is drawn, in percent of the resolution. Less is faster; DLSS, FSR or XeSS bring it back to the full size. The menus keep their size. More than it was at the start counts from the next start on.",
    ),
    now(
        "graphics.smoothing",
        "Edge smoothing",
        Kind::Choice(&["game", "dlss", "fsr", "xess"]),
        "game",
        "What smooths edges, and enlarges a smaller scene: the game's own way, NVIDIA's DLSS (GeForce RTX cards), AMD's FSR or Intel's XeSS (all cards).",
    ),
    now("graphics.sharpening", "Sharpening", Kind::Number(&[], 0, 100), "0", "How much fine detail is brought out. 0 is off."),
    now(
        "graphics.texture_filtering",
        "Texture filtering",
        Kind::Choice(&["game", "4x", "8x", "16x"]),
        "game",
        "How sharp the ground and walls stay where you see them at a slant: as in the game, or with anisotropic filtering of at least so much.",
    ),
    now(
        "graphics.shadows",
        "Shadow detail",
        Kind::Choice(&["low", "game", "high", "highest"]),
        "game",
        "How fine shadows are: half as fine as on the PS4, as there, with maps twice as fine, or four times as fine for the sun's.",
    ),
    now("graphics.shadow_distance", "Shadow distance", Kind::Number(&[], 50, 300), "100", "How far off the sun's shadows are drawn, in percent of the game's own distance."),
    now("graphics.detail_distance", "Detail distance", Kind::Number(&[], 50, 300), "100", "How far off things keep their detail, and are drawn at all, in percent of the game's own distance."),
    now("graphics.motion_blur", "Motion blur", Kind::Number(&[], 0, 100), "100", "How much of the game's motion blur there is, in percent. 0 is off; so for the five below."),
    now("graphics.depth_of_field", "Depth of field", Kind::Number(&[], 0, 100), "100", "How much what the game's camera isn't focused on is blurred: in scenes, and while aiming."),
    now("graphics.bloom", "Bloom", Kind::Number(&[], 0, 150), "100", "How far bright things glow into what is round them."),
    now("graphics.lens_flares", "Lens flares", Kind::Number(&[], 0, 100), "100", "Reflections of bright lights in the camera's lens."),
    now("graphics.vignette", "Vignette", Kind::Number(&[], 0, 100), "100", "How much darker the picture is towards its corners."),
    now("graphics.film_grain", "Film grain", Kind::Number(&[], 0, 100), "100", "Fine noise over the picture."),
    now("controls.mouse_sensitivity", "Mouse sensitivity", Kind::Number(&[], 1, 500), "100", "How far the mouse turns the camera. It turns it directly: no acceleration, no smoothing, no dead zone."),
    now("controls.mouse_sensitivity_up_down", "Mouse sensitivity, up and down", Kind::Number(&["same"], 1, 500), "same", "The same for looking up and down: as sideways (same), or a number of its own."),
    now("controls.mouse_invert_sideways", "Invert the mouse, sideways", Kind::Switch, "off", "The mouse to the right turns the camera to the left."),
    now("controls.mouse_invert_up_down", "Invert the mouse, up and down", Kind::Switch, "off", "The mouse forward looks down."),
    now(
        "game.prompts",
        "Button prompts",
        Kind::Choice(&["auto", "keyboard", "xbox", "playstation"]),
        "auto",
        "Which buttons the game's texts show. Auto: those of what you have in hand, changing as you change it, with your own keys. Or always the same.",
    ),
    now("game.hud_size", "HUD size", Kind::Number(&[], 50, 150), "100", "How large the HUD is, in percent: health, map, tasks. The reticle and the menus keep their size."),
    now("game.hud_edges", "HUD distance from the edges", Kind::Number(&[], 0, 20), "0", "How far the HUD stays away from the screen's edges, in percent of the picture's height, besides the game's own margin."),
    now(
        "game.hud_width",
        "HUD width on wide screens",
        Kind::Number(&[], 0, 100),
        "100",
        "On screens wider than 16:9, how far out the HUD lies: 0 is as on a 16:9 screen, 100 at the screen's own edges.",
    ),
    now("game.skip_logos", "Skip the logos", Kind::Switch, "off", "The makers' logos before the title are left out."),
    now("game.hold_behind", "Pause in the background", Kind::Switch, "off", "The game stands still while another program is in front."),
    now("sound.device", "Sound device", Kind::Text, "", "Which device plays: the system's own choice, followed when it changes (nothing here), or a device by its name or a part of it. The log lists them."),
    now(
        "sound.speakers",
        "Speakers",
        Kind::Choice(&["auto", "stereo", "surround"]),
        "auto",
        "Auto: as many as the device has; the system's 3D sound for headphones counts as surround. Stereo and surround: always so.",
    ),
    now("sound.volume", "Volume", Kind::Number(&[], 0, 100), "100", "How loud everything is, in percent. The game's own options have music, voices and effects one by one."),
    now("sound.mute_behind", "Mute in the background", Kind::Switch, "on", "Nothing is heard while another program is in front."),
    later(
        "system.processor",
        "Processor layout",
        Kind::Choice(&["all", "home", "split"]),
        "all",
        "On which of the processor's cores the game runs: all of them as the system likes, those that share one cache (home), or the game there and the port's own work on the others (split).",
    ),
    now("system.log_keys", "Tell controls in the log", Kind::Switch, "off", "For finding out why a key or button does nothing: the log says what was pressed and what it did."),
];

/// What stands at the beginning of a section.
const NOTES: [(&str, &str); 2] = [
    (
        "keys",
        "Keys and mouse buttons for what the game does, several between commas. Keys by their place, as they are called on an American keyboard: W, 1, Space, Enter,
Shift, LeftShift, Up, F1, Numpad0, Minus ... The mouse: Mouse1 (left), Mouse2 (right), Mouse3 (the middle one), Mouse4 and Mouse5 (at the side), WheelUp,
WheelDown. Shift+, Ctrl+ or Alt+ before one: only with that key held. In menus Enter always confirms, Escape and Backspace go back, the arrow keys go about.",
    ),
    (
        "controller",
        "The same for a controller's buttons, by their places on an Xbox controller: A, B, X, Y, LB, RB, LT, RT, LS, RS (the sticks pressed), Up, Down, Left, Right,
Start, Back, Guide, Share, Touchpad, Paddle1 to Paddle4.",
    ),
];
/// All of them: those above, and a control's keys and buttons each (`pads::CONTROLS`).
pub fn all() -> &'static [Setting] {
    let one = |section: &str, c: &crate::pads::Control, fits: fn(&str) -> Result<String, String>, default| Setting {
        key: format!("{section}.{}", c.name).leak(),
        ..now("", c.label, Kind::Checked(fits), default, "")
    };
    let keys = crate::pads::CONTROLS.iter().map(|c| one("keys", c, keys::fit, c.keys));
    let buttons = crate::pads::CONTROLS.iter().filter(|c| !c.pad.is_empty()).map(|c| one("controller", c, keys::fit_pad, c.pad));
    ALL.iter().copied().chain(keys).chain(buttons).collect::<Vec<_>>().leak()
}

static SETTINGS: OnceLock<Settings> = OnceLock::new();
pub fn get() -> &'static Settings {
    SETTINGS.get().expect("read at the start")
}
/// The limit was set by the command line or by a list of steps, for this run: the settings leave it alone.
pub static LIMIT_SET: AtomicBool = AtomicBool::new(false);

/// Reads them, once, before anything asks. Nothing is in use yet (`begin`).
pub fn open(own: &Path) {
    let (s, wrong) = Settings::open(all(), "inFAMOUS Second Son: the port's settings. They may be changed here while the game runs.", &NOTES, &own.join("settings.ini"));
    wrong.iter().for_each(|w| say!("settings: {w}"));
    let _ = SETTINGS.set(s);
}
/// Everything into use, after the card and the window are there and the wishes for this run are known (`Settings::only_now`).
pub fn begin() {
    let s = get();
    let l = s.not_as_they_come();
    say!("settings: {}{}", if l.is_empty() { "all as they come".into() } else { l.join(", ") }, if s.first() { " (no file yet)" } else { "" });
    // (The player finds them all in the file, from the first start on. In a test run's folder there is one only if the test brings it.)
    if s.first()
        && !TEST.load(Relaxed)
        && let Err(e) = s.keep()
    {
        say!("settings: {e}");
    }
    // (What the card does begins as the game has it: only what is wished otherwise costs anything.)
    let as_it_comes = |s: &Setting| (s.key.starts_with("graphics.") || s.key == "display.pictures_between" || TEST.load(Relaxed)) && get().get(s.key) == s.default;
    s.list().iter().filter(|s| !as_it_comes(s)).for_each(|s| put(s.key));
}
/// A run for tests: its window is behind all others, and what stands as it comes stays as tests have it.
pub static TEST: AtomicBool = AtomicBool::new(false);
/// The screen's size, where there is one to go by.
static SCREEN: OnceLock<(u32, u32)> = OnceLock::new();
pub fn screen(size: Option<(u32, u32)>) {
    if let Some(s) = size {
        let _ = SCREEN.set(s);
    }
}
pub fn screen_size() -> Option<(u32, u32)> {
    SCREEN.get().copied()
}
/// Pictures a second it shows, in thousandths (0: not known).
pub fn screen_rate() -> u32 {
    RATE.load(Relaxed)
}
/// How large the picture is, and how large the scene is drawn, in percent of that: at the start.
pub fn sizes() -> ((u32, u32), f64) {
    let s = get();
    let whole = |(w, h): (u32, u32)| (w / 2 * 2, h / 2 * 2);
    let out = s.size("display.resolution").map(|[w, h]| (w, h)).or(SCREEN.get().map(|n| whole(*n))).unwrap_or((1920, 1080));
    (out, scale(s.number("graphics.render_scale").unwrap_or(100)))
}
/// A render scale in percent. (The makers' own ratios for 67, 58 and 33.)
fn scale(percent: i32) -> f64 {
    match percent {
        67 => 100.0 / 1.5,
        58 => 100.0 / 1.724,
        33 => 100.0 / 3.0,
        n => n as f64,
    }
}
/// Pictures a second the screen shows, in thousandths (0: not known).
static RATE: AtomicU32 = AtomicU32::new(0);
/// The window is on a screen of such a rate now.
pub fn rate(thousandths: u32) {
    if RATE.swap(thousandths, Relaxed) != thousandths {
        say!("the display shows {:.2} pictures a second", thousandths as f64 / 1e3);
        limit();
    }
}
/// The limit as it is now: with `display` it goes with the screen's rate.
fn limit() {
    let Some(s) = SETTINGS.get().filter(|_| !LIMIT_SET.load(Relaxed)) else { return };
    let n = match s.get("display.frame_limit").as_str() {
        "none" => 0,
        "display" => Some(RATE.load(Relaxed).div_ceil(1000)).filter(|n| *n > 0).unwrap_or(60),
        n => n.parse::<u32>().unwrap_or(60),
    };
    crate::display::LIMIT.store(n, Relaxed);
}
/// Whether the picture goes over the whole screen, by the setting; the window's own thread sees to it.
pub static FULLSCREEN: AtomicBool = AtomicBool::new(false);
/// Another program is in front.
pub static BEHIND: AtomicBool = AtomicBool::new(false);
/// The game stands still behind other programs (a setting).
static HOLD: AtomicBool = AtomicBool::new(false);
/// Whether it does now: whoever makes its frames and its sound waits until it doesn't.
pub fn wait_in_front() {
    while HOLD.load(Relaxed) && BEHIND.load(Relaxed) {
        std::thread::sleep(Duration::from_millis(5));
    }
}
/// How loud it is now.
pub fn loudness() {
    let s = get();
    let quiet = s.on("sound.mute_behind") && BEHIND.load(Relaxed);
    audio::loud(if quiet { 0.0 } else { s.number("sound.volume").unwrap_or(100) as f32 / 100.0 });
}
/// What was pressed is told in the log.
pub static TELL_KEYS: AtomicBool = AtomicBool::new(false);

/// Puts one into use as it is now.
fn put(key: &str) {
    let s = get();
    let number = |k: &str| s.number(k).unwrap_or(0);
    let r: Result<(), String> = match key {
        "display.mode" => {
            FULLSCREEN.store(s.get(key) == "fullscreen", Relaxed);
            Ok(())
        }
        "display.frame_limit" => {
            limit();
            Ok(())
        }
        "display.overlay" => {
            crate::meter::set(&s.get(key));
            Ok(())
        }
        "game.skip_logos" => {
            crate::files::NO_LOGOS.store(s.on(key), Relaxed);
            Ok(())
        }
        "game.hold_behind" => {
            HOLD.store(s.on(key), Relaxed);
            Ok(())
        }
        k if crate::effects::set(k, number(k) as u32) || crate::hud::set(k, number(k) as u32) => Ok(()),
        "graphics.field_of_view" => {
            crate::lens::set(number(key) as f32);
            Ok(())
        }
        "graphics.texture_filtering" => {
            graphics::resolve::looks(s.get(key).trim_end_matches('x').parse().unwrap_or(1));
            Ok(())
        }
        "graphics.shadows" => {
            graphics::shadows::fine(match s.get(key).as_str() { "low" => 1, "high" => 4, "highest" => 8, _ => 2 });
            Ok(())
        }
        "graphics.shadow_distance" => {
            graphics::shadows::reach(number(key) as u32);
            Ok(())
        }
        "graphics.sharpening" => {
            graphics::crisp::set(number(key) as u32);
            Ok(())
        }
        "graphics.camera_distance" => {
            crate::lens::distance(number(key) as u32);
            Ok(())
        }
        "display.v_sync" => {
            graphics::screen::mode(match s.get(key).as_str() {
                "off" => Present::Immediate,
                "fast" => Present::Newest,
                _ => Present::Wait,
            });
            Ok(())
        }
        "game.prompts" => {
            crate::pads::show_always(&s.get(key));
            Ok(())
        }
        "display.pictures_between" => {
            graphics::between::set(match s.get(key).as_str() {
                "auto" => graphics::between::AUTO,
                n => n.parse().unwrap_or(0),
            });
            Ok(())
        }
        "graphics.render_scale" => {
            graphics::size::scene(scale(number(key)));
            Ok(())
        }
        "graphics.smoothing" => upscale::Method::parse(match s.get(key).as_str() { "game" => "off", m => m }).map(graphics::resolve::choose).ok_or("no such way".into()),
        k if k.starts_with("controls.mouse_") => {
            let sideways = number("controls.mouse_sensitivity") as f64 / 100.0;
            let up = s.number("controls.mouse_sensitivity_up_down").map_or(sideways, |n| n as f64 / 100.0);
            let way = |k: &str| if s.on(k) { -1.0 } else { 1.0 };
            crate::mouse::sensitivity([sideways * way("controls.mouse_invert_sideways"), up * way("controls.mouse_invert_up_down")]);
            Ok(())
        }
        "sound.device" | "sound.speakers" => {
            let channels = match s.get("sound.speakers").as_str() {
                "stereo" => Some(2),
                "surround" => Some(8),
                _ => None,
            };
            audio::choose(&s.get("sound.device"), channels).map(|r| r.into_iter().for_each(|t| say!("sound: {t}")))
        }
        "sound.volume" | "sound.mute_behind" => {
            loudness();
            Ok(())
        }
        "system.log_keys" => {
            TELL_KEYS.store(s.on(key), Relaxed);
            Ok(())
        }
        // (Sizes and the processor's layout count from the next start.)
        _ => Ok(()),
    };
    if let Err(e) = r {
        say!("settings: {key}: {e}");
    }
}
/// Changes one, at once and in the file.
pub fn set(key: &str, value: &str) -> Result<(), String> {
    if get().set(key, value)? {
        say!("settings: {key} = {}", get().get(key));
        if key == "display.frame_limit" {
            LIMIT_SET.store(false, Relaxed);
        }
        put(key);
    }
    Ok(())
}
/// Now and then: whether the player has changed the file.
pub fn look() {
    static LAST: std::sync::Mutex<Option<Instant>> = std::sync::Mutex::new(None);
    let Some(s) = SETTINGS.get() else { return };
    {
        let mut l = LAST.lock().unwrap();
        if l.is_some_and(|t| t.elapsed() < Duration::from_millis(500)) {
            return;
        }
        *l = Some(Instant::now());
    }
    let (changed, wrong) = s.look();
    wrong.iter().for_each(|w| say!("settings: {w}"));
    for k in changed {
        say!("settings: {k} = {} (from the file)", s.get(k));
        put(k);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_setting_is_whole() {
        let all = all();
        for s in all {
            assert_eq!(settings::fit(s, s.default).as_deref(), Ok(s.default), "{}", s.key);
            let section = s.key.split('.').next().unwrap();
            assert!(s.key.split('.').count() == 2 && !s.label.is_empty(), "{}", s.key);
            assert!(s.help.ends_with(['.', ')']) || s.help.is_empty() && NOTES.iter().any(|n| n.0 == section), "{}", s.key);
            assert_eq!(all.iter().filter(|o| o.key == s.key).count(), 1, "{}", s.key);
        }
        // (Sections stand together in the file.)
        let sections: Vec<&str> = all.iter().map(|s| s.key.split('.').next().unwrap()).collect();
        let mut seen: Vec<&str> = Vec::new();
        for s in sections {
            assert!(seen.last() == Some(&s) || !seen.contains(&s), "{s} stands in two places");
            seen.push(s);
        }
    }
}
