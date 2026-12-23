//! The game's menus, as far as the port has to know of them.

/// The menu on top (nought: none is open). (0x27d890 opens one, 0x27f060 works it once a frame.)
const TOP: u32 = 0x1d1f800;

/// Whether a menu is open: keys and the mouse mean something else then.
pub fn open() -> bool {
    // SAFETY: a word of the game's data.
    host::base() != 0 && unsafe { (host::at(TOP) as *const usize).read_volatile() } != 0
}
