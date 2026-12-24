//! Which texts the game looks up: some say what it wants of the player's hands (`hand`); for test runs each is told once, so that a log says which screen is
//! open.

use crate::say;
use clib::string;
use host::{for_game, ours};
use std::collections::HashSet;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

pub static TELL: AtomicBool = AtomicBool::new(false);
static SEEN: Mutex<Option<HashSet<u64>>> = Mutex::new(None);

for_game! {
    /// The entry of a text: at 8 its name and, behind its end, the words.
    fn look_up(table: usize, number: u64, how: usize) -> usize {
        let e = own::look_up()(table, number, how);
        crate::hand::asked(number);
        if TELL.load(Relaxed) && e != 0 && SEEN.lock().unwrap().get_or_insert_default().insert(number) {
            // SAFETY: the game's entry.
            let (name, words) = unsafe {
                let p = *((e + 8) as *const *const u8);
                let name = string(p);
                let words = string(p.add(name.len() + 1));
                (name, words)
            };
            say!("text {name}: {}", words.replace('\n', " / "));
            // (Who asks, for finding the code behind a screen.)
            let here = 0u64;
            say!("  number {number:016x}, asked by {}", crate::report::callers(&raw const here as u64, 14).iter().map(|a| format!("{a:x}")).collect::<Vec<_>>().join(" "));
        }
        e
    }
}
ours! {
    look_up(also): 0x535fa0, fn(usize, u64, usize) -> usize, look_up;
}
