//! A large buffer with memory behind only those of its pages that somebody uses: a game's block of memory of gigabytes, of which programs read a few
//! hundred megabytes. What programs read elsewhere in it is zeros, what they write there is lost.
//!
//! **As long as the card has room, memory once put behind a page stays there**, though nobody uses it any more. Each time some comes or goes the driver takes 0.2 to 45 ms, and while it does whoever asks it
//! for anything else waits too: the main thread for a picture, the sender for its queue (found on 2026-12-28 in a run through the whole city: 9 of its 13 frames of more than 17 ms).
//! A card with room for all of it has all of it from the start (`Gpu::buffer` instead of `Gpu::spread`): who uses what is counted all the same, and nothing comes or goes.
//!
//! **Zeros behind what is empty** (`Zeros`). Drivers promise that reads where no memory lies give zeros, and NVIDIA's keep it. The owner's Shadow of the Colossus port lost AMD's RX 9070 with the first
//! program that read there (its first players' reports, 2026-12-30), and The Last Guardian, which has no such buffers, runs on the same PCs. So on other makers' cards one small piece of memory full of
//! zeros stands behind every part that has nothing else, which asks nothing of them but plain reads. (From that port, d873ed6, which had these buffers from here.)

use super::resources::shared;
use super::memory::Kind;
use super::{Buffer, Gpu, Memory, err};
use crate::gpu_log;
use ash::vk;
use parking_lot::Mutex;

/// Memory is taken in pieces of so many bytes, and given back when all of one is free.
const SLAB: u64 = 16 << 20;
/// How large the piece of zeros is: with 4 GiB of nothing it stands in 260 places.
const ZEROS: u64 = 16 << 20;
/// Memory full of zeros, and which kind it is.
pub(crate) struct Zeros {
    memory: vk::DeviceMemory,
    ty: u32,
}
/// It behind [from, to) of a buffer, in as many pieces as that takes.
fn zeros(z: &Zeros, from: u64, to: u64) -> impl Iterator<Item = vk::SparseMemoryBind> {
    let m = z.memory;
    (from..to).step_by(ZEROS as usize).map(move |at| vk::SparseMemoryBind::default().resource_offset(at).size((to - at).min(ZEROS)).memory(m))
}

/// Which page of memory stands behind which page of the buffer. (Plain numbers: which slab, which page of it.)
#[derive(Default)]
struct Pages {
    /// For each page of the buffer: how many use it, and what stands behind it.
    of: Vec<(u32, Option<(u32, u32)>)>,
    /// For each slab its free pages, as runs (first, how many), in order; None: there is no such slab.
    slabs: Vec<Option<Vec<(u32, u32)>>>,
    per_slab: u32,
}
/// A run of pages: the first in the buffer, how many, and the memory's slab and first page there (None: nothing any more).
type Run = (u64, u32, Option<(u32, u32)>);

impl Pages {
    fn new(pages: u64, per_slab: u32) -> Pages {
        Pages { of: vec![(0, None); pages as usize], slabs: vec![], per_slab }
    }
    /// Up to `n` pages one after another; a new slab if there are none (its number is told).
    fn some(&mut self, n: u32) -> ((u32, u32), u32, bool) {
        let best = self.slabs.iter().enumerate().filter_map(|(i, s)| Some((i, s.as_ref()?))).flat_map(|(i, s)| s.iter().enumerate().map(move |(k, r)| (i, k, r.1)));
        // (The smallest run that is long enough, else the longest.)
        if let Some((i, k, _)) = best.min_by_key(|x| if x.2 >= n { (0, x.2) } else { (1, u32::MAX - x.2) }) {
            let runs = self.slabs[i].as_mut().unwrap();
            let (first, there) = runs[k];
            let m = n.min(there);
            if m == there {
                runs.remove(k);
            } else {
                runs[k] = (first + m, there - m);
            }
            return ((i as u32, first), m, false);
        }
        let i = self.slabs.iter().position(|s| s.is_none()).unwrap_or_else(|| {
            self.slabs.push(None);
            self.slabs.len() - 1
        });
        let m = n.min(self.per_slab);
        self.slabs[i] = Some(if m < self.per_slab { vec![(m, self.per_slab - m)] } else { vec![] });
        ((i as u32, 0), m, true)
    }
    /// One more user for pages [from, to): what has to be put behind those that had none, and the slabs to be made for it; and which of them nobody else uses, though something is behind them.
    fn take(&mut self, from: u64, to: u64) -> (Vec<Run>, Vec<u32>, Vec<(u64, u32)>) {
        let (mut runs, mut new, mut again) = (vec![], vec![], Vec::<(u64, u32)>::new());
        let mut i = from;
        while i < to {
            if self.of[i as usize].1.is_some() {
                if self.of[i as usize].0 == 0 {
                    match again.last_mut() {
                        Some(r) if r.0 + r.1 as u64 == i => r.1 += 1,
                        _ => again.push((i, 1)),
                    }
                }
                self.of[i as usize].0 += 1;
                i += 1;
                continue;
            }
            let n = (i..to).take_while(|k| self.of[*k as usize].1.is_none()).count() as u32;
            let (at, m, made) = self.some(n);
            if made {
                new.push(at.0);
            }
            for k in 0..m {
                self.of[(i + k as u64) as usize] = (1, Some((at.0, at.1 + k)));
            }
            runs.push((i, m, Some(at)));
            i += m as u64;
        }
        (runs, new, again)
    }
    /// One user fewer.
    fn give(&mut self, from: u64, to: u64) {
        self.of[from as usize..to as usize].iter_mut().for_each(|p| p.0 = p.0.saturating_sub(1));
    }
    /// What nobody uses has nothing behind it from now on. The memory is free once `freed` is told.
    fn unused(&mut self) -> Vec<(u64, (u32, u32))> {
        self.of.iter_mut().enumerate().filter(|(_, p)| p.0 == 0).filter_map(|(i, p)| Some((i as u64, p.1.take()?))).collect()
    }
    /// They have it still: it couldn't be taken from behind them.
    fn stays(&mut self, l: &[(u64, (u32, u32))]) {
        l.iter().for_each(|&(i, m)| self.of[i as usize].1 = Some(m));
    }
    /// What was to come behind these (`take`) never did.
    fn never(&mut self, l: &[Run]) -> Vec<(u64, (u32, u32))> {
        l.iter().flat_map(|&(at, n, _)| at..at + n as u64).filter_map(|i| Some((i, self.of[i as usize].1.take()?))).collect()
    }
    /// Pages of memory nobody uses any more; the slabs that are empty now.
    fn freed(&mut self, l: &[(u64, (u32, u32))]) -> Vec<u32> {
        let mut empty = vec![];
        for &(_, (s, p)) in l {
            let Some(runs) = self.slabs[s as usize].as_mut() else { continue };
            let k = runs.partition_point(|r| r.0 < p);
            runs.insert(k, (p, 1));
            if k + 1 < runs.len() && runs[k].0 + runs[k].1 == runs[k + 1].0 {
                runs[k].1 += runs.remove(k + 1).1;
            }
            if k > 0 && runs[k - 1].0 + runs[k - 1].1 == runs[k].0 {
                runs[k - 1].1 += runs.remove(k).1;
            }
            if runs[..] == [(0, self.per_slab)] {
                self.slabs[s as usize] = None;
                empty.push(s);
            }
        }
        empty
    }
}
/// Pages that lost their memory, as runs.
fn runs(l: &[(u64, (u32, u32))]) -> Vec<Run> {
    let mut o: Vec<Run> = vec![];
    for &(i, _) in l {
        match o.last_mut() {
            Some(r) if r.0 + r.1 as u64 == i => r.1 += 1,
            _ => o.push((i, 1, None)),
        }
    }
    o
}

/// The memory behind a buffer made by `Gpu::spread`.
pub struct Parts {
    buffer: &'static Buffer,
    page: u64,
    bits: u32,
    /// What memory it has it has for good.
    whole: bool,
    all: Mutex<(Pages, Vec<Option<Memory>>)>,
}

impl Gpu {
    /// The piece of zeros, made when it is first asked for. None: nothing stands behind empty parts (NVIDIA's cards, or the device can't show the same memory in several places).
    fn zeros(&'static self) -> Option<&'static Zeros> {
        let make = || {
            let both = self.families();
            let info = shared(vk::BufferCreateInfo::default().size(ZEROS).usage(vk::BufferUsageFlags::TRANSFER_DST | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS), &both);
            // SAFETY: plain object creation; the memory is filled before anybody knows of it.
            unsafe {
                let raw = err("a buffer of zeros", self.dev.create_buffer(&info, None))?;
                let ty = self.memory.first_type(Kind::Device, self.dev.get_buffer_memory_requirements(raw).memory_type_bits).ok_or("no kind of memory fits")?;
                let mut flags = vk::MemoryAllocateFlagsInfo::default().flags(vk::MemoryAllocateFlags::DEVICE_ADDRESS);
                let memory = err("memory of zeros", self.dev.allocate_memory(&vk::MemoryAllocateInfo::default().allocation_size(ZEROS).memory_type_index(ty).push_next(&mut flags), None))?;
                err("memory of zeros", self.dev.bind_buffer_memory(raw, memory, 0))?;
                let b = self.made(raw, Memory::NONE, ZEROS, "zeros");
                let mut c = self.commands()?;
                c.fill_buffer(&b, 0, ZEROS, 0);
                let n = self.submit(vec![c.finish()], &[], None)?;
                if !self.wait(n) {
                    return Err("the device doesn't answer".to_string());
                }
                Ok(Zeros { memory, ty })
            }
        };
        self.zeros.get_or_init(|| self.aliased.then(make)?.map_err(|e: String| gpu_log!(1, "nothing stands behind empty parts: {e}")).ok()).as_ref()
    }
    /// What a buffer with empty parts is made with.
    pub(super) fn empty_parts(&'static self) -> vk::BufferCreateFlags {
        let f = vk::BufferCreateFlags::SPARSE_BINDING | vk::BufferCreateFlags::SPARSE_RESIDENCY;
        if self.zeros().is_some() { f | vk::BufferCreateFlags::SPARSE_ALIASED } else { f }
    }
    /// Zeros behind all of a buffer just made.
    pub(super) fn zeros_behind(&'static self, raw: vk::Buffer) {
        let Some(z) = self.zeros() else { return };
        // SAFETY: our buffer.
        let r = unsafe { self.dev.get_buffer_memory_requirements(raw) };
        if r.memory_type_bits >> z.ty & 1 == 0 || !ZEROS.is_multiple_of(r.alignment.max(1)) {
            gpu_log!(1, "nothing stands behind empty parts: they take memory {:#b} in pieces of {}, the zeros are of kind {}", r.memory_type_bits, r.alignment, z.ty);
            return;
        }
        let t = std::time::Instant::now();
        let binds: Vec<_> = zeros(z, 0, r.size).collect();
        match self.behind(raw, &binds) {
            Ok(()) => gpu_log!(0, "zeros behind {} MiB with nothing else, in {} places ({:.1} ms)", r.size >> 20, binds.len(), t.elapsed().as_secs_f64() * 1e3),
            Err(e) => gpu_log!(1, "nothing stands behind empty parts: {e}"),
        }
    }
    /// Memory for parts of a buffer; waits until it is there. (Nothing uses the parts that lose theirs: the caller's word.)
    fn behind(&self, raw: vk::Buffer, binds: &[vk::SparseMemoryBind]) -> Result<(), String> {
        let buffers = [vk::SparseBufferMemoryBindInfo::default().buffer(raw).binds(binds)];
        // SAFETY: our buffer and memory; who asked waits here until it is there.
        unsafe {
            let fence = err("fence", self.dev.create_fence(&Default::default(), None))?;
            let r = self.with_binds(|q| self.dev.queue_bind_sparse(q, &[vk::BindSparseInfo::default().buffer_binds(&buffers)], fence)).and_then(|_| self.dev.wait_for_fences(&[fence], true, u64::MAX));
            self.dev.destroy_fence(fence, None);
            err("memory behind a buffer", r)
        }
    }

    /// A buffer of `size` bytes with nothing behind it yet (`Parts`). Err: the device can't do that.
    pub fn spread(&'static self, size: u64) -> Result<Buffer, String> {
        use vk::BufferUsageFlags as U;
        if !self.sparse {
            return Err("the device can't leave parts of a buffer empty".into());
        }
        let usage = U::TRANSFER_DST | U::TRANSFER_SRC | U::SHADER_DEVICE_ADDRESS | U::STORAGE_BUFFER | U::INDEX_BUFFER | U::UNIFORM_BUFFER | U::INDIRECT_BUFFER;
        let both = self.families();
        let info = shared(vk::BufferCreateInfo::default().size(size).usage(usage).flags(self.empty_parts()), &both);
        // SAFETY: plain object creation.
        let raw = err("a buffer with empty parts", unsafe { self.dev.create_buffer(&info, None) })?;
        self.zeros_behind(raw);
        Ok(self.made(raw, Memory::NONE, size, "a block with empty parts"))
    }
}

impl Parts {
    /// `buffer`: from `Gpu::spread`, or one that has all its memory.
    pub fn new(buffer: &'static Buffer) -> Parts {
        // SAFETY: our buffer.
        let req = unsafe { buffer.gpu.dev.get_buffer_memory_requirements(buffer.raw) };
        let page = req.alignment.max(1 << 16);
        let mut pages = Pages::new(buffer.size.div_ceil(page), (SLAB / page).max(1) as u32);
        let whole = buffer.has_memory();
        if whole {
            // (Where it lies there nobody asks.)
            pages.of.fill((0, Some((0, 0))));
        }
        Parts { buffer, page, bits: req.memory_type_bits, whole, all: Mutex::new((pages, vec![])) }
    }
    fn pages(&self, (from, to): (u64, u64)) -> (u64, u64) {
        (from / self.page, to.min(self.buffer.size).div_ceil(self.page))
    }
    /// Bytes of memory behind it now.
    pub fn held(&self) -> u64 {
        if self.whole { self.buffer.size } else { self.all.lock().1.iter().flatten().count() as u64 * SLAB.max(self.page) }
    }

    /// Sees to it that there is memory behind stretches of the buffer (from, to), once more for each time it is asked. Returns those that nobody else uses:
    /// anything may stand there. Waits until it is there.
    /// Err: there is no more memory, and nothing has changed.
    pub fn back(&self, l: &[(u64, u64)]) -> Result<Vec<(u64, u64)>, String> {
        let g = self.buffer.gpu;
        let mut all = self.all.lock();
        let (pages, slabs) = &mut *all;
        let (mut new, mut again, mut done) = (vec![], vec![], Ok(()));
        for r in l.iter().filter(|r| r.1 > r.0) {
            let (from, to) = self.pages(*r);
            let (runs, made, there) = pages.take(from, to);
            again.extend(there);
            for s in made {
                let req = vk::MemoryRequirements { size: SLAB.max(self.page), alignment: self.page, memory_type_bits: self.bits };
                slabs.resize(slabs.len().max(s as usize + 1), None);
                match g.memory.alloc(&g.dev, req, Kind::Device, true, false) {
                    Ok(m) => slabs[s as usize] = Some(m),
                    Err(e) => done = Err(e),
                }
            }
            new.extend(runs);
        }
        if let Err(e) = done.and_then(|()| self.bind(&new, slabs)) {
            self.give(l, pages);
            let none = pages.never(&new);
            self.free(&none, pages, slabs);
            // (All that nobody uses goes as well: there may be enough then.)
            let _ = self.sweep(pages, slabs);
            return Err(e);
        }
        Ok(new.iter().map(|r| (r.0, r.1)).chain(again).map(|r| (r.0 * self.page, (r.0 + r.1 as u64) * self.page)).collect())
    }
    fn give(&self, l: &[(u64, u64)], pages: &mut Pages) {
        for r in l.iter().filter(|r| r.1 > r.0) {
            let (from, to) = self.pages(*r);
            pages.give(from, to);
        }
    }
    /// What nobody uses gives its memory back.
    fn sweep(&self, pages: &mut Pages, slabs: &mut [Option<Memory>]) -> Result<(), String> {
        let gone = pages.unused();
        // (A driver may refuse even that. Then the pages still lead there, and nobody else may have it.)
        if let Err(e) = self.bind(&runs(&gone), slabs) {
            pages.stays(&gone);
            return Err(e);
        }
        self.free(&gone, pages, slabs);
        Ok(())
    }
    /// All that is behind it now stays for good, used or not.
    pub fn stay(&mut self) {
        self.whole = true;
    }
    /// Bytes of a page.
    pub fn page(&self) -> u64 {
        self.page
    }
    fn free(&self, gone: &[(u64, (u32, u32))], pages: &mut Pages, slabs: &mut [Option<Memory>]) {
        for s in pages.freed(gone) {
            if let Some(m) = slabs[s as usize].take() {
                self.buffer.gpu.memory.free(&self.buffer.gpu.dev, m);
            }
        }
    }
    /// Whether there is memory behind all of a stretch.
    pub fn has(&self, from: u64, to: u64) -> bool {
        let (from, to) = self.pages((from, to));
        self.all.lock().0.of[from as usize..to as usize].iter().all(|p| p.1.is_some())
    }
    /// One user fewer for such stretches; memory nobody uses any more goes back once the card is short of it. The device must be done with it.
    pub fn let_go(&self, l: &[(u64, u64)]) -> Result<(), String> {
        let mut all = self.all.lock();
        let (pages, slabs) = &mut *all;
        self.give(l, pages);
        if self.whole || self.buffer.gpu.memory.roomy() { Ok(()) } else { self.sweep(pages, slabs) }
    }
    fn bind(&self, l: &[Run], slabs: &[Option<Memory>]) -> Result<(), String> {
        if l.is_empty() {
            return Ok(());
        }
        let g = self.buffer.gpu;
        let mut binds = vec![];
        for &(at, n, m) in l {
            let (from, bytes) = (at * self.page, (n as u64 * self.page).min(self.buffer.size.next_multiple_of(self.page) - at * self.page));
            let b = vk::SparseMemoryBind::default().resource_offset(from).size(bytes);
            match (m.and_then(|(s, p)| Some((slabs[s as usize].as_ref()?, p))), g.zeros()) {
                (Some((s, p)), _) => binds.push(b.memory(s.raw).memory_offset(s.offset + p as u64 * self.page)),
                (None, Some(z)) if self.bits >> z.ty & 1 != 0 => binds.extend(zeros(z, from, from + bytes)),
                (None, _) => binds.push(b),
            }
        }
        // (Nothing uses these pages: the caller's word for those that go, and what comes waits until they are there.)
        g.behind(self.buffer.raw, &binds)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_come_and_go() {
        let mut p = Pages::new(1000, 256);
        // More than a slab, in two.
        let (runs, new, again) = p.take(10, 310);
        assert_eq!((runs, new, again), (vec![(10, 256, Some((0, 0))), (266, 44, Some((1, 0)))], vec![0, 1], vec![]));
        // What overlaps is used twice, only the rest is new.
        assert_eq!(p.take(300, 320), (vec![(310, 10, Some((1, 44)))], vec![], vec![]));
        p.give(10, 310);
        // What nobody uses keeps what is behind it, and has it at once when it is asked for again.
        assert_eq!(p.take(100, 110), (vec![], vec![], vec![(100, 10)]));
        assert_eq!(p.take(105, 115), (vec![], vec![], vec![(110, 5)]));
        p.give(100, 110);
        p.give(105, 115);
        let gone = p.unused();
        assert_eq!((gone.len(), runs_of(&gone)), (290, vec![(10, 290, None)]));
        assert_eq!(p.freed(&gone), vec![0]);
        // The hole that is left is used again, the smallest that is long enough first.
        assert_eq!(p.take(500, 510).0, vec![(500, 10, Some((1, 0)))]);
        p.give(300, 320);
        let gone = p.unused();
        assert_eq!(runs_of(&gone), vec![(300, 20, None)]);
        assert_eq!((p.freed(&gone), p.slabs[1].clone()), (vec![], Some(vec![(10, 246)])));
        assert_eq!(p.take(0, 256).0, vec![(0, 246, Some((1, 10))), (246, 10, Some((0, 0)))]);
        // What couldn't be taken away stays, and has it at once when it is asked for again; what never came is free at once.
        let (_, _, again) = p.take(300, 305);
        assert!(again.is_empty());
        p.give(300, 305);
        let gone = p.unused();
        p.stays(&gone);
        assert_eq!(p.take(300, 305), (vec![], vec![], vec![(300, 5)]));
        let (runs, _, _) = p.take(600, 610);
        p.give(600, 610);
        let none = p.never(&runs);
        assert_eq!((none.len(), p.freed(&none), p.of[600].1), (10, vec![], None));
        p.give(300, 305);
        let gone = p.unused();
        p.freed(&gone);
        // Given back more often than taken: nothing happens.
        p.give(900, 910);
        assert!(p.unused().is_empty());
        p.give(0, 1000);
        let all = p.unused();
        assert_eq!((p.freed(&all), p.slabs.iter().flatten().count()), (vec![0, 1], 0));
    }
    fn runs_of(l: &[(u64, (u32, u32))]) -> Vec<Run> {
        runs(l)
    }
}
