//! Shortcuts to the launcher, where the system has places for them (`sys::shortcut`).

use std::path::{Path, PathBuf};
pub use sys::shortcut::Where;

/// What a player calls it here; None: this system has none.
pub fn name(w: Where) -> Option<&'static str> {
    place(w)?;
    Some(match w {
        Where::Desktop => "Shortcut on the desktop",
        Where::Menu if cfg!(windows) => "Shortcut in the Start menu",
        Where::Menu => "Entry in the applications menu",
    })
}
/// Where the shortcut is, or would be. (`ISS_SHORTCUTS`: another folder, for tests.)
pub fn place(w: Where) -> Option<PathBuf> {
    let test = std::env::var_os("ISS_SHORTCUTS").map(|d| PathBuf::from(d).join(if w == Where::Desktop { "desktop" } else { "menu" }));
    test.or_else(|| sys::shortcut::folder(w)).map(|d| d.join(sys::shortcut::file(config::NAME)))
}
pub fn has(w: Where) -> bool {
    place(w).is_some_and(|p| p.is_file())
}
/// Makes the shortcut to `program`, or takes it away.
pub fn set(w: Where, on: bool, program: &Path, icon: Option<&Path>) -> Result<(), String> {
    let p = place(w).ok_or("no such place")?;
    if on { sys::shortcut::make(&p, config::NAME, program, icon) } else { std::fs::remove_file(&p).map_err(|e| e.to_string()) }
}
