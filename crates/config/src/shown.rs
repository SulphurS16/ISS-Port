//! How the settings read on a page: the values a setting offers, what they are called, and its row. The same on the pages in the game and in the launcher; what is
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
    /// Whether a setting can be this here: an upscaler that this card or this copy of the port hasn't, a language the player's copy hasn't, rays without a card for them can't.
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
    /// Whether the screen is set to HDR (None: not known).
    fn hdr(&self) -> Option<bool> {
        None
    }
}

/// Why a setting does nothing as things are: it is greyed out then, and says so. None: it counts. (The owner's wish, 2026-12-28.)
pub fn idle(key: &str, all: &Settings, here: &dyn Here) -> Option<&'static str> {
    let upscales = all.get("graphics.upscaling") != "off";
    let wide = || {
        let size = all.size("display.resolution").or(here.own_size());
        size.is_none_or(|[w, h]| w as f32 / h.max(1) as f32 > 1.8)
    };
    match key {
        "display.monitor" if here.screens().len() == 1 => Some("You have only one screen."),
        "display.refresh_rate" if all.get("display.window") != "exclusive" => Some("Only used in Fullscreen."),
        "display.hdr" if here.hdr() == Some(false) => Some("Turn on HDR in your system's display settings first."),
        "display.hdr_brightness" if here.hdr() == Some(false) || !all.on("display.hdr") => Some("Only used with HDR."),
        "graphics.upscaling_quality" if !upscales => Some("Only used with Upscaling."),
        "graphics.render_scale" if upscales => Some("Only used without Upscaling."),
        k if is_ray(k) && !here.can(k, "on") => Some("This graphics card has no ray tracing."),
        "game.hud_width" if !wide() => Some("Only used on an ultrawide screen."),
        "sound.mute_behind" if all.on("game.hold_behind") => Some("The game already pauses in the background."),
        _ => None,
    }
}

/// The rates offered as a limit.
const RATES: [i32; 7] = [30, 60, 90, 120, 144, 165, 240];

/// The numbers offered for a setting where a page shows them in a list (the pages in the game have a bar for these).
fn steps(key: &str) -> &'static [i32] {
    match key {
        "graphics.render_scale" => &[50, 60, 70, 80, 90, 100, 125, 150, 200],
        "graphics.field_of_view" => &[60, 65, 70, 75, 80, 85, 90, 95, 100, 105, 110],
        "graphics.camera_distance" => &[50, 60, 70, 80, 90, 100, 110, 120, 130, 140, 150, 175, 200],
        "graphics.shadow_distance" | "graphics.detail_distance" => &[50, 75, 100, 150, 200, 250, 300],
        "graphics.bloom" => &[0, 25, 50, 75, 100, 125, 150],
        "graphics.sharpening" | "sound.volume" => &[0, 10, 20, 30, 40, 50, 60, 70, 80, 90, 100],
        "controls.mouse_sensitivity" | "controls.mouse_sensitivity_up_down" => &[10, 20, 30, 40, 50, 60, 70, 80, 90, 100, 110, 120, 130, 140, 150, 175, 200, 250, 300, 400, 500],
        "controls.dead_zone_left" => &[0, 5, 10, 15, 20, 25, 30, 40, 50],
        "controls.dead_zone_right" => &[0, 5, 10, 13, 15, 20, 25, 30, 40, 50],
        "game.menu_size" => &[70, 80, 90, 100],
        "game.hud_size" => &[50, 60, 70, 80, 90, 100, 110, 120, 130, 140, 150],
        "game.hud_edges" => &[0, 2, 4, 6, 8, 10, 15, 20],
        "saves.backups" => &[5, 10, 20, 50, 100],
        "display.hdr_brightness" => &[75, 100, 125, 150, 200, 250, 300, 400],
        _ => &[0, 25, 50, 75, 100],
    }
}

/// The values a page offers for a setting, in their order: the player's own always among them. (None: a text.)
pub fn offered(s: &Setting, now: &str, here: &dyn Here) -> Vec<String> {
    let words = |l: &[&str]| l.iter().map(|w| w.to_string()).collect::<Vec<_>>();
    let mut l: Vec<String> = match (s.kind, s.key) {
        (Kind::Switch | Kind::Choice(_), k) if is_ray(k) && !here.can(k, "on") => words(&["off"]),
        (Kind::Switch, _) => words(&["off", "on"]),
        (Kind::Choice(l), key) => words(l).into_iter().filter(|v| v == now || here.can(key, v)).collect(),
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
        // (The numbers first, as the owner's other ports have them.)
        (Kind::Number(..), "display.frame_limit") => RATES.iter().map(|n| n.to_string()).chain(words(&["display", "none"])).collect(),
        (Kind::Number(w, ..), k) => words(w).into_iter().chain(steps(k).iter().map(|n| n.to_string())).collect(),
        (Kind::Text, "saves.folder") => std::iter::once(String::new()).chain(crate::keeping::systems().map(|p| p.display().to_string())).collect(),
        (Kind::Text, "display.monitor") => std::iter::once(String::new()).chain(here.screens()).collect(),
        (Kind::Text, "sound.device") => std::iter::once(String::new()).chain(here.sounds()).collect(),
        _ => return Vec::new(),
    };
    if !l.iter().any(|v| v == now) {
        // (Among numbers and sizes at its place, else last.)
        let size = |v: &str| v.split('x').filter_map(|n| n.parse::<u64>().ok()).product::<u64>();
        let number = now.split('x').all(|n| n.parse::<u64>().is_ok());
        let is_number = |v: &String| v.split('x').all(|n| n.parse::<u64>().is_ok());
        let behind = l.iter().rposition(is_number).map_or(l.len(), |i| i + 1);
        let at = if number { l.iter().position(|v| is_number(v) && size(v) > size(now)).unwrap_or(behind) } else { l.len() };
        l.insert(at, now.into());
    }
    l
}
/// The name of a size's shape where it is wider than most screens.
fn shape(w: u32, h: u32) -> &'static str {
    match w as f32 / h.max(1) as f32 {
        r if r > 3.2 => "{} (Super Ultrawide)",
        r if r > 2.2 => "{} (Ultrawide)",
        _ => "{}",
    }
}
fn is_ray(key: &str) -> bool {
    key.starts_with("graphics.ray_traced")
}
/// What a value is called on the page.
pub fn called(s: &Setting, value: &str, here: &dyn Here) -> String {
    let words = |t: &str| say(t).to_string();
    let share = |v: &str| fill("{} %", &[v]);
    match (s.key, value) {
        // (By the screen, or by the window in its frame.)
        ("display.resolution", "display") => here.own_size().map_or(words("Automatic"), |[w, h]| fill("Automatic ({})", &[&format!("{w} x {h}")])),
        ("display.resolution", v) => {
            let mut n = v.split('x').filter_map(|n| n.parse().ok());
            let (w, h) = (n.next().unwrap_or(0), n.next().unwrap_or(1));
            fill(shape(w, h), &[&format!("{w} x {h}")])
        }
        ("display.frame_limit", "display") => match here.rate() {
            0 => words("Match Screen"),
            n => fill("Match Screen ({})", &[&format!("{}", (n as f64 / 1e3).round())]),
        },
        ("display.frame_limit", "none") => words("Unlimited"),
        ("display.frame_limit", v) if RATES.iter().any(|r| r.to_string() == v) => v.into(),
        ("display.frame_limit", v) => fill("{} (Custom)", &[v]),
        ("display.window", "exclusive") => words("Fullscreen"),
        ("display.low_latency", "reflex") => "NVIDIA Reflex".into(),
        ("display.low_latency", "boost") => "Reflex + Boost".into(),
        ("display.low_latency", "antilag") => "AMD Anti-Lag 2".into(),
        ("display.overlay", "rate") => words("FPS Only"),
        ("display.overlay", "all") => words("Detailed"),
        ("display.pictures_between", v @ ("2x" | "3x" | "4x")) => v.into(),
        ("display.monitor" | "sound.device", "") | ("display.refresh_rate", "display") => words("Automatic"),
        ("display.hdr_brightness", "desktop") => words("Match Desktop"),
        ("display.hdr_brightness", v) => format!("{v} nits"),
        ("display.refresh_rate", v) => format!("{v} Hz"),
        ("graphics.upscaling", "dlss") => "NVIDIA DLSS".into(),
        ("graphics.upscaling", "fsr") => "AMD FSR".into(),
        ("graphics.upscaling", "xess") => "Intel XeSS".into(),
        ("graphics.upscaling_quality", "native") => words("Native AA"),
        ("graphics.upscaling_quality", "ultra_performance") => words("Ultra Performance"),
        ("graphics.texture_filtering" | "graphics.texture_detail" | "graphics.shadows", "game") => words("Original (PS4)"),
        ("graphics.texture_filtering", v) => v.into(),
        ("graphics.texture_detail", "reduced") => words("Low"),
        ("graphics.shadows", "highest") => words("Max"),
        ("graphics.ray_traced_shadows", "on") => words("Everywhere"),
        // (In degrees. Not all of the game's letters have the sign for them.)
        ("graphics.field_of_view", "70") => fill("{} (Original)", &[value]),
        ("graphics.field_of_view", v) => v.into(),
        ("graphics.render_scale", v) => match v {
            "200" => fill("{} % (Supersampling)", &[v]),
            "100" => fill("{} % (Native)", &[v]),
            _ => share(v),
        },
        ("graphics.shadow_distance" | "graphics.detail_distance" | "graphics.camera_distance", "100") | ("controls.dead_zone_left", "10") | ("controls.dead_zone_right", "13") => fill("{} % (Original)", &[value]),
        ("controls.dead_zone_left" | "controls.dead_zone_right", "0") => words("Off"),
        ("graphics.sharpening" | "graphics.motion_blur" | "graphics.depth_of_field" | "graphics.bloom" | "graphics.lens_flares" | "graphics.vignette" | "graphics.film_grain", "0") => words("Off"),
        ("game.hud_width", "0") => words("Centered"),
        ("game.hud_width", "100") => words("Full Width"),
        ("game.prompts", "keyboard") => words("Keyboard & Mouse"),
        ("game.prompts", "xbox") => "Xbox".into(),
        ("game.prompts", "playstation") => "PlayStation".into(),
        // (Each in its own words.)
        ("game.language", l) if crate::texts::called(l).is_some() => crate::texts::called(l).unwrap_or_default().into(),
        ("saves.folder", "") => words("Default"),
        ("saves.folder", v) if crate::keeping::systems().is_some_and(|p| p.display().to_string() == v) => words("Saved Games Folder"),
        ("saves.folder", v) => v.into(),
        ("saves.backups", "none") => words("Off"),
        ("saves.backups", v) => v.into(),
        (_, "auto") => words("Automatic"),
        (_, "same") => words("Same as Above"),
        (_, v) if matches!(s.kind, Kind::Number(..)) => share(v),
        (_, v) if matches!(s.kind, Kind::Switch | Kind::Choice(_)) => {
            let mut c = v.chars();
            words(&c.next().map_or(String::new(), |f| f.to_uppercase().chain(c).collect::<String>()))
        }
        (_, v) => v.into(),
    }
}
/// A number the pages in the game show as a bar.
pub fn is_bar(s: &Setting) -> bool {
    matches!(s.kind, Kind::Number(..)) && !["display.frame_limit", "display.refresh_rate", "display.hdr_brightness", "saves.backups", "graphics.render_scale", "controls.dead_zone_left", "controls.dead_zone_right"].contains(&s.key)
}
/// What a setting does, in the player's language; with that it needs a restart, or why it can't be used here.
pub fn help(s: &Setting, here: &dyn Here) -> String {
    if is_ray(s.key) && !here.can(s.key, "on") {
        return say("This graphics card has no ray tracing.").into();
    }
    if s.next_start { format!("{} {}", say(s.help), say("Needs a game restart.")) } else { say(s.help).into() }
}
/// A setting as a row, as it is now; `all`: with all others, by which it may do nothing (`idle`).
pub fn row(s: &Setting, now: String, all: &Settings, here: &dyn Here) -> Row {
    let what = match s.kind {
        Kind::Checked(_) => What::Keys(if now.is_empty() { "-".into() } else { crate::caps::of(s.key, &now) }),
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
    Row { off: idle(s.key, all, here).map(|why| say(why).to_string()), ..Row::new(s.key, say(s.label), &help(s, here), what) }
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
            l.get(if at >= l.len() as i32 { 0 } else { at.max(0) as usize }).cloned().unwrap_or(now)
        }
    }
}
/// A bar pulled to so full.
pub fn pulled(s: &Setting, full: f32) -> Option<String> {
    let Kind::Number(_, from, to) = s.kind else { return None };
    Some((from + ((to - from) as f32 * full).round() as i32).to_string())
}

/// The row of the graphics' quality at one stroke (`list::QUALITY_PRESET`), which stands for several settings: what it is called, and what it is for.
pub const QUALITY_LABEL: (&str, &str) = ("Quality Preset", "Sets textures, shadows and detail together.");
/// What the steps of `QUALITY` are called, in their order.
pub fn quality_names() -> [String; 4] {
    ["Low", "Original (PS4)", "High", "Max"].map(|n| say(n).to_string())
}
pub fn quality_row(settings: &Settings) -> Row {
    let now = crate::list::quality(settings);
    let text = now.map_or_else(|| say("Custom").to_string(), |i| quality_names()[i].clone());
    let what = What::Choice { text, before: now.is_none_or(|i| i > 0), after: now.is_none_or(|i| i + 1 < QUALITY.len()) };
    Row::new(crate::list::QUALITY_PRESET, say(QUALITY_LABEL.0), say(QUALITY_LABEL.1), what)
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
    /// A card that can none of it.
    struct Plain;
    impl Here for Plain {
        fn can(&self, key: &str, value: &str) -> bool {
            !is_ray(key) && !["reflex", "boost", "antilag", "dlss", "fsr", "xess"].contains(&value)
        }
    }
    fn about(key: &str) -> Setting {
        *crate::list::all().iter().find(|s| s.key == key).unwrap()
    }
    #[test]
    fn a_value_of_the_players_own_stands_among_the_others() {
        let l = offered(&about("display.frame_limit"), "100", &Nothing);
        assert_eq!(l, ["30", "60", "90", "100", "120", "144", "165", "240", "display", "none"]);
        assert_eq!(offered(&about("display.frame_limit"), "300", &Nothing)[7..], ["300", "display", "none"]);
        let l = offered(&about("display.resolution"), "2048x1152", &Nothing);
        assert_eq!(l.iter().position(|v| v == "2048x1152"), Some(6), "{l:?}");
        assert_eq!(offered(&about("display.v_sync"), "on", &Nothing), ["on", "fast", "off"]);
        assert_eq!(offered(&about("graphics.detail_distance"), "70", &Nothing)[..3], ["50", "70", "75"]);
        assert_eq!(offered(&about("sound.device"), "An amplifier", &Nothing), ["", "An amplifier"]);
        assert_eq!(turned(&about("display.v_sync"), "off".into(), 1, &Nothing), "on");
        assert_eq!(turned(&about("graphics.sharpening"), "50".into(), -3, &Nothing), "47");
        assert_eq!(turned(&about("graphics.render_scale"), "100".into(), -1, &Nothing), "90");
        // (In steps, with the game's own among them: a bar beside it leaves no room for their names in most languages.)
        assert_eq!([1, -1].map(|by| turned(&about("controls.dead_zone_right"), "13".into(), by, &Nothing)), ["15", "10"]);
    }
    #[test]
    fn what_the_card_cant_do_isnt_offered() {
        assert_eq!(offered(&about("graphics.upscaling"), "off", &Plain), ["off"]);
        assert_eq!(offered(&about("graphics.upscaling"), "fsr", &Plain), ["off", "fsr"]);
        assert_eq!(offered(&about("graphics.ray_traced_shadows"), "off", &Plain), ["off"]);
        assert_eq!(offered(&about("display.low_latency"), "on", &Plain), ["off", "on"]);
        assert_eq!(offered(&about("graphics.upscaling"), "off", &Nothing), ["off", "dlss", "fsr", "xess"]);
    }
    #[test]
    fn what_does_nothing_now_says_why() {
        let f = std::env::temp_dir().join(format!("iss-idle-{}.ini", std::process::id()));
        let _ = std::fs::remove_file(&f);
        let s = crate::list::open(&f).0;
        let idle = |k: &str| idle(k, &s, &Nothing);
        assert_eq!([idle("display.refresh_rate"), idle("graphics.upscaling_quality"), idle("graphics.render_scale")], [Some("Only used in Fullscreen."), Some("Only used with Upscaling."), None]);
        for (k, v) in [("display.window", "exclusive"), ("graphics.upscaling", "fsr"), ("display.hdr", "off"), ("display.resolution", "2560x1440"), ("game.hold_behind", "on")] {
            s.set(k, v).unwrap();
        }
        assert_eq!([idle("display.refresh_rate"), idle("graphics.upscaling_quality"), idle("graphics.render_scale")], [None, None, Some("Only used without Upscaling.")]);
        assert!([idle("display.hdr_brightness"), idle("game.hud_width"), idle("sound.mute_behind")].iter().all(|w| w.is_some()) && idle("display.hdr").is_none());
        let row = row(&about("graphics.render_scale"), "100".into(), &s, &Nothing);
        assert_eq!(row.off.as_deref(), Some("Only used without Upscaling."));
        let _ = std::fs::remove_file(&f);
    }
    #[test]
    fn values_have_names() {
        let called = |k: &str, v: &str| called(&about(k), v, &Nothing);
        assert_eq!([called("graphics.render_scale", "100"), called("graphics.render_scale", "90")], ["100 % (Native)", "90 %"]);
        assert_eq!([called("display.frame_limit", "144"), called("display.frame_limit", "157"), called("display.frame_limit", "none")], ["144", "157 (Custom)", "Unlimited"]);
        assert_eq!([called("display.v_sync", "off"), called("graphics.bloom", "0"), called("graphics.bloom", "50")], ["Off", "Off", "50 %"]);
        assert_eq!([called("display.hdr_brightness", "desktop"), called("display.hdr_brightness", "150")], ["Match Desktop", "150 nits"]);
        assert_eq!([called("display.resolution", "2560x1440"), called("display.resolution", "3440x1440"), called("display.resolution", "5120x1440")], ["2560 x 1440", "3440 x 1440 (Ultrawide)", "5120 x 1440 (Super Ultrawide)"]);
        assert_eq!([called("game.prompts", "auto"), called("game.hud_width", "0"), called("sound.device", ""), called("saves.backups", "none")], ["Automatic", "Centered", "Automatic", "Off"]);
        assert_eq!([called("graphics.upscaling_quality", "balanced"), called("graphics.shadows", "game"), called("display.frame_limit", "display"), called("display.pictures_between", "2x")], ["Balanced", "Original (PS4)", "Match Screen", "2x"]);
        assert_eq!(pulled(&about("sound.volume"), 0.5).as_deref(), Some("50"));
    }
    /// The owner's wish (2026-12-24): short, and no colon or semicolon.
    #[test]
    fn every_value_offered_can_be_and_reads_plainly() {
        for s in crate::list::all() {
            for v in offered(s, s.default, &Nothing) {
                assert!(settings::fit(s, &v).is_ok(), "{} = {v}", s.key);
                let c = called(s, &v, &Nothing);
                assert!(!c.is_empty() && !(s.key != "saves.folder" && c.contains([':', ';'])) && c.chars().count() <= 40 || s.key == "saves.folder", "{} = {v} is called {c}", s.key);
            }
        }
    }
}
