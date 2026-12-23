//! What the game leaves out of its picture when the card is slow: here, nothing.
//!
//! It times the card's frame (begin and end, written by the card) and compares it with a thirtieth of a second (`docs/ENGINE.md`, "What the
//! game leaves out when the card is slow"). From 32 to 33 ms on it smooths edges in one picture alone (FXAA) instead of over two (SMAA T2x,
//! for which it moves its camera by a quarter pixel in turns), and draws particles smaller.
//! On a PC that is the player's choice, not something that comes and goes with the load: the game is told the card needed no time.

use host::ours;
use std::sync::LazyLock;

/// (`ISS_SLOW=1`, to see what the game does then: a card that always takes too long.)
static SLOW: LazyLock<bool> = LazyLock::new(|| std::env::var("ISS_SLOW").is_ok_and(|v| v == "1"));

host::for_game! {
    /// How long the card took for what a pair of its time stamps encloses (1000: a thirtieth of a second).
    fn card_took(_stamps: usize) -> f32 {
        if *SLOW { 2000.0 } else { 0.0 }
    }
}
ours! {
    card_took: 0x196ef0, fn(usize) -> f32, card_took;
}
