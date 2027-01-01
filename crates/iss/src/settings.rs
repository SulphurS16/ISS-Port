//! The port's settings, put into use. (Which there are and what they do: `config::list`, for the launcher too.) They lie in `settings.ini` in the player's folder
//! and may be changed there while the game runs; the game's own options stay where they are, in the game.
//!
//! What is wished on the command line counts for that run alone. Test runs have a folder, and so settings, of their own; without a file there the port is as
//! tests have it: 1920x1080 at 60, nothing in between; or, with `ISS_PLAYER=1`, as a player gets it. (After the owner's First Light port, `crates/ifl/src/settings.rs`.)

use crate::{graphics, say, screens};
use gnm::gpu::Present;
use settings::{Setting, Settings};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::*};
use std::time::{Duration, Instant};

static SETTINGS: OnceLock<Settings> = OnceLock::new();
pub fn get() -> &'static Settings {
    SETTINGS.get().expect("read at the start")
}
/// The limit was set by the command line or by a list of steps, for this run: the settings leave it alone.
pub static LIMIT_SET: AtomicBool = AtomicBool::new(false);

/// Reads them, once, before anything asks. Nothing is in use yet (`begin`). `safe`: this once as they come, in a window; what the player changes then is forgotten
/// at the next start, and their own file isn't touched.
pub fn open(paths: &config::paths::Paths, safe: bool) {
    let (mut s, wrong) = config::list::open(&paths.settings());
    wrong.iter().for_each(|w| say!("settings: {w}"));
    if safe {
        say!("safe mode: settings as they come, in a window");
        let file = paths.user.join("safe-mode.ini");
        let _ = std::fs::remove_file(&file);
        let new = config::list::open(&file).0;
        for k in config::list::KEPT {
            let _ = new.set(k, &s.get(k));
        }
        for (k, v) in [("display.window", "windowed"), ("display.resolution", "1920x1080"), ("display.frame_limit", "60")] {
            let _ = new.set(k, v);
        }
        s = new;
    }
    let _ = SETTINGS.set(s);
}
/// The very first start here: what suits the device, for the player to go on from. (Not in test runs, which are alike everywhere; there it is only said.)
pub fn first_start() {
    let s = get();
    if !s.first() {
        return;
    }
    let d = crate::first::of(&graphics::core().g.caps, sizes().0.into());
    let l = crate::first::choose(&d);
    say!("the first start on {}; to suit it: {}", crate::first::said(&d), l.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join(", "));
    if !as_tests() {
        for (k, v) in l {
            if let Err(e) = s.set(k, &v) {
                say!("settings: {e}");
            }
        }
    }
}
/// Everything into use, after the card and the window are there and the wishes for this run are known (`Settings::only_now`).
pub fn begin() {
    let s = get();
    let l = s.not_as_they_come();
    say!("settings: {}{}", if l.is_empty() { "all as they come".into() } else { l.join(", ") }, if s.first() { " (no file yet)" } else { "" });
    // (The player finds them all in the file, from the first start on. In a test run's folder there is one only if the test brings it.)
    if s.first()
        && !as_tests()
        && let Err(e) = s.keep()
    {
        say!("settings: {e}");
    }
    // (What the card does begins as the game has it: only what is wished otherwise costs anything.)
    let as_it_comes = |s: &Setting| (s.key.starts_with("graphics.") || as_tests()) && get().get(s.key) == s.default;
    s.list().iter().filter(|s| !as_it_comes(s)).for_each(|s| put(s.key));
}
/// A run for tests: its window is behind all others, and what stands as it comes stays as tests have it.
pub static TEST: AtomicBool = AtomicBool::new(false);
/// `ISS_PLAYER=1` in such a run: its settings are a player's, the first start's choice for the device among them. Only the window stays behind, and nothing of the player's is touched.
pub fn as_tests() -> bool {
    static PLAYER: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| std::env::var("ISS_PLAYER").is_ok_and(|v| v == "1"));
    TEST.load(Relaxed) && !*PLAYER
}
/// Pictures a second the screen shows, in thousandths (0: not known).
pub fn screen_rate() -> u32 {
    RATE.load(Relaxed)
}
/// How large the picture is to be, and how large the scene is drawn, in percent of that.
pub fn sizes() -> ((u32, u32), f64) {
    let s = get();
    let own = screens::own_size().filter(|_| !TEST.load(Relaxed));
    let [w, h] = s.size("display.resolution").or(own).unwrap_or([1920, 1080]);
    // (With an upscaler chosen that can't be had, and none in its place, as if none were chosen.)
    let scene = if graphics::resolve::none_instead() { s.number("graphics.render_scale").unwrap_or(100) as f64 / 100.0 } else { config::list::scene(s) };
    ((w, h), scene * 100.0)
}
/// The screen or the window may be another one now: the picture goes along.
pub fn sizes_again() {
    let (shown, percent) = sizes();
    // (Tests may have it otherwise: `ISS_SIZE`, `size`.)
    if !TEST.load(Relaxed) || get().get("display.resolution") != "display" {
        graphics::size::show(shown);
    }
    graphics::size::scene(percent);
}
/// Pictures a second the screen shows, in thousandths (0: not known).
static RATE: AtomicU32 = AtomicU32::new(0);
/// The window is on a screen of such a rate now.
pub fn rate(thousandths: u32) {
    if RATE.swap(thousandths, Relaxed) != thousandths {
        say!("the display shows {:.2} pictures a second", thousandths as f64 / 1e3);
        if thousandths > 0 {
            graphics::screen::rate(thousandths as f64 / 1e3);
        }
        // (Tests keep the limit they have.)
        if !as_tests() {
            limit();
        }
    }
}
/// The limit as it is now: with `display` it goes with the screen's rate.
fn limit() {
    let Some(s) = SETTINGS.get().filter(|_| !LIMIT_SET.load(Relaxed)) else { return };
    // (With the display's own rate a hair under it: without V-Sync a display that waits for its pictures (G-SYNC, FreeSync) does so only below its highest rate, and one that doesn't shows each once. Until
    // 2026-12-28 it was rounded up, to 166 on one of 165.08, for V-Sync was on from the start and held the frames.)
    let n = match s.get("display.frame_limit").as_str() {
        "none" => 0.0,
        "display" => Some(RATE.load(Relaxed) as f64 / 1e3 - 0.05).filter(|n| *n > 1.0).unwrap_or(60.0),
        n => n.parse::<f64>().unwrap_or(60.0),
    };
    crate::display::limit_to(n);
}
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
        "display.window" | "display.monitor" | "display.refresh_rate" => {
            screens::PLACE.store(true, Relaxed);
            Ok(())
        }
        "display.resolution" => {
            sizes_again();
            screens::PLACE.store(true, Relaxed);
            Ok(())
        }
        "saves.folder" => {
            crate::keeping::lie_in(&s.get(key));
            Ok(())
        }
        "saves.backups" => {
            crate::keeping::most(s.number(key).unwrap_or(0).max(0) as u32);
            Ok(())
        }
        "display.frame_limit" => {
            limit();
            Ok(())
        }
        "display.hdr_brightness" => {
            graphics::bend::bright(if s.get(key) == "desktop" { 0 } else { number(key) as u32 });
            Ok(())
        }
        "display.low_latency" => {
            crate::begins::choose(&s.get(key));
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
        "graphics.ray_traced_shadows" => graphics::rays::shadows(&s.get(key)),
        "graphics.ray_traced_occlusion" => graphics::rays::occlusion(s.on(key)),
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
                // (So many times the game's own frames.)
                n => n.strip_suffix('x').and_then(|n| n.parse::<u32>().ok()).map_or(0, |n| n.saturating_sub(1)),
            });
            Ok(())
        }
        // (How large the scene is goes by the upscaler's quality, or without one by the render scale.)
        "graphics.upscaling" | "graphics.upscaling_quality" | "graphics.render_scale" => {
            graphics::size::scene(config::list::scene(s) * 100.0);
            if key == "graphics.upscaling" { upscale::Method::parse(&s.get(key)).map(graphics::resolve::choose).ok_or("no such way".into()) } else { Ok(()) }
        }
        "display.hdr" => {
            graphics::hdr::wish(s.on(key));
            Ok(())
        }
        k if k.starts_with("controls.mouse_") => {
            let sideways = number("controls.mouse_sensitivity") as f64 / 100.0;
            let up = s.number("controls.mouse_sensitivity_up_down").map_or(sideways, |n| n as f64 / 100.0);
            let way = |k: &str| if s.on(k) { -1.0 } else { 1.0 };
            crate::mouse::sensitivity([sideways * way("controls.mouse_invert_sideways"), up * way("controls.mouse_invert_up_down")]);
            Ok(())
        }
        "controls.dead_zone_left" | "controls.dead_zone_right" => {
            crate::pads::dead_zones([number("controls.dead_zone_left"), number("controls.dead_zone_right")].map(|n| n.clamp(0, 50) as u32));
            Ok(())
        }
        "sound.device" | "sound.speakers" => {
            let channels = match s.get("sound.speakers").as_str() {
                "stereo" => Some(2),
                "surround" => Some(8),
                _ => None,
            };
            audio::choose(&s.get("sound.device"), channels);
            Ok(())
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
