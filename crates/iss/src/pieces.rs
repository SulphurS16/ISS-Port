//! For test runs (`ISS_HEAP=1`): the physics' memory watched. It takes its larger pieces from the C library by two functions of its own (0x66f160, 0x66f180); each gets a border
//! behind it here, and who took it and who gave it back is kept. So a piece given back twice, or written over, is told with everybody who had to do with it.

use crate::say;
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};
use std::time::Instant;

static ON: LazyLock<bool> = LazyLock::new(|| std::env::var("ISS_HEAP").is_ok_and(|v| v != "0"));
const BORDER: usize = 64;
const SIGN: u64 = 0xb0de_b0de_5ea1_ed00;
type By = [u32; 12];
struct Piece {
    size: usize,
    taken: (By, Instant),
    given: Option<(By, Instant)>,
}
static PIECES: Mutex<Option<HashMap<usize, Piece>>> = Mutex::new(None);

host::ours! {
    take(also): 0x66f160, fn(usize, i32) -> usize, take;
    give(also): 0x66f180, fn(usize, usize, i32), give;
    film_gone(also): 0x289d00, fn(usize), film_gone;
}
/// One of the engine's texts: how often it is held, then its letters.
fn text(at: usize) -> String {
    let where_ = match crate::memory::BLOCKS.lock().unwrap().iter().position(|b| (b.0..b.0 + b.1).contains(&at)) {
        Some(k) => format!("in block {k}"),
        None if (host::base()..host::base() + host::program().size).contains(&at) => "the program's own".into(),
        None => "of the heap".into(),
    };
    // SAFETY: a text's place; looked at only as far as its page goes.
    let b = unsafe { std::slice::from_raw_parts(at as *const u8, 66.min(4096 - at % 4096)) };
    format!("{at:x} ({where_}, held {} times: {})", u16::from_le_bytes([b[0], b[1]]), b[2..].iter().take_while(|&&c| c != 0).map(|&c| if c.is_ascii_graphic() { c as char } else { '.' }).collect::<String>())
}
host::for_game! {
    fn film_gone(film: usize) {
        if *ON {
            let name = |k: usize| unsafe { *((film + k) as *const usize) };
            say!("film {film:x} goes: {}; {}", text(name(0x40)), text(name(0x48)));
        }
        own::film_gone()(film)
    }
    fn take(o: usize, size: i32) -> usize {
        if !*ON || size <= 0 {
            return own::take()(o, size);
        }
        let p = own::take()(o, size + BORDER as i32);
        if p != 0 {
            taken(p, size as usize);
        }
        p
    }
    fn give(o: usize, p: usize, size: i32) {
        if !*ON || p == 0 {
            return own::give()(o, p, size);
        }
        if given(p, size) {
            own::give()(o, p, size + BORDER as i32)
        }
    }
}
/// A film has been made: for the log.
pub fn film(film: usize, kind: u32) {
    if *ON {
        // SAFETY: the engine's film, its name at +0x40.
        say!("film {film:x} made, kind {kind}: {}, by {}", text(unsafe { *((film + 0x40) as *const usize) }), named(&by()));
    }
}
fn by() -> By {
    let here = 0u64;
    let mut by = By::default();
    by.iter_mut().zip(crate::report::callers(&raw const here as u64, 12)).for_each(|(b, a)| *b = a as u32);
    by
}
fn named(b: &By) -> String {
    b.iter().take_while(|&&a| a != 0).map(|a| format!("{a:x}")).collect::<Vec<_>>().join(" ")
}
#[inline(never)]
fn taken(p: usize, size: usize) {
    // SAFETY: the border lies within the piece, which was taken that much larger.
    unsafe { std::slice::from_raw_parts_mut((p + size) as *mut u8, BORDER).chunks_exact_mut(8).for_each(|c| c.copy_from_slice(&SIGN.to_le_bytes())) };
    PIECES.lock().unwrap().get_or_insert_default().insert(p, Piece { size, taken: (by(), Instant::now()), given: None });
}
/// Whether the piece may go back.
#[inline(never)]
fn given(p: usize, size: i32) -> bool {
    let (by, now) = (by(), Instant::now());
    let mut l = PIECES.lock().unwrap();
    let ago = |t: Instant| (now - t).as_secs_f64();
    let Some(x) = l.get_or_insert_default().get_mut(&p) else {
        say!("FAULT: the physics gives back {p:x} ({size} bytes), which it never took; by {}", named(&by));
        return false;
    };
    let t = format!("taken {:.3} s ago ({} bytes) by {}", ago(x.taken.1), x.size, named(&x.taken.0));
    if let Some((b, w)) = &x.given {
        say!("FAULT: the physics gives back {p:x} ({size} bytes) twice: now by {}; {:.3} s ago by {}; {t}", named(&by), ago(*w), named(b));
        return false;
    }
    if x.size != size.max(0) as usize {
        say!("FAULT: the physics gives back {p:x} as {size} bytes, by {}; {t}", named(&by));
    }
    // SAFETY: the piece is still taken, with its border.
    let (front, behind) = unsafe { (std::slice::from_raw_parts((p - 16) as *const u64, 2), std::slice::from_raw_parts((p + x.size) as *const u8, BORDER)) };
    if behind.chunks_exact(8).any(|c| c != SIGN.to_le_bytes()) {
        say!("FAULT: written over behind {p:x} ({} bytes): {:02x?}; given back by {}; {t}", x.size, behind, named(&by));
    }
    let align = front[1] >> 32 & !1;
    let whole = front[0] == (x.size + BORDER) as u64 && front[1] as u32 as u64 == align;
    if !whole {
        // (Whoever lies in front of it, for they wrote too far.)
        let before = l.as_ref().unwrap().iter().filter(|(a, _)| **a < p).max_by_key(|(a, _)| **a).map_or(String::new(), |(a, x)| {
            format!("; in front of it {a:x} ({} bytes{}), taken by {}", x.size, if x.given.is_some() { ", given back" } else { "" }, named(&x.taken.0))
        });
        say!("FAULT: written over in front of {p:x}: {front:x?}; given back by {}; {t}{before}", named(&by));
        return false;
    }
    x.given = Some((by, now));
    true
}
/// Every piece still out, looked at: for a list of steps (`pieces`).
pub fn look() -> Result<(), String> {
    let l = PIECES.lock().unwrap();
    let l = l.as_ref().ok_or("ISS_HEAP=1 first")?;
    let (mut n, mut bytes, mut bad) = (0, 0, 0);
    for (&p, x) in l.iter().filter(|(_, x)| x.given.is_none()) {
        (n, bytes) = (n + 1, bytes + x.size);
        // SAFETY: as above.
        let (front, behind) = unsafe { (std::slice::from_raw_parts((p - 16) as *const u64, 2), std::slice::from_raw_parts((p + x.size) as *const u8, BORDER)) };
        if behind.chunks_exact(8).any(|c| c != SIGN.to_le_bytes()) || front[0] != (x.size + BORDER) as u64 {
            bad += 1;
            say!("FAULT: written over beside {p:x} ({} bytes): in front {front:x?}, behind {behind:02x?}; taken {:.3} s ago by {}", x.size, x.taken.1.elapsed().as_secs_f64(), named(&x.taken.0));
        }
    }
    say!("the physics has {n} pieces, {:.1} MB; {bad} of them written over beside", bytes as f64 / 1e6);
    Ok(())
}
