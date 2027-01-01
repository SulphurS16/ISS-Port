//! The game's addresses as the card sees them: windows of 4 GiB, each served by one buffer. Programs look the window up in
//! the globals (see `shaders`), the recording asks here.

use gpu::{Buffer, Gpu};
use std::sync::atomic::{AtomicPtr, AtomicU64, Ordering::*};

/// A stretch of the game's addresses and the buffer that holds it.
pub struct Region {
    pub base: u64,
    pub buffer: Buffer,
    pub twin: Twin,
}

/// What the processor has at a region's addresses.
#[derive(Clone, Copy)]
pub enum Twin {
    /// Nothing.
    No,
    /// The same memory.
    Shared,
    /// What its bytes were copied from.
    Same,
    /// The same, where this says so; elsewhere no memory.
    Where(fn(u64) -> bool),
}

// (What the programs expect of the card's table.)
const _: () = assert!(shaders::SAMPLER_TWINS == gpu::SAMPLER_TWINS && shaders::SAMPLER_MASK + 1 == 2 * gpu::SAMPLER_TWINS);

pub struct Space {
    globals: Buffer,
    /// Where probes in programs count (`shaders::Variant::probes`).
    pub probes: Buffer,
    /// Where programs that move things note how far each went (`shaders::Moves`), for the two lists of records that take turns.
    pub ways: Buffer,
    windows: [AtomicPtr<Region>; shaders::WINDOWS as usize],
    /// Windows the game's own addresses will need.
    kept: std::ops::RangeInclusive<usize>,
    /// Windows without memory.
    pub nothing: Option<Buffer>,
    /// Where the second list of records begins (`second_records`).
    second: AtomicU64,
}

impl Space {
    /// `kept`: windows that addresses chosen by the system must not lie in.
    pub fn new(g: &'static Gpu, kept: std::ops::RangeInclusive<usize>) -> Result<Space, String> {
        let globals = g.upload_buffer(gpu::GLOBALS_BYTES)?;
        g.set_globals(&globals);
        let zeros = g.upload_buffer(256)?;
        // SAFETY: both are ours, mapped and not yet in use.
        unsafe { std::ptr::write_bytes(zeros.ptr(), 0, 256) };
        // Windows without memory: 4 GiB of nothing, and some more for what begins near their end.
        let nothing = g.nothing((4 << 30) + (64 << 20));
        let probes = g.readback_buffer(64 << 10)?;
        let ways = g.buffer(shaders::WAYS as u64 * 32)?;
        let s = Space { globals, probes, ways, windows: [const { AtomicPtr::new(std::ptr::null_mut()) }; shaders::WINDOWS as usize], kept, nothing, second: AtomicU64::new(u64::MAX) };
        for w in 0..shaders::WINDOWS {
            match &s.nothing {
                Some(b) => s.row(w, b.address, b.address + b.size),
                None => s.row(w, zeros.address, zeros.address + 256),
            }
        }
        s.row(shaders::ROW_ZEROS, zeros.address, zeros.address + 256);
        s.word(shaders::ROW_IMAGES, 0, g.table_size() - 1);
        s.word(shaders::ROW_IMAGES, 2, s.probes.address as u32);
        s.word(shaders::ROW_IMAGES, 3, (s.probes.address >> 32) as u32);
        s.word(shaders::ROW_WAYS, 0, s.ways.address as u32);
        s.word(shaders::ROW_WAYS, 1, (s.ways.address >> 32) as u32);
        // (Not known yet: no list begins there.)
        s.word(shaders::ROW_WAYS, 2, u32::MAX);
        std::mem::forget(zeros);
        Ok(s)
    }

    fn word(&self, row: u32, i: u32, v: u32) {
        // SAFETY: within the globals; programs under way see the old or the new word.
        unsafe { (self.globals.ptr() as *mut u32).add((row * 4 + i) as usize).write_volatile(v) };
    }
    /// A window: where it begins for the card, and where what it shows ends.
    fn row(&self, row: u32, address: u64, end: u64) {
        let end = end - 64;
        for (i, v) in [address as u32, (address >> 32) as u32, end as u32, (end >> 32) as u32].into_iter().enumerate() {
            self.word(row, i as u32, v);
        }
    }

    /// Where the second of the two lists of records begins that programs that move things append to.
    pub fn second_records(&self, address: u64) {
        self.word(shaders::ROW_WAYS, 2, address as u32);
        self.second.store(address, Release);
    }
    /// Whether a list of records is that one.
    pub fn is_second(&self, address: u64) -> bool {
        self.second.load(Acquire) == address
    }
    /// The card's address of the notes beside a list of records.
    pub fn ways_of(&self, second: bool) -> u64 {
        self.ways.address + if second { shaders::WAYS as u64 * 16 } else { 0 }
    }

    /// Whether no region has a window that [base, base + size) needs, nor will have one. (The first window stays empty for
    /// good: what has no address reads from there.)
    pub fn free(&self, base: u64, size: u64) -> bool {
        let w = |a: u64| (a >> 32) as usize % shaders::WINDOWS as usize;
        let kept = w(crate::arena::START)..=w(crate::arena::END - 1);
        (base >> 32..=(base + size - 1) >> 32).map(|h| w(h << 32)).all(|w| w != 0 && !kept.contains(&w) && !self.kept.contains(&w) && self.windows[w].load(Acquire).is_null())
    }

    /// Lets the card see [base, base + size of the buffer). No other region may share a window of 4 GiB with it.
    pub fn add(&self, base: u64, buffer: Buffer, twin: Twin) {
        let end = base + buffer.size;
        let r = Box::leak(Box::new(Region { base, buffer, twin }));
        for w in base >> 32..=(end - 1) >> 32 {
            // (Where the window would begin: programs add the address's lower half.)
            let start = (r.buffer.address + (w << 32)).wrapping_sub(base);
            self.row((w as u32) % shaders::WINDOWS, start, r.buffer.address + r.buffer.size);
            self.windows[w as usize % shaders::WINDOWS as usize].store(r, Release);
        }
    }

    /// A word as the card will see it, where the processor can read it too.
    pub fn read(&self, address: u64) -> Option<u32> {
        let p = self.windows[(address >> 32) as usize % shaders::WINDOWS as usize].load(Acquire);
        // SAFETY: regions live as long as the program.
        let r = unsafe { p.as_ref() }?;
        let there = match r.twin {
            Twin::No => false,
            Twin::Same | Twin::Shared => true,
            Twin::Where(f) => f(address),
        };
        // SAFETY: memory of this process, by what the region says.
        (there && address & 3 == 0 && address.wrapping_sub(r.base) < r.buffer.size).then(|| unsafe { std::ptr::read_volatile(address as *const u32) })
    }

    /// Whether the processor sees what the card writes at an address.
    pub fn shared(&self, address: u64) -> bool {
        let p = self.windows[(address >> 32) as usize % shaders::WINDOWS as usize].load(Acquire);
        // SAFETY: regions live as long as the program.
        unsafe { p.as_ref() }.is_some_and(|r| matches!(r.twin, Twin::Shared))
    }

    /// The buffer that holds an address, and where in it.
    #[inline]
    pub fn find(&self, address: u64) -> Option<(&'static Buffer, u64)> {
        let p = self.windows[(address >> 32) as usize % shaders::WINDOWS as usize].load(Acquire);
        // SAFETY: regions live as long as the program.
        let r = unsafe { p.as_ref() }?;
        let at = address.wrapping_sub(r.base);
        (at < r.buffer.size).then_some((&r.buffer, at))
    }
}
