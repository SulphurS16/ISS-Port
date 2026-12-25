//! For development: the main loop's largest calls, noted for the picture of a frame (`spans <name> [<frames>]` in a script, `tools/spans.py`). Only in runs a script drives.

use host::{for_game, ours};
use sys::spans::span;

for_game! {
    fn people(o: usize, moves: i32) {
        let _s = span("people and bodies", moves as u64);
        own::people()(o, moves)
    }
    fn things(o: usize) {
        let _s = span("the world's things", 0);
        own::things()(o)
    }
    fn passes(o: usize) {
        let _s = span("the passes", 0);
        own::passes()(o)
    }
    fn ends(o: usize) {
        let _s = span("the frame's end", 0);
        own::ends()(o)
    }
}
ours! {
    people(also): 0x47cf40, fn(usize, i32), people;
    things(also): 0x571c20, fn(usize), things;
    passes(also): 0x41bb50, fn(usize), passes;
    ends(also): 0x196c30, fn(usize), ends;
}
/// Notes who does what for so many frames: `<own folder>/<name>-spans.txt`.
pub fn note(name: &str, frames: u64) {
    use std::sync::atomic::Ordering::Relaxed;
    let shown = || crate::display::SHOWN.load(Relaxed);
    let until = shown() + frames + 2;
    sys::spans::set(true);
    let from = std::time::Instant::now();
    while shown() < until && from.elapsed().as_secs() < 20 {
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    sys::spans::set(false);
    let to = crate::places::get().own.join(format!("{name}-spans.txt"));
    match std::fs::write(&to, sys::spans::told()) {
        Ok(()) => crate::say!("{frames} frames noted in {name}"),
        Err(e) => crate::say!("{name} can't be written: {e}"),
    }
}
