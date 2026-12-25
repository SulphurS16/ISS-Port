//! A quick way to find things again by keys the port itself makes: what the standard library does against keys made to collide costs more than the look-up. (Each word is turned into what
//! came before and multiplied, as Firefox and rustc do it.)

use std::hash::{BuildHasherDefault, Hasher};

#[derive(Default, Clone, Copy)]
pub struct Quick(u64);
impl Quick {
    #[inline]
    fn add(&mut self, v: u64) {
        self.0 = (self.0.rotate_left(5) ^ v).wrapping_mul(0xf135_7aea_2e62_a9c5);
    }
}
impl Hasher for Quick {
    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        let mut l = bytes.chunks_exact(8);
        for c in &mut l {
            self.add(u64::from_le_bytes(c.try_into().unwrap()));
        }
        let rest = l.remainder();
        if !rest.is_empty() {
            let mut w = [0; 8];
            w[..rest.len()].copy_from_slice(rest);
            self.add(u64::from_le_bytes(w));
        }
    }
    #[inline]
    fn write_u8(&mut self, v: u8) {
        self.add(v as u64);
    }
    #[inline]
    fn write_u16(&mut self, v: u16) {
        self.add(v as u64);
    }
    #[inline]
    fn write_u32(&mut self, v: u32) {
        self.add(v as u64);
    }
    #[inline]
    fn write_u64(&mut self, v: u64) {
        self.add(v);
    }
    #[inline]
    fn write_usize(&mut self, v: usize) {
        self.add(v as u64);
    }
    /// (The multiplication leaves the best of it at the top; the map picks its place by the lowest bits.)
    #[inline]
    fn finish(&self) -> u64 {
        self.0.rotate_left(26)
    }
}
pub type Map<K, V> = std::collections::HashMap<K, V, BuildHasherDefault<Quick>>;
