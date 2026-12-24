//! The port's own words on its pages and in its launcher, in the languages the game's texts come in.
//!
//! Whoever writes something writes it in English and passes it through `say`; what has no entry stays English. (The settings' file has its own notes, in English.)
//! `words/en.txt` has every text, a line each (`\n`: a new line in it); the other files have the same lines in their languages.

use std::collections::HashMap;
use std::sync::OnceLock;

/// The languages, by the engine's names for them, and their texts. (Spanish is that of Latin America, Portuguese that of Brazil.)
pub const LANGUAGES: [(&str, &str); 14] = [
    ("english", include_str!("words/en.txt")),
    ("french", include_str!("words/fr.txt")),
    ("spanish", include_str!("words/es.txt")),
    ("portuguese", include_str!("words/pt.txt")),
    ("german", include_str!("words/de.txt")),
    ("italian", include_str!("words/it.txt")),
    ("dutch", include_str!("words/nl.txt")),
    ("polish", include_str!("words/pl.txt")),
    ("russian", include_str!("words/ru.txt")),
    ("danish", include_str!("words/da.txt")),
    ("norwegian", include_str!("words/no.txt")),
    ("swedish", include_str!("words/sv.txt")),
    ("finnish", include_str!("words/fi.txt")),
    ("turkish", include_str!("words/tr.txt")),
];
/// Which of them has this name.
pub fn number(name: &str) -> Option<usize> {
    LANGUAGES.iter().position(|l| l.0 == name)
}
/// A language's lines.
fn lines(of: usize) -> &'static [String] {
    static ALL: [OnceLock<Vec<String>>; LANGUAGES.len()] = [const { OnceLock::new() }; LANGUAGES.len()];
    ALL[of].get_or_init(|| LANGUAGES[of].1.lines().map(|l| l.replace("\\n", "\n")).collect())
}
/// Which line an English text is.
fn line(english: &str) -> Option<usize> {
    static AT: OnceLock<HashMap<&'static str, usize>> = OnceLock::new();
    AT.get_or_init(|| lines(0).iter().enumerate().map(|(i, l)| (l.as_str(), i)).collect()).get(english).copied()
}

/// Which language the player reads: whoever knows says so.
static LANGUAGE: OnceLock<fn() -> usize> = OnceLock::new();
fn language() -> usize {
    LANGUAGE.get().map_or(0, |f| f()).min(LANGUAGES.len() - 1)
}
/// (Its number in `LANGUAGES`.)
pub fn read_in(which: fn() -> usize) {
    let _ = LANGUAGE.set(which);
}
/// A text of the port's in the player's language.
pub fn say(english: &str) -> &str {
    match language() {
        0 => english,
        l => line(english).and_then(|n| lines(l).get(n)).map_or(english, |t| t),
    }
}
/// The same with something put in for each `{}`, one after the other.
pub fn fill(english: &str, with: &[&str]) -> String {
    let mut parts = say(english).split("{}");
    let mut out = parts.next().unwrap_or_default().to_string();
    for (i, p) in parts.enumerate() {
        out += with.get(i).copied().unwrap_or_default();
        out += p;
    }
    out
}
/// In capitals, as the player's language has them. (Turkish has an i with its dot and one without.)
pub fn upper(text: &str) -> String {
    if LANGUAGES[language()].0 == "turkish" { text.replace('i', "\u{130}").to_uppercase() } else { text.to_uppercase() }
}
/// What a setting does, for beside the list.
pub fn help(key: &str) -> Option<&'static str> {
    HELP.iter().find(|h| h.0 == key).map(|h| say(h.1))
}

const HELP: [(&str, &str); 49] = [
    ("display.hdr_brightness", "How bright the picture is on a screen set to HDR.\n\nAs on the desktop: white is as bright as everywhere else on this screen.\n\n100 %: as on the PS4, where it was made for a dark room."),
    ("display.low_latency", "The game reads your controls as late as it can: no picture stands in line for the screen (V-Sync) or for the graphics card longer than it has to."),
    ("game.folder", "The folder your copy of the game lies in."),
    ("display.window", "Borderless: over the whole screen, and quick to leave.\n\nWindowed: in a frame.\n\nExclusive: the screen is the game's alone, with the resolution and refresh rate chosen here.\n\nAlt+Enter and F11 change between a window and the whole screen."),
    ("display.monitor", "Which screen the game is on."),
    ("display.refresh_rate", "How often the screen shows a new picture. Only in exclusive fullscreen; otherwise it stays as on the desktop."),
    ("display.resolution", "The size of the picture. The screen's own is the sharpest."),
    ("display.frame_limit", "The most pictures a second. The game keeps its speed at any number.\n\nThe screen's: as many as it can show. None: as many as this PC can make."),
    ("display.v_sync", "On: the picture never tears.\n\nFast: no tearing either, and less delay, if this PC makes more pictures than the screen can show.\n\nOff: the least delay, but the picture can tear."),
    ("display.pictures_between", "Draws up to three more pictures between two of the game's frames, for smoother movement.\n\nAuto: as many as the graphics card has time for."),
    ("graphics.render_scale", "How large the scene is drawn. Less is faster, more is sharper. DLSS, FSR and XeSS bring a smaller scene back to the full size. The menus are always sharp."),
    ("display.overlay", "Shows in the upper left corner how many pictures a second there are.\n\nEverything: also the slowest hundredth of them, and how busy the graphics card and the processor are."),
    ("graphics.field_of_view", "How wide you see while playing, in degrees from side to side on a 16:9 screen. A wider screen sees more at its sides.\n\n70 is the game's own."),
    ("graphics.camera_distance", "How far the camera stays away while playing. 100 is the game's own distance."),
    ("graphics.smoothing", "What smooths edges: the game's own way, NVIDIA DLSS (GeForce RTX cards), AMD FSR or Intel XeSS (all cards). The last three also bring a smaller scene back to the full size."),
    ("graphics.sharpening", "Brings out fine detail."),
    ("graphics.texture_filtering", "How sharp the ground and walls stay where you see them at a slant (anisotropic filtering). It costs little on most graphics cards."),
    ("graphics.texture_detail", "How fine the pictures on surfaces are: as on the PS4, or the large ones half as fine. Reduced is for graphics cards with little memory."),
    ("graphics.shadows", "How fine shadows are: half as fine as on the PS4, as there, twice as fine, or four times as fine for the sun's."),
    ("graphics.shadow_distance", "How far off the sun's shadows are drawn. 100 is as on the PS4."),
    ("graphics.ray_traced_shadows", "What the sun sees, worked out with rays: shadows are sharp close to what throws them and softer farther off. Much more work for the graphics card.\n\nNear: not for what is far away, for about half of that work."),
    ("graphics.ray_traced_occlusion", "How much light reaches corners, cracks and the ground under things, worked out with rays: more exact than the game's own way, and much more work for the graphics card."),
    ("graphics.detail_distance", "How far off things keep their detail, and are drawn at all. 100 is as on the PS4; more needs a faster PC."),
    ("graphics.motion_blur", "How much fast movement is blurred. 0 is off, 100 the game's own."),
    ("graphics.depth_of_field", "How much is blurred that the camera isn't focused on: in scenes, and while aiming."),
    ("graphics.bloom", "How far bright things glow into what is round them."),
    ("graphics.lens_flares", "Reflections of bright lights in the camera's lens."),
    ("graphics.vignette", "How much darker the picture is towards its corners."),
    ("graphics.film_grain", "Fine noise over the picture."),
    ("controls.mouse_sensitivity", "How far the mouse turns the camera. Its movement is passed on as it is, without acceleration or smoothing."),
    ("controls.mouse_sensitivity_up_down", "The same for looking up and down."),
    ("controls.mouse_invert_sideways", "The mouse to the right looks to the left."),
    ("controls.mouse_invert_up_down", "The mouse forward looks down."),
    ("sound.device", "Which device plays. The system's choice is followed when it changes."),
    ("sound.speakers", "Auto: as many as the device has. The system's 3D sound for headphones counts as surround."),
    ("sound.volume", "How loud everything is. Music, voices and effects have volumes of their own in the game's options."),
    ("sound.mute_behind", "No sound while another program is in front."),
    ("saves.folder", "Where your saves lie: with the port, or where your system keeps saves. Those there are go along if the new folder has none. Any other folder can be written into the settings' file."),
    ("saves.backups", "All saves are copied by themselves, at each start and while you play. So many of these backups are kept."),
    ("game.language", "The language of voices and texts.\n\nAuto: the one your system is set to, if the game has it."),
    ("game.prompts", "The buttons the game shows.\n\nAuto: those of what you have in hand, with your own keys, changing as you change it."),
    ("game.menu_size", "How large the game's menus and these pages are."),
    ("game.hud_size", "How large the HUD is: health, map, tasks. The reticle and the menus keep their size."),
    ("game.hud_edges", "How far the HUD stays away from the screen's edges."),
    ("game.hud_width", "On screens wider than 16:9, how far out the HUD lies.\n\n0: as on a 16:9 screen. 100: at the screen's own edges."),
    ("game.skip_logos", "The makers' logo before the title is left out."),
    ("game.hold_behind", "The game stands still while another program is in front."),
    ("system.processor", "On which of the processor's cores the game runs.\n\nAll cores: as the system likes.\n\nOne half: those that share one cache.\n\nBoth halves, apart: the game on one, the port's own work on the other."),
    ("system.log_keys", "For finding out why a key or button does nothing: the log says what was pressed and what it did."),
];

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn everything_is_there_in_every_language() {
        let all = lines(0);
        let ends = |t: &str| t.ends_with(['.', '?', '!', ':']);
        for (n, (name, _)) in LANGUAGES.iter().enumerate() {
            assert_eq!(lines(n).len(), all.len(), "{name}");
            for (i, (e, t)) in all.iter().zip(lines(n)).enumerate() {
                // (A sentence is one in every language, and has as many gaps and lines.)
                let same = |f: &dyn Fn(&str) -> usize| f(e) == f(t);
                assert!(!t.is_empty() && ends(e) == ends(t) && same(&|t| t.matches("{}").count()) && same(&|t| t.matches('\n').count()), "{name}, line {}: {e} / {t}", i + 1);
            }
        }
        for (i, e) in all.iter().enumerate() {
            assert_eq!(line(e), Some(i), "{e}: twice");
        }
        for s in crate::list::all() {
            assert!(line(s.label).is_some(), "{}", s.label);
            let control = s.key.starts_with("keys.") || s.key.starts_with("controller.");
            assert!(if control { line(s.help).is_some() } else { HELP.iter().any(|h| h.0 == s.key && line(h.1).is_some()) }, "{}: {}", s.key, s.help);
        }
        for c in crate::exit::ALL {
            let (what, todo) = crate::exit::says(c as u32);
            assert!(line(what).is_some() && (todo.is_empty() || line(todo).is_some()), "{what} {todo}");
        }
    }
}
