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
// (Labels and help are short, without colons and semicolons (the owner, 2026-12-24), and called as the same settings of the owner's First Light port are (2026-12-26);
// in the player's language they come from `words/`.)
static ALL: [Setting; 49] = [
    now("display.window", "Window Mode", Kind::Choice(&["windowed", "borderless", "exclusive"]), "borderless", "Alt+Enter switches between a window and the whole screen."),
    now("display.monitor", "Monitor", Kind::Text, "", "The screen the game is on."),
    now("display.resolution", "Resolution", Kind::Size(&["display"]), "display", "The size of the picture."),
    now("display.refresh_rate", "Refresh Rate", Kind::Number(&["display"], 24, 1000), "display", "The screen's rate in fullscreen."),
    now("display.frame_limit", "Frame Rate Limit", Kind::Number(&["display", "none"], 20, 1000), "display", "The most frames per second."),
    now("display.v_sync", "V-Sync", Kind::Choice(&["on", "fast", "off"]), "on", "Stops tearing. Off has the least delay."),
    now("display.hdr_brightness", "HDR Brightness", Kind::Number(&["desktop"], 50, 400), "desktop", "How bright white is in HDR."),
    now("display.low_latency", "Low Latency", Kind::Choice(&["off", "on", "reflex", "boost", "antilag"]), "on", "Starts each frame as late as possible for faster response."),
    now("display.pictures_between", "Frames In Between", Kind::Choice(&["off", "auto", "1", "2", "3"]), "auto", "Draws more frames for smoother motion when the card has time."),
    now("display.overlay", "Performance Overlay", Kind::Choice(&["off", "rate", "all"]), "off", "Shows the frame rate and more in the corner."),
    now("graphics.render_scale", "Render Scale", Kind::Number(&[], 25, 200), "100", "Lower is faster. Higher is smoother."),
    now("graphics.field_of_view", "Field of View", Kind::Number(&[], 60, 110), "70", "How much you see at once."),
    now("graphics.camera_distance", "Camera Distance", Kind::Number(&[], 50, 200), "100", "How far the camera stays behind you."),
    now("graphics.smoothing", "Anti-Aliasing", Kind::Choice(&["game", "dlss", "fsr", "xess"]), "game", "Smooths edges. DLSS, FSR and XeSS also upscale at a lower Render Scale."),
    now("graphics.sharpening", "Sharpening", Kind::Number(&[], 0, 100), "0", "Makes the picture crisper."),
    now("graphics.texture_filtering", "Texture Filtering", Kind::Choice(&["game", "4x", "8x", "16x"]), "game", "Keeps textures sharp at an angle."),
    later("graphics.texture_detail", "Texture Quality", Kind::Choice(&["reduced", "game"]), "game", "Low needs less graphics memory."),
    now("graphics.shadows", "Shadow Quality", Kind::Choice(&["low", "game", "high", "highest"]), "game", "How sharp shadows are."),
    now("graphics.shadow_distance", "Shadow Distance", Kind::Number(&[], 50, 300), "100", "How far shadows reach."),
    now("graphics.ray_traced_shadows", "Ray-Traced Shadows", Kind::Choice(&["off", "near", "on"]), "off", "Truer shadows of the sun."),
    now("graphics.ray_traced_occlusion", "Ray-Traced AO", Kind::Switch, "off", "Truer shading in corners."),
    now("graphics.detail_distance", "Detail Distance", Kind::Number(&[], 50, 300), "100", "How far away models keep their detail."),
    now("graphics.motion_blur", "Motion Blur", Kind::Number(&[], 0, 100), "100", "Blurs fast movement."),
    now("graphics.depth_of_field", "Depth of Field", Kind::Number(&[], 0, 100), "100", "Blurs what is out of focus."),
    now("graphics.bloom", "Bloom", Kind::Number(&[], 0, 150), "100", "A glow around bright lights."),
    now("graphics.lens_flares", "Lens Flares", Kind::Number(&[], 0, 100), "100", "Reflections of bright lights in the lens."),
    now("graphics.vignette", "Vignette", Kind::Number(&[], 0, 100), "100", "Darker corners of the picture."),
    now("graphics.film_grain", "Film Grain", Kind::Number(&[], 0, 100), "100", "Fine noise over the picture."),
    now("controls.mouse_sensitivity", "Mouse Sensitivity", Kind::Number(&[], 1, 500), "100", "How fast the mouse turns the camera."),
    now("controls.mouse_sensitivity_up_down", "Vertical Sensitivity", Kind::Number(&["same"], 1, 500), "same", "How fast the mouse turns the camera up and down."),
    now("controls.mouse_invert_sideways", "Invert Mouse X", Kind::Switch, "off", "Moving the mouse right looks left."),
    now("controls.mouse_invert_up_down", "Invert Mouse Y", Kind::Switch, "off", "Moving the mouse forward looks down."),
    now("sound.device", "Audio Device", Kind::Text, "", "The device that plays the sound."),
    now("sound.speakers", "Speaker Setup", Kind::Choice(&["auto", "stereo", "surround"]), "auto", "Automatic follows the audio device."),
    now("sound.volume", "Volume", Kind::Number(&[], 0, 100), "100", "How loud the game is."),
    now("sound.mute_behind", "Mute in Background", Kind::Switch, "on", "Mutes the game while another window is in front."),
    later("game.folder", "Game Folder", Kind::Text, "", "The folder that holds the game and its update."),
    later(
        "game.language",
        "Language",
        Kind::Choice(&[
            // (Whatever a release of the game may have. Those the player's copy hasn't got aren't offered.)
            "auto", "english", "british", "french", "quebecois", "german", "italian", "spanish", "latino", "portuguese", "brazilian", "dutch", "danish", "finnish", "norwegian", "swedish",
            "polish", "russian", "turkish", "japanese", "korean", "chinese", "chinese_s",
        ]),
        "auto",
        "The language of voices and texts.",
    ),
    now("game.prompts", "Button Prompts", Kind::Choice(&["auto", "keyboard", "xbox", "playstation"]), "auto", "The buttons the game shows. Automatic follows the last device used."),
    now("game.menu_size", "Menu Size", Kind::Number(&[], 70, 100), "100", "The size of the menus."),
    now("game.hud_size", "HUD Size", Kind::Number(&[], 50, 150), "100", "The size of the HUD."),
    now("game.hud_edges", "HUD Edge Distance", Kind::Number(&[], 0, 20), "0", "How far the HUD stays from the screen's edges."),
    now("game.hud_width", "HUD Width", Kind::Number(&[], 0, 100), "100", "Where the HUD sits on wide screens."),
    now("game.skip_logos", "Skip Intro Logos", Kind::Switch, "off", "Starts at the title screen."),
    now("game.hold_behind", "Pause in Background", Kind::Switch, "off", "Pauses the game while another window is in front."),
    now("saves.folder", "Save Folder", Kind::Text, "", "Where saves are kept."),
    now("saves.backups", "Save Backups", Kind::Number(&["none"], 1, 200), "20", "How many backups to keep."),
    later("system.processor", "Processor Cores", Kind::Choice(&["all", "home", "split"]), "home", "The cores the game runs on."),
    now("system.log_keys", "Log Controls", Kind::Switch, "off", "Writes pressed keys and buttons to the log."),
];

/// The pages the settings stand on, in the game and in the launcher: a page's name, its settings in their order, what it is for. (As the owner's First Light port has
/// them, by way of their Bloodborne port. `QUALITY_PRESET`: the graphics' quality at one stroke.)
pub struct Page {
    pub name: &'static str,
    pub help: &'static str,
    pub keys: &'static [&'static str],
}
pub const QUALITY_PRESET: &str = "quality";
pub static PAGES: [Page; 7] = [
    Page {
        name: "Display",
        help: "Frame rate, resolution, screen and window.",
        keys: &[
            "display.frame_limit", "display.v_sync", "display.low_latency", "display.pictures_between", "display.resolution", "display.window", "display.monitor", "display.refresh_rate", "display.overlay",
        ],
    },
    Page {
        name: "Graphics",
        help: "Quality, ray tracing and the camera.",
        keys: &[
            QUALITY_PRESET, "graphics.texture_filtering", "graphics.texture_detail", "graphics.shadows", "graphics.shadow_distance", "graphics.detail_distance", "graphics.ray_traced_occlusion",
            "graphics.ray_traced_shadows", "graphics.field_of_view", "graphics.camera_distance",
        ],
    },
    Page {
        name: "Image",
        help: "Anti-aliasing, upscaling, HUD and menus.",
        keys: &["graphics.smoothing", "graphics.render_scale", "graphics.sharpening", "display.hdr_brightness", "game.hud_size", "game.hud_edges", "game.hud_width", "game.menu_size"],
    },
    Page {
        name: "Effects",
        help: "Blur, glow and other effects.",
        keys: &["graphics.motion_blur", "graphics.depth_of_field", "graphics.bloom", "graphics.lens_flares", "graphics.vignette", "graphics.film_grain"],
    },
    Page {
        name: "Controls",
        help: "Mouse, button prompts, keys and buttons.",
        keys: &["controls.mouse_sensitivity", "controls.mouse_sensitivity_up_down", "controls.mouse_invert_sideways", "controls.mouse_invert_up_down", "game.prompts"],
    },
    Page {
        name: "General",
        help: "Sound, language and more.",
        // (The last two are this port's alone.)
        keys: &[
            "sound.speakers", "sound.device", "sound.volume", "sound.mute_behind", "game.hold_behind", "game.skip_logos", "game.language", "system.processor", "system.log_keys",
        ],
    },
    Page { name: "Saves", help: "Save folder, backups and PS4 saves.", keys: &["saves.folder", "saves.backups"] },
];
pub fn page(name: &str) -> &'static Page {
    PAGES.iter().find(|p| p.name == name).expect("one of the pages")
}

/// What stands at the beginning of a section.
const NOTES: [(&str, &str); 2] = [
    (
        "keys",
        "Keyboard and mouse. Names such as W, Space, F1, Mouse1 or WheelUp, also after Shift+, Ctrl+ or Alt+, separated by commas.",
    ),
    (
        "controller",
        "Controller, by the places of an Xbox controller's buttons. A, B, X, Y, LB, RB, LT, RT, LS, RS, Up, Down, Left, Right, Start, Back, Guide, Share,
Touchpad, Paddle1 to Paddle4.",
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

/// A render scale's share. (The makers' own ratios for 77, 67, 58 and 33.)
pub fn scale(percent: i32) -> f64 {
    match percent {
        77 => 1.0 / 1.3,
        67 => 1.0 / 1.5,
        58 => 1.0 / 1.724,
        33 => 1.0 / 3.0,
        n => n as f64 / 100.0,
    }
}

/// The settings in this file, with what was wrong in it.
pub fn open(file: &Path) -> (Settings, Vec<String>) {
    Settings::open(all(), "inFAMOUS Second Son's PC settings. Changes apply at once.", &NOTES, file)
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
            assert!(s.key.split('.').count() == 2 && !s.label.is_empty() && s.help.ends_with('.'), "{}", s.key);
            assert_eq!(all.iter().filter(|o| o.key == s.key).count(), 1, "{}", s.key);
        }
        // (Each stands on one page, but for the game's folder, which the launcher asks for, and the controls, which have pages of their own.)
        for s in ALL.iter().filter(|s| s.key != "game.folder") {
            assert_eq!(PAGES.iter().flat_map(|p| p.keys).filter(|k| **k == s.key).count(), 1, "{}", s.key);
        }
        assert!(PAGES.iter().flat_map(|p| p.keys).all(|k| *k == QUALITY_PRESET || ALL.iter().any(|s| s.key == *k)));
        // (Sections stand together in the file.)
        let sections: Vec<&str> = all.iter().map(|s| s.key.split('.').next().unwrap()).collect();
        let mut seen: Vec<&str> = Vec::new();
        for s in sections {
            assert!(seen.last() == Some(&s) || !seen.contains(&s), "{s} stands in two places");
            seen.push(s);
        }
    }
    /// The file the player finds: short remarks, none with a colon or a semicolon.
    #[test]
    fn the_file_is_plain() {
        let f = std::env::temp_dir().join(format!("iss-list-{}.ini", std::process::id()));
        let _ = std::fs::remove_file(&f);
        open(&f).0.keep().unwrap();
        let t = std::fs::read_to_string(&f).unwrap();
        for l in t.lines() {
            assert!(!l.contains([':', ';']), "{l}");
        }
        assert!(t.contains("The most frames per second.") && t.contains("frame_limit = display\n"), "{t}");
        std::fs::remove_file(&f).unwrap();
    }
    #[test]
    fn a_smaller_scene_has_whole_pairs_of_points() {
        let size = |n: u32, p: i32| (n as f64 * scale(p) / 2.0).round() as u32 * 2;
        assert_eq!((size(2560, 67), size(1440, 67)), (1706, 960));
        assert_eq!((size(3840, 50), size(2160, 50)), (1920, 1080));
        assert_eq!(size(2560, 100), 2560);
    }
}
