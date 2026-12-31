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
/// The PC has no memory left.
pub const NO_MEMORY: u8 = 13;
/// A program of the game the port doesn't know: another release's, built otherwise.
pub const OTHER_PROGRAM: u8 = 14;
/// It crashed (the log says where).
pub const CRASH: u8 = 101;
/// The game's program gave up by itself.
pub const GAVE_UP: u8 = 102;

/// It was ended from outside: by Windows' task manager, with its console, or at the end of the session.
pub fn outside(code: u32) -> bool {
    matches!(code, 1 | 0xC000_013A | 0x4001_0004)
}

/// What a player is told: what happened, and what may help. (It passes through the texts' table, as everything that is shown. Worded as in the owner's First Light port.)
pub fn says(code: u32) -> &'static str {
    match u8::try_from(if outside(code) { ENDED as u32 } else { code }).unwrap_or(255) {
        FINE => "",
        ENDED => "The game was closed by another program.",
        ARGUMENTS => "The game was started the wrong way. Use the launcher.",
        CARD_LOST => "The graphics driver stopped responding. Updating it may help.",
        RUNNING => "The game is already running.",
        NO_GAME => "The game's files weren't found.",
        GAME_UNUSABLE => "The game's files are incomplete or damaged.",
        GAME_VERSION => "The port needs inFAMOUS Second Son with update 1.07.",
        GRAPHICS => "The game needs Vulkan 1.3. Updating your graphics driver may help.",
        FOLDER => "The port can't write to its folder. The disk may be full.",
        ADDRESSES => "Another program is blocking the game. Close overlays and try again.",
        PROCESSOR => "Your processor is too old for the game.",
        NO_MEMORY => "Your PC ran out of memory. Close other programs and try again.",
        START => "The game couldn't start. The logs show what happened.",
        OTHER_PROGRAM => "This version of the game isn't supported yet. Please report it.",
        CRASH => "The game crashed. The logs show what happened.",
        // (What it noticed itself, and numbers of the system's own.)
        _ => "The game stopped because of an error. The logs show what happened.",
    }
}
/// The same; none for a good end.
pub fn said(code: u32) -> Option<&'static str> {
    Some(says(code)).filter(|t| !t.is_empty())
}
/// Whether the logs may say more about it.
pub fn in_the_logs(code: u32) -> bool {
    !outside(code) && matches!(u8::try_from(code).unwrap_or(255), CARD_LOST | START | OTHER_PROGRAM | CRASH | GAVE_UP | 255)
}

/// All there are.
pub const ALL: [u8; 17] = [FINE, ENDED, ARGUMENTS, CARD_LOST, RUNNING, NO_GAME, GAME_UNUSABLE, GAME_VERSION, GRAPHICS, FOLDER, ADDRESSES, PROCESSOR, START, NO_MEMORY, OTHER_PROGRAM, CRASH, GAVE_UP];

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_reason_has_words_of_its_own() {
        for c in ALL {
            assert_eq!(said(c as u32).is_none(), c == FINE, "{c}");
            assert_eq!(ALL.iter().filter(|o| says(**o as u32) == says(c as u32)).count(), 1, "{c}");
        }
        assert!(said(0xC000_0005).is_some() && in_the_logs(0xC000_0005) && !in_the_logs(NO_GAME as u32));
        // (Closed with its console, or at the end of the session.)
        assert!(says(0xC000_013A) == says(ENDED as u32) && !in_the_logs(0xC000_013A));
    }
}
