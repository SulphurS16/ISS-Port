//! How the game's program ends: its exit code, and what to tell the player. Whoever starts it (this port's launcher, the owner's shared one, a script)
//! goes by these numbers, so they stay as they are; new ones are added behind. (All below 256: other systems hand on no more.)
//!
//! (The same numbers as the owner's SOTC port has, `crates/config/src/exit.rs`.)

/// Ended by the player.
pub const FINE: u8 = 0;
/// Ended from outside: Windows' task manager gives this number.
pub const ENDED: u8 = 1;
/// An argument it doesn't know, or one without its value.
pub const ARGUMENTS: u8 = 2;
/// The graphics card stopped working for the game.
pub const CARD_LOST: u8 = 3;
/// Another one runs already.
pub const RUNNING: u8 = 4;
/// No game files where the settings say.
pub const NO_GAME: u8 = 5;
/// The game files are there but can't be used: still encrypted, some missing or cut short, another program.
pub const GAME_UNUSABLE: u8 = 6;
/// Another version of the game than this port is for.
pub const GAME_VERSION: u8 = 7;
/// No graphics card, or driver, that can do what the port needs.
pub const GRAPHICS: u8 = 8;
/// Its own folder can't be written.
pub const FOLDER: u8 = 9;
/// There is no room for the game's program in its process (an overlay, a cheat tool, a virus scanner is in the way).
pub const ADDRESSES: u8 = 10;
/// The processor lacks instructions the game's program uses.
pub const PROCESSOR: u8 = 11;
/// It didn't start, for a reason of its own (the log has it).
pub const START: u8 = 12;
/// It crashed (the log says where).
pub const CRASH: u8 = 101;
/// The game's program gave up by itself.
pub const GAVE_UP: u8 = 102;

/// What a player is told: what happened, what to do. (Both pass through the texts' table, as everything that is shown.)
pub fn says(code: u32) -> (&'static str, &'static str) {
    match u8::try_from(code).unwrap_or(255) {
        FINE => ("The game was closed.", ""),
        ARGUMENTS => ("The game was started with a launch option it doesn't know.", "Take your own launch options out and start it again."),
        CARD_LOST => (
            "The graphics card stopped working for the game.",
            "Usually its driver was reset, or an overclock is too much. Update the graphics driver, undo any overclock, and try lower settings.",
        ),
        RUNNING => ("The game is running already.", "Look for its window on the taskbar. If there is none, end it in the task manager."),
        NO_GAME => ("The game's files weren't found.", "Choose the folder of your game again."),
        GAME_UNUSABLE => ("The game's files can't be used.", "Some may be missing, damaged or still encrypted. Check the game's files to see which."),
        GAME_VERSION => ("This is another version of the game than the port is for.", "It needs the European version, CUSA00004, with its update 1.07."),
        GRAPHICS => ("No graphics card here can do what the game needs.", "It needs Vulkan 1.3. Update the graphics driver; a card from about 2016 on should do."),
        FOLDER => ("The game can't write its own folder.", "The disk may be full, or the folder write-protected."),
        ADDRESSES => (
            "There is no room for the game in this PC's memory, or another program is in the way.",
            "Close other programs, overlays and recording tools and start it again.",
        ),
        PROCESSOR => ("This PC's processor is too old for the game.", "It needs AVX, which processors have had since about 2011."),
        CRASH => ("The game crashed.", "Start it again. If it happens again at the same place, try safe mode; the log says more."),
        GAVE_UP => ("The game stopped because of a fault it noticed itself.", "Start it again. If it happens again, the log says more."),
        START => ("The game didn't start.", "The log says why."),
        ENDED => ("The game was ended from outside.", "If it had stopped answering, try safe mode; the log says more."),
        // (Numbers of the system's own.)
        _ => ("The game ended unexpectedly.", "Start it again. If it happens again, the log says more."),
    }
}

/// All there are.
pub const ALL: [u8; 15] = [FINE, ENDED, ARGUMENTS, CARD_LOST, RUNNING, NO_GAME, GAME_UNUSABLE, GAME_VERSION, GRAPHICS, FOLDER, ADDRESSES, PROCESSOR, START, CRASH, GAVE_UP];

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_reason_has_words_of_its_own() {
        for c in ALL {
            let (what, todo) = says(c as u32);
            assert!(!what.is_empty() && (c == FINE || !todo.is_empty()) && what != says(9999).0, "{c}");
            assert_eq!(ALL.iter().filter(|o| says(**o as u32).0 == what).count(), 1, "{c}");
        }
    }
}
