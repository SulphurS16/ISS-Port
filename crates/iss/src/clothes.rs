//! For finding a hang: the last events of clothes' loading, told when the game stands still.

use crate::say;
use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::Instant;

static EVENTS: Mutex<VecDeque<(Instant, String)>> = Mutex::new(VecDeque::new());
pub fn note(what: String) {
    let mut e = EVENTS.lock().unwrap();
    if e.len() >= 400 {
        e.pop_front();
    }
    e.push_back((Instant::now(), what));
}
pub fn tell() {
    for (t, e) in EVENTS.lock().unwrap().iter() {
        say!("  {:.1} ms ago: {e}", t.elapsed().as_secs_f64() * 1e3);
    }
}
fn long(at: usize) -> usize {
    let mut b = [0; 8];
    sys::memory::peek(at, &mut b);
    usize::from_le_bytes(b)
}
fn word(at: usize) -> i32 {
    long(at) as u32 as i32
}
/// A package's kind for the clothes'.
pub fn is(package: usize) -> bool {
    word(package + 0x78) == 0xf
}
pub fn segment(s: usize) -> String {
    format!("segment {s:x} ({:08x}, {} KB at {:x})", word(s), word(s + 4) >> 10, long(s + 0x10))
}
fn item(i: usize) -> String {
    format!("item {:x} (state {}, for {:x}, package {:x} in state {}, request {:x}, places {:x} {:x})", i & 0xfff, word(i), long(i + 8), long(i + 0x10), word(long(i + 0x10) + 0x88), long(i + 0x18), long(i + 0x30), long(i + 0x40))
}

host::for_game! {
    fn give(a: usize, package: usize, s: usize) {
        if is(package) {
            note(format!("given back: {} of package {package:x} (its state {}, {}), now at once: {}", segment(s), word(package + 0x88), word(package + 0xc4), word(host::at(0x7f11270))));
        }
        own::give()(a, package, s)
    }
    fn gone(a: usize, e: usize) {
        let i = (0..word(a + 0xa8).clamp(0, 6) as usize).map(|k| long(a + 0x78 + 8 * k)).find(|i| long(i + 0x10) == long(e));
        note(format!("gone: package {:x}, {:08x}, {:08x}, {:x}; {}", long(e), word(e + 8), word(e + 12), long(e + 16), i.map_or("no item has it".into(), item)));
        own::gone()(a, e)
    }
    fn becomes(i: usize, state: i32) {
        if word(i) != state {
            note(format!("{} becomes {state}", item(i)));
        }
        own::becomes()(i, state)
    }
    fn all_done(a: usize) {
        note("all has to be done now".into());
        own::all_done()(a);
        note("all is done".into());
    }
}
host::ours! {
    give(also): 0x3082f0, fn(usize, usize, usize), give;
    gone(also): 0x3d72b0, fn(usize, usize), gone;
    becomes(also): 0x3d4ca0, fn(usize, i32), becomes;
    all_done(also): 0x3d5bb0, fn(usize), all_done;
}
