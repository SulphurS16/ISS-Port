//! Programs made for the formats a draw's buffers really have.
//!
//! The game's vertex programs fetch their vertices by formatted loads, a few each, and each load's format stands in the buffer's description, which the program reads
//! while running. Written out for every format there is, the decoding was most of a program: some 150 instructions a load, for every corner. The descriptions lie in
//! tables the processor can follow from a draw's registers, so a draw's formats are known when its pipeline is chosen: they are handed to the driver as
//! specialization constants, one for each description, and it keeps only the way those formats are read. A constant left at `ANY_FORMAT` has the program read the
//! format while running, as before. The few pixel programs with such loads go the same way.
//!
//! (After the owner's SOTC port, its `emit/formats.rs`, 5836a55, which has the thought from their First Light port, 196615b.)

use super::sources::{self, Read};
use gcn::analysis::{Prov, Ptr};

/// What no format is: a constant left so has the program read the format while running.
pub const ANY_FORMAT: u32 = u32::MAX;
/// The bits of a description's last word that say how an element is read: the channels' order, the kind of number, their widths.
pub const FORMAT_BITS: u32 = 0x7FFFF;
/// So many of a program's descriptions get a constant; the formats of others are read while running.
pub const MOST_FORMATS: usize = 12;

/// Where the formats a program's constants stand for lie: the last word of each buffer's description, in the constants' order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Formats {
    pub(super) words: Vec<Prov>,
    /// The same where each stands in a table one of the registers' pairs names: the register, where in the table the word is.
    quick: Vec<(u8, u32)>,
}

impl Formats {
    pub(super) fn of(words: Vec<Prov>) -> Formats {
        let one = |p: &Prov| match p {
            Prov::Mem(Ptr::User(r), at) => Some((*r as u8, *at)),
            _ => None,
        };
        let quick: Option<Vec<_>> = words.iter().map(one).collect();
        Formats { quick: quick.unwrap_or_default(), words }
    }
    pub fn len(&self) -> usize {
        self.words.len()
    }
    pub fn is_empty(&self) -> bool {
        self.words.is_empty()
    }

    /// The formats as a draw's registers lead to them; `ANY_FORMAT` for one that can't be read or that says nothing (yet).
    #[inline]
    pub fn read(&self, user: &[u32], read: Read) -> [u32; MOST_FORMATS] {
        let mut out = [ANY_FORMAT; MOST_FORMATS];
        let known = |w: Option<u32>| w.map(|w| w & FORMAT_BITS).filter(|w| *w != 0).unwrap_or(ANY_FORMAT);
        if self.quick.len() == self.words.len() {
            for (o, &(r, at)) in out.iter_mut().zip(&self.quick) {
                let table = user.get(r as usize).zip(user.get(r as usize + 1)).map(|(a, b)| *a as u64 | ((*b & 0xFFFF) as u64) << 32);
                *o = known(table.and_then(|t| read(t + at as u64)));
            }
        } else {
            for (o, p) in out.iter_mut().zip(&self.words) {
                *o = known(sources::value(p, user, read));
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_draws_formats_are_found_behind_its_registers() {
        // Two descriptions in the table the first registers name, one straight in the registers, one in a table another table names.
        let word = |at: u32| Prov::Mem(Ptr::User(0), at);
        let memory = |a: u64| match a {
            0x101C => Some(0xFFF8_0000 | 13 << 15 | 7 << 12 | 0xFAC),
            // (The table is there, this description isn't yet.)
            0x104C => Some(0),
            0x1080 => Some(0x3000),
            0x1084 => Some(0),
            0x300C => Some(5 << 15 | 7 << 12 | 0xFAC),
            _ => None,
        };
        let l = Formats::of(vec![word(28), word(76), word(140)]);
        assert_eq!(l.quick.len(), 3);
        let w = l.read(&[0x1000, 0], &memory);
        assert_eq!(w[..3], [13 << 15 | 7 << 12 | 0xFAC, ANY_FORMAT, ANY_FORMAT]);
        // The long way finds the same.
        let mut slow = l.clone();
        slow.quick.clear();
        assert_eq!(slow.read(&[0x1000, 0], &memory), w);
        assert_eq!(l.read(&[], &memory), [ANY_FORMAT; MOST_FORMATS]);
        let l = Formats::of(vec![word(28), Prov::User(5), Prov::Mem(Ptr::Mem(std::sync::Arc::new(Ptr::User(0)), 128), 12)]);
        assert!(l.quick.is_empty());
        assert_eq!(l.read(&[0x1000, 0, 0, 0, 0, 4 << 15 | 4 << 12 | 4], &memory)[..3], [13 << 15 | 7 << 12 | 0xFAC, 4 << 15 | 4 << 12 | 4, 5 << 15 | 7 << 12 | 0xFAC]);
    }
}
