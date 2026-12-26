//! A script that waits for a button in the world (the places where a prompt says what can be done there): the engine's waiter (0x48 bytes, made by 0x58f2d0) points at the button and writes into it once
//! the wait is over.
//!
//! **When a place is left the button goes first**, a frame later its memory goes back, and only then the script's wait is ended: the waiter read the button's marks from memory that was no longer the
//! button's and put a zero into it. By then it may be anybody's. (Found by the owner's First Light port on 2026-12-26, whose heap looks for such; the engine's three functions are the same here, and on the
//! PS4 it goes the same way.) So the waiter counts among those who hold the button, as everybody else does who keeps one of the engine's things (`+8`), and whoever lets go last gives it back.
//!
//! (From the owner's First Light port, 34255c2, `crates/ifl/src/buttons.rs`.)

use host::{for_game, ours, theirs};

/// In a button: its waiter. In a waiter: the button. In every thing of the engine's: how many hold it.
const WAITER: usize = 0x310;
const BUTTON: usize = 0x38;
const HELD: usize = 8;

for_game! {
    fn wait(button: usize, takes_it_away: bool) {
        // SAFETY: the engine's button and its waiter, on the game's main thread, here and below.
        unsafe {
            let waiter = (button + WAITER) as *const usize;
            let had = *waiter != 0;
            own::wait()(button, takes_it_away);
            if !had && *waiter != 0 {
                *((button + HELD) as *mut i32) += 1;
            }
        }
    }
    fn over(waiter: usize) {
        unsafe {
            let button = *((waiter + BUTTON) as *const usize);
            own::over()(waiter);
            let_go(button);
        }
    }
    fn ended(waiter: usize) {
        unsafe {
            let button = *((waiter + BUTTON) as *const usize);
            own::ended()(waiter);
            let_go(button);
        }
    }
}
/// # Safety
/// A button the waiter held.
unsafe fn let_go(button: usize) {
    unsafe {
        let held = (button + HELD) as *mut i32;
        *held -= 1;
        if *held == 0 {
            theirs::give_back()(button);
        }
    }
}
theirs! {
    give_back: 0xaa250, fn(usize);
}
ours! {
    wait(also): 0x58f2d0, fn(usize, bool), wait;
    over(also): 0x58f6f0, fn(usize), over;
    ended(also): 0x58f730, fn(usize), ended;
}
