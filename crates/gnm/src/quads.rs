//! Quads made into triangles: no card of ours draws them. Those without indices take a list that is always the same (`Core::quads`);
//! meshes of quads with their own list have it made into one of triangles here, once, for as long as it stays what it is.

use crate::space::Space;
use gpu::{Buffer, Gpu};
use parking_lot::Mutex;
use std::collections::HashMap;

/// Bytes for all lists made.
const ROOM: u64 = 32 << 20;

/// Where a list made lies in `buffer`, what it was made of, and in which frame that was last looked at.
#[derive(Clone, Copy)]
struct Made {
    at: u64,
    hash: u64,
    frame: u64,
}
#[derive(Default)]
struct Lists {
    made: HashMap<(u64, u32, bool), Made>,
    next: u64,
}
pub struct Turned {
    pub buffer: Buffer,
    lists: Mutex<Lists>,
}

impl Turned {
    pub fn new(g: &'static Gpu) -> Result<Turned, String> {
        Ok(Turned { buffer: g.upload_buffer(ROOM)?, lists: Mutex::default() })
    }
    /// The list for `count` indices of quads at an address of the game's, as a place in `buffer`. None: they can't be read.
    pub fn list(&self, space: &Space, address: u64, count: u32, wide: bool, frame: u64) -> Option<u64> {
        let (count, size) = (count / 4 * 4, if wide { 4 } else { 2 });
        let bytes = count as u64 * size;
        if count == 0 || address % size != 0 || space.find(address).is_none() || space.find(address + bytes - 1).is_none() {
            return None;
        }
        // SAFETY: the game's memory, looked up above; its lists of indices are whole when they are drawn with.
        let from = unsafe { std::slice::from_raw_parts(address as *const u8, bytes as usize) };
        let mut l = self.lists.lock();
        let before = l.made.get(&(address, count, wide)).copied();
        if before.is_some_and(|m| m.frame == frame) {
            return before.map(|m| m.at);
        }
        // (Another mesh may lie there by now.)
        let hash = from.as_chunks::<8>().0.iter().fold(count as u64, |h, b| (h ^ u64::from_le_bytes(*b)).wrapping_mul(0x9E37_79B9_7F4A_7C15).rotate_left(29));
        let at = match before.filter(|m| m.hash == hash) {
            Some(m) => m.at,
            None => {
                let n = (bytes / 4 * 6).next_multiple_of(16);
                if n > ROOM {
                    return None;
                }
                if l.next + n > ROOM {
                    gpu::say(1, "the lists of quads made into triangles begin anew");
                    *l = Lists::default();
                }
                let at = l.next;
                l.next += n;
                // SAFETY: the buffer's own memory, a part nobody else has.
                unsafe {
                    if wide {
                        turn(from.as_ptr() as *const u32, self.buffer.ptr().add(at as usize) as *mut u32, count);
                    } else {
                        turn(from.as_ptr() as *const u16, self.buffer.ptr().add(at as usize) as *mut u16, count);
                    }
                }
                at
            }
        };
        l.made.insert((address, count, wide), Made { at, hash, frame });
        Some(at)
    }
}
/// # Safety
/// Room for `count` indices to read and half as many again to write.
unsafe fn turn<T: Copy>(from: *const T, to: *mut T, count: u32) {
    for q in 0..count as usize / 4 {
        for (i, k) in [0, 1, 2, 0, 2, 3].into_iter().enumerate() {
            // SAFETY: the caller's word.
            unsafe { to.add(q * 6 + i).write(from.add(q * 4 + k).read()) };
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn two_triangles_for_a_quad() {
        let (q, mut t) = ([10u16, 11, 12, 13, 20, 21, 22, 23], [0u16; 12]);
        unsafe { super::turn(q.as_ptr(), t.as_mut_ptr(), 8) };
        assert_eq!(t, [10, 11, 12, 10, 12, 13, 20, 21, 22, 20, 22, 23]);
    }
}
