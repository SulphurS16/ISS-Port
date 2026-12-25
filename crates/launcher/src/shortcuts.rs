//! Shortcuts to the launcher, made at the player's word, where the system has places for them (`sys::shortcut`). `ISS_SHORTCUTS=<folder>`: the desktop and the menu are
//! that folder's `desktop` and `menu` (tests).

use std::path::{Path, PathBuf};
pub use sys::shortcut::Where;

/// Where the shortcut is, or would be. None: this system has no such place.
fn place(w: Where) -> Option<PathBuf> {
    let test = std::env::var_os("ISS_SHORTCUTS").map(|d| PathBuf::from(d).join(if w == Where::Desktop { "desktop" } else { "menu" }));
    test.or_else(|| sys::shortcut::folder(w)).map(|d| d.join(sys::shortcut::file(config::NAME)))
}
pub fn offered(w: Where) -> bool {
    place(w).is_some()
}
pub fn has(w: Where) -> bool {
    place(w).is_some_and(|p| p.is_file())
}
/// Makes the shortcut to `program`, or takes it away. (`icon`: the programs' picture as a file, for systems that want one.)
pub fn set(w: Where, on: bool, program: &Path, icon: Option<&Path>) -> Result<(), String> {
    let Some(p) = place(w) else { return Ok(()) };
    let r = if on { sys::shortcut::make(&p, config::NAME, program, icon) } else { std::fs::remove_file(&p).map_err(|e| e.to_string()) };
    r.map_err(|e| config::texts::fill("The shortcut can't be changed. {}", &[&e]))
}
pub fn remove_all() {
    [Where::Desktop, Where::Menu].into_iter().filter(|w| has(*w)).for_each(|w| drop(place(w).map(std::fs::remove_file)));
}
