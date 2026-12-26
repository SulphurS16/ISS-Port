//! Sets of formats programs' buffers were met with (`shaders::Formats`), by number: pipelines are made for them (`Programs::formats`).
//!
//! A line of a list: a program's key, then the formats of its descriptions in the order of its constants, all in hex. One list comes with the port, gathered by going
//! through the whole game, the player's own grows with what is met beyond it.

use parking_lot::RwLock;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::*};

/// So many sets a program has pipelines of its own for; with others it reads the formats while running. (Nearly all have one or two.)
pub const SETS: usize = 8;
/// A program's sets so far: a hash of the words above the set's number each; 0 where there is none yet.
pub type Known = [AtomicU64; SETS];

/// Programs are made for the formats their buffers have; off: they read them while running, as before 2026-12-24 (`formats off` in a script, `ISS_FORMATS=0`).
pub static FORMATS: std::sync::LazyLock<AtomicBool> = std::sync::LazyLock::new(|| AtomicBool::new(std::env::var("ISS_FORMATS").map_or(true, |v| v != "0")));

#[derive(Default)]
struct Inner {
    /// By number, from 1 on.
    all: Vec<&'static [u32]>,
    by: HashMap<&'static [u32], u16>,
    /// What programs were met with, by their key.
    known: HashMap<u64, Vec<Vec<u32>>>,
    file: Option<std::fs::File>,
}
#[derive(Default)]
pub struct Sets(RwLock<Inner>);

/// A hash with its lowest 16 bits free, never 0.
#[inline]
fn hash(w: &[u32]) -> u64 {
    let h = w.iter().fold(0x9E37_79B9_7F4A_7C15u64, |h, w| {
        let h = (h ^ *w as u64).wrapping_mul(0xD6E8_FEB8_6659_FD93);
        h ^ h >> 32
    });
    (h | 1 << 63) & !0xFFFF
}

impl Inner {
    fn read(&mut self, text: &str) {
        for l in text.lines() {
            let mut w = l.split_whitespace();
            let Some(h) = w.next().and_then(|h| u64::from_str_radix(h, 16).ok()) else { continue };
            let Ok(f) = w.map(|x| u32::from_str_radix(x, 16)).collect::<Result<Vec<_>, _>>() else { continue };
            let k = self.known.entry(h).or_default();
            if !f.is_empty() && f.len() <= shaders::MOST_FORMATS && k.len() < SETS && !k.contains(&f) {
                k.push(f);
            }
        }
    }
    fn keep(&mut self, program: u64, w: &[u32]) {
        let k = self.known.entry(program).or_default();
        if k.iter().any(|x| x == w) {
            return;
        }
        k.push(w.to_vec());
        if let Some(f) = self.file.as_mut() {
            let l = format!("{program:016x} {}\n", w.iter().map(|x| format!("{x:x}")).collect::<Vec<_>>().join(" "));
            let _ = std::io::Write::write_all(f, l.as_bytes());
        }
    }
}

impl Sets {
    /// Reads which formats programs were met with, from the list that comes with the port and the player's own; new ones go there. Before the first program is loaded.
    pub fn open(&self, file: &std::path::Path, shipped: &str) {
        let mut s = self.0.write();
        s.read(shipped);
        s.read(&std::fs::read_to_string(file).unwrap_or_default());
        s.file = std::fs::OpenOptions::new().append(true).create(true).open(file).map_err(|e| gpu::say(1, &format!("which formats programs read can't be kept: {e}"))).ok();
    }
    /// What a program was met with by earlier runs.
    pub fn of(&self, program: u64) -> Vec<Vec<u32>> {
        self.0.read().known.get(&program).cloned().unwrap_or_default()
    }
    /// How many programs it knows any of.
    pub fn count(&self) -> usize {
        self.0.read().known.len()
    }
    /// The number of a program's formats; 0: nothing is known of them, or it was met with too many.
    #[inline]
    pub fn number(&self, sets: &Known, program: u64, w: &[u32]) -> u16 {
        let h = hash(w);
        for x in sets {
            let x = x.load(Acquire);
            if x & !0xFFFF == h {
                return x as u16;
            }
            if x == 0 {
                break;
            }
        }
        if w.iter().all(|x| *x == shaders::ANY_FORMAT) { 0 } else { self.add(sets, program, w) }
    }
    /// The same, noted with the program and kept for later runs.
    pub fn add(&self, sets: &Known, program: u64, w: &[u32]) -> u16 {
        let mut s = self.0.write();
        let n = match s.by.get(w) {
            Some(n) => *n,
            None if s.all.len() + 1 >= u16::MAX as usize => return 0,
            None => {
                let l: &'static [u32] = Box::leak(w.to_vec().into_boxed_slice());
                s.all.push(l);
                let n = s.all.len() as u16;
                s.by.insert(l, n);
                n
            }
        };
        let h = hash(w);
        for x in sets {
            let is = x.load(Relaxed);
            if is & !0xFFFF == h {
                return n;
            }
            if is == 0 {
                x.store(h | n as u64, Release);
                s.keep(program, w);
                return n;
            }
        }
        0
    }
    /// A set's words, for a program's constants.
    pub fn words(&self, number: u16) -> &'static [u32] {
        if number == 0 { &[] } else { self.0.read().all.get(number as usize - 1).copied().unwrap_or_default() }
    }
}
/// The numbers of the sets a program was met with so far.
pub fn numbers(sets: &Known) -> Vec<u16> {
    if !FORMATS.load(Relaxed) {
        return vec![];
    }
    sets.iter().map(|x| x.load(Acquire)).take_while(|x| *x != 0).map(|x| x as u16).collect()
}
/// What a program's work is known by in the store, made for these formats.
pub fn key(plain: u64, w: &[u32]) -> u64 {
    w.iter().fold(plain, |h, w| (h ^ (*w as u64 | 1 << 40)).wrapping_mul(0x100_0000_01b3).rotate_left(23))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sets_are_known_again() {
        let file = std::env::temp_dir().join(format!("gnm-sets-{}", std::process::id()));
        let _ = std::fs::remove_file(&file);
        let open = || {
            let s = Sets::default();
            s.open(&file, "00000000000000aa 6ffac 27fac\n");
            s
        };
        let s = open();
        assert_eq!(s.of(0xaa), [[0x6ffac, 0x27fac]]);
        let (a, b) = (Known::default(), Known::default());
        let n = s.number(&a, 0xbb, &[1, 2]);
        assert_eq!((n, s.number(&a, 0xbb, &[1, 2]), s.number(&b, 0xcc, &[1, 2]), s.words(n)), (n, n, n, &[1u32, 2][..]));
        // Nothing known of any of them: none; of one: a set.
        assert_eq!(s.number(&a, 0xbb, &[shaders::ANY_FORMAT; 2]), 0);
        let m = s.number(&a, 0xbb, &[1, shaders::ANY_FORMAT]);
        assert!(m != 0 && m != n && numbers(&a) == [n, m]);
        // No more than there is room for.
        let l: Vec<u16> = (3..20).map(|i| s.number(&a, 0xbb, &[i, i])).collect();
        assert_eq!(l.iter().filter(|n| **n != 0).count(), SETS - 2);
        assert_ne!(key(5, &[1, 2]), key(5, &[2, 1]));
        assert_eq!(key(5, &[]), 5);
        let s = open();
        assert_eq!((s.of(0xbb).len(), s.of(0xcc), s.count()), (SETS, vec![vec![1, 2]], 3));
        let _ = std::fs::remove_file(&file);
    }
}
