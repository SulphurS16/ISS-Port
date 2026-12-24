//! How the settings stand on a page: the values a setting offers, what they are called, and its row. The same on the pages in the game and in the launcher; what is
//! known of the device just now each of the two says itself (`Here`).

use crate::list::QUALITY;
use crate::texts::{help, say};
use pages::{Row, What};
use settings::{Kind, Setting, Settings};

/// What is known of the device.
pub trait Here {
    /// The sizes and rates the screen can be set to, and the screens' names.
    fn sizes(&self) -> Vec<[u32; 2]> {
        Vec::new()
    }
    fn rates(&self) -> Vec<u32> {
        Vec::new()
    }
    fn screens(&self) -> Vec<String> {
        Vec::new()
    }
    fn sounds(&self) -> Vec<String> {
        Vec::new()
    }
    /// Whether a choice can be had here (an upscaler that this card or this copy of the port hasn't can't).
    fn can(&self, _key: &str, _value: &str) -> bool {
        true
    }
    /// How large the picture is where the player leaves it to the port, and whether that goes by a window in a frame.
    fn own_size(&self) -> Option<[u32; 2]> {
        None
    }
    fn framed(&self) -> bool {
        false
    }
    /// Pictures a second of the screen, in thousandths (0: not known).
    fn rate(&self) -> u32 {
        0
    }
}

/// The values the page offers for a setting that may be many things, in their order: the player's own always among them.
pub fn offered(s: &Setting, now: &str, here: &dyn Here) -> Vec<String> {
    let words = |l: &[&str]| l.iter().map(|w| w.to_string()).collect::<Vec<_>>();
    let mut l: Vec<String> = match (s.kind, s.key) {
        (Kind::Switch, _) => words(&["off", "on"]),
        (Kind::Choice(l), key) => words(l).into_iter().filter(|v| v == now || here.can(key, v)).collect(),
        (Kind::Number(w, ..), "display.frame_limit") => words(w).into_iter().chain([30, 60, 90, 120, 144, 165, 240].map(|n| n.to_string())).collect(),
        (Kind::Size(w), _) => {
            // (What the screen can show, but for the smallest, and the usual ones: a picture may be larger than its screen, or of another shape.)
            const SIZES: [[u32; 2]; 14] = [
                [1280, 720], [1280, 800], [1600, 900], [1920, 1080], [1920, 1200], [2560, 1080], [2560, 1440], [2560, 1600], [3440, 1440], [3840, 1080], [3840, 1600], [3840, 2160], [5120, 1440], [5120, 2160],
            ];
            let mut l: Vec<[u32; 2]> = here.sizes().into_iter().filter(|s| s[0] >= 1280 && s[1] >= 720 && s[0] % 2 == 0 && s[1] % 2 == 0).chain(SIZES).collect();
            l.sort_by_key(|s| (s[0] * s[1], s[0]));
            l.dedup();
            words(w).into_iter().chain(l.iter().map(|[w, h]| format!("{w}x{h}"))).collect()
        }
        (Kind::Number(w, ..), "display.refresh_rate") => words(w).into_iter().chain(here.rates().iter().map(|n| n.to_string())).collect(),
        (Kind::Text, "saves.folder") => std::iter::once(String::new()).chain(crate::keeping::systems().map(|p| p.display().to_string())).collect(),
        (Kind::Number(w, ..), "saves.backups") => words(w).into_iter().chain([5, 10, 20, 50, 100].map(|n| n.to_string())).collect(),
        (Kind::Text, "display.monitor") => std::iter::once(String::new()).chain(here.screens()).collect(),
        (Kind::Text, "sound.device") => std::iter::once(String::new()).chain(here.sounds()).collect(),
        _ => Vec::new(),
    };
    if !l.iter().any(|v| v == now) {
        // (Among numbers and sizes at its place, else last.)
        let size = |v: &str| v.split('x').filter_map(|n| n.parse::<u64>().ok()).product::<u64>();
        let at = l.iter().position(|v| size(v) > size(now) && size(now) > 1).unwrap_or(l.len());
        l.insert(at, now.into());
    }
    l
}
/// What a value is called on the page.
pub fn called(s: &Setting, value: &str, here: &dyn Here) -> String {
    let own = say("The screen's");
    match (s.key, value) {
        ("display.resolution", "display") => {
            let own = if here.framed() { say("The window's") } else { own };
            here.own_size().map_or(own.into(), |[w, h]| format!("{own} ({w} x {h})"))
        }
        ("display.resolution", v) => v.replace('x', " x "),
        ("display.frame_limit", "display") => match here.rate() {
            0 => own.into(),
            n => format!("{own} ({})", (n as f64 / 1e3).round()),
        },
        ("display.v_sync", "fast") => say("Fast").into(),
        ("display.overlay", "rate") => "FPS".into(),
        ("display.overlay", "all") => say("Everything").into(),
        ("display.pictures_between", "1") => say("One").into(),
        ("display.pictures_between", "2") => say("Two").into(),
        ("display.pictures_between", "3") => say("Three").into(),
        ("game.prompts", "keyboard") => say("Keyboard and mouse").into(),
        ("game.prompts", "xbox") => "Xbox".into(),
        // (Each in its own words.)
        ("game.language", "english") => "English (US)".into(),
        ("game.language", "british") => "English (UK)".into(),
        ("game.language", "danish") => "Dansk".into(),
        ("game.language", "dutch") => "Nederlands".into(),
        ("game.language", "finnish") => "Suomi".into(),
        ("game.language", "french") => "Français".into(),
        ("game.language", "german") => "Deutsch".into(),
        ("game.language", "italian") => "Italiano".into(),
        ("game.language", "norwegian") => "Norsk".into(),
        ("game.language", "polish") => "Polski".into(),
        ("game.language", "portuguese") => "Português".into(),
        ("game.language", "russian") => "Русский (Russian)".into(),
        ("game.language", "spanish") => "Español".into(),
        ("game.language", "swedish") => "Svenska".into(),
        ("game.language", "turkish") => "Türkçe".into(),
        ("system.processor", "all") => say("All cores").into(),
        ("system.processor", "home") => say("One half").into(),
        ("system.processor", "split") => say("Both halves, apart").into(),
        ("game.prompts", "playstation") => "PlayStation".into(),
        ("graphics.smoothing" | "graphics.texture_filtering" | "graphics.texture_detail" | "graphics.shadows", "game") => say("The game's own").into(),
        ("graphics.texture_filtering", v) => v.into(),
        ("graphics.shadows", "highest") => say("Highest").into(),
        ("graphics.ray_traced_shadows", "on") => say("Everywhere").into(),
        ("graphics.smoothing", "dlss") => "NVIDIA DLSS".into(),
        ("graphics.smoothing", "fsr") => "AMD FSR".into(),
        ("graphics.smoothing", "xess") => "Intel XeSS".into(),
        ("sound.device", "") => say("The system's choice").into(),
        ("display.monitor", "") => say("The main one").into(),
        ("saves.folder", "") => say("The port's").into(),
        ("saves.folder", v) if crate::keeping::systems().is_some_and(|p| p.display().to_string() == v) => say("The system's folder for saves").into(),
        ("saves.folder", v) => v.into(),
        ("saves.backups", v) if v != "none" => v.into(),
        ("display.refresh_rate", "display") | ("display.hdr_brightness", "desktop") => say("As on the desktop").into(),
        ("display.refresh_rate", v) => format!("{v} Hz"),
        ("graphics.field_of_view", v) => format!("{v}\u{b0}"),
        (_, "same") => say("As sideways").into(),
        (_, "none") => say("None").into(),
        (_, v) if is_bar(s) => format!("{v} %"),
        (_, v) => {
            let mut c = v.chars();
            say(&c.next().map_or(String::new(), |f| f.to_uppercase().chain(c).collect::<String>())).into()
        }
    }
}
/// A number the page shows as a bar.
pub fn is_bar(s: &Setting) -> bool {
    matches!(s.kind, Kind::Number(..)) && !["display.frame_limit", "display.refresh_rate", "saves.backups"].contains(&s.key)
}
/// A setting as a row, as it is now.
pub fn row(s: &Setting, now: String, here: &dyn Here) -> Row {
    let what = match s.kind {
        Kind::Checked(_) => What::Keys(if now.is_empty() { "-".into() } else { now }),
        Kind::Number(_, from, to) if is_bar(s) => {
            let full = now.parse::<i32>().map_or(0.0, |n| (n - from) as f32 / (to - from) as f32);
            What::Bar { full, text: called(s, &now, here) }
        }
        _ => {
            let l = offered(s, &now, here);
            let at = l.iter().position(|v| *v == now).unwrap_or(0);
            What::Choice { text: called(s, &now, here), before: at > 0, after: at + 1 < l.len() }
        }
    };
    let help = help(s.key).unwrap_or(say(s.help));
    let help = if s.next_start { format!("{help}\n\n{}", say("Takes effect at the next start.")) } else { help.to_string() };
    Row::new(s.key, say(s.label), &help, what)
}
/// The value so many further than now (at the end the first one again, if only one step is asked for and there is no more).
pub fn turned(s: &Setting, now: String, by: i32, here: &dyn Here) -> String {
    match s.kind {
        Kind::Number(words, from, to) if is_bar(s) => match now.parse::<i32>() {
            Ok(n) if n == from && by < 0 && !words.is_empty() => words[0].into(),
            Ok(n) => (n + by).clamp(from, to).to_string(),
            Err(_) if by > 0 => from.to_string(),
            Err(_) => now,
        },
        _ => {
            let l = offered(s, &now, here);
            let at = l.iter().position(|v| *v == now).unwrap_or(0) as i32 + by;
            l[if at >= l.len() as i32 { 0 } else { at.max(0) as usize }].clone()
        }
    }
}
/// A bar pulled to so full.
pub fn pulled(s: &Setting, full: f32) -> Option<String> {
    let Kind::Number(_, from, to) = s.kind else { return None };
    Some((from + ((to - from) as f32 * full).round() as i32).to_string())
}

/// The row of the graphics' quality at one stroke, which stands for several settings.
pub const AT_ONE_STROKE: &str = "quality";
pub fn quality_row(settings: &Settings) -> Row {
    let now = crate::list::quality(settings);
    let text = match now.map(|i| QUALITY[i].0) {
        Some("low") => "Low",
        Some("game") => "As on the PS4",
        Some("high") => "High",
        Some(_) => "Highest",
        None => "Custom",
    };
    let what = What::Choice { text: say(text).into(), before: now.is_none_or(|i| i > 0), after: now.is_none_or(|i| i + 1 < QUALITY.len()) };
    Row::new(AT_ONE_STROKE, say("Quality"), say("Sets texture filtering, shadows and detail distance at one stroke: for a modest PC, as on the PS4, or beyond it. Each can be changed on its own, too."), what)
}
/// So many steps further (none by those names now: from the one as on the PS4 on), or back to that one: the settings and what they are to be.
pub fn quality_turned(settings: &Settings, by: Option<i32>) -> [(&'static str, &'static str); 4] {
    QUALITY[match (by, crate::list::quality(settings)) {
        (Some(by), Some(i)) => (i as i32 + by).clamp(0, QUALITY.len() as i32 - 1) as usize,
        (Some(by), None) if by > 0 => 2,
        (Some(_), None) => 0,
        (None, _) => 1,
    }]
    .1
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Nothing;
    impl Here for Nothing {}
    fn about(key: &str) -> Setting {
        *crate::list::all().iter().find(|s| s.key == key).unwrap()
    }
    #[test]
    fn a_value_of_the_players_own_stands_among_the_others() {
        let l = offered(&about("display.frame_limit"), "100", &Nothing);
        assert_eq!(l, ["display", "none", "30", "60", "90", "100", "120", "144", "165", "240"]);
        let l = offered(&about("display.resolution"), "2048x1152", &Nothing);
        assert_eq!(l.iter().position(|v| v == "2048x1152"), Some(6), "{l:?}");
        assert_eq!(offered(&about("display.v_sync"), "on", &Nothing), ["on", "fast", "off"]);
        assert_eq!(turned(&about("display.v_sync"), "off".into(), 1, &Nothing), "on");
        assert_eq!(turned(&about("graphics.render_scale"), "100".into(), -3, &Nothing), "97");
    }
    #[test]
    fn values_have_names() {
        let called = |k: &str, v: &str| called(&about(k), v, &Nothing);
        assert_eq!(called("graphics.render_scale", "67"), "67 %");
        assert_eq!(called("display.frame_limit", "144"), "144");
        assert_eq!(called("display.v_sync", "off"), "Off");
        assert_eq!(called("display.resolution", "2560x1440"), "2560 x 1440");
        assert_eq!(pulled(&about("sound.volume"), 0.5).as_deref(), Some("50"));
    }
}
