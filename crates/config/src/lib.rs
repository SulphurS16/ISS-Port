//! What the game's program and its launcher both know of this port on a player's PC: its settings and their texts, where the player's things lie, whether the
//! player's copy of the game is whole and the right one, how the saves are told apart, and what the numbers mean with which the game's program ends.

pub mod caps;
pub mod carry;
pub mod controls;
pub mod device;
pub mod exit;
pub mod first;
pub mod game;
pub mod keeping;
pub mod list;
pub mod paths;
pub mod shown;
pub mod texts;
pub mod trials;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// The game, as the player knows it: on windows, shortcuts, in messages.
pub const NAME: &str = "inFAMOUS Second Son";
