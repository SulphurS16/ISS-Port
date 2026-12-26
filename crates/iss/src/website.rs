//! The Paper Trail's website, as far as the game needs one.
//!
//! Half of the Paper Trail was played there: the game sent which pieces of evidence the player had found, the player solved a puzzle on the website, and the
//! game asked for the answer before it opened the next mission. The website was closed in 2018. So the port answers in its place, on the device itself and at
//! once: evidence that was sent counts as looked at, and the puzzle that followed it as solved. (The puzzles themselves were never part of the game.)
//!
//! The engine's object for it (0xe17388): the 48 answers from +8 on, the state of its question +0xd0 (2: answered), where it is with it +0x954 (-1: at rest),
//! whether the answer was good +0x95c. A script asks (0x15e500), asks how it stands (0x15ecc0: 0 nobody is signed in, 1 to 4 on the way or no good, 5 answered).

use crate::graphics::calls::rd;
use crate::say;

/// What the engine's list of missions knows about: a mission, whether it is done (2 and more), the part of it with the evidence's name.
const MISSIONS: u32 = 0x7f77a90;
const MISSIONS_NUMBER: u32 = 0x7f77a98;
const DONE: usize = 0x10;
const EVIDENCE: u32 = 0x18;
const NAME: usize = 0x10;
/// Of the object: the answers, the question's state, where it is, whether the answer was good.
const ANSWERS: usize = 8;
const STATE: usize = 0xd0;
const AT: usize = 0x954;
const GOOD: usize = 0x95c;
/// The names of the answers, in the engine's order: week, then evidence looked at (`es`) and puzzle solved (`w`) by turns; the last eight belong to the end.
const EACH: [u32; 6] = [3, 4, 3, 3, 3, 4];
pub const NAMES: usize = 48;

/// What the website would say to this evidence (`w1m1e`: the first week's first).
pub fn answers(sent: &[String]) -> [bool; NAMES] {
    let mut l = [false; NAMES];
    let mut at = 0;
    for (week, n) in EACH.iter().enumerate() {
        for i in 0..*n {
            let its = sent.iter().any(|s| s.eq_ignore_ascii_case(&format!("w{}m{}e", week + 1, 2 * i + 1)));
            (l[at], l[at + 1]) = (its, its);
            at += 2;
        }
    }
    // (All that is asked for beside the last evidence.)
    let end = l[at - 1];
    l[at..].fill(end);
    l
}
/// The evidence the player has found so far.
fn found() -> Vec<String> {
    // SAFETY: the engine's own list, on its main thread; its texts: how many use them, then the letters.
    unsafe {
        let (l, n) = (rd::<usize>(host::at(MISSIONS)), rd::<i16>(host::at(MISSIONS_NUMBER)).max(0) as usize);
        (0..n)
            .map(|i| rd::<usize>(l + 8 * i))
            .filter(|m| *m != 0 && rd::<i8>(m + DONE) >= 2)
            .filter_map(|m| {
                let e = theirs::part()(m, EVIDENCE);
                (e != 0).then(|| std::ffi::CStr::from_ptr((rd::<usize>(e + NAME) + 2) as *const _).to_string_lossy().into_owned())
            })
            .collect()
    }
}
host::for_game! {
    fn asked(o: usize) {
        let sent = found();
        let l = answers(&sent);
        // SAFETY: the engine's object, on its main thread.
        let changed = unsafe {
            if rd::<i32>(o + AT) != -1 {
                return;
            }
            let there = std::slice::from_raw_parts_mut((o + ANSWERS) as *mut i32, NAMES);
            let changed = there.iter().zip(&l).any(|(a, b)| *a != *b as i32);
            there.iter_mut().zip(&l).for_each(|(a, b)| *a = *b as i32);
            *((o + STATE) as *mut i32) = 2;
            *((o + GOOD) as *mut u8) = 1;
            changed
        };
        if changed {
            say!("the Paper Trail: {} pieces of evidence sent ({}), {} answers", sent.len(), sent.join(" "), l.iter().filter(|x| **x).count());
            // What the engine does with a new answer: it notes what may be opened, and opens it.
            theirs::note()(host::at(0x7f79610));
            // SAFETY: a number of the engine's.
            if unsafe { rd::<i32>(host::at(0x7f77b00)) } > 1 {
                theirs::open()(host::at(0x7f77a80));
            }
        }
    }
    /// (Nobody has to be signed in anywhere.)
    fn stands(o: usize) -> u32 {
        own::stands()(o).max(1)
    }
}
host::ours! {
    asked: 0x15e500, fn(usize), asked;
    stands(also): 0x15ecc0, fn(usize) -> u32, stands;
}
host::theirs! {
    /// A part of a mission, by its kind.
    part: 0x527cb0, fn(usize, u32) -> usize;
    note: 0x571a00, fn(usize);
    open: 0x52e0a0, fn(usize);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn evidence_opens_what_comes_next() {
        let on = |s: &[&str]| -> Vec<usize> { answers(&s.iter().map(|x| x.to_string()).collect::<Vec<_>>()).iter().enumerate().filter(|x| *x.1).map(|x| x.0).collect() };
        assert_eq!(on(&[]), []);
        // (w1m1es w1m2w w1m3es w1m4w w1m5es w1m6w w2m1es w2m2w ...)
        assert_eq!(on(&["w1m1e"]), [0, 1]);
        assert_eq!(on(&["w1m1e", "w2m1e", "w9m1e"]), [0, 1, 6, 7]);
        // (w6m7es, w6m8w, k1 to k8.)
        assert_eq!(on(&["w6m7e"]), (38..48).collect::<Vec<_>>());
        assert_eq!(EACH.iter().sum::<u32>() * 2 + 8, NAMES as u32);
    }
}
