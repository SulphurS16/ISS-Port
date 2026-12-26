//! How the settings stand on a page: the values a setting offers, what they are called, and its row. The same on the pages in the game and in the launcher; what is
//! known of the device just now each of the two says itself (`Here`).

use crate::list::QUALITY;
use crate::texts::{fill, say};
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
    match (s.key, value) {
        ("display.resolution", "display") => match (here.own_size().map(|[w, h]| format!("{w} x {h}")), here.framed()) {
            (Some(t), false) => fill("Display ({})", &[&t]),
            (Some(t), true) => format!("{} ({t})", say("Automatic")),
            (None, _) => say("Automatic").into(),
        },
        ("display.resolution", v) => v.replace('x', " x "),
        ("display.frame_limit", "display") => match here.rate() {
            0 => say("Automatic").into(),
            n => fill("Display ({})", &[&(n as f64 / 1e3).round().to_string()]),
        },
        ("display.frame_limit", "none") => say("Unlimited").into(),
        ("display.window", "exclusive") => say("Fullscreen").into(),
        ("display.v_sync", "fast") => say("Fast").into(),
        ("display.overlay", "rate") => "FPS".into(),
        ("display.overlay", "all") => say("Full").into(),
        ("game.prompts", "keyboard") => say("Keyboard & Mouse").into(),
        ("game.prompts", "xbox") => "Xbox".into(),
        ("game.prompts", "playstation") => "PlayStation".into(),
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
        ("game.language", "russian") => "Русский".into(),
        ("game.language", "spanish") => "Español".into(),
        ("game.language", "swedish") => "Svenska".into(),
        ("game.language", "turkish") => "Türkçe".into(),
        ("game.language", "quebecois") => "Français (Canada)".into(),
        ("game.language", "brazilian") => "Português (Brasil)".into(),
        ("game.language", "latino") => "Español (Latinoamérica)".into(),
        ("game.language", "japanese") => "日本語".into(),
        ("game.language", "korean") => "한국어".into(),
        ("game.language", "chinese") => "繁體中文".into(),
        ("game.language", "chinese_s") => "简体中文".into(),
        ("system.processor", "all") => say("All Cores").into(),
        ("system.processor", "home") => say("One Half").into(),
        ("system.processor", "split") => say("Both Halves").into(),
        // (As the console has it.)
        ("graphics.smoothing" | "graphics.texture_filtering" | "graphics.texture_detail" | "graphics.shadows", "game") => "PS4".into(),
        ("graphics.texture_detail", "reduced") => say("Low").into(),
        ("graphics.texture_filtering", v) => v.into(),
        ("graphics.shadows", "highest") => say("Max").into(),
        ("graphics.ray_traced_shadows", "on") => say("Everywhere").into(),
        ("display.low_latency", "reflex") => "NVIDIA Reflex".into(),
        ("display.low_latency", "boost") => "Reflex + Boost".into(),
        ("display.low_latency", "antilag") => "AMD Anti-Lag 2".into(),
        ("graphics.smoothing", "dlss") => "NVIDIA DLSS".into(),
        ("graphics.smoothing", "fsr") => "AMD FSR".into(),
        ("graphics.smoothing", "xess") => "Intel XeSS".into(),
        // (The makers' own steps by their names.)
        ("graphics.render_scale", "33") => fill("{} % (Ultra Performance)", &["33"]),
        ("graphics.render_scale", "50") => fill("{} % (Performance)", &["50"]),
        ("graphics.render_scale", "58") => fill("{} % (Balanced)", &["58"]),
        ("graphics.render_scale", "67") => fill("{} % (Quality)", &["67"]),
        ("graphics.render_scale", "77") => fill("{} % (Ultra Quality)", &["77"]),
        ("graphics.render_scale", "100") => fill("{} % (Native)", &["100"]),
        ("sound.device" | "display.monitor" | "saves.folder", "") => say("Default").into(),
        ("sound.device" | "display.monitor" | "saves.folder", v) => v.into(),
        ("display.refresh_rate", "display") => say("Same as Desktop").into(),
        // (Beside a bar there is no room for more.)
        ("display.hdr_brightness", "desktop") => say("Automatic").into(),
        ("display.refresh_rate", v) => format!("{v} Hz"),
        // (In degrees; not all of the game's letters have the sign for them.)
        ("graphics.field_of_view", v) => v.into(),
        (_, "same") => say("Same").into(),
        (_, "none") => say("Off").into(),
        (_, "auto") => say("Automatic").into(),
        (_, v) if is_bar(s) => format!("{v} %"),
        (_, v) => {
            let mut c = v.chars();
            say(&c.next().map_or(String::new(), |f| f.to_uppercase().chain(c).collect::<String>())).into()
        }
    }
}
/// The values for a list alone, where there are no bars (the launcher): of a number the steps a player would want, and the one it is.
pub fn listed(s: &Setting, now: &str, here: &dyn Here) -> Vec<String> {
    let Kind::Number(words, from, to) = s.kind else { return offered(s, now, here) };
    if !is_bar(s) {
        return offered(s, now, here);
    }
    let mut l: Vec<i32> = match s.key {
        "graphics.render_scale" => vec![25, 33, 50, 58, 67, 77, 100, 125, 150, 200],
        _ => {
            let step = match to - from {
                0..=20 => 1,
                21..=60 => 5,
                61..=150 => 10,
                _ => 25,
            };
            (from..=to).filter(|n| n % step == 0 || *n == from).collect()
        }
    };
    l.extend(now.parse::<i32>().ok());
    l.sort_unstable();
    l.dedup();
    words.iter().map(|w| w.to_string()).chain(l.iter().map(i32::to_string)).collect()
}
/// A number the page shows as a bar.
pub fn is_bar(s: &Setting) -> bool {
    matches!(s.kind, Kind::Number(..)) && !["display.frame_limit", "display.refresh_rate", "saves.backups"].contains(&s.key)
}
/// A setting as a row, as it is now.
pub fn row(s: &Setting, now: String, here: &dyn Here) -> Row {
    // (Beside a bar there is room for the number alone: what the makers call a step stands with the help.)
    let name = if is_bar(s) { called(s, &now, here) } else { String::new() };
    let what = match s.kind {
        Kind::Checked(_) => What::Keys(if now.is_empty() { "-".into() } else { crate::caps::of(s.key, &now) }),
        Kind::Number(_, from, to) if is_bar(s) => {
            let full = now.parse::<i32>().map_or(0.0, |n| (n - from) as f32 / (to - from) as f32);
            What::Bar { full, text: name.split(" (").next().unwrap_or_default().into() }
        }
        _ => {
            let l = offered(s, &now, here);
            let at = l.iter().position(|v| *v == now).unwrap_or(0);
            What::Choice { text: called(s, &now, here), before: at > 0, after: at + 1 < l.len() }
        }
    };
    let help = say(s.help);
    let more = if s.next_start { say("Takes effect at the next start.") } else if name.contains(" (") { &name } else { "" };
    let help = if more.is_empty() { help.to_string() } else { format!("{help}\n\n{more}") };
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

/// What the graphics' quality at one stroke is called, which stands for several settings: the one it is now, if one.
pub const QUALITY_LABEL: &str = "Quality Preset";
pub const QUALITY_HELP: &str = "Sets filtering, shadows and detail together.";
pub fn quality_called(at: Option<usize>) -> &'static str {
    match at.map(|i| QUALITY[i].0) {
        Some("low") => say("Low"),
        Some("game") => "PS4",
        Some("high") => say("High"),
        Some(_) => say("Max"),
        None => say("Custom"),
    }
}
/// Its row.
pub fn quality_row(settings: &Settings) -> Row {
    let now = crate::list::quality(settings);
    let what = What::Choice { text: quality_called(now).into(), before: now.is_none_or(|i| i > 0), after: now.is_none_or(|i| i + 1 < QUALITY.len()) };
    Row::new(crate::list::QUALITY_PRESET, say(QUALITY_LABEL), say(QUALITY_HELP), what)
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
    fn a_list_has_steps_where_the_pages_have_a_bar() {
        assert_eq!(listed(&about("sound.volume"), "55", &Nothing), ["0", "10", "20", "30", "40", "50", "55", "60", "70", "80", "90", "100"]);
        assert_eq!(listed(&about("graphics.field_of_view"), "70", &Nothing).len(), 11);
        assert_eq!(listed(&about("display.hdr_brightness"), "desktop", &Nothing)[..3], ["desktop", "50", "75"]);
        assert_eq!(listed(&about("display.v_sync"), "on", &Nothing), ["on", "fast", "off"]);
    }
    #[test]
    fn values_have_names() {
        let called = |k: &str, v: &str| called(&about(k), v, &Nothing);
        assert_eq!((called("graphics.render_scale", "67"), called("graphics.render_scale", "70")), ("67 % (Quality)".into(), "70 %".into()));
        assert_eq!((called("graphics.shadows", "game"), called("display.pictures_between", "2")), ("PS4".into(), "2".into()));
        assert_eq!(called("display.frame_limit", "144"), "144");
        assert_eq!(called("display.v_sync", "off"), "Off");
        assert_eq!(called("display.resolution", "2560x1440"), "2560 x 1440");
        assert_eq!(pulled(&about("sound.volume"), 0.5).as_deref(), Some("50"));
    }
}
