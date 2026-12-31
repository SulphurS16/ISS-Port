//! Device memory in blocks, handed out in pieces: best fit in an ordered list of holes. What the system leaves this program of the card (`VK_EXT_memory_budget`)
//! is kept to for textures: beyond 97 % of it they lie in the processor's memory.

use super::err;
use crate::gpu_log;
use ash::vk;
use std::time::{Duration, Instant};
use parking_lot::Mutex;

const BLOCK: u64 = 128 << 20;
/// The same in the processor's memory, where little is kept for long: what is on its way to the card, and what comes back from there.
const SMALL: u64 = 32 << 20;
/// The same on cards with little memory (`SPARING`), and from how many bytes on a piece lies alone, for images and for plain data.
const SPARED: [(u64, u64); 2] = [(16 << 20, 2 << 20), (32 << 20, 8 << 20)];
/// The card has little memory: small pieces lie in small blocks, large ones alone, so that what goes leaves no holes. (More calls into the driver, which larger cards needn't pay. After the
/// owner's Shadow of the Colossus port, f081983.)
pub static SPARING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// How often the driver was asked for a block, and given one back.
pub static ASKED: [std::sync::atomic::AtomicU64; 2] = [const { std::sync::atomic::AtomicU64::new(0) }; 2];
/// How long a block with nothing in it rests before the system gets it back, in the processor's memory, on the card, and on the card where the processor writes it directly. A call into
/// the driver for one takes milliseconds, whoever needs memory waits meanwhile, and while it lasts the driver holds up everything else that is asked of it. (From the owner's First Light port,
/// 2b3b3b9. Until 2026-12-24 empty blocks went back at once.)
const REST: [Duration; 3] = [Duration::from_secs(20), Duration::from_secs(10), Duration::from_secs(3)];
/// The largest single pieces play takes one after another as the game's buffers grow (`gnm::arena`): one lies ready.
const STRETCH: u64 = 256 << 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    /// Fastest for the device.
    Device,
    /// Written by the processor in order, read by the device: in video memory where that can be written directly.
    Upload,
    /// The same, for the device to copy from: never in video memory's directly written part, which is small on many PCs.
    Staging,
    /// Written by the device, read by the processor.
    Readback,
}

#[derive(Clone, Copy, Debug)]
pub struct Memory {
    pub(crate) raw: vk::DeviceMemory,
    pub(crate) offset: u64,
    pub(crate) size: u64,
    pub(crate) ptr: *mut u8,
    block: u32,
}

impl Memory {
    pub(crate) const NONE: Memory = Memory { raw: vk::DeviceMemory::null(), offset: 0, size: 0, ptr: std::ptr::null_mut(), block: u32::MAX };
    /// An allocation of its own, outside the blocks.
    pub(crate) fn own(raw: vk::DeviceMemory, size: u64, ptr: *mut u8) -> Memory {
        Memory { raw, offset: 0, size, ptr, block: u32::MAX - 1 }
    }
}

unsafe impl Send for Memory {}
unsafe impl Sync for Memory {}

/// A piece of memory the processor can write.
#[derive(Clone, Copy, Debug)]
pub struct MappedRange {
    pub ptr: *mut u8,
    pub size: u64,
}

/// `GPU_MEMORY_TRACE=file`: every piece taken and given back, a line each, into `file.PROCESS`, to try other ways of placing them on (`tools/places_sim.py`).
fn trace(line: std::fmt::Arguments) {
    use std::io::Write;
    static TO: std::sync::OnceLock<Option<Mutex<std::io::BufWriter<std::fs::File>>>> = std::sync::OnceLock::new();
    let to = TO.get_or_init(|| std::env::var("GPU_MEMORY_TRACE").ok().and_then(|p| std::fs::File::create(format!("{p}.{}", std::process::id())).ok()).map(|f| Mutex::new(std::io::BufWriter::new(f))));
    if let Some(f) = to {
        let _ = writeln!(f.lock(), "{line}");
    }
}

struct Block {
    raw: vk::DeviceMemory,
    size: u64,
    ptr: *mut u8,
    ty: u32,
    /// Images laid out for speed and plain data never share a block.
    linear: bool,
    /// (offset, size), by offset.
    holes: Vec<(u64, u64)>,
    whole: bool,
    /// Nothing has lain in it since then.
    empty: Option<Instant>,
}

pub(crate) struct Allocator {
    props: vk::PhysicalDeviceMemoryProperties,
    blocks: Mutex<Vec<Option<Block>>>,
    direct: u64,
    /// Buffers may be asked for their addresses.
    addresses: bool,
    used: std::sync::atomic::AtomicU64,
    direct_used: std::sync::atomic::AtomicU64,
    /// When the driver last refused a block of the card's memory that is written directly: other programs use the same small part of it (214 MiB in all where the board
    /// doesn't open up the whole card). Not asked for again for a while.
    direct_refused: Mutex<Option<Instant>>,
    /// Where to ask how much of each heap the system leaves this program and how much it uses (`VK_EXT_memory_budget`).
    budget: Option<(ash::Instance, vk::PhysicalDevice)>,
    /// The last answer: when, each heap's budget and use, and what has been taken since.
    budget_seen: Mutex<Option<Seen>>,
    /// For tests: so much of the card's own memory and no more, as a smaller card has (`GPU_CARD_MB`); as if the system left so much of it (`GPU_BUDGET_MB`). 0: as it is.
    limits: [u64; 2],
    /// Blocks of the card's memory refused for a limit or the system's budget.
    pub refused: std::sync::atomic::AtomicU64,
    /// So many blocks lie ready for what is on its way to the card (`ready`); 0: nothing is kept ready.
    kept: std::sync::atomic::AtomicUsize,
}
type Heaps = [u64; vk::MAX_MEMORY_HEAPS];
type Seen = (Instant, Heaps, Heaps, u64);

unsafe impl Send for Allocator {}
unsafe impl Sync for Allocator {}

impl Allocator {
    pub fn new(props: vk::PhysicalDeviceMemoryProperties, addresses: bool, direct: u64, budget: Option<(ash::Instance, vk::PhysicalDevice)>) -> Allocator {
        let limits = ["GPU_CARD_MB", "GPU_BUDGET_MB"].map(|n| std::env::var(n).ok().and_then(|v| v.trim().parse::<u64>().ok()).map_or(0, |mb| mb << 20));
        if limits != [0; 2] {
            gpu_log!(0, "the card taken for a smaller one: {} MiB (GPU_CARD_MB), of which the system leaves {} (GPU_BUDGET_MB; 0: as it is)", limits[0] >> 20, limits[1] >> 20);
        }
        Allocator { props, blocks: Mutex::new(Vec::new()), direct, addresses, used: Default::default(), direct_used: Default::default(), direct_refused: Default::default(), budget, budget_seen: Default::default(), limits, refused: Default::default(), kept: Default::default() }
    }

    /// How much of a heap the system leaves this program and how much it uses (asked at most four times a second, with what has been taken since): none without the
    /// extension, or where the answer makes no sense.
    fn heap_budget(&self, heap: u32) -> Option<(u64, u64)> {
        let (instance, pdev) = self.budget.as_ref()?;
        let mut seen = self.budget_seen.lock();
        if seen.as_ref().is_none_or(|s| s.0.elapsed().as_millis() >= 250) {
            let mut b = vk::PhysicalDeviceMemoryBudgetPropertiesEXT::default();
            let mut p = vk::PhysicalDeviceMemoryProperties2::default().push_next(&mut b);
            // SAFETY: a plain query of the device the extension was asked for on.
            unsafe { instance.get_physical_device_memory_properties2(*pdev, &mut p) };
            *seen = Some((Instant::now(), b.heap_budget, b.heap_usage, 0));
        }
        let s = seen.as_ref()?;
        let size = self.props.memory_heaps[heap as usize].size;
        let (mut budget, used) = (s.1[heap as usize], s.2[heap as usize] + s.3);
        let limit = self.limits.into_iter().filter(|l| *l != 0).min();
        if let Some(l) = limit.filter(|_| self.props.memory_heaps[heap as usize].flags.contains(vk::MemoryHeapFlags::DEVICE_LOCAL)) {
            budget = budget.min(l);
        }
        (budget >= 256 << 20 && budget <= size).then_some((budget, used))
    }
    /// The card's largest heap: what the system leaves this program of it and how much it uses.
    pub fn card_budget(&self) -> Option<(u64, u64)> {
        let heaps = &self.props.memory_heaps[..self.props.memory_heap_count as usize];
        let i = (0..heaps.len()).filter(|&i| heaps[i].flags.contains(vk::MemoryHeapFlags::DEVICE_LOCAL)).max_by_key(|&i| heaps[i].size)?;
        self.heap_budget(i as u32)
    }
    /// What the system counts of the card's largest heap for this program beyond our own blocks there, asked at once: what the driver takes for itself. (From the owner's Shadow of the
    /// Colossus port, c6497ee.)
    pub fn beside(&self) -> Option<i64> {
        let (instance, pdev) = self.budget.as_ref()?;
        let mut b = vk::PhysicalDeviceMemoryBudgetPropertiesEXT::default();
        let mut p = vk::PhysicalDeviceMemoryProperties2::default().push_next(&mut b);
        let heaps = &self.props.memory_heaps[..self.props.memory_heap_count as usize];
        let i = (0..heaps.len()).filter(|&i| heaps[i].flags.contains(vk::MemoryHeapFlags::DEVICE_LOCAL)).max_by_key(|&i| heaps[i].size)?;
        let ours: u64 = self.blocks.lock().iter().flatten().filter(|x| self.props.memory_types[x.ty as usize].heap_index as usize == i).map(|x| x.size).sum();
        // SAFETY: a plain question about the device the extension was asked for on.
        unsafe { instance.get_physical_device_memory_properties2(*pdev, &mut p) };
        Some(b.heap_usage[i] as i64 - ours as i64)
    }
    /// The blocks by their kind: whether on the card, whether the processor writes them directly, plain data or images, whether each holds one piece alone; how many, MB, MB of them empty, MB
    /// that rest whole.
    pub fn told(&self) -> Vec<String> {
        let mut by = std::collections::BTreeMap::<(bool, bool, bool, bool), [u64; 4]>::new();
        for b in self.blocks.lock().iter().flatten() {
            let seen = self.props.memory_types[b.ty as usize].property_flags.contains(vk::MemoryPropertyFlags::HOST_VISIBLE);
            let e = by.entry((!self.on_card(b.ty), seen, b.linear, b.whole)).or_default();
            let free: u64 = b.holes.iter().map(|h| h.1).sum();
            (e[0], e[1], e[2], e[3]) = (e[0] + 1, e[1] + b.size, e[2] + free, e[3] + if b.empty.is_some() { b.size } else { 0 });
        }
        let word = |(pc, seen, linear, alone): &(bool, bool, bool, bool)| {
            format!("{}{}, {}{}", if *pc { "the PC's memory" } else { "the card's" }, if *seen && !*pc { ", written directly" } else { "" }, if *linear { "plain data" } else { "images" }, if *alone { ", alone" } else { "" })
        };
        by.iter().map(|(k, v)| format!("{} blocks, {} MB, {} of them empty ({} rest whole): {}", v[0], v[1] >> 20, v[2] >> 20, v[3] >> 20, word(k))).collect()
    }
    /// How much memory the card has: its largest heap, or what a test says it has.
    pub fn card(&self) -> u64 {
        let l = self.props.memory_heaps[..self.props.memory_heap_count as usize].iter();
        let all = l.filter(|h| h.flags.contains(vk::MemoryHeapFlags::DEVICE_LOCAL)).map(|h| h.size).max().unwrap_or(0);
        if self.limits[0] != 0 { all.min(self.limits[0]) } else { all }
    }
    /// Whether a memory type lies in the card's own memory.
    fn on_card(&self, ty: u32) -> bool {
        self.props.memory_heaps[self.props.memory_types[ty as usize].heap_index as usize].flags.contains(vk::MemoryHeapFlags::DEVICE_LOCAL)
    }
    /// Whether a block more would go beyond what there is, or beyond what the system leaves this program of it. Beyond that the system moves pieces to and fro while
    /// they are drawn with, a stall each time: `spill`, what may just as well lie in the processor's memory, goes there instead, as if the card were full.
    fn too_much(&self, ty: u32, bytes: u64, spill: bool) -> bool {
        if !self.on_card(ty) {
            return false;
        }
        let held = || self.blocks.lock().iter().flatten().filter(|b| self.on_card(b.ty)).map(|b| b.size).sum::<u64>();
        let (most, used) = if self.limits[0] != 0 && held() + bytes > self.limits[0] {
            (self.limits[0], held())
        } else {
            match self.heap_budget(self.props.memory_types[ty as usize].heap_index) {
                Some((most, used)) if spill && used + bytes > most / 100 * 97 => (most, used),
                _ => return false,
            }
        };
        if self.refused.fetch_add(1, std::sync::atomic::Ordering::Relaxed) < 4 {
            gpu_log!(0, "{} MiB more of the card's memory not taken: {} of {} MiB in use", bytes >> 20, used >> 20, most >> 20);
        }
        true
    }

    pub fn used(&self) -> (u64, u64) {
        let reserved = self.blocks.lock().iter().flatten().map(|b| b.size).sum();
        (self.used.load(std::sync::atomic::Ordering::Relaxed), reserved)
    }

    /// Memory types fit for a kind, best first.
    fn types(&self, kind: Kind, bits: u32) -> Vec<u32> {
        use vk::MemoryPropertyFlags as F;
        let direct_left = self.direct.saturating_sub(self.direct_used.load(std::sync::atomic::Ordering::Relaxed)) > self.direct / 4
            && (kind != Kind::Upload || self.direct_refused.lock().is_none_or(|t| t.elapsed().as_secs() >= 10));
        let mut l: Vec<(i32, u32)> = self
            .props
            .memory_types_as_slice()
            .iter()
            .enumerate()
            .filter(|(i, _)| bits & 1 << i != 0)
            .filter_map(|(i, t)| {
                let f = t.property_flags;
                let has = |x: F| f.contains(x);
                let s = match kind {
                    Kind::Device => has(F::DEVICE_LOCAL) as i32 * 4 - has(F::HOST_VISIBLE) as i32,
                    Kind::Upload if has(F::HOST_VISIBLE | F::HOST_COHERENT) => (has(F::DEVICE_LOCAL) && direct_left) as i32 * 4 - has(F::HOST_CACHED) as i32 - (has(F::DEVICE_LOCAL) && !direct_left) as i32 * 2,
                    Kind::Staging if has(F::HOST_VISIBLE | F::HOST_COHERENT) => 4 - has(F::DEVICE_LOCAL) as i32 * 4 - has(F::HOST_CACHED) as i32,
                    Kind::Readback if has(F::HOST_VISIBLE | F::HOST_COHERENT) => has(F::HOST_CACHED) as i32 * 4 - has(F::DEVICE_LOCAL) as i32,
                    _ => return None,
                };
                // (Memory for special uses comes after everything else.)
                let odd = (f & !(F::DEVICE_LOCAL | F::HOST_VISIBLE | F::HOST_COHERENT | F::HOST_CACHED)).is_empty();
                Some((if odd { s } else { s - 100 }, i as u32))
            })
            .collect();
        l.sort_by_key(|x| std::cmp::Reverse(x.0));
        l.into_iter().map(|x| x.1).collect()
    }

    /// The kind of memory among `bits` that suits best.
    pub fn first_type(&self, kind: Kind, bits: u32) -> Option<u32> {
        self.types(kind, bits).first().copied()
    }

    /// The kind of memory among `bits` that both sides see at once, cached by the processor if there is a choice.
    pub fn shared_type(&self, bits: u32) -> Option<u32> {
        use vk::MemoryPropertyFlags as F;
        let l = self.props.memory_types_as_slice();
        (0..l.len() as u32).filter(|i| bits >> i & 1 != 0 && l[*i as usize].property_flags.contains(F::HOST_VISIBLE | F::HOST_COHERENT)).max_by_key(|&i| l[i as usize].property_flags.contains(F::HOST_CACHED))
    }

    /// `spill`: it may lie in the processor's memory once what the system leaves of the card is used up (pictures only read from: textures). What is drawn into stays
    /// on the card all the same: from the processor's memory that brings a game down to a few frames a second. (After the owner's Bloodborne port, `crates/gpu` there.)
    pub fn alloc(&self, dev: &ash::Device, req: vk::MemoryRequirements, kind: Kind, linear: bool, spill: bool) -> Result<Memory, String> {
        let types = self.types(kind, req.memory_type_bits);
        for &ty in &types {
            if let Some(m) = self.alloc_from(dev, req, ty, linear, spill)? {
                trace(format_args!("+ {} {} {} {} {} {ty}", m.block, m.offset, m.size, req.alignment, if linear { "Linear" } else { "Images" }));
                self.used.fetch_add(m.size, std::sync::atomic::Ordering::Relaxed);
                return Ok(m);
            }
        }
        Err(format!("out of memory for {} bytes ({kind:?})", req.size))
    }

    fn alloc_from(&self, dev: &ash::Device, req: vk::MemoryRequirements, ty: u32, linear: bool, spill: bool) -> Result<Option<Memory>, String> {
        let align = req.alignment.max(1);
        let size = req.size.next_multiple_of(align.min(4096));
        let sparing = self.on_card(ty) && SPARING.load(std::sync::atomic::Ordering::Relaxed);
        // (What is copied from comes in pieces of 16 MiB, two to a block. Until 2026-12-28 each was a call into the driver of its own.)
        let (block, alone) = if !self.on_card(ty) { (SMALL, SMALL + 1) } else if sparing { SPARED[linear as usize] } else { (BLOCK, BLOCK / 4 + 1) };
        let big = size >= alone;
        let mut blocks = self.blocks.lock();
        if big {
            // One of about that size that rests: the smallest.
            let fits = |x: &Block| x.whole && x.empty.is_some() && x.ty == ty && x.linear == linear && x.size >= size && x.size - size <= size / 4;
            let found = blocks.iter().enumerate().filter_map(|(i, x)| x.as_ref().filter(|x| fits(x)).map(|x| (x.size, i))).min();
            if let Some((_, i)) = found {
                let x = blocks[i].as_mut().unwrap();
                x.empty = None;
                x.holes = if x.size > size { vec![(size, x.size - size)] } else { vec![] };
                return Ok(Some(Memory { raw: x.raw, offset: 0, size, ptr: x.ptr, block: i as u32 }));
            }
        } else {
            // The smallest hole that fits; where holes count, one in the fullest block, so that the others empty.
            let mut best: Option<((u64, u64), usize, usize, u64)> = None;
            for (b, x) in blocks.iter().enumerate() {
                let Some(x) = x else { continue };
                if x.ty != ty || x.linear != linear || x.whole {
                    continue;
                }
                let free = if sparing { x.holes.iter().map(|h| h.1).sum() } else { 0 };
                for (h, &(o, n)) in x.holes.iter().enumerate() {
                    let at = o.next_multiple_of(align);
                    if at + size <= o + n && best.is_none_or(|y| (free, n) < y.0) {
                        best = Some(((free, n), b, h, at));
                    }
                }
            }
            if let Some((_, b, h, at)) = best {
                let x = blocks[b].as_mut().unwrap();
                x.empty = None;
                let (o, n) = x.holes.remove(h);
                let mut i = h;
                if at > o {
                    x.holes.insert(i, (o, at - o));
                    i += 1;
                }
                if at + size < o + n {
                    x.holes.insert(i, (at + size, o + n - at - size));
                }
                return Ok(Some(Memory { raw: x.raw, offset: at, size, ptr: if x.ptr.is_null() { x.ptr } else { x.ptr.wrapping_add(at as usize) }, block: b as u32 }));
            }
        }
        let heap = self.props.memory_heaps[self.props.memory_types[ty as usize].heap_index as usize].size;
        let bytes = if big { size } else { block.min(heap / 16).max(size) };
        // (From here on without the others waiting: the driver takes its time.)
        drop(blocks);
        let Some((raw, ptr)) = self.taken(dev, ty, linear, bytes, spill)? else { return Ok(None) };
        let holes = if bytes > size { vec![(size, bytes - size)] } else { vec![] };
        let i = self.put(Block { raw, size: bytes, ptr, ty, linear, holes, whole: big, empty: None });
        Ok(Some(Memory { raw, offset: 0, size, ptr, block: i as u32 }))
    }
    /// A block from the driver, mapped where it can be. None: there is no room, or it is refused.
    fn taken(&self, dev: &ash::Device, ty: u32, linear: bool, bytes: u64, spill: bool) -> Result<Option<(vk::DeviceMemory, *mut u8)>, String> {
        let t = self.props.memory_types[ty as usize];
        let mappable = t.property_flags.contains(vk::MemoryPropertyFlags::HOST_VISIBLE);
        let direct = mappable && t.property_flags.contains(vk::MemoryPropertyFlags::DEVICE_LOCAL);
        if self.too_much(ty, bytes, spill) && (self.give_back(dev, t.heap_index) == 0 || self.too_much(ty, bytes, spill)) {
            return Ok(None);
        }
        let t0 = Instant::now();
        ASKED[0].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        // SAFETY: a plain allocation, mapped for its whole life where it can be.
        unsafe {
            let mut flags = vk::MemoryAllocateFlagsInfo::default().flags(vk::MemoryAllocateFlags::DEVICE_ADDRESS);
            let mut info = vk::MemoryAllocateInfo::default().allocation_size(bytes).memory_type_index(ty);
            if linear && self.addresses {
                info = info.push_next(&mut flags);
            }
            let mut r = dev.allocate_memory(&info, None);
            if r.is_err() && self.give_back(dev, t.heap_index) > 0 {
                r = dev.allocate_memory(&info, None);
            }
            let raw = match r {
                Ok(m) => m,
                Err(e) => {
                    gpu_log!(1, "memory type {ty}: {} MiB refused ({e})", bytes >> 20);
                    if direct {
                        *self.direct_refused.lock() = Some(Instant::now());
                    }
                    return Ok(None);
                }
            };
            let ptr = if mappable { err("map", dev.map_memory(raw, 0, vk::WHOLE_SIZE, vk::MemoryMapFlags::empty()))? as *mut u8 } else { std::ptr::null_mut() };
            if t0.elapsed().as_micros() > 2000 {
                gpu_log!(0, "a block of {} MiB (type {ty}) took {:.1} ms", bytes >> 20, t0.elapsed().as_secs_f64() * 1e3);
            }
            if direct {
                self.direct_used.fetch_add(bytes, std::sync::atomic::Ordering::Relaxed);
            }
            if self.on_card(ty)
                && let Some(s) = self.budget_seen.lock().as_mut()
            {
                s.3 += bytes;
            }
            Ok(Some((raw, ptr)))
        }
    }
    /// Among the others: at which place.
    fn put(&self, block: Block) -> usize {
        let mut blocks = self.blocks.lock();
        match blocks.iter().position(|b| b.is_none()) {
            Some(i) => {
                blocks[i] = Some(block);
                i
            }
            None => {
                blocks.push(Some(block));
                blocks.len() - 1
            }
        }
    }

    // **Ready before anybody needs it** (2026-12-28). A call into the driver for a block takes 2 to 140 ms in the middle of play, whoever needs the memory waits, and everybody else who asks the driver for
    // something too: a scene stood still for a moment now and then (found by the owner's SOTC, Demon's Souls and The Last Guardian ports; here 102 calls of more than 2 ms in one tour of 14 minutes). So
    // blocks for what is on its way to the card are there from the start and stay, and of each kind of the card's memory in use the next block is taken ahead, by a thread nobody waits for.

    /// From now on so many blocks lie ready for what is on its way to the card. (For play; whoever only prepares programs needs none.)
    pub fn keep_ready(&self, blocks: usize) {
        self.kept.store(blocks, std::sync::atomic::Ordering::Relaxed);
    }
    /// The kind of memory that is copied from, where it lies in the PC's.
    fn copied_from(&self) -> Option<u32> {
        self.types(Kind::Staging, u32::MAX).first().copied().filter(|t| !self.on_card(*t))
    }
    /// One block more of what is to lie ready, where one is missing. False: all is there.
    pub fn ahead(&self, dev: &ash::Device) -> bool {
        let kept = self.kept.load(std::sync::atomic::Ordering::Relaxed);
        if kept == 0 {
            return false;
        }
        let from = self.copied_from();
        let sparing = SPARING.load(std::sync::atomic::Ordering::Relaxed);
        // (Asked before the blocks are held.)
        let room = !sparing && self.card_budget().is_none_or(|(budget, used)| used + 4 * BLOCK < budget / 100 * 80);
        let device = self.types(Kind::Device, u32::MAX).first().copied();
        let next = {
            let blocks = self.blocks.lock();
            let these = |ty: u32, linear: bool, whole: bool| blocks.iter().flatten().filter(move |b| b.ty == ty && b.linear == linear && b.whole == whole && (!whole || b.size == STRETCH));
            let empty = |ty: u32, linear: bool, whole: bool| these(ty, linear, whole).filter(|b| b.empty.is_some()).count();
            match (from, device.filter(|_| room)) {
                // (So many in all, used or not, and one more only where none of them is empty: a new part of the city takes some for a moment, and for each that was made then and given back later the driver
                // was asked twice.)
                (Some(ty), _) if these(ty, true, false).count() < kept || empty(ty, true, false) == 0 => Some((ty, true, SMALL, false)),
                (_, Some(ty)) if empty(ty, false, false) == 0 => Some((ty, false, BLOCK, false)),
                (_, Some(ty)) if empty(ty, true, false) == 0 => Some((ty, true, BLOCK, false)),
                (_, Some(ty)) if empty(ty, true, true) == 0 => Some((ty, true, STRETCH, true)),
                _ => None,
            }
        };
        let Some((ty, linear, bytes, whole)) = next else { return false };
        match self.taken(dev, ty, linear, bytes, true) {
            Ok(Some((raw, ptr))) => {
                self.put(Block { raw, size: bytes, ptr, ty, linear, holes: vec![(0, bytes)], whole, empty: Some(Instant::now()) });
                true
            }
            // (There is none now: nobody asks again and again.)
            _ => {
                self.keep_ready(0);
                false
            }
        }
    }

    pub fn free(&self, dev: &ash::Device, m: Memory) {
        if m.block == u32::MAX {
            return;
        }
        if m.block == u32::MAX - 1 {
            // SAFETY: its one buffer is gone.
            unsafe { dev.free_memory(m.raw, None) };
            return;
        }
        self.used.fetch_sub(m.size, std::sync::atomic::Ordering::Relaxed);
        trace(format_args!("- {} {} {}", m.block, m.offset, m.size));
        let mut blocks = self.blocks.lock();
        let b = blocks[m.block as usize].as_mut().unwrap();
        let i = b.holes.partition_point(|h| h.0 < m.offset);
        b.holes.insert(i, (m.offset, m.size));
        if i + 1 < b.holes.len() && b.holes[i].0 + b.holes[i].1 == b.holes[i + 1].0 {
            b.holes[i].1 += b.holes[i + 1].1;
            b.holes.remove(i + 1);
        }
        if i > 0 && b.holes[i - 1].0 + b.holes[i - 1].1 == b.holes[i].0 {
            b.holes[i - 1].1 += b.holes[i].1;
            b.holes.remove(i);
        }
        if b.holes == [(0, b.size)] {
            b.empty = Some(Instant::now());
        }
    }

    /// The card has so much left that what was taken of it may stay, used or not: the next part of the city wants it again, and each call for it into the driver holds up all others for a moment.
    pub fn roomy(&self) -> bool {
        self.card_budget().is_some_and(|(budget, used)| used <= budget / 100 * 70)
    }
    /// It is nearly full: none of its own rests at all. (Between `roomy` and this nothing changes. The next block is taken ahead up to 80 % (`ahead`), so it can't be one that goes at once. Until the evening
    /// of 2026-12-28 this began where `roomy` ends, and on cards of 8 and 12 GB the driver was asked for the same 256 MB again and again, 8 to 32 times a second by the arithmetic.)
    fn tight(&self) -> bool {
        let most = if SPARING.load(std::sync::atomic::Ordering::Relaxed) { 70 } else { 85 };
        self.card_budget().is_some_and(|(budget, used)| used > budget / 100 * most)
    }
    /// Gives one block back that has rested long enough (called again and again by the cleaner's thread, which nobody waits for). One of each kind always stays, and what lies ready (`ahead`); where the
    /// card is nearly full none of its own rests at all, and where it has room all of its own stay (until 2026-12-28 for ten seconds: a run through the city stood still for up to 18 ms where they went).
    pub fn tidy(&self, dev: &ash::Device) {
        let (roomy, tight) = (self.roomy(), self.tight());
        let from = self.copied_from();
        let gone = {
            let mut blocks = self.blocks.lock();
            let long = |x: &Block| {
                let direct = self.props.memory_types[x.ty as usize].property_flags.contains(vk::MemoryPropertyFlags::HOST_VISIBLE);
                let rest = match (self.on_card(x.ty), tight) {
                    (true, _) if roomy => return false,
                    (true, true) => Duration::ZERO,
                    (true, false) => REST[1 + direct as usize],
                    (false, _) => REST[0],
                };
                x.empty.is_some_and(|t| t.elapsed() >= rest)
            };
            let kept = self.kept.load(std::sync::atomic::Ordering::Relaxed);
            let ready = |x: &Block| match x.whole {
                true if kept == 0 || tight || x.size != STRETCH => 0,
                _ => 1,
            };
            let copied_from = |x: &Block| x.linear && !x.whole && from == Some(x.ty);
            let last = |x: &Block| copied_from(x) && blocks.iter().flatten().filter(|y| copied_from(y)).count() <= kept || blocks.iter().flatten().filter(|y| y.ty == x.ty && y.linear == x.linear && y.whole == x.whole && (!x.whole || y.size == x.size) && y.empty.is_some()).count() <= ready(x);
            let found = blocks.iter().position(|b| b.as_ref().is_some_and(|x| long(x) && !last(x)));
            found.and_then(|i| blocks[i].take())
        };
        if let Some(b) = gone {
            self.drop_block(dev, b);
        }
    }
    /// Gives back every block of a heap that rests: there is no room for more. How many.
    fn give_back(&self, dev: &ash::Device, heap: u32) -> usize {
        let l: Vec<Block> = {
            let mut blocks = self.blocks.lock();
            let here = |x: &Block| x.empty.is_some() && self.props.memory_types[x.ty as usize].heap_index == heap;
            blocks.iter_mut().filter(|b| b.as_ref().is_some_and(here)).filter_map(|b| b.take()).collect()
        };
        let n = l.len();
        l.into_iter().for_each(|b| self.drop_block(dev, b));
        if n > 0 {
            // (What the system said before no longer holds.)
            *self.budget_seen.lock() = None;
        }
        n
    }
    fn drop_block(&self, dev: &ash::Device, b: Block) {
        let t = self.props.memory_types[b.ty as usize].property_flags;
        if t.contains(vk::MemoryPropertyFlags::DEVICE_LOCAL | vk::MemoryPropertyFlags::HOST_VISIBLE) {
            self.direct_used.fetch_sub(b.size, std::sync::atomic::Ordering::Relaxed);
        }
        let t0 = Instant::now();
        ASKED[1].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        // SAFETY: nothing lies in it, and nobody finds it any more.
        unsafe { dev.free_memory(b.raw, None) };
        if t0.elapsed().as_micros() > 2000 {
            gpu_log!(0, "a block of {} MiB (type {}) took {:.1} ms to give back", b.size >> 20, b.ty, t0.elapsed().as_secs_f64() * 1e3);
        }
    }
}
