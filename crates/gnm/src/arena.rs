//! Video memory for the game's buffers: addresses of their own, which only the card can follow. Each stretch of 256 MiB has a
//! window of its own among the game's addresses (`space`), so programs find it as they find the rest.

use crate::space::Space;
use gpu::{Access, Buffer, Commands, Gpu};
use parking_lot::{Mutex, RwLock, RwLockReadGuard};
use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;

/// The first window, and how many there may be (the game's own addresses end far below).
const FIRST: u64 = 0x30;
const WINDOWS: u64 = 16;
pub const START: u64 = FIRST << 32;
pub const END: u64 = (FIRST + WINDOWS) << 32;
/// The last of them hold indices alone, so that draws of many meshes can share one index buffer.
const INDICES: u64 = 4;
const STRETCH: u64 = 256 << 20;
/// Blocks begin at multiples of this: what programs want of constants, textures' descriptions and whole cache lines.
const ALIGN: u64 = 64;
/// Frames a block given back is kept for.
const KEPT: u64 = 6;
/// Staging memory is taken in pieces of this size.
const PIECE: u64 = 16 << 20;
/// Blocks that never change and aren't larger may be tables, which the processor has to read too.
const TABLE: usize = 4 << 10;
/// Such blocks' words, by address.
pub type Kept = BTreeMap<u64, Box<[u32]>>;

#[derive(Default)]
struct Blocks {
    /// The first window, how many there may be, how many stretches there are.
    first: u64,
    windows: u64,
    stretches: u64,
    /// Free room by address, and by size and address.
    holes: BTreeMap<u64, u64>,
    sizes: std::collections::BTreeSet<(u64, u64)>,
    taken: BTreeMap<u64, u64>,
    gone: VecDeque<(u64, u64)>,
    frame: u64,
    used: u64,
}

impl Blocks {
    fn hole(&mut self, at: u64, n: u64) {
        self.holes.insert(at, n);
        self.sizes.insert((n, at));
    }
    fn unhole(&mut self, at: u64) -> u64 {
        let n = self.holes.remove(&at).unwrap();
        self.sizes.remove(&(n, at));
        n
    }
    fn give(&mut self, at: u64) {
        let Some(n) = self.taken.remove(&at) else { return };
        self.used -= n;
        let (mut a, mut n) = (at, n);
        if let Some((&b, &m)) = self.holes.range(..a).next_back() {
            if b + m == a {
                self.unhole(b);
                (a, n) = (b, n + m);
            }
        }
        if self.holes.contains_key(&(a + n)) {
            n += self.unhole(a + n);
        }
        self.hole(a, n);
    }
}

/// Data for a block, on its way.
pub(crate) enum Work {
    Copy { from: Arc<Buffer>, at: u64, to: u64, n: u64 },
    Zero { to: u64, n: u64 },
}

pub struct Arena {
    g: &'static Gpu,
    /// For everything, for indices.
    blocks: [Mutex<Blocks>; 2],
    /// The piece of staging memory in use and how far it is.
    staging: Mutex<Option<(Arc<Buffer>, u64)>>,
    waiting: Mutex<Vec<Work>>,
    kept: RwLock<Kept>,
}

/// What was sent to the card since this was last asked, by the window it went to (4 GiB of the game's addresses each): how many pieces, how many bytes.
static SENT: Mutex<BTreeMap<u32, (u32, u64)>> = Mutex::new(BTreeMap::new());
pub fn sent() -> Vec<(u32, (u32, u64))> {
    std::mem::take(&mut *SENT.lock()).into_iter().collect()
}

impl Arena {
    pub fn new(g: &'static Gpu) -> Arena {
        Arena {
            g,
            blocks: [(FIRST, WINDOWS - INDICES), (FIRST + WINDOWS - INDICES, INDICES)].map(|(first, windows)| Mutex::new(Blocks { first, windows, ..Default::default() })),
            staging: Mutex::new(None),
            waiting: Mutex::default(),
            kept: RwLock::default(),
        }
    }

    pub fn has(&self, address: u64) -> bool {
        (START..END).contains(&address)
    }

    /// Room for `n` bytes; None: there is none (the caller keeps its buffer where it was).
    pub fn take(&self, space: &Space, n: u64) -> Option<u64> {
        self.take_from(0, space, n)
    }
    /// The same for indices.
    pub fn take_indices(&self, space: &Space, n: u64) -> Option<u64> {
        self.take_from(1, space, n).or_else(|| self.take_from(0, space, n))
    }
    fn take_from(&self, part: usize, space: &Space, n: u64) -> Option<u64> {
        let n = n.max(1).next_multiple_of(ALIGN);
        if n > STRETCH {
            return None;
        }
        let mut b = self.blocks[part].lock();
        let found = b.sizes.range((n, 0)..).next().map(|x| x.1);
        let at = match found {
            Some(a) => a,
            None => {
                if b.stretches == b.windows {
                    return None;
                }
                let base = (b.first + b.stretches) << 32;
                match self.g.buffer(STRETCH) {
                    Ok(x) => space.add(base, x, crate::space::Twin::No),
                    Err(e) => {
                        gpu::say(1, &format!("no more video memory for the game's buffers: {e}"));
                        return None;
                    }
                }
                b.stretches += 1;
                b.hole(base, STRETCH);
                base
            }
        };
        let have = b.unhole(at);
        if have > n {
            b.hole(at + n, have - n);
        }
        b.taken.insert(at, n);
        b.used += n;
        Some(at)
    }

    /// The game gave a block back; lists of the last frames may still read it.
    pub fn give(&self, address: u64) {
        let mut b = self.blocks[(address >> 32 >= FIRST + WINDOWS - INDICES) as usize].lock();
        let f = b.frame;
        b.gone.push_back((f, address));
    }

    pub fn frame(&self) {
        for b in &self.blocks {
            let mut b = b.lock();
            b.frame += 1;
            while b.gone.front().is_some_and(|x| x.0 + KEPT <= b.frame) {
                let a = b.gone.pop_front().unwrap().1;
                b.give(a);
                self.kept.write().remove(&a);
            }
        }
    }

    /// Bytes in use, and taken from the card.
    pub fn used(&self) -> (u64, u64) {
        self.blocks.iter().map(|b| b.lock()).fold((0, 0), |s, b| (s.0 + b.used, s.1 + b.stretches * STRETCH))
    }

    /// Fills a block with data that never changes, before the next lists.
    pub fn put_for_good(&self, address: u64, data: &[u8]) -> Result<(), String> {
        if data.len() <= TABLE {
            let words = data.chunks_exact(4).map(|w| u32::from_le_bytes([w[0], w[1], w[2], w[3]])).collect();
            self.kept.write().insert(address, words);
        }
        self.put(address, data)
    }
    /// Small blocks that never change, to be read.
    pub fn kept(&self) -> RwLockReadGuard<'_, Kept> {
        self.kept.read()
    }
    /// Where the block ends in which an address lies.
    pub fn end(&self, address: u64) -> Option<u64> {
        if !self.has(address) {
            return None;
        }
        let b = self.blocks[(address >> 32 >= FIRST + WINDOWS - INDICES) as usize].lock();
        b.taken.range(..=address).next_back().map(|(a, n)| a + n).filter(|e| *e > address)
    }

    /// Fills a block with data, before the next lists.
    pub fn put(&self, address: u64, data: &[u8]) -> Result<(), String> {
        let n = data.len() as u64;
        if n == 0 {
            return Ok(());
        }
        let (b, at) = {
            let mut s = self.staging.lock();
            match &mut *s {
                Some((b, at)) if *at + n <= b.size => {
                    let r = (b.clone(), *at);
                    *at = (*at + n).next_multiple_of(16);
                    r
                }
                _ => {
                    let b = Arc::new(self.g.staging_buffer(n.max(PIECE))?);
                    *s = Some((b.clone(), n.next_multiple_of(16)));
                    (b, 0)
                }
            }
        };
        // SAFETY: this part of the mapped buffer is ours alone; it is copied from only once this is done.
        unsafe { std::ptr::copy_nonoverlapping(data.as_ptr(), b.ptr().add(at as usize), n as usize) };
        self.waiting.lock().push(Work::Copy { from: b, at, to: address, n });
        Ok(())
    }
    /// The same from memory both sides see: the card copies it itself. What is there must stay until then.
    pub fn share(&self, from: &Arc<Buffer>, at: u64, address: u64, n: u64) {
        self.waiting.lock().push(Work::Copy { from: from.clone(), at, to: address, n });
    }
    pub fn zero(&self, address: u64, n: u64) {
        self.waiting.lock().push(Work::Zero { to: address, n: n.next_multiple_of(4) });
    }

    pub(crate) fn take_work(&self) -> Vec<Work> {
        let l = std::mem::take(&mut *self.waiting.lock());
        let mut s = SENT.lock();
        for w in &l {
            if let Work::Copy { to, n, .. } = w {
                let e = s.entry((to >> 32) as u32).or_default();
                *e = (e.0 + 1, e.1 + n);
            }
        }
        l
    }
    /// Taken, but not recorded: in front of what waits by now.
    pub(crate) fn once_more(&self, mut l: Vec<Work>) {
        let mut w = self.waiting.lock();
        l.append(&mut w);
        *w = l;
    }
    /// Records it.
    pub(crate) fn work(&self, space: &Space, c: &mut Commands, l: &[Work]) {
        if l.is_empty() {
            return;
        }
        c.buffers(Access::All, Access::CopyTo);
        c.barriers();
        let mut written = Written::default();
        // (Parts from one buffer to another go as one step.)
        let mut parts: Vec<(u64, u64, u64)> = vec![];
        let mut both: Option<(&Buffer, &'static Buffer)> = None;
        for w in l {
            let (Work::Copy { to, n, .. } | Work::Zero { to, n }) = w;
            let again = written.again(*to, *n);
            let next = match w {
                Work::Copy { from, to, .. } => space.find(*to).map(|(b, _)| (&**from, b)),
                Work::Zero { .. } => None,
            };
            let same = matches!((both, next), (Some(a), Some(b)) if std::ptr::eq(a.0, b.0) && std::ptr::eq(a.1, b.1));
            if (again || !same)
                && let Some((from, to)) = both.take()
            {
                c.copy_parts(from, to, &parts);
                parts.clear();
            }
            if again {
                // (Copies and fills of one batch go on side by side: zeroes for fresh memory could come after what was put there.)
                c.buffers(Access::CopyTo, Access::CopyTo);
                c.barriers();
            }
            match w {
                Work::Copy { at, to, n, .. } => {
                    if let (Some(x), Some((_, o))) = (next, space.find(*to)) {
                        both = Some(x);
                        parts.push((*at, o, *n));
                    }
                }
                Work::Zero { to, n } => {
                    if let Some((b, o)) = space.find(*to) {
                        c.fill_buffer(b, o, *n, 0);
                    }
                }
            }
        }
        if let Some((from, to)) = both {
            c.copy_parts(from, to, &parts);
        }
        c.buffers(Access::CopyTo, Access::All);
        // (The piece begun goes on being filled: what is copied now lies before what comes next.)
    }
}

/// Places written since the last wait.
#[derive(Default)]
struct Written(BTreeMap<u64, u64>);
impl Written {
    /// Notes another one. True: some of it was written since the last wait, so there has to be one now.
    fn again(&mut self, to: u64, n: u64) -> bool {
        let (mut from, mut end) = (to, to + n);
        if self.0.range(..end).next_back().is_some_and(|x| *x.1 > from) {
            self.0.clear();
            self.0.insert(from, end);
            return true;
        }
        // (Neighbours become one: most follow each other.)
        if let Some((a, _)) = self.0.range(..from).next_back().filter(|x| *x.1 == from).map(|x| (*x.0, *x.1)) {
            from = a;
        }
        if let Some(b) = self.0.remove(&end) {
            end = b;
        }
        self.0.insert(from, end);
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_place_written_twice_waits() {
        let mut w = Written::default();
        assert!(!w.again(0, 100) && !w.again(200, 50) && !w.again(100, 100));
        assert_eq!(w.0.iter().map(|x| (*x.0, *x.1)).collect::<Vec<_>>(), [(0, 250)]);
        assert!(!w.again(250, 1) && !w.again(300, 10));
        // Inside, over an edge, around: each time only what came since counts.
        assert!(w.again(20, 5) && !w.again(0, 20) && !w.again(300, 10) && w.again(305, 100) && w.again(0, 1000));
        assert!(!w.again(1000, 0) && !w.again(1000, 8));
    }
    #[test]
    fn holes_join_again() {
        let mut b = Blocks::default();
        b.hole(0, 1024);
        for (a, n) in [(0u64, 256u64), (256, 256), (512, 512)] {
            let h = b.unhole(a);
            if h > n {
                b.hole(a + n, h - n);
            }
            b.taken.insert(a, n);
            b.used += n;
        }
        assert!(b.holes.is_empty());
        for a in [256, 0, 512] {
            b.give(a);
        }
        assert_eq!((b.holes.get(&0), b.holes.len(), b.used), (Some(&1024), 1, 0));
    }
}
