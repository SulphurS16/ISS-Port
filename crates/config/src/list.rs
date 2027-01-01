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
// (Labels and help are short, without colons and semicolons (the owner, 2026-12-24), and read like any PC game's (the owner, 2026-12-28): the owner's other ports take them over from here. In the player's
// language they come from `words/`.)
static ALL: [Setting; 53] = [
    now("display.window", "Window Mode", Kind::Choice(&["windowed", "borderless", "exclusive"]), "borderless", "Alt+Enter switches between a window and the whole screen."),
    now("display.monitor", "Monitor", Kind::Text, "", "The screen the game is on."),
    now("display.resolution", "Resolution", Kind::Size(&["display"]), "display", "Automatic matches your screen."),
    now("display.refresh_rate", "Refresh Rate", Kind::Number(&["display"], 24, 1000), "display", "How often your screen shows a new picture."),
    now("display.frame_limit", "Frame Rate Limit", Kind::Number(&["display", "none"], 20, 1000), "display", "The highest FPS the game may reach, frames in between included."),
    now("display.v_sync", "V-Sync", Kind::Choice(&["on", "fast", "off"]), "off", "Stops screen tearing. Off reacts fastest."),
    now(
        "display.pictures_between",
        "Frames In Between",
        Kind::Choice(&["off", "auto", "2x", "3x", "4x"]),
        "auto",
        "Extra real frames drawn by the graphics card. Automatic adds them when it has power to spare.",
    ),
    now("display.low_latency", "Low Latency", Kind::Choice(&["off", "on", "reflex", "boost", "antilag"]), "on", "Makes the game react faster to what you press."),
    now("display.hdr", "HDR", Kind::Switch, "on", "Brighter lights and richer colors on an HDR screen."),
    now("display.hdr_brightness", "HDR Brightness", Kind::Number(&["desktop"], 50, 400), "desktop", "The brightness of white in HDR."),
    now("display.overlay", "Performance Overlay", Kind::Choice(&["off", "rate", "all"]), "off", "Shows the FPS and more in the corner."),
    now("graphics.upscaling", "Upscaling", Kind::Choice(&["off", "dlss", "fsr", "xess"]), "off", "Raises the FPS by rendering fewer pixels and filling in the rest. Also smooths edges."),
    now(
        "graphics.upscaling_quality",
        "Upscaling Quality",
        Kind::Choice(&["native", "quality", "balanced", "performance", "ultra_performance"]),
        "quality",
        "Native AA renders at full resolution and looks best. Ultra Performance is fastest.",
    ),
    now("graphics.render_scale", "Render Scale", Kind::Number(&[], 25, 200), "100", "Higher is sharper, lower is faster."),
    later("graphics.texture_detail", "Texture Quality", Kind::Choice(&["reduced", "game"]), "game", "Low uses less VRAM."),
    now("graphics.texture_filtering", "Texture Filtering", Kind::Choice(&["game", "4x", "8x", "16x"]), "game", "Keeps textures sharp at an angle, such as roads."),
    now("graphics.shadows", "Shadow Quality", Kind::Choice(&["low", "game", "high", "highest"]), "game", "How sharp shadows are."),
    now("graphics.shadow_distance", "Shadow Distance", Kind::Number(&[], 50, 300), "100", "How far away shadows are drawn."),
    now("graphics.detail_distance", "Detail Distance", Kind::Number(&[], 50, 300), "100", "How far away objects keep their detail."),
    now("graphics.ray_traced_shadows", "Ray-Traced Shadows", Kind::Choice(&["off", "near", "on"]), "off", "More realistic shadows from the sun. Needs a fast graphics card."),
    now("graphics.ray_traced_occlusion", "Ray-Traced AO", Kind::Switch, "off", "More realistic shading in corners. Needs a fast graphics card."),
    now("graphics.field_of_view", "Field of View", Kind::Number(&[], 60, 110), "70", "How much you see at once."),
    now("graphics.camera_distance", "Camera Distance", Kind::Number(&[], 50, 200), "100", "How far the camera stays behind you."),
    now("graphics.sharpening", "Sharpening", Kind::Number(&[], 0, 100), "0", "Makes the picture crisper."),
    now("graphics.motion_blur", "Motion Blur", Kind::Number(&[], 0, 100), "100", "Blurs fast movement."),
    now("graphics.depth_of_field", "Depth of Field", Kind::Number(&[], 0, 100), "100", "Blurs what is out of focus."),
    now("graphics.bloom", "Bloom", Kind::Number(&[], 0, 150), "100", "A glow around bright lights."),
    now("graphics.lens_flares", "Lens Flares", Kind::Number(&[], 0, 100), "100", "Reflections of bright lights in the lens."),
    now("graphics.vignette", "Vignette", Kind::Number(&[], 0, 100), "100", "Darker corners of the picture."),
    now("graphics.film_grain", "Film Grain", Kind::Number(&[], 0, 100), "100", "Fine noise over the picture."),
    now("controls.mouse_sensitivity", "Mouse Sensitivity", Kind::Number(&[], 1, 500), "100", "How fast the mouse turns the camera."),
    now("controls.mouse_sensitivity_up_down", "Vertical Sensitivity", Kind::Number(&["same"], 1, 500), "same", "How fast the mouse looks up and down."),
    now("controls.mouse_invert_sideways", "Invert Mouse X", Kind::Switch, "off", "Moving the mouse right looks left."),
    now("controls.mouse_invert_up_down", "Invert Mouse Y", Kind::Switch, "off", "Moving the mouse forward looks down."),
    // (The game's own by default: the PS4's controller says 13 of 127, the camera has 0.13 of its own.)
    now("controls.dead_zone_left", "Left Stick Dead Zone", Kind::Number(&[], 0, 50), "10", "How far the stick has to move before the game reacts."),
    now("controls.dead_zone_right", "Right Stick Dead Zone", Kind::Number(&[], 0, 50), "13", "How far the stick has to move before the game reacts."),
    now("sound.volume", "Volume", Kind::Number(&[], 0, 100), "100", "How loud the game is."),
    now("sound.device", "Audio Device", Kind::Text, "", "Where the sound comes out."),
    now("sound.speakers", "Speaker Setup", Kind::Choice(&["auto", "stereo", "surround"]), "auto", "Automatic matches your audio device."),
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
        "The language of voices, subtitles and menus.",
    ),
    now("game.prompts", "Button Prompts", Kind::Choice(&["auto", "keyboard", "xbox", "playstation"]), "auto", "The buttons the game shows. Automatic follows what you play with."),
    now("game.menu_size", "Menu Size", Kind::Number(&[], 70, 100), "100", "The size of the menus."),
    now("game.hud_size", "HUD Size", Kind::Number(&[], 50, 150), "100", "The size of the HUD."),
    now("game.hud_edges", "HUD Edge Distance", Kind::Number(&[], 0, 20), "0", "How far the HUD stays from the edges of the screen."),
    now("game.hud_width", "HUD Width", Kind::Number(&[], 0, 100), "100", "How far the HUD spreads out on an ultrawide screen."),
    now("game.skip_logos", "Skip Intro Logos", Kind::Switch, "off", "Starts at the title screen."),
    now("game.hold_behind", "Pause in Background", Kind::Switch, "off", "Pauses the game while another window is in front."),
    now("saves.folder", "Save Folder", Kind::Text, "", "Where your saves are kept."),
    now("saves.backups", "Backups to Keep", Kind::Number(&["none"], 1, 200), "20", "How many backups to keep."),
    later("system.processor", "Processor Cores", Kind::Choice(&["all", "home", "split"]), "home", "The cores the game runs on."),
    now("system.log_keys", "Log Controls", Kind::Switch, "off", "Writes pressed keys and buttons to the log."),
];
/// These two aren't for players (the owner, 2026-12-28): they stand in the file alone, for whoever looks for a fault.
pub const HIDDEN: [&str; 2] = ["system.processor", "system.log_keys"];

/// The pages the settings stand on, in the game and in the launcher: a page's name, its settings in their order, what it is for. (The owner's order of 2026-12-28, which their other ports take over.
/// `QUALITY_PRESET`: the graphics' quality at one stroke.)
pub struct Page {
    pub name: &'static str,
    pub help: &'static str,
    pub keys: &'static [&'static str],
}
pub const QUALITY_PRESET: &str = "quality";
pub static PAGES: [Page; 7] = [
    Page {
        name: "Display",
        help: "Window, resolution, frame rate and HDR.",
        keys: &[
            "display.window", "display.monitor", "display.resolution", "display.refresh_rate", "display.frame_limit", "display.v_sync", "display.pictures_between", "display.low_latency", "display.hdr",
            "display.hdr_brightness",
        ],
    },
    Page {
        name: "Graphics",
        help: "Upscaling, quality, ray tracing and the camera.",
        keys: &[
            "graphics.upscaling", "graphics.upscaling_quality", "graphics.render_scale", QUALITY_PRESET, "graphics.texture_detail", "graphics.texture_filtering", "graphics.shadows",
            "graphics.shadow_distance", "graphics.detail_distance", "graphics.ray_traced_shadows", "graphics.ray_traced_occlusion", "graphics.field_of_view", "graphics.camera_distance",
        ],
    },
    Page {
        name: "Effects",
        help: "Sharpening, blur, glow and other effects.",
        keys: &["graphics.sharpening", "graphics.motion_blur", "graphics.depth_of_field", "graphics.bloom", "graphics.lens_flares", "graphics.vignette", "graphics.film_grain"],
    },
    Page { name: "Audio", help: "Volume and speakers.", keys: &["sound.volume", "sound.device", "sound.speakers", "sound.mute_behind"] },
    Page {
        name: "Interface",
        help: "HUD, menus, overlay and language.",
        keys: &["game.hud_size", "game.hud_width", "game.hud_edges", "game.menu_size", "display.overlay", "game.language", "game.skip_logos", "game.hold_behind"],
    },
    Page {
        name: "Controls",
        help: "Mouse, controller and button prompts.",
        keys: &["controls.mouse_sensitivity", "controls.mouse_sensitivity_up_down", "controls.mouse_invert_sideways", "controls.mouse_invert_up_down", "controls.dead_zone_left", "controls.dead_zone_right", "game.prompts"],
    },
    Page { name: "Saves", help: "Save folder, backups and PS4 saves.", keys: &["saves.folder", "saves.backups"] },
];
/// Keys and buttons have a page of their own, which isn't a list of settings: in front of the last.
pub const BINDINGS: (&str, &str) = ("Key Bindings", "Every key, mouse button and controller button.");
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

/// What an upscaler's quality draws of the picture, each way. (The makers' own ratios.)
pub fn ratio(quality: &str) -> f64 {
    match quality {
        "quality" => 1.0 / 1.5,
        "balanced" => 1.0 / 1.724,
        "performance" => 1.0 / 2.0,
        "ultra_performance" => 1.0 / 3.0,
        _ => 1.0,
    }
}
/// How large the scene is drawn, over the picture's size each way: by the upscaler's quality, or without one by the render scale.
pub fn scene(s: &Settings) -> f64 {
    match s.get("graphics.upscaling").as_str() {
        "off" => s.number("graphics.render_scale").unwrap_or(100) as f64 / 100.0,
        _ => ratio(&s.get("graphics.upscaling_quality")),
    }
}

/// The settings in this file, with what was wrong in it.
pub fn open(file: &Path) -> (Settings, Vec<String>) {
    renamed(file);
    Settings::open(all(), "inFAMOUS Second Son's PC settings. Changes apply at once.", &NOTES, file)
}
/// What a file from before 2026-12-28 calls otherwise: the anti-aliasing that is an upscaler now, with its quality in the render scale, and the frames in between by how many there are.
fn renamed(file: &Path) {
    let Ok(text) = std::fs::read_to_string(file) else { return };
    let of = |k: &str| text.lines().filter_map(|l| l.split_once('=')).find(|x| x.0.trim() == k).map(|x| x.1.trim().to_string());
    let Some(smoothing) = of("smoothing").filter(|_| of("upscaling").is_none()) else { return };
    let quality = match of("render_scale").and_then(|n| n.parse::<i32>().ok()).unwrap_or(100) {
        ..=41 => "ultra_performance",
        42..=53 => "performance",
        54..=62 => "balanced",
        63..=85 => "quality",
        _ => "native",
    };
    let upscales = smoothing != "game";
    let line = |l: &str| -> String {
        match l.split_once('=').map(|(k, v)| (k.trim(), v.trim())) {
            Some(("smoothing", _)) if upscales => format!("upscaling = {smoothing}\nupscaling_quality = {quality}"),
            Some(("smoothing", _)) => "upscaling = off".into(),
            Some(("render_scale", _)) if upscales => "render_scale = 100".into(),
            Some(("pictures_between", n @ ("1" | "2" | "3"))) => format!("pictures_between = {}x", n.parse::<u32>().unwrap_or(1) + 1),
            _ => l.into(),
        }
    };
    let new: Vec<String> = text.lines().map(line).collect();
    let _ = files::replace(file, (new.join("\n") + "\n").as_bytes());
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
        for s in ALL.iter().filter(|s| s.key != "game.folder" && !HIDDEN.contains(&s.key)) {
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
        assert!(t.contains("The highest FPS the game may reach") && t.contains("frame_limit = display\n"), "{t}");
        std::fs::remove_file(&f).unwrap();
    }
    #[test]
    fn a_smaller_scene_has_whole_pairs_of_points() {
        let size = |n: u32, q: &str| (n as f64 * ratio(q) / 2.0).round() as u32 * 2;
        assert_eq!((size(2560, "quality"), size(1440, "quality")), (1706, 960));
        assert_eq!((size(3840, "performance"), size(2160, "performance")), (1920, 1080));
        assert_eq!(size(2560, "native"), 2560);
    }
    /// The file of a player from before: what was chosen goes on as it was.
    #[test]
    fn an_older_file_is_understood() {
        let f = std::env::temp_dir().join(format!("iss-older-{}.ini", std::process::id()));
        let had = |t: &str| {
            std::fs::write(&f, t).unwrap();
            let (s, wrong) = open(&f);
            assert!(wrong.is_empty(), "{wrong:?}");
            ["graphics.upscaling", "graphics.upscaling_quality", "graphics.render_scale", "display.pictures_between"].map(|k| s.get(k))
        };
        assert_eq!(had("[display]\npictures_between = 2\n[graphics]\nrender_scale = 58\nsmoothing = dlss\n"), ["dlss", "balanced", "100", "3x"]);
        assert_eq!(had("[graphics]\nrender_scale = 150\nsmoothing = game\n"), ["off", "quality", "150", "auto"]);
        assert_eq!(had("[graphics]\nupscaling = fsr\nrender_scale = 80\n"), ["fsr", "quality", "80", "auto"]);
        std::fs::remove_file(&f).unwrap();
    }
}
