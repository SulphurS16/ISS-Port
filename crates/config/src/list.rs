//! The port's settings: which there are, what they do and what they may be. They lie in `settings.ini` in the player's folder and may be changed there while the
//! game runs; the game's own options stay where they are, in the game. (Putting them into use is the game's program's: `crates/iss/src/settings.rs`.)

use settings::{Kind, Setting, Settings};
use std::path::Path;

const fn now(key: &'static str, label: &'static str, kind: Kind, default: &'static str, help: &'static str) -> Setting {
    Setting { key, label, help, kind, default, next_start: false }
}
const fn later(key: &'static str, label: &'static str, kind: Kind, default: &'static str, help: &'static str) -> Setting {
    Setting { next_start: true, ..now(key, label, kind, default, help) }
}
static ALL: [Setting; 49] = [
    now(
        "display.window",
        "Window",
        Kind::Choice(&["borderless", "windowed", "exclusive"]),
        "borderless",
        "Borderless: over the whole screen, and quick to leave. Windowed: in a frame. Exclusive: the screen is the game's alone and set to the size and rate chosen here. (Alt+Enter and F11 change between a window and the whole screen.)",
    ),
    now("display.monitor", "Monitor", Kind::Text, "", "Which screen the game is on: the system's main one (nothing here), or one by its name or a part of it. The log lists them."),
    now("display.resolution", "Resolution", Kind::Size(&["display"]), "display", "How large the picture is: as large as the screen (display), or any size and shape."),
    now(
        "display.refresh_rate",
        "Refresh rate",
        Kind::Number(&["display"], 24, 1000),
        "display",
        "How often the screen shows a new picture while it is the game's alone (exclusive): as on the desktop (display), or the nearest it can to a number.",
    ),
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
        "display.hdr_brightness",
        "HDR brightness",
        Kind::Number(&["desktop"], 50, 400),
        "desktop",
        "How bright the picture is on a screen set to HDR: white as the system has it there (desktop), or in percent of the PS4's, which had it at about 100 nits.",
    ),
    now(
        "display.low_latency",
        "Low latency",
        Kind::Switch,
        "on",
        "The game reads your controls as late as it can: no picture stands in line for the screen (V-Sync) or for the graphics card longer than it has to.",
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
        "In the picture's upper left corner: pictures a second (rate), or besides the slowest hundredth of them and what the graphics card and the processor do (all).",
    ),
    now(
        "graphics.render_scale",
        "Render scale",
        Kind::Number(&[], 25, 200),
        "100",
        "How large the scene is drawn, in percent of the resolution. Less is faster; DLSS, FSR or XeSS bring it back to the full size. The menus keep their size.",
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
    later(
        "graphics.texture_detail",
        "Texture detail",
        Kind::Choice(&["reduced", "game"]),
        "game",
        "How fine the pictures on surfaces are: as on the PS4, or the large ones half as fine each way. Reduced needs less of the graphics card's memory.",
    ),
    now(
        "graphics.shadows",
        "Shadow detail",
        Kind::Choice(&["low", "game", "high", "highest"]),
        "game",
        "How fine shadows are: half as fine as on the PS4, as there, with maps twice as fine, or four times as fine for the sun's.",
    ),
    now("graphics.shadow_distance", "Shadow distance", Kind::Number(&[], 50, 300), "100", "How far off the sun's shadows are drawn, in percent of the game's own distance."),
    now(
        "graphics.ray_traced_shadows",
        "Ray-traced sun shadows",
        Kind::Choice(&["off", "near", "on"]),
        "off",
        "What the sun sees, worked out with rays: sharp near what throws a shadow and softer farther from it. Near: as far as you see such things well. On: at any distance. Much more work for the graphics card, which has to have ray tracing.",
    ),
    now(
        "graphics.ray_traced_occlusion",
        "Ray-traced ambient occlusion",
        Kind::Switch,
        "off",
        "How much light corners, cracks and the ground under things get, worked out with rays: more exact than the game's own way, and much more work for the graphics card, which has to have ray tracing.",
    ),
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
    later("game.folder", "Your copy of the game", Kind::Text, "", "The folder it lies in, a whole path: the one with CUSA00004 in it, and with its update if that has a folder of its own. The launcher asks for it."),
    later(
        "game.language",
        "Language",
        Kind::Choice(&[
            "auto", "english", "british", "danish", "dutch", "finnish", "french", "german", "italian", "norwegian", "polish", "portuguese", "russian", "spanish", "swedish", "turkish",
        ]),
        "auto",
        "The language of voices and texts. Auto: the system's, if the game has it, else English. Where the game has no voices in a language they are English.",
    ),
    now(
        "game.prompts",
        "Button prompts",
        Kind::Choice(&["auto", "keyboard", "xbox", "playstation"]),
        "auto",
        "Which buttons the game's texts show. Auto: those of what you have in hand, changing as you change it, with your own keys. Or always the same.",
    ),
    now("game.menu_size", "Menu size", Kind::Number(&[], 70, 100), "100", "How large the game's menus and the pages of PC Settings are, in percent."),
    now("game.hud_size", "HUD size", Kind::Number(&[], 50, 150), "100", "How large the HUD is, in percent: health, map, tasks. The reticle keeps its size, the menus have their own."),
    now("game.hud_edges", "HUD distance from the edges", Kind::Number(&[], 0, 20), "0", "How far the HUD stays away from the screen's edges, in percent of the picture's height, besides the game's own margin."),
    now(
        "game.hud_width",
        "HUD width on wide screens",
        Kind::Number(&[], 0, 100),
        "100",
        "On screens wider than 16:9, how far out the HUD lies: 0 is as on a 16:9 screen, 100 at the screen's own edges.",
    ),
    now("game.skip_logos", "Skip the logos", Kind::Switch, "off", "The makers' logo before the title is left out."),
    now("game.hold_behind", "Pause in the background", Kind::Switch, "off", "The game stands still while another program is in front."),
    now("saves.folder", "Folder", Kind::Text, "", "Where the saves lie: beside this file (nothing here), or a whole path. Those there are go along if the new folder has none."),
    now("saves.backups", "Backups kept", Kind::Number(&["none"], 1, 200), "20", "All saves are copied into saves-backups by themselves, at a start and while playing; so many of these copies are kept."),
    later(
        "system.processor",
        "Processor layout",
        Kind::Choice(&["all", "home", "split"]),
        "home",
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
WheelDown. Shift+, Ctrl+ or Alt+ before one: only with that key held. In menus these are fixed: Enter and Space
confirm, Escape and Backspace go back, the arrow keys go about, Q and E turn the pages, F1 is triangle; the mouse points, its left button
confirms and its right one goes back.",
    ),
    (
        "controller",
        "The same for a controller's buttons, by their places on an Xbox controller: A, B, X, Y, LB, RB, LT, RT, LS, RS (the sticks pressed), Up, Down, Left, Right,
Start, Back, Guide, Share, Touchpad, Paddle1 to Paddle4.",
    ),
];
/// All of them: those above, and a control's keys and buttons each (`controls::CONTROLS`).
pub fn all() -> &'static [Setting] {
    let one = |section: &str, c: &crate::controls::Control, fits: fn(&str) -> Result<String, String>, default| Setting {
        key: format!("{section}.{}", c.name).leak(),
        ..now("", c.label, Kind::Checked(fits), default, c.help)
    };
    let keys = crate::controls::CONTROLS.iter().map(|c| one("keys", c, keys::fit, c.keys));
    let buttons = crate::controls::CONTROLS.iter().filter(|c| !c.pad.is_empty()).map(|c| one("controller", c, keys::fit_pad, c.pad));
    ALL.iter().copied().chain(keys).chain(buttons).collect::<Vec<_>>().leak()
}

/// The graphics' quality at one stroke: a name, and what the settings that make it up are then. The first is for modest PCs, the second as on the PS4.
pub const QUALITY: [(&str, [(&str, &str); 4]); 4] = [
    ("low", [("graphics.texture_filtering", "game"), ("graphics.shadows", "low"), ("graphics.shadow_distance", "60"), ("graphics.detail_distance", "70")]),
    ("game", [("graphics.texture_filtering", "game"), ("graphics.shadows", "game"), ("graphics.shadow_distance", "100"), ("graphics.detail_distance", "100")]),
    ("high", [("graphics.texture_filtering", "16x"), ("graphics.shadows", "high"), ("graphics.shadow_distance", "100"), ("graphics.detail_distance", "100")]),
    ("highest", [("graphics.texture_filtering", "16x"), ("graphics.shadows", "highest"), ("graphics.shadow_distance", "200"), ("graphics.detail_distance", "200")]),
];
/// Which of them the settings are now, if one.
pub fn quality(s: &Settings) -> Option<usize> {
    QUALITY.iter().position(|q| q.1.iter().all(|(k, v)| s.get(k) == *v))
}

/// A render scale's share. (The makers' own ratios for 67, 58 and 33.)
pub fn scale(percent: i32) -> f64 {
    match percent {
        67 => 1.0 / 1.5,
        58 => 1.0 / 1.724,
        33 => 1.0 / 3.0,
        n => n as f64 / 100.0,
    }
}

/// The settings in this file, with what was wrong in it.
pub fn open(file: &Path) -> (Settings, Vec<String>) {
    Settings::open(all(), "inFAMOUS Second Son: the port's settings. They may be changed here while the game runs.", &NOTES, file)
}
/// What isn't a matter of taste: a reset leaves these as they are.
pub const KEPT: [&str; 3] = ["game.folder", "game.language", "saves.folder"];
/// Puts all of them back to what they come with, but for those.
pub fn reset(s: &Settings) -> Result<Vec<&'static str>, String> {
    let keys: Vec<&str> = s.list().iter().map(|x| x.key).filter(|k| !KEPT.contains(k)).collect();
    s.reset(&keys)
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
    #[test]
    fn a_smaller_scene_has_whole_pairs_of_points() {
        let size = |n: u32, p: i32| (n as f64 * scale(p) / 2.0).round() as u32 * 2;
        assert_eq!((size(2560, 67), size(1440, 67)), (1706, 960));
        assert_eq!((size(3840, 50), size(2160, 50)), (1920, 1080));
        assert_eq!(size(2560, 100), 2560);
    }
}
