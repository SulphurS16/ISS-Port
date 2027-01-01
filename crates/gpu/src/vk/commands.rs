//! Recording and submitting. One recording has one thread; different ones are made in parallel.

use super::pipeline::{compare_index, stencil_op};
use super::open::{BESIDE, COPIES, MAIN};
use super::resources::{Buffer, Image, View, compare};
use super::{Gpu, Pipeline, err};
use crate::gpu_log;
use crate::{Access, Load, RasterState, Rect, Region, Topology, Viewport};
use ash::vk;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering::*};
use std::time::{Duration, Instant};

pub(crate) struct Recorder {
    pub pool: vk::CommandPool,
    pub raw: vk::CommandBuffer,
    /// The tables its steps hand pieces out by (`Commands::copy_all`), and how much of the last one is written. They are written anew with the recording.
    tables: Vec<Buffer>,
    used: u64,
}
/// A piece of memory and where it goes: from a byte of one buffer on to a byte of another one on, so many bytes.
#[derive(Clone, Copy)]
pub struct Piece<'a> {
    pub from: &'a Buffer,
    pub at: u64,
    pub to: &'a Buffer,
    pub offset: u64,
    pub size: u64,
}
/// What one group of the step that hands pieces out takes, how large a piece it takes at all, how large a table is.
const STRETCH: u64 = 256;
const LONGEST: u64 = 256 << 10;
const TABLE: u64 = 64 << 10;

pub struct Commands {
    gpu: &'static Gpu,
    r: Option<Recorder>,
    cmd: vk::CommandBuffer,
    images: Vec<vk::ImageMemoryBarrier2<'static>>,
    /// Stages and accesses of memory barriers asked for since the last `barriers`.
    memory: vk::MemoryBarrier2<'static>,
    /// For the second queue's family, which computes only; for the third's, which only copies (then both).
    pub(crate) compute_only: bool,
    copies_only: bool,
    again: bool,
    begun: Option<Begun>,
    /// Images with a layout of their own that are out of it just now (`Image::apart`).
    out: Vec<vk::Image>,
    /// Something was waited for without the card's front end being told of it (`counts`); as a recording begins nobody knows. And whether the pass under way was only taken up again here.
    owed: bool,
    resumed: bool,
    /// For the pass begun next: what says how large the blocks are in each tile of it, and how wide a tile is.
    rate: Option<(vk::ImageView, u32)>,
}
/// One that is thrown away unfinished may be begun again.
impl Drop for Commands {
    fn drop(&mut self) {
        if let Some(r) = self.r.take() {
            self.gpu.stock(self.compute_only, self.copies_only).lock().give(0, r);
        }
    }
}

// SAFETY: a recording moves between threads only as a whole.
unsafe impl Send for Commands {}

/// A finished recording, to submit once; one begun by `Gpu::commands_again` as often as wanted. Whoever keeps a copy of it keeps its
/// commands.
#[derive(Clone)]
pub struct Submission {
    held: Arc<Held>,
    /// Data put onto the card for what follows (`as_uploads`).
    uploads: bool,
}
struct Held {
    r: Option<Recorder>,
    gpu: &'static Gpu,
    compute_only: bool,
    copies_only: bool,
    /// The last submission it was part of.
    last: AtomicU64,
    /// It may be submitted again: what it names has to stay until nobody has it any more.
    again: bool,
    begun: Option<Begun>,
    /// The driver had no memory for it, or it couldn't even be begun: it must not be sent (`Commands::finish`).
    broken: bool,
}
/// A recording's number among those begun (`rest`), until it was sent for the last time or thrown away.
struct Begun(&'static Gpu, u64);
impl Drop for Begun {
    fn drop(&mut self) {
        self.0.garbage.end(self.1);
    }
}
impl Gpu {
    fn begun(&'static self) -> Begun {
        Begun(self, self.garbage.begin())
    }
}
impl Held {
    /// It was submitted as the `n`th.
    fn sent(&self, n: u64) {
        if self.last.fetch_max(n, AcqRel) == 0 && !self.again {
            self.over();
        }
    }
    /// Nothing that is let go from now on waits for it.
    fn over(&self) {
        if let Some(b) = &self.begun {
            self.gpu.garbage.end(b.1);
        }
    }
}

impl Submission {
    /// It names no buffer and no image: kept for good, it holds nothing back that is let go meanwhile.
    pub fn names_nothing(self) -> Submission {
        self.held.over();
        self
    }
    /// Says that this one puts data onto the card that work on either queue may read: submitted first in `submit`, as a
    /// submission of its own that the second queue waits for.
    pub fn as_uploads(mut self) -> Submission {
        self.uploads = true;
        self
    }
    /// Whether it does (`as_uploads`).
    pub fn uploads(&self) -> bool {
        self.uploads
    }
    /// One that couldn't even be begun: what is sent with it is left out as with one the driver had no memory for.
    pub fn missing(gpu: &'static Gpu) -> Submission {
        Submission { held: Arc::new(Held { r: None, gpu, compute_only: false, copies_only: false, last: AtomicU64::new(0), again: false, begun: None, broken: true }), uploads: false }
    }
    /// It isn't whole and is never sent.
    pub fn broken(&self) -> bool {
        self.held.broken
    }
}
// SAFETY: a finished recording isn't changed any more.
unsafe impl Send for Held {}
unsafe impl Sync for Held {}

impl Submission {
    fn raw(&self) -> Option<vk::CommandBuffer> {
        self.held.r.as_ref().map(|r| r.raw)
    }
}

/// What a recording is for (`Gpu::surely`): sent once, as often as wanted, beside drawing, or for copies between buffers alone.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum For {
    Once,
    Again,
    Beside,
    Copies,
}

/// So long what the driver has no memory for is asked for again: what other programs hold comes and goes, and what the device is done with comes back.
pub(crate) const PATIENT: Duration = Duration::from_secs(10);
fn no_memory(e: vk::Result) -> bool {
    matches!(e, vk::Result::ERROR_OUT_OF_DEVICE_MEMORY | vk::Result::ERROR_OUT_OF_HOST_MEMORY)
}

/// `GPU_BREAK_END=<n>`, a test: every nth recording is as if the driver had had no memory for it. `GPU_BREAK_END=w<n>`: and none is made again.
struct Breaks {
    each: u64,
    given_up: bool,
}
static BREAKS: std::sync::LazyLock<Breaks> = std::sync::LazyLock::new(|| {
    let v = std::env::var("GPU_BREAK_END").unwrap_or_default();
    let n = v.trim().trim_start_matches('w');
    Breaks { each: n.parse().unwrap_or(0), given_up: n.len() < v.trim().len() }
});
fn breaks() -> bool {
    static N: AtomicU64 = AtomicU64::new(0);
    BREAKS.each > 0 && (N.fetch_add(1, Relaxed) + 1).is_multiple_of(BREAKS.each)
}

/// Its commands may be begun again once the device has passed the last submission they were in.
impl Drop for Held {
    fn drop(&mut self) {
        if let Some(r) = self.r.take() {
            self.gpu.stock(self.compute_only, self.copies_only).lock().give(self.last.load(Acquire), r);
        }
    }
}

/// A set of targets to draw into.
pub struct Pass<'a> {
    pub colors: [Option<(&'a View, Load)>; 8],
    /// The view, what happens to its depth and to its stencil, whether it is only tested against.
    pub depth: Option<(&'a View, Load, Load, bool)>,
    pub width: u32,
    pub height: u32,
    pub layers: u32,
}

pub static WHOLE_STOPS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// Stages, accesses and layout of an access. (Every image stays in the general layout but a window's: the programs find
/// textures by themselves, so nobody here knows which ones a draw reads.)
fn of(a: Access) -> (vk::PipelineStageFlags2, vk::AccessFlags2, vk::ImageLayout) {
    told(a, WHOLE_STOPS.load(Relaxed))
}
/// `whole`: where everything is meant, for all the card has.
fn told(a: Access, whole: bool) -> (vk::PipelineStageFlags2, vk::AccessFlags2, vk::ImageLayout) {
    use vk::{AccessFlags2 as A, ImageLayout as L, PipelineStageFlags2 as S};
    let shaders = S::PRE_RASTERIZATION_SHADERS | S::FRAGMENT_SHADER | S::COMPUTE_SHADER;
    let tests = S::EARLY_FRAGMENT_TESTS | S::LATE_FRAGMENT_TESTS;
    match a {
        Access::All if whole => told(Access::Others, whole),

        Access::Nothing => (S::NONE, A::NONE, L::UNDEFINED),
        Access::Read => (shaders, A::SHADER_SAMPLED_READ | A::SHADER_STORAGE_READ, L::GENERAL),
        Access::Storage => (shaders, A::SHADER_SAMPLED_READ | A::SHADER_STORAGE_READ | A::SHADER_STORAGE_WRITE, L::GENERAL),
        Access::Color => (S::COLOR_ATTACHMENT_OUTPUT, A::COLOR_ATTACHMENT_READ | A::COLOR_ATTACHMENT_WRITE, L::GENERAL),
        Access::Depth => (tests, A::DEPTH_STENCIL_ATTACHMENT_READ | A::DEPTH_STENCIL_ATTACHMENT_WRITE, L::GENERAL),
        Access::DepthRead => (tests | shaders, A::DEPTH_STENCIL_ATTACHMENT_READ | A::SHADER_SAMPLED_READ, L::GENERAL),
        Access::CopyFrom => (S::ALL_TRANSFER, A::TRANSFER_READ, L::GENERAL),
        Access::CopyTo => (S::ALL_TRANSFER, A::TRANSFER_WRITE, L::GENERAL),
        Access::Present => (S::NONE, A::NONE, L::PRESENT_SRC_KHR),
        Access::Input => (S::INDEX_INPUT | S::DRAW_INDIRECT | shaders, A::INDEX_READ | A::UNIFORM_READ | A::INDIRECT_COMMAND_READ | A::SHADER_STORAGE_READ, L::GENERAL),
        Access::Compute if whole => (
            S::COMPUTE_SHADER | S::ALL_TRANSFER | COUNTS.0,
            A::SHADER_SAMPLED_READ | A::SHADER_STORAGE_READ | A::SHADER_STORAGE_WRITE | A::UNIFORM_READ | A::TRANSFER_READ | A::TRANSFER_WRITE | COUNTS.1,
            L::GENERAL,
        ),
        Access::Compute => (S::COMPUTE_SHADER | S::ALL_TRANSFER, A::SHADER_SAMPLED_READ | A::SHADER_STORAGE_READ | A::SHADER_STORAGE_WRITE | A::UNIFORM_READ | A::TRANSFER_READ | A::TRANSFER_WRITE, L::GENERAL),
        Access::Build => (S::ACCELERATION_STRUCTURE_BUILD_KHR, A::ACCELERATION_STRUCTURE_READ_KHR | A::ACCELERATION_STRUCTURE_WRITE_KHR | A::SHADER_READ, L::GENERAL),
        Access::Trace => (shaders, A::ACCELERATION_STRUCTURE_READ_KHR, L::GENERAL),
        Access::All => (
            shaders | tests | S::COLOR_ATTACHMENT_OUTPUT | S::INDEX_INPUT | S::ALL_TRANSFER,
            A::SHADER_SAMPLED_READ | A::SHADER_STORAGE_READ | A::SHADER_STORAGE_WRITE | A::UNIFORM_READ | A::INDEX_READ | A::TRANSFER_READ | A::TRANSFER_WRITE | A::COLOR_ATTACHMENT_READ | A::COLOR_ATTACHMENT_WRITE | A::DEPTH_STENCIL_ATTACHMENT_READ | A::DEPTH_STENCIL_ATTACHMENT_WRITE,
            L::GENERAL,
        ),
        Access::Rate => (S::FRAGMENT_SHADING_RATE_ATTACHMENT_KHR, A::FRAGMENT_SHADING_RATE_ATTACHMENT_READ_KHR, L::GENERAL),
        Access::Others => (S::ALL_COMMANDS, A::MEMORY_READ | A::MEMORY_WRITE, L::GENERAL),
        Access::Seen => (S::ALL_COMMANDS | S::HOST, A::MEMORY_READ | A::MEMORY_WRITE | A::HOST_READ, L::GENERAL),
    }
}

/// What the card's front end reads by itself before any program runs: of draws and groups the card counted, how many. A wait that it takes part in costs twice to three times as much as any other
/// (between two small passes 3.3 us for 1.5, between two steps 2.8 for 0.9, on an RTX 4090; `stops`), and a frame has 140 of them. So it takes part only where something of that kind follows
/// (`Commands::counts`). Until 2026-12-30 each wait was for everything the card has: a tenth of the city's frame.
/// (`WHOLE_STOPS`, `stops whole|fine` in a script: as it was, to compare.)
const COUNTS: (vk::PipelineStageFlags2, vk::AccessFlags2) = (vk::PipelineStageFlags2::DRAW_INDIRECT, vk::AccessFlags2::INDIRECT_COMMAND_READ);

/// Of an access, what a queue for compute alone has: its stages and what they do.
fn computing((s, a, l): (vk::PipelineStageFlags2, vk::AccessFlags2, vk::ImageLayout)) -> (vk::PipelineStageFlags2, vk::AccessFlags2, vk::ImageLayout) {
    use vk::{AccessFlags2 as A, PipelineStageFlags2 as S};
    let stages = S::COMPUTE_SHADER | S::DRAW_INDIRECT | S::ALL_TRANSFER | S::COPY | S::CLEAR | S::HOST | S::ALL_COMMANDS;
    let does = A::SHADER_READ | A::SHADER_WRITE | A::SHADER_SAMPLED_READ | A::SHADER_STORAGE_READ | A::SHADER_STORAGE_WRITE | A::UNIFORM_READ | A::INDIRECT_COMMAND_READ | A::TRANSFER_READ | A::TRANSFER_WRITE | A::HOST_READ | A::HOST_WRITE | A::MEMORY_READ | A::MEMORY_WRITE;
    let s = s & stages;
    (s, if s.is_empty() { A::NONE } else { a & does }, l)
}

/// The same for one that only copies.
fn copying((s, a, l): (vk::PipelineStageFlags2, vk::AccessFlags2, vk::ImageLayout)) -> (vk::PipelineStageFlags2, vk::AccessFlags2, vk::ImageLayout) {
    use vk::{AccessFlags2 as A, PipelineStageFlags2 as S};
    let s = s & (S::ALL_TRANSFER | S::HOST | S::ALL_COMMANDS);
    (s, if s.is_empty() { A::NONE } else { a & (A::TRANSFER_READ | A::TRANSFER_WRITE | A::HOST_READ | A::HOST_WRITE | A::MEMORY_READ | A::MEMORY_WRITE) }, l)
}

const WRITES: vk::AccessFlags2 = vk::AccessFlags2::from_raw(
    vk::AccessFlags2::SHADER_STORAGE_WRITE.as_raw() | vk::AccessFlags2::COLOR_ATTACHMENT_WRITE.as_raw() | vk::AccessFlags2::DEPTH_STENCIL_ATTACHMENT_WRITE.as_raw() | vk::AccessFlags2::TRANSFER_WRITE.as_raw() | vk::AccessFlags2::MEMORY_WRITE.as_raw() | vk::AccessFlags2::ACCELERATION_STRUCTURE_WRITE_KHR.as_raw(),
);

fn layers(i: &Image, r: &Region, aspect: vk::ImageAspectFlags) -> vk::ImageSubresourceLayers {
    vk::ImageSubresourceLayers { aspect_mask: aspect & i.aspect, mip_level: r.mip, base_array_layer: r.layer, layer_count: r.layers }
}

/// Recordings nobody uses right now. Each keeps the memory of the largest thing it ever held, so few are used over and over: the one given back last is
/// taken first, and what lies unused for a while is let go. (Until 2026-12-23 all that were done were begun again for plain use; those recorded to be
/// submitted more than once found none and were made anew, frame after frame: 3,000 of them, and 15 GB of the driver's after a quarter of an hour.)
#[derive(Default)]
pub(crate) struct Stock {
    /// The submission each was in last, and the look (`make_ready`) at which it came back.
    free: Vec<(u64, u64, Recorder)>,
    /// Begun already, for plain use.
    ready: Vec<Recorder>,
    /// Plain ones asked for since the last look; how many a frame needs, by the last looks.
    asked: usize,
    need: usize,
    looks: u64,
}
/// Looks (one a frame) after which an unused recording is let go.
const IDLE: u64 = 600;

impl Stock {
    /// One the device is done with, the last that came back first.
    fn take(&mut self, done: u64) -> Option<Recorder> {
        self.free.iter().rposition(|x| x.0 <= done).map(|i| self.free.remove(i).2)
    }
    fn give(&mut self, last: u64, r: Recorder) {
        self.free.push((last, self.looks, r));
    }
    /// Those unused for long, a few at a time.
    fn idle(&mut self, done: u64) -> Vec<Recorder> {
        self.looks += 1;
        let mut l = vec![];
        while l.len() < 4 && self.free.first().is_some_and(|x| x.0 <= done && x.1 + IDLE < self.looks) {
            l.push(self.free.remove(0).2);
        }
        l
    }
    /// All the device is done with.
    fn all(&mut self, done: u64) -> Vec<Recorder> {
        self.free.extract_if(.., |x| x.0 <= done).map(|x| x.2).collect()
    }
}

impl Gpu {
    /// A recording that `f` makes, anew where the driver had no memory for it. One that is missing after all that takes what it is sent with along
    /// (`Submission::missing`), and who is told of that (`when_short`) ends the program.
    pub fn surely(&'static self, what: For, f: &dyn Fn(&mut Commands)) -> Submission {
        let from = Instant::now();
        loop {
            let c = match what {
                For::Once => self.commands(),
                For::Again => self.commands_again(),
                For::Beside => self.commands_beside(),
                For::Copies => self.commands_for_copies(),
            };
            match c {
                Ok(mut c) => {
                    f(&mut c);
                    let s = c.finish();
                    if !s.broken() || BREAKS.given_up {
                        return s;
                    }
                }
                Err(e) => crate::say(2, &e),
            }
            if self.fault.is_lost() {
                return Submission::missing(self);
            }
            if from.elapsed() > PATIENT {
                self.none_left();
                return Submission::missing(self);
            }
            self.make_room();
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    /// The driver found no memory for something: said.
    fn short(&self, what: &str, e: vk::Result) {
        let n = self.shorts.fetch_add(1, AcqRel) + 1;
        if n <= 8 || n.is_power_of_two() {
            gpu_log!(1, "the driver has no memory for {what} ({e}, {n} times so far)");
        }
    }
    /// How often the driver found no memory for a recording or a submission.
    pub fn shorts(&self) -> u64 {
        self.shorts.load(Acquire)
    }
    /// Recordings that wait to be used again give their memory back.
    fn make_room(&self) {
        let done = self.finished();
        let l: Vec<Recorder> = [&self.stock, &self.stock_beside, &self.stock_copies].into_iter().flat_map(|s| s.lock().all(done)).collect();
        l.into_iter().for_each(|r| self.away(r));
    }
    /// A recording nobody uses any more goes. **First its memory back, then its pool**: it may be begun already, and NVIDIA's driver, 621.40, gives the memory of a pool that goes with a recording under
    /// way to others while it is still in use. Some run of a program elsewhere holds nothing but zeros then, and the device is lost with it. Vulkan allows it. (Found and proven in the owner's Demon's
    /// Souls port, c1560a0c, which had lost the card eight times in two days by it.)
    fn away(&self, r: Recorder) {
        self.recordings.fetch_sub(1, Relaxed);
        // SAFETY: the device is done with it, and nobody else has it.
        unsafe {
            let _ = self.dev.reset_command_pool(r.pool, vk::CommandPoolResetFlags::RELEASE_RESOURCES);
            self.dev.destroy_command_pool(r.pool, None);
        }
    }

    /// A new recording.
    pub fn commands(&'static self) -> Result<Commands, String> {
        let done = self.finished();
        let (ready, free) = {
            let mut s = self.stock.lock();
            s.asked += 1;
            match s.ready.pop() {
                Some(r) => (Some(r), None),
                None => (None, s.take(done)),
            }
        };
        let r = match ready {
            Some(r) => r,
            None => self.begin(free)?,
        };
        Ok(Commands { gpu: self, cmd: r.raw, r: Some(r), images: Vec::new(), memory: Default::default(), compute_only: false, copies_only: false, again: false, begun: Some(self.begun()), out: Vec::new(), owed: true, resumed: false, rate: None })
    }

    /// A new recording that may be submitted more than once.
    pub fn commands_again(&'static self) -> Result<Commands, String> {
        let done = self.finished();
        let free = self.stock.lock().take(done);
        let r = self.begin_as(free, self.family, vk::CommandBufferUsageFlags::SIMULTANEOUS_USE)?;
        Ok(Commands { gpu: self, cmd: r.raw, r: Some(r), images: Vec::new(), memory: Default::default(), compute_only: false, copies_only: false, again: true, begun: Some(self.begun()), out: Vec::new(), owed: true, resumed: false, rate: None })
    }

    /// A new recording for the second queue (`submit_beside`): of its family where that isn't drawing's.
    pub fn commands_beside(&'static self) -> Result<Commands, String> {
        if !self.beside_compute_only() {
            return self.commands();
        }
        let done = self.finished();
        let free = self.stock_beside.lock().take(done);
        let r = self.begin_on(free, self.side_family)?;
        Ok(Commands { gpu: self, cmd: r.raw, r: Some(r), images: Vec::new(), memory: Default::default(), compute_only: true, copies_only: false, again: false, begun: Some(self.begun()), out: Vec::new(), owed: true, resumed: false, rate: None })
    }

    /// A new recording for the queue that only copies (`submit_copies`); where there is none, for the second queue.
    pub fn commands_for_copies(&'static self) -> Result<Commands, String> {
        if !self.copies_apart() {
            return self.commands_beside();
        }
        let done = self.finished();
        let free = self.stock_copies.lock().take(done);
        let r = self.begin_on(free, self.copier_family)?;
        Ok(Commands { gpu: self, cmd: r.raw, r: Some(r), images: Vec::new(), memory: Default::default(), compute_only: true, copies_only: true, again: false, begun: Some(self.begun()), out: Vec::new(), owed: false, resumed: false, rate: None })
    }

    /// Where recordings of that kind go once submitted.
    fn stock(&self, compute_only: bool, copies_only: bool) -> &parking_lot::Mutex<Stock> {
        if copies_only { &self.stock_copies } else if compute_only { &self.stock_beside } else { &self.stock }
    }

    /// Begins recordings the device is done with again, ahead of who needs them: as many as a frame takes. Lets unused ones go. Once a frame.
    pub(crate) fn make_ready(&self) {
        let done = self.finished();
        let (begin, mut over) = {
            let mut s = self.stock.lock();
            s.need = s.asked.max(s.need - s.need / 16);
            s.asked = 0;
            let most = s.need + 8;
            let mut back = vec![];
            while s.ready.len() > most {
                back.extend(s.ready.pop());
            }
            for r in back {
                s.give(0, r);
            }
            let missing = s.need.saturating_sub(s.ready.len());
            let l: Vec<_> = (0..missing).map_while(|_| s.take(done)).collect();
            (l, s.idle(done))
        };
        over.extend(self.stock_beside.lock().idle(done));
        over.extend(self.stock_copies.lock().idle(done));
        let l: Vec<_> = begin.into_iter().filter_map(|r| self.begin(Some(r)).map_err(|e| crate::say(2, &e)).ok()).collect();
        self.stock.lock().ready.extend(l);
        over.into_iter().for_each(|r| self.away(r));
    }

    /// A recording begun: one the device is done with, or a new one.
    fn begin(&self, free: Option<Recorder>) -> Result<Recorder, String> {
        self.begin_on(free, self.family)
    }
    fn begin_on(&self, free: Option<Recorder>, family: u32) -> Result<Recorder, String> {
        self.begin_as(free, family, vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT)
    }
    fn begin_as(&self, free: Option<Recorder>, family: u32, flags: vk::CommandBufferUsageFlags) -> Result<Recorder, String> {
        // SAFETY: a pool is reset and used only once the device has finished its commands.
        unsafe {
            let (mut r, again) = match free {
                Some(r) => (r, true),
                None => {
                    let pool = err("command pool", self.dev.create_command_pool(&vk::CommandPoolCreateInfo::default().queue_family_index(family).flags(vk::CommandPoolCreateFlags::TRANSIENT), None))?;
                    self.recordings.fetch_add(1, Relaxed);
                    let raw = self.dev.allocate_command_buffers(&vk::CommandBufferAllocateInfo::default().command_pool(pool).command_buffer_count(1)).map(|l| l[0]);
                    let r = Recorder { pool, raw: raw.unwrap_or_default(), tables: Vec::new(), used: 0 };
                    if raw.is_err() {
                        self.away(r);
                        return err("commands", raw.map(|_| unreachable!()));
                    }
                    (r, false)
                }
            };
            let begun = if again { self.dev.reset_command_pool(r.pool, vk::CommandPoolResetFlags::empty()) } else { Ok(()) }
                .and_then(|()| self.dev.begin_command_buffer(r.raw, &vk::CommandBufferBeginInfo::default().flags(flags)));
            if begun.is_err() {
                self.away(r);
                return err("begin commands", begun.map(|()| unreachable!()));
            }
            // (Its tables are free again with it. One that once needed many keeps the last alone.)
            r.used = 0;
            r.tables.drain(..r.tables.len().saturating_sub(1));
            let cmd = r.raw;
            let points: &[vk::PipelineBindPoint] = if self.copier.is_some() && family == self.copier_family { &[] } else if family == self.family { &[vk::PipelineBindPoint::GRAPHICS, vk::PipelineBindPoint::COMPUTE] } else { &[vk::PipelineBindPoint::COMPUTE] };
            for &p in points {
                self.dev.cmd_bind_descriptor_sets(cmd, p, self.layout, 0, &[self.table.set], &[]);
            }
            Ok(r)
        }
    }

    /// Before the program ends: the card gets nothing more, and finishes what it is at. (A program that ends in the middle leaves it to the driver to clean up everything at once.) False: not
    /// in that time. (After the owner's Bloodborne port, `Gpu::last`, 7906d26.)
    pub fn last(&'static self, most: std::time::Duration) -> bool {
        let until = std::time::Instant::now() + most;
        let left = || until.saturating_duration_since(std::time::Instant::now());
        // (The queue that shows pictures last: it waits for the others.)
        let mut mine = Vec::new();
        for l in [self.copier.as_ref().map(|s| &s.0), self.side.as_ref().map(|s| &s.0), Some(&self.queue), self.shows.as_ref()].into_iter().flatten() {
            let Some(q) = l.try_lock_for(left()) else { return false };
            mine.push(*q);
            // (For good: nobody submits any more.)
            std::mem::forget(q);
        }
        let (to, done) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            // SAFETY: the queues are this thread's alone from now on.
            let _ = to.send(mine.into_iter().all(|q| unsafe { self.dev.queue_wait_idle(q) }.is_ok()));
        });
        done.recv_timeout(left()).unwrap_or(false)
    }

    /// How many recordings there are, in use or waiting to be used again.
    pub fn recordings(&self) -> usize {
        self.recordings.load(Relaxed)
    }

    /// For a library that uses a queue of the device by itself: `f` runs while nobody else uses `q` (one that isn't known here: any of them).
    pub fn alone<T>(&self, q: vk::Queue, f: impl FnOnce() -> T) -> T {
        for l in [Some(&self.queue), self.side.as_ref().map(|s| &s.0)].into_iter().flatten() {
            let g = l.lock();
            if *g == q {
                return f();
            }
        }
        let _all = (self.side.as_ref().map(|s| s.0.lock()), self.queue.lock());
        f()
    }

    /// Submits recordings in order as one; waits for what `wait` names first (an image to draw on), signals what `signal`
    /// names after. Returns the submission's number.
    pub fn submit(&self, l: Vec<Submission>, wait: &[vk::Semaphore], signal: Option<vk::Semaphore>) -> Result<u64, String> {
        self.submit_as(l, wait, signal, true)
    }
    /// The same for work that needs nothing of what the second queue did since the last submission: that one still waits for it.
    pub fn submit_apart(&self, l: Vec<Submission>) -> Result<u64, String> {
        self.submit_as(l, &[], None, false)
    }
    /// The same for one that draws one of the window's images: `signal` is what its presenting waits for.
    pub fn submit_to_window(&self, l: Vec<Submission>, wait: Option<vk::Semaphore>, signal: vk::Semaphore) -> Result<u64, String> {
        self.submit_as(l, wait.as_slice(), Some(signal), false)
    }
    /// The last thing in each submission: the processor sees whatever was written by then. It goes by the device's count of what is done (`finished`, `wait`), and Vulkan promises of no such
    /// count that what was written can be read: only a barrier that names the processor does. (After what the owner's Demon's Souls port found with the words its card writes, 7101b38f.) One for
    /// each queue's family, recorded once.
    fn seen(&self, beside: bool) -> Option<vk::CommandBuffer> {
        *self.seen[beside as usize].get_or_init(|| {
            let family = if beside { self.side_family } else { self.family };
            let r = self.begin_as(None, family, vk::CommandBufferUsageFlags::SIMULTANEOUS_USE).inspect_err(|e| crate::say(2, e)).ok()?;
            let b = [vk::MemoryBarrier2::default()
                .src_stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS)
                .src_access_mask(vk::AccessFlags2::MEMORY_WRITE)
                .dst_stage_mask(vk::PipelineStageFlags2::HOST)
                .dst_access_mask(vk::AccessFlags2::HOST_READ)];
            // SAFETY: a recording just begun, which nobody else has.
            unsafe {
                self.dev.cmd_pipeline_barrier2(r.raw, &vk::DependencyInfo::default().memory_barriers(&b));
                self.dev.end_command_buffer(r.raw).ok()?;
            }
            Some(r.raw)
        })
    }
    /// What goes to the device: all of it, or, where something of it is missing (`broken`), only new data. The rest goes by what the missing one was to make, how many of something there are, and
    /// the device is lost with it (SOTC 3563cac).
    fn infos(&self, l: &[Submission], beside: bool, broken: bool) -> Vec<vk::CommandBufferSubmitInfo<'static>> {
        let l: Vec<_> = l.iter().filter(|s| !s.held.broken && (!broken || s.uploads)).filter_map(|s| s.raw()).collect();
        let seen = self.seen(beside).filter(|_| !l.is_empty());
        l.into_iter().chain(seen).map(|c| vk::CommandBufferSubmitInfo::default().command_buffer(c)).collect()
    }
    /// Hands work to a queue, again where the driver has no memory for that: nothing has happened then.
    fn hand(&self, q: vk::Queue, info: &[vk::SubmitInfo2]) -> Result<(), vk::Result> {
        let from = Instant::now();
        loop {
            // SAFETY: the caller holds the queue; the recordings are finished, and submitted once or begun for more.
            match unsafe { self.dev.queue_submit2(q, info, vk::Fence::null()) } {
                Err(e) if no_memory(e) => {
                    self.short("handing work over", e);
                    if from.elapsed() > PATIENT {
                        self.none_left();
                        return Err(e);
                    }
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(e) => {
                    if e == vk::Result::ERROR_DEVICE_LOST {
                        self.lost();
                    }
                    return Err(e);
                }
                Ok(()) => return Ok(()),
            }
        }
    }
    /// Whether submission `n` went without its work, because something of it was missing: what it was to make is as it was before.
    pub fn left_out(&self, n: u64) -> bool {
        n != 0 && self.left_out.lock().contains(&n)
    }
    fn leaves_out(&self, n: u64) {
        let mut l = self.left_out.lock();
        l.push_back(n);
        if l.len() > 64 {
            l.pop_front();
        }
        gpu_log!(1, "submission {n} goes without its work: a recording is missing");
    }
    fn submit_as(&self, l: Vec<Submission>, wait: &[vk::Semaphore], signal: Option<vk::Semaphore>, after_beside: bool) -> Result<u64, String> {
        // (Nor without what the second queue was to make for it.)
        let broken = l.iter().any(|s| s.held.broken) | (after_beside && !l.is_empty() && self.missing_beside.swap(false, AcqRel));
        let infos = self.infos(&l, false, broken);
        let all = vk::PipelineStageFlags2::ALL_COMMANDS;
        let mut waits: Vec<_> = wait.iter().map(|&s| vk::SemaphoreSubmitInfo::default().semaphore(s).stage_mask(all)).collect();
        let mut before = vec![];
        let q = self.queue.lock();
        // (What the second queue did before is seen by what follows here.)
        if let Some((_, s)) = self.side.as_ref().filter(|_| after_beside) {
            let last = self.side_last.0.load(Acquire);
            if last > self.side_last.1.swap(last, AcqRel) {
                before.push(vk::SemaphoreSubmitInfo::default().semaphore(*s).value(last).stage_mask(all));
            }
        }
        // (And what was copied for it.)
        if let Some((_, s)) = self.copier.as_ref().filter(|_| after_beside) {
            let last = self.copies_last.0.load(Acquire);
            if last > self.copies_last.1.swap(last, AcqRel) {
                before.push(vk::SemaphoreSubmitInfo::default().semaphore(*s).value(last).stage_mask(all));
            }
        }
        // (Data put onto the card goes first, as a submission of its own, which the second queue waits for: what it reads may
        // have come that way. Only it waits for the second queue then, the rest for what `wait` names.)
        let apart = (self.side.is_some() || self.copier.is_some()) && l.len() > 1 && l[0].uploads && !l[0].held.broken;
        let (n, last) = self.open.next(MAIN, 1 + apart as u64).into_inner();
        let mut signals = vec![vk::SemaphoreSubmitInfo::default().semaphore(self.timeline).value(last).stage_mask(all)];
        if let Some(s) = signal {
            signals.push(vk::SemaphoreSubmitInfo::default().semaphore(s).stage_mask(all));
        }
        let first = [vk::SemaphoreSubmitInfo::default().semaphore(self.timeline).value(n).stage_mask(all)];
        let r = if self.pretended {
            // SAFETY: the device's own semaphore, which only goes up.
            unsafe { self.dev.signal_semaphore(&vk::SemaphoreSignalInfo::default().semaphore(self.timeline).value(last)) }
        } else if apart {
            let info = [
                vk::SubmitInfo2::default().command_buffer_infos(&infos[..1]).wait_semaphore_infos(&before).signal_semaphore_infos(&first),
                vk::SubmitInfo2::default().command_buffer_infos(&infos[1..]).wait_semaphore_infos(&waits).signal_semaphore_infos(&signals),
            ];
            self.hand(*q, &info)
        } else {
            waits.extend(before);
            let info = [vk::SubmitInfo2::default().command_buffer_infos(&infos).wait_semaphore_infos(&waits).signal_semaphore_infos(&signals)];
            self.hand(*q, &info)
        };
        err("submit", r)?;
        if broken {
            self.leaves_out(last);
        }
        if l.first().is_some_and(|s| s.uploads) {
            self.uploads_last.fetch_max(n, AcqRel);
        }
        drop(q);
        self.keep(l, last);
        Ok(last)
    }

    /// The recordings of a submission: free to begin again once the device has passed it, and nobody keeps them.
    fn keep(&self, l: Vec<Submission>, n: u64) {
        l.iter().for_each(|s| s.held.sent(n));
    }

    /// Whether a queue has to wait for submission `last` of another one, whose work it goes by. Where that is done already nobody needs to on NVIDIA's cards, whose memory has one cache for all queues. Vulkan promises
    /// that elsewhere only to a queue that waits (`Caps::across`): there it does once for each. `waited`: the last it has waited for. (On a player's RX 6750 XT the owner's Demon's Souls port drew effects by the numbers
    /// of an earlier moment, its 3482beb2.)
    fn has_to_wait(&self, last: u64, waited: &AtomicU64) -> bool {
        if self.caps.across { last > self.finished.load(Acquire) } else { last > waited.fetch_max(last, AcqRel) }
    }
    /// Submits recordings on the second queue, beside drawing (where there is none: as `submit`). Nothing in them may use an
    /// image: images' layouts are followed in one order only. Recorded by `commands_beside`.
    pub fn submit_beside(&self, l: Vec<Submission>) -> Result<u64, String> {
        let Some((queue, s)) = &self.side else { return self.submit(l, &[], None) };
        if l.iter().any(|s| s.held.compute_only != self.beside_compute_only()) {
            return Err("recordings for another queue beside drawing".into());
        }
        // (Once some of it is missing, the rest of the frame's is left out too, up to the drawing that goes by it.)
        let broken = l.iter().any(|s| s.held.broken) || self.missing_beside.load(Acquire);
        self.missing_beside.fetch_or(broken, AcqRel);
        let infos = self.infos(&l, true, broken);
        let q = queue.lock();
        // (What drawing's queue put onto the card before may be read here.)
        let uploads = self.uploads_last.load(Acquire);
        let mut waits: Vec<_> = self.has_to_wait(uploads, &self.waited[0]).then(|| vk::SemaphoreSubmitInfo::default().semaphore(self.timeline).value(uploads).stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS)).into_iter().collect();
        waits.extend(self.after_copies());
        let n = *self.open.next(BESIDE, 1).start();
        let signals = [vk::SemaphoreSubmitInfo::default().semaphore(*s).value(n).stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS)];
        let info = [vk::SubmitInfo2::default().command_buffer_infos(&infos).wait_semaphore_infos(&waits).signal_semaphore_infos(&signals)];
        let r = self.hand(*q, &info);
        err("submit", r)?;
        if broken {
            self.leaves_out(n);
        }
        self.side_last.0.fetch_max(n, AcqRel);
        drop(q);
        self.keep(l, n);
        Ok(n)
    }

    /// What work beside drawing waits for besides: copies that may still be under way.
    fn after_copies(&self) -> Option<vk::SemaphoreSubmitInfo<'static>> {
        let (_, s) = self.copier.as_ref()?;
        let last = self.copies_last.0.load(Acquire);
        self.has_to_wait(last, &self.waited[1]).then(|| vk::SemaphoreSubmitInfo::default().semaphore(*s).value(last).stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS))
    }
    /// Submits copies between buffers on the queue that does nothing else (where there is none: beside drawing). They wait for what the second queue was given before, and whatever either queue is
    /// given after them waits for them. Nothing drawing is still at may read what they write. Recorded by `commands_for_copies`.
    pub fn submit_copies(&self, l: Vec<Submission>) -> Result<u64, String> {
        let Some((queue, s)) = &self.copier else { return self.submit_beside(l) };
        if l.iter().any(|s| !s.held.copies_only) {
            return Err("recordings for another queue than the one for copies".into());
        }
        // (As beside drawing: what goes by data that isn't there is left out too, up to the next drawing.)
        let broken = l.iter().any(|s| s.held.broken);
        self.missing_beside.fetch_or(broken, AcqRel);
        let infos: Vec<_> = l.iter().filter(|s| !s.held.broken).filter_map(|s| s.raw()).map(|c| vk::CommandBufferSubmitInfo::default().command_buffer(c)).collect();
        let all = vk::PipelineStageFlags2::ALL_COMMANDS;
        let q = queue.lock();
        let beside = self.side_last.0.load(Acquire);
        let waits: Vec<_> = self.side.as_ref().filter(|_| self.has_to_wait(beside, &self.waited[2])).map(|(_, s)| vk::SemaphoreSubmitInfo::default().semaphore(*s).value(beside).stage_mask(all)).into_iter().collect();
        let n = *self.open.next(COPIES, 1).start();
        let signals = [vk::SemaphoreSubmitInfo::default().semaphore(*s).value(n).stage_mask(all)];
        let info = [vk::SubmitInfo2::default().command_buffer_infos(&infos).wait_semaphore_infos(&waits).signal_semaphore_infos(&signals)];
        err("submit", self.hand(*q, &info))?;
        if broken {
            self.leaves_out(n);
        }
        self.copies_last.0.fetch_max(n, AcqRel);
        drop(q);
        self.keep(l, n);
        Ok(n)
    }

    /// Whether pictures are handed to the display on a queue of its own, beside the one that draws them.
    pub fn shows_beside(&self) -> bool {
        self.shows.is_some()
    }
    /// The queue pictures are handed to the display on.
    pub(crate) fn with_shows<T>(&self, f: impl FnOnce(vk::Queue) -> T) -> T {
        match &self.shows {
            Some(q) => {
                let q = q.lock();
                f(*q)
            }
            None => self.with_queue(f),
        }
    }
    /// The queue memory is put behind buffers by: one of its own where the device has it, so that neither side waits for the other.
    pub(crate) fn with_binds<T>(&self, f: impl FnOnce(vk::Queue) -> T) -> T {
        match &self.binds {
            Some(q) => f(*q.lock()),
            None => self.with_queue(f),
        }
    }
    pub(crate) fn with_queue<T>(&self, f: impl FnOnce(vk::Queue) -> T) -> T {
        let q = self.queue.lock();
        f(*q)
    }
}

impl Commands {
    /// **One the driver had no memory for must not be sent**: it may hold work without what that needs, and the device is lost with it (the owner's Demon's Souls port, 2026-12-25). It is marked, and
    /// left out with all that goes by it (`Gpu::infos`). What has to go through is made by `Gpu::surely`.
    pub fn finish(mut self) -> Submission {
        self.barriers();
        // SAFETY: the recording was begun by `commands`.
        let mut r = unsafe { self.gpu.dev.end_command_buffer(self.cmd) };
        if breaks() {
            r = Err(vk::Result::ERROR_OUT_OF_DEVICE_MEMORY);
        }
        if let Err(e) = r {
            self.gpu.short("a recording", e);
        }
        Submission { held: Arc::new(Held { r: self.r.take(), gpu: self.gpu, compute_only: self.compute_only, copies_only: self.copies_only, last: AtomicU64::new(0), again: self.again, begun: self.begun.take(), broken: r.is_err() }), uploads: false }
    }

    /// Whether this goes to the second queue.
    pub fn beside(&self) -> bool {
        self.compute_only
    }
    pub(crate) fn for_copies(&self) -> bool {
        self.copies_only
    }
    pub fn gpu(&self) -> &'static Gpu {
        self.gpu
    }
    pub(crate) fn raw(&self) -> vk::CommandBuffer {
        self.cmd
    }
    /// Runs a compute program of the port's own, with `words` as its constants.
    pub fn compute(&mut self, p: &Pipeline, words: &[u32], x: u32, y: u32, z: u32) {
        self.pipeline(p);
        self.words(0, words);
        self.dispatch(x, y, z);
    }

    /// Lets another maker's library record, outside any pass, after the barriers asked for. Nothing set before holds after it
    /// but the table.
    pub fn lend(&mut self, f: impl FnOnce(vk::CommandBuffer)) {
        // (By what stages of the card others work isn't known here.)
        self.buffers(Access::Others, Access::Others);
        self.barriers();
        f(self.cmd);
        self.buffers(Access::Others, Access::Others);
        for p in [vk::PipelineBindPoint::GRAPHICS, vk::PipelineBindPoint::COMPUTE] {
            // SAFETY: as when the recording was begun.
            unsafe { self.gpu.dev.cmd_bind_descriptor_sets(self.cmd, p, self.gpu.layout, 0, &[self.gpu.table.set], &[]) };
        }
    }

    // --- Ordering -----------------------------------------------------------------------------------------------------

    /// An image of a window's, taken for what is put there next: whatever was on it before doesn't matter, but the card may wait for it (`Taken::wait`), so it changes behind that.
    pub fn taken(&mut self, i: &Image, to: Access) {
        self.image(i, Access::Nothing, to);
        if let Some(b) = self.images.last_mut() {
            b.src_stage_mask = vk::PipelineStageFlags2::ALL_COMMANDS;
        }
    }

    /// Asks for an image (all of it) to go from one access to another; `barriers` carries it out.
    pub fn image(&mut self, i: &Image, from: Access, to: Access) {
        // (Two changes of one image have an order only in two barriers. Levels of it, all changed at once, don't meet.)
        if self.images.iter().any(|b| b.image == i.raw && b.subresource_range.level_count == vk::REMAINING_MIP_LEVELS) {
            self.barriers();
        }
        let ((s0, a0, l0), (s1, a1, l1)) = self.of_both(from, to);
        // (One with a layout of its own is in that but for writes by programs and copies.)
        let layout = |a: Access, l: vk::ImageLayout| if l == vk::ImageLayout::GENERAL && !matches!(a, Access::Storage | Access::CopyFrom | Access::CopyTo) { i.home } else { l };
        let (l0, l1) = (layout(from, l0), layout(to, l1));
        if i.apart() {
            self.out.retain(|x| *x != i.raw);
            if l1 != i.home {
                self.out.push(i.raw);
            }
        }
        self.images.push(
            vk::ImageMemoryBarrier2::default()
                .src_stage_mask(s0)
                .src_access_mask(a0 & WRITES)
                .dst_stage_mask(s1)
                .dst_access_mask(a1)
                .old_layout(l0)
                .new_layout(l1)
                .image(i.raw)
                .subresource_range(vk::ImageSubresourceRange { aspect_mask: i.aspect, base_mip_level: 0, level_count: vk::REMAINING_MIP_LEVELS, base_array_layer: 0, layer_count: vk::REMAINING_ARRAY_LAYERS }),
        );
    }

    /// An image goes out of the layout of its own for a copy, if it has one and isn't out already: whether it did, and so has to go back (`home`).
    fn leaves(&mut self, i: &Image, to: Access) -> bool {
        let goes = i.apart() && !self.out.contains(&i.raw);
        if goes {
            self.image(i, Access::All, to);
            self.barriers();
        }
        goes
    }
    /// Does something that writes to these images by programs, or hands them to somebody who takes them in the general layout: those with a layout of their own are
    /// out of it meanwhile (`Image::apart`).
    pub fn writing<T>(&mut self, l: &[&Image], f: impl FnOnce(&mut Commands) -> T) -> T {
        let l: Vec<&&Image> = l.iter().filter(|i| i.apart()).collect();
        if !l.is_empty() {
            l.iter().for_each(|i| self.image(i, Access::All, Access::Storage));
            self.barriers();
        }
        let r = f(self);
        l.iter().for_each(|i| self.image(i, Access::Storage, Access::All));
        r
    }
    fn home(&mut self, i: &Image, left: bool, from: Access) {
        if left {
            self.image(i, from, Access::All);
        }
    }

    /// The same for one mip level of an image.
    pub fn image_mip(&mut self, i: &Image, mip: u32, from: Access, to: Access) {
        if self.images.iter().any(|b| b.image == i.raw && b.subresource_range.base_mip_level == mip) {
            self.barriers();
        }
        self.image(i, from, to);
        let r = &mut self.images.last_mut().unwrap().subresource_range;
        (r.base_mip_level, r.level_count) = (mip, 1);
    }

    /// Asks for the results of one kind of access to buffers to be seen by another.
    pub fn buffers(&mut self, from: Access, to: Access) {
        let ((s0, a0, _), (s1, a1, _)) = self.of_both(from, to);
        self.memory.src_stage_mask |= s0;
        self.memory.src_access_mask |= a0 & WRITES;
        self.memory.dst_stage_mask |= s1;
        self.memory.dst_access_mask |= a1;
    }

    /// Both accesses, as far as this recording's queue has them.
    fn of_both(&self, from: Access, to: Access) -> ((vk::PipelineStageFlags2, vk::AccessFlags2, vk::ImageLayout), (vk::PipelineStageFlags2, vk::AccessFlags2, vk::ImageLayout)) {
        if self.copies_only {
            (copying(of(from)), copying(of(to)))
        } else if self.compute_only {
            // (A queue for compute alone does nothing but steps and copies, and what waits there is told just those on every maker's cards. A stop for all a card has is another kind on AMD's: an event at the very end of
            // its pipeline and a look at memory until that is there, for a mere pause of the steps (GPUOpen's pal, `ComputeCmdBuffer::WriteWaitEop` and `WriteWaitCsIdle`). 2027-01-01.)
            (computing(told(from, false)), computing(told(to, false)))
        } else {
            (of(from), of(to))
        }
    }

    /// What comes next, a pass or a step, has draws or groups in it that the card counted: the card's front end has to see their numbers too. (A step may ask for it itself; in front of a pass it
    /// has to be known, as nothing can be waited for within one.)
    pub fn counts(&mut self) {
        if self.owed || self.has_barriers() {
            let ((s, a, _), _) = self.of_both(Access::All, Access::All);
            self.memory.src_stage_mask |= s;
            self.memory.src_access_mask |= a & WRITES;
            self.memory.dst_stage_mask |= COUNTS.0;
            self.memory.dst_access_mask |= COUNTS.1;
        }
    }

    pub fn has_barriers(&self) -> bool {
        !self.images.is_empty() || !self.memory.src_stage_mask.is_empty()
    }

    /// Carries out what was asked for. Not within a pass.
    pub fn barriers(&mut self) {
        if !self.has_barriers() {
            return;
        }
        let m = [self.memory];
        let mut d = vk::DependencyInfo::default().image_memory_barriers(&self.images);
        if !self.memory.src_stage_mask.is_empty() {
            d = d.memory_barriers(&m);
        }
        // SAFETY: recording.
        unsafe { self.gpu.dev.cmd_pipeline_barrier2(self.cmd, &d) };
        self.owed = !self.memory.dst_stage_mask.intersects(COUNTS.0 | vk::PipelineStageFlags2::ALL_COMMANDS);
        self.images.clear();
        self.memory = Default::default();
    }

    // --- Passes and state ---------------------------------------------------------------------------------------------

    pub fn begin(&mut self, p: &Pass) {
        self.begin_part(p, false, false, false)
    }
    /// The pass begun next has an image that says how large the blocks of pixels may be its pixel programs run for (`usage::RATE`), one number for each tile so many points wide. Every pipeline in it has to be made for that
    /// (`PipelineDesc::coarse`).
    pub fn rate(&mut self, v: &View, tile: u32) {
        self.rate = Some((v.raw, tile));
    }
    /// A pass that several recordings share, submitted one behind the other with nothing in between: `resumed`, it goes on where the one before put it aside, told the very same; `aside`: it will be
    /// put aside at this one's end. `counts`: draws in it are counted by the card.
    pub fn begin_part(&mut self, p: &Pass, resumed: bool, aside: bool, counts: bool) {
        if resumed {
            // (Where it began it was waited for them: nothing may come between the two.)
            (self.resumed, self.owed) = (true, self.owed && !counts);
        } else if counts {
            self.counts();
        }
        self.barriers();
        let load = |l: Load| match l {
            Load::Keep => vk::AttachmentLoadOp::LOAD,
            Load::Discard => vk::AttachmentLoadOp::DONT_CARE,
            Load::Clear(_) => vk::AttachmentLoadOp::CLEAR,
        };
        // (What draws of this pass may read while they draw to it.)
        let mut own = super::Switch::new(1000527001); // VkAttachmentFeedbackLoopInfoEXT
        own.on = 1;
        let own = &raw const own as *const std::ffi::c_void;
        let one_layout = self.gpu.caps.one_layout;
        let looped = |v: &View| if one_layout && v.desc.usage & crate::usage::OWN != 0 { own } else { std::ptr::null() };
        let n = p.colors.iter().rposition(|c| c.is_some()).map_or(0, |i| i + 1);
        let colors: Vec<_> = p.colors[..n]
            .iter()
            .map(|c| match c {
                None => vk::RenderingAttachmentInfo::default(),
                Some((v, l)) => {
                    let a = vk::RenderingAttachmentInfo { p_next: looped(v), ..Default::default() }.image_view(v.raw).image_layout(v.home).load_op(load(*l)).store_op(vk::AttachmentStoreOp::STORE);
                    if let Load::Clear(c) = l { a.clear_value(vk::ClearValue { color: vk::ClearColorValue { float32: *c } }) } else { a }
                }
            })
            .collect();
        let mut info = vk::RenderingInfo::default().render_area(vk::Rect2D { offset: vk::Offset2D::default(), extent: vk::Extent2D { width: p.width, height: p.height } }).layer_count(p.layers.max(1)).color_attachments(&colors);
        let ds = |v: &View, l: Load, ro: bool| {
            let a = vk::RenderingAttachmentInfo { p_next: looped(v), ..Default::default() }
                .image_view(v.raw)
                .image_layout(v.home)
                .load_op(load(l))
                .store_op(if ro { vk::AttachmentStoreOp::NONE } else { vk::AttachmentStoreOp::STORE });
            if let Load::Clear(c) = l { a.clear_value(vk::ClearValue { depth_stencil: vk::ClearDepthStencilValue { depth: c[0], stencil: c[1] as u32 } }) } else { a }
        };
        let (d, s);
        if let Some((v, dl, sl, ro)) = p.depth {
            d = ds(v, dl, ro);
            s = ds(v, sl, ro);
            info = info.depth_attachment(&d);
            if v.desc.format.depth().class() == crate::FormatClass::DepthStencil {
                info = info.stencil_attachment(&s);
            }
        }
        for (on, flag) in [(resumed, vk::RenderingFlags::RESUMING), (aside, vk::RenderingFlags::SUSPENDING)] {
            if on {
                info.flags |= flag;
            }
        }
        let mut rate = vk::RenderingFragmentShadingRateAttachmentInfoKHR::default();
        if let Some((v, tile)) = self.rate.take() {
            rate = rate.image_view(v).image_layout(vk::ImageLayout::GENERAL).shading_rate_attachment_texel_size(vk::Extent2D { width: tile, height: tile });
            info = info.push_next(&mut rate);
        }
        // SAFETY: recording.
        unsafe { self.gpu.dev.cmd_begin_rendering(self.cmd, &info) };
    }

    pub fn end(&mut self) {
        // SAFETY: recording.
        unsafe { self.gpu.dev.cmd_end_rendering(self.cmd) };
        // (What this recording didn't see waited for itself it doesn't know.)
        self.owed |= std::mem::take(&mut self.resumed);
    }
    /// A pass has draws counted by the card, and whoever began it didn't say so.
    #[cold]
    fn untold(&self) {
        static SAID: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        if !SAID.swap(true, Relaxed) {
            crate::say(2, "FAULT: draws the card counted in a pass that wasn't begun for them");
        }
    }

    /// Clears targets of the pass under way.
    pub fn clear_targets(&mut self, colors: &[(u32, [f32; 4])], depth: Option<f32>, stencil: Option<u8>, area: Rect, layers: u32) {
        let mut l: Vec<_> = colors.iter().map(|&(i, c)| vk::ClearAttachment { aspect_mask: vk::ImageAspectFlags::COLOR, color_attachment: i, clear_value: vk::ClearValue { color: vk::ClearColorValue { float32: c } } }).collect();
        let mut aspect = vk::ImageAspectFlags::empty();
        if depth.is_some() {
            aspect |= vk::ImageAspectFlags::DEPTH;
        }
        if stencil.is_some() {
            aspect |= vk::ImageAspectFlags::STENCIL;
        }
        if !aspect.is_empty() {
            l.push(vk::ClearAttachment { aspect_mask: aspect, color_attachment: 0, clear_value: vk::ClearValue { depth_stencil: vk::ClearDepthStencilValue { depth: depth.unwrap_or(0.0), stencil: stencil.unwrap_or(0) as u32 } } });
        }
        let r = [vk::ClearRect { rect: rect(area), base_array_layer: 0, layer_count: layers.max(1) }];
        // SAFETY: recording.
        unsafe { self.gpu.dev.cmd_clear_attachments(self.cmd, &l, &r) };
    }

    pub fn pipeline(&mut self, p: &Pipeline) {
        if let Some(m) = &self.gpu.marks {
            // SAFETY: recording; the mark is only a number to tell it by.
            unsafe { m.cmd_set_checkpoint(self.cmd, ash::vk::Handle::as_raw(p.raw) as *const _) };
        }
        // SAFETY: recording.
        unsafe { self.gpu.dev.cmd_bind_pipeline(self.cmd, if p.compute { vk::PipelineBindPoint::COMPUTE } else { vk::PipelineBindPoint::GRAPHICS }, p.raw) };
    }

    pub fn topology(&mut self, t: Topology) {
        // (Drawing's state means nothing to a queue for compute alone, which may not be told it: every setter leaves it out.)
        if self.compute_only {
            return;
        }
        let t = super::pipeline::topology(t);
        // SAFETY: recording.
        unsafe { self.gpu.dev.cmd_set_primitive_topology(self.cmd, t) };
    }

    /// Viewports and scissors, as many of each. y points up in clip space (Direct3D's way), whatever the interface's own is.
    pub fn viewports(&mut self, v: &[Viewport], s: &[Rect]) {
        if self.compute_only {
            return;
        }
        let mut vs = [vk::Viewport::default(); 16];
        let mut ss = [vk::Rect2D::default(); 16];
        for (i, (v, r)) in v.iter().zip(s).enumerate().take(16) {
            vs[i] = vk::Viewport { x: v.x, y: v.y + v.height, width: v.width.max(1.0), height: -v.height, min_depth: v.min.clamp(0.0, 1.0), max_depth: v.max.clamp(0.0, 1.0) };
            if v.height == 0.0 {
                vs[i].height = -1.0;
            }
            ss[i] = rect(*r);
        }
        let n = v.len().clamp(1, 16);
        // SAFETY: recording.
        unsafe {
            self.gpu.dev.cmd_set_viewport_with_count(self.cmd, &vs[..n]);
            self.gpu.dev.cmd_set_scissor_with_count(self.cmd, &ss[..n]);
        }
    }

    /// Culling, depth, stencil and bias; what equals `last` isn't recorded again.
    pub fn raster(&mut self, s: &RasterState, last: Option<&RasterState>) {
        if self.compute_only {
            return;
        }
        let d = &self.gpu.dev;
        let c = self.cmd;
        // SAFETY: recording.
        unsafe {
            let new = |f: fn(&RasterState, &RasterState) -> bool| last.is_none_or(|l| !f(s, l));
            if new(|a, b| (a.cull_front, a.cull_back) == (b.cull_front, b.cull_back)) {
                let mut m = vk::CullModeFlags::NONE;
                if s.cull_front {
                    m |= vk::CullModeFlags::FRONT;
                }
                if s.cull_back {
                    m |= vk::CullModeFlags::BACK;
                }
                d.cmd_set_cull_mode(c, m);
            }
            if new(|a, b| a.front_ccw == b.front_ccw) {
                d.cmd_set_front_face(c, if s.front_ccw { vk::FrontFace::COUNTER_CLOCKWISE } else { vk::FrontFace::CLOCKWISE });
            }
            if self.gpu.caps.dynamic_clamp && new(|a, b| a.clamp == b.clamp) {
                self.gpu.dynamic.cmd_set_depth_clamp_enable(c, s.clamp);
            }
            if new(|a, b| a.bias == b.bias) {
                let on = s.bias[0] != 0.0 || s.bias[2] != 0.0;
                d.cmd_set_depth_bias_enable(c, on);
                if on {
                    d.cmd_set_depth_bias(c, s.bias[0], s.bias[1], s.bias[2]);
                }
            }
            if new(|a, b| (a.depth_test, a.depth_write, a.depth_compare) == (b.depth_test, b.depth_write, b.depth_compare)) {
                d.cmd_set_depth_test_enable(c, s.depth_test);
                d.cmd_set_depth_write_enable(c, s.depth_test && s.depth_write);
                d.cmd_set_depth_compare_op(c, compare(s.depth_compare));
            }
            if new(|a, b| (a.stencil, a.stencil_read, a.stencil_write, a.front, a.back, a.stencil_ref) == (b.stencil, b.stencil_read, b.stencil_write, b.front, b.back, b.stencil_ref)) {
                d.cmd_set_stencil_test_enable(c, s.stencil);
                if s.stencil {
                    for (face, f) in [(vk::StencilFaceFlags::FRONT, s.front), (vk::StencilFaceFlags::BACK, s.back)] {
                        d.cmd_set_stencil_op(c, face, stencil_op(f.ops[0]), stencil_op(f.ops[2]), stencil_op(f.ops[1]), compare_index(f.compare));
                    }
                }
                let both = vk::StencilFaceFlags::FRONT_AND_BACK;
                if !s.stencil && last.is_none() {
                    d.cmd_set_stencil_op(c, both, vk::StencilOp::KEEP, vk::StencilOp::KEEP, vk::StencilOp::KEEP, vk::CompareOp::ALWAYS);
                }
                d.cmd_set_stencil_compare_mask(c, both, s.stencil_read as u32);
                d.cmd_set_stencil_write_mask(c, both, s.stencil_write as u32);
                d.cmd_set_stencil_reference(c, both, s.stencil_ref as u32);
            }
            if self.gpu.caps.depth_bounds && new(|a, b| a.bounds == b.bounds) {
                d.cmd_set_depth_bounds_test_enable(c, s.bounds.is_some());
                if let Some([from, to]) = s.bounds {
                    d.cmd_set_depth_bounds(c, from.clamp(0.0, 1.0), to.clamp(0.0, 1.0));
                }
            }
            if self.gpu.caps.loops_told && new(|a, b| a.own == b.own) {
                let aspects = [(1, vk::ImageAspectFlags::COLOR), (2, vk::ImageAspectFlags::DEPTH | vk::ImageAspectFlags::STENCIL)];
                let mask = aspects.into_iter().filter(|a| s.own & a.0 != 0).fold(vk::ImageAspectFlags::empty(), |m, a| m | a.1);
                (self.gpu.loops.fp().cmd_set_attachment_feedback_loop_enable_ext)(c, mask);
            }
        }
    }

    /// No culling, no depth, no stencil: a plain draw of one's own.
    pub fn plain_state(&mut self) {
        let face = crate::StencilFace { ops: [0; 3], compare: 7 };
        let s = RasterState {
            cull_front: false,
            cull_back: false,
            front_ccw: false,
            clamp: false,
            bias: [0.0; 3],
            depth_test: false,
            depth_write: false,
            depth_compare: crate::Compare::Always,
            stencil: false,
            stencil_read: 255,
            stencil_write: 255,
            front: face,
            back: face,
            stencil_ref: 0,
            own: 0,
            bounds: None,
        };
        self.raster(&s, None);
        self.blend_constants([0.0; 4]);
    }

    pub fn blend_constants(&mut self, c: [f32; 4]) {
        if self.compute_only {
            return;
        }
        // SAFETY: recording.
        unsafe { self.gpu.dev.cmd_set_blend_constants(self.cmd, &c) };
    }

    // --- Resources of draws and dispatches ----------------------------------------------------------------------------

    /// Words of push constants from word `at` on.
    pub fn words(&mut self, at: u32, w: &[u32]) {
        // SAFETY: recording; the words are plain data.
        unsafe { self.gpu.dev.cmd_push_constants(self.cmd, self.gpu.layout, vk::ShaderStageFlags::ALL, at * 4, std::slice::from_raw_parts(w.as_ptr() as *const u8, w.len() * 4)) };
    }

    pub fn index_buffer(&mut self, b: &Buffer, offset: u64, wide: bool) {
        if self.compute_only {
            return;
        }
        // SAFETY: recording.
        unsafe { self.gpu.dev.cmd_bind_index_buffer(self.cmd, b.raw, offset, if wide { vk::IndexType::UINT32 } else { vk::IndexType::UINT16 }) };
    }

    // --- Work ---------------------------------------------------------------------------------------------------------

    pub fn draw(&mut self, count: u32, instances: u32, first: u32, first_instance: u32) {
        // SAFETY: recording.
        unsafe { self.gpu.dev.cmd_draw(self.cmd, count, instances, first, first_instance) };
    }
    pub fn draw_indexed(&mut self, count: u32, instances: u32, first: u32, base: i32, first_instance: u32) {
        // SAFETY: recording.
        unsafe { self.gpu.dev.cmd_draw_indexed(self.cmd, count, instances, first, base, first_instance) };
    }
    /// `count` draws whose arguments lie `stride` bytes apart.
    pub fn draw_indirect(&mut self, b: &Buffer, offset: u64, indexed: bool, count: u32, stride: u32) {
        if self.owed {
            self.untold();
        }
        // SAFETY: recording.
        unsafe { if indexed { self.gpu.dev.cmd_draw_indexed_indirect(self.cmd, b.raw, offset, count, stride) } else { self.gpu.dev.cmd_draw_indirect(self.cmd, b.raw, offset, count, stride) } };
    }
    /// As many indexed draws as the word at `at` in `counts` says, no more than `most`.
    pub fn draw_counted(&mut self, b: &Buffer, offset: u64, counts: &Buffer, at: u64, most: u32, stride: u32) {
        if self.owed {
            self.untold();
        }
        // SAFETY: recording.
        unsafe { self.gpu.dev.cmd_draw_indexed_indirect_count(self.cmd, b.raw, offset, counts.raw, at, most, stride) };
    }
    pub fn dispatch(&mut self, x: u32, y: u32, z: u32) {
        // SAFETY: recording.
        unsafe { self.gpu.dev.cmd_dispatch(self.cmd, x, y, z) };
    }
    pub fn dispatch_indirect(&mut self, b: &Buffer, offset: u64) {
        if self.owed {
            self.counts();
            self.barriers();
        }
        // SAFETY: recording.
        unsafe { self.gpu.dev.cmd_dispatch_indirect(self.cmd, b.raw, offset) };
    }

    // --- Copies (images in CopyFrom and CopyTo) -----------------------------------------------------------------------

    pub fn copy_buffer(&mut self, from: &Buffer, at: u64, to: &Buffer, offset: u64, size: u64) {
        let r = [vk::BufferCopy { src_offset: at, dst_offset: offset, size }];
        // SAFETY: recording.
        unsafe { self.gpu.dev.cmd_copy_buffer(self.cmd, from.raw, to.raw, &r) };
    }

    /// Whether copies are handed out by a step here. On AMD's cards each small copy on the queue for compute alone costs a multiple of what it does: their own driver says of the packet it is made of that it "causes the CP to
    /// idle and switch queues on async compute" (GPUOpen's xgl, `CmdBuffer::Begin`). A player's RX 9070 XT took more than 10 ms for a frame's effects where thousands of pieces came together, and drawing stood still meanwhile
    /// (2026-12-31). One step for all of them takes some 70 microseconds on an RTX 4090, as long as its copies do there (`tries::copies`).
    fn hands_out(&self) -> bool {
        self.compute_only && !self.copies_only && self.gpu.caps.hands_out
    }
    /// What comes next is copies (`copy_all`): all that came before is waited for, now.
    pub fn before_copies(&mut self) {
        if self.hands_out() {
            self.buffers(Access::All, Access::Compute);
        } else {
            self.buffers(Access::All, Access::CopyFrom);
            self.buffers(Access::All, Access::CopyTo);
        }
        self.barriers();
    }
    /// What `copy_all` did is waited for by what comes next.
    pub fn behind_copies(&mut self, then: Access) {
        self.buffers(if self.hands_out() { Access::Compute } else { Access::CopyTo }, then);
    }
    /// Copies pieces of memory, all of them at once: none writes what another one reads or writes. (What they wait for and what waits for them: `before_copies`, `behind_copies`.)
    pub fn copy_all(&mut self, l: &[Piece]) {
        let mut one_by_one: Vec<&Piece> = Vec::new();
        if self.hands_out() {
            let mut t: Vec<[u32; 4]> = Vec::with_capacity(l.len());
            for p in l {
                let (mut from, mut to, mut left) = (p.from.address + p.at, p.to.address + p.offset, p.size);
                if left > LONGEST || (from | to | left) & 3 != 0 {
                    one_by_one.push(p);
                    continue;
                }
                while left > 0 {
                    let n = left.min(STRETCH);
                    // (An address has 48 bits: how many words, less one, goes above the first one's.)
                    t.push([from as u32, (from >> 32) as u32 | (n as u32 / 4 - 1) << 24, to as u32, (to >> 32) as u32]);
                    (from, to, left) = (from + n, to + n, left - n);
                }
            }
            if !self.hand_out(&t) {
                one_by_one = l.iter().collect();
            }
        } else {
            one_by_one.extend(l);
        }
        for g in one_by_one.chunk_by(|a, b| a.from.raw == b.from.raw && a.to.raw == b.to.raw) {
            let r: Vec<_> = g.iter().filter(|p| p.size > 0).map(|p| vk::BufferCopy { src_offset: p.at, dst_offset: p.offset, size: p.size }).collect();
            if !r.is_empty() {
                // SAFETY: recording.
                unsafe { self.gpu.dev.cmd_copy_buffer(self.cmd, g[0].from.raw, g[0].to.raw, &r) };
            }
        }
    }
    /// The step for it. False: it can't be had.
    fn hand_out(&mut self, t: &[[u32; 4]]) -> bool {
        let Some(p) = self.gpu.hands() else { return false };
        // (As many groups as every card takes at once.)
        for t in t.chunks(65_535) {
            let bytes = size_of_val(t) as u64;
            let Some(r) = &mut self.r else { return false };
            if r.tables.last().is_none_or(|b| r.used + bytes > b.size) {
                match self.gpu.upload_buffer(bytes.max(TABLE)) {
                    Ok(b) => r.tables.push(b),
                    Err(e) => {
                        crate::say(2, &format!("a table of pieces: {e}"));
                        return false;
                    }
                }
                r.used = 0;
            }
            let Some(b) = r.tables.last() else { return false };
            // SAFETY: a stretch of the recording's own table, which the processor writes; the device reads it once the recording is submitted.
            unsafe { std::ptr::copy_nonoverlapping(t.as_ptr().cast::<u8>(), b.ptr().add(r.used as usize), bytes as usize) };
            let at = b.address + r.used;
            r.used += bytes;
            self.compute(p, &[at as u32, (at >> 32) as u32], t.len() as u32, 1, 1);
        }
        true
    }

    /// From a buffer whose rows are `row` texels (0: tight) to an image.
    pub fn copy_to_image(&mut self, from: &Buffer, at: u64, row: u32, rows: u32, to: &Image, r: &Region, stencil: bool) {
        let c = [self.buffer_image(at, row, rows, to, r, stencil)];
        let to_left = self.leaves(to, Access::CopyTo);
        // SAFETY: recording.
        unsafe { self.gpu.dev.cmd_copy_buffer_to_image(self.cmd, from.raw, to.raw, vk::ImageLayout::GENERAL, &c) };
        self.home(to, to_left, Access::CopyTo);
    }
    pub fn copy_from_image(&mut self, from: &Image, r: &Region, to: &Buffer, at: u64, stencil: bool) {
        let c = [self.buffer_image(at, 0, 0, from, r, stencil)];
        let from_left = self.leaves(from, Access::CopyFrom);
        // SAFETY: recording.
        unsafe { self.gpu.dev.cmd_copy_image_to_buffer(self.cmd, from.raw, vk::ImageLayout::GENERAL, to.raw, &c) };
        self.home(from, from_left, Access::CopyFrom);
    }
    fn buffer_image(&self, at: u64, row: u32, rows: u32, i: &Image, r: &Region, stencil: bool) -> vk::BufferImageCopy {
        let aspect = if stencil { vk::ImageAspectFlags::STENCIL } else { vk::ImageAspectFlags::COLOR | vk::ImageAspectFlags::DEPTH };
        vk::BufferImageCopy {
            buffer_offset: at,
            buffer_row_length: row,
            buffer_image_height: rows,
            image_subresource: layers(i, r, aspect),
            image_offset: vk::Offset3D { x: r.offset[0], y: r.offset[1], z: r.offset[2] },
            image_extent: vk::Extent3D { width: r.size[0], height: r.size[1], depth: r.size[2] },
        }
    }

    pub fn copy_image(&mut self, from: &Image, a: &Region, to: &Image, b: &Region) {
        let all = vk::ImageAspectFlags::COLOR | vk::ImageAspectFlags::DEPTH | vk::ImageAspectFlags::STENCIL;
        let c = [vk::ImageCopy {
            src_subresource: layers(from, a, all),
            src_offset: vk::Offset3D { x: a.offset[0], y: a.offset[1], z: a.offset[2] },
            dst_subresource: layers(to, b, all),
            dst_offset: vk::Offset3D { x: b.offset[0], y: b.offset[1], z: b.offset[2] },
            extent: vk::Extent3D { width: a.size[0], height: a.size[1], depth: a.size[2] },
        }];
        let from_left = self.leaves(from, Access::CopyFrom);
        let to_left = self.leaves(to, Access::CopyTo);
        // SAFETY: recording.
        unsafe { self.gpu.dev.cmd_copy_image(self.cmd, from.raw, vk::ImageLayout::GENERAL, to.raw, vk::ImageLayout::GENERAL, &c) };
        self.home(from, from_left, Access::CopyFrom);
        self.home(to, to_left, Access::CopyTo);
    }

    pub fn resolve(&mut self, from: &Image, a: &Region, to: &Image, b: &Region) {
        let c = [vk::ImageResolve {
            src_subresource: layers(from, a, vk::ImageAspectFlags::COLOR),
            src_offset: vk::Offset3D::default(),
            dst_subresource: layers(to, b, vk::ImageAspectFlags::COLOR),
            dst_offset: vk::Offset3D::default(),
            extent: vk::Extent3D { width: a.size[0], height: a.size[1], depth: 1 },
        }];
        let from_left = self.leaves(from, Access::CopyFrom);
        let to_left = self.leaves(to, Access::CopyTo);
        // SAFETY: recording.
        unsafe { self.gpu.dev.cmd_resolve_image(self.cmd, from.raw, vk::ImageLayout::GENERAL, to.raw, vk::ImageLayout::GENERAL, &c) };
        self.home(from, from_left, Access::CopyFrom);
        self.home(to, to_left, Access::CopyTo);
    }

    /// Scales part of an image into part of another.
    pub fn blit(&mut self, from: &Image, a: &Region, to: &Image, b: &Region, linear: bool) {
        let o = |r: &Region| [vk::Offset3D { x: r.offset[0], y: r.offset[1], z: r.offset[2] }, vk::Offset3D { x: r.offset[0] + r.size[0] as i32, y: r.offset[1] + r.size[1] as i32, z: r.offset[2] + r.size[2] as i32 }];
        let c = [vk::ImageBlit { src_subresource: layers(from, a, from.aspect), src_offsets: o(a), dst_subresource: layers(to, b, to.aspect), dst_offsets: o(b) }];
        let from_left = self.leaves(from, Access::CopyFrom);
        let to_left = self.leaves(to, Access::CopyTo);
        // SAFETY: recording.
        unsafe { self.gpu.dev.cmd_blit_image(self.cmd, from.raw, vk::ImageLayout::GENERAL, to.raw, vk::ImageLayout::GENERAL, &c, if linear { vk::Filter::LINEAR } else { vk::Filter::NEAREST }) };
        self.home(from, from_left, Access::CopyFrom);
        self.home(to, to_left, Access::CopyTo);
    }

    /// Clears mip `mip` of `layers` layers of a colour image in CopyTo.
    pub fn clear_color(&mut self, i: &Image, mip: u32, layers: u32, c: [f32; 4]) {
        let r = [vk::ImageSubresourceRange { aspect_mask: vk::ImageAspectFlags::COLOR, base_mip_level: mip, level_count: 1, base_array_layer: 0, layer_count: layers }];
        let i_left = self.leaves(i, Access::CopyTo);
        // SAFETY: recording.
        unsafe { self.gpu.dev.cmd_clear_color_image(self.cmd, i.raw, vk::ImageLayout::GENERAL, &vk::ClearColorValue { float32: c }, &r) };
        self.home(i, i_left, Access::CopyTo);
    }

    pub fn fill_buffer(&mut self, b: &Buffer, offset: u64, size: u64, word: u32) {
        // SAFETY: recording.
        unsafe { self.gpu.dev.cmd_fill_buffer(self.cmd, b.raw, offset, size & !3, word) };
    }

    /// Writes a few words into a buffer, in order with the copies around it.
    pub fn write_buffer(&mut self, b: &Buffer, offset: u64, words: &[u32]) {
        // SAFETY: recording; the words are plain data.
        unsafe { self.gpu.dev.cmd_update_buffer(self.cmd, b.raw, offset, std::slice::from_raw_parts(words.as_ptr() as *const u8, words.len() * 4)) };
    }

    /// Clears layers of one level of a colour image; `whole`: the numbers are whole ones, by their bits.
    pub fn clear_image(&mut self, i: &Image, mip: u32, layer: u32, layers: u32, c: [f32; 4], whole: bool) {
        let r = [vk::ImageSubresourceRange { aspect_mask: vk::ImageAspectFlags::COLOR, base_mip_level: mip, level_count: 1, base_array_layer: layer, layer_count: layers }];
        let v = if whole { vk::ClearColorValue { uint32: c.map(|x| x as u32) } } else { vk::ClearColorValue { float32: c } };
        let i_left = self.leaves(i, Access::CopyTo);
        // SAFETY: recording.
        unsafe { self.gpu.dev.cmd_clear_color_image(self.cmd, i.raw, vk::ImageLayout::GENERAL, &v, &r) };
        self.home(i, i_left, Access::CopyTo);
    }

    /// The same for depth, stencil or both.
    pub fn clear_depth(&mut self, i: &Image, mip: u32, layer: u32, layers: u32, depth: Option<f32>, stencil: Option<u8>) {
        let mut aspect = vk::ImageAspectFlags::empty();
        if depth.is_some() {
            aspect |= vk::ImageAspectFlags::DEPTH;
        }
        if stencil.is_some() {
            aspect |= vk::ImageAspectFlags::STENCIL;
        }
        let r = [vk::ImageSubresourceRange { aspect_mask: aspect & i.aspect, base_mip_level: mip, level_count: 1, base_array_layer: layer, layer_count: layers }];
        let v = vk::ClearDepthStencilValue { depth: depth.unwrap_or(0.0), stencil: stencil.unwrap_or(0) as u32 };
        let i_left = self.leaves(i, Access::CopyTo);
        // SAFETY: recording.
        unsafe { self.gpu.dev.cmd_clear_depth_stencil_image(self.cmd, i.raw, vk::ImageLayout::GENERAL, &v, &r) };
        self.home(i, i_left, Access::CopyTo);
    }

    /// Names what follows until `label_end`, for frame debuggers.
    pub fn label(&mut self, name: &str) {
        if let Some(d) = &self.gpu.debug_dev {
            let n = std::ffi::CString::new(name).unwrap_or_default();
            // SAFETY: recording.
            unsafe { d.cmd_begin_debug_utils_label(self.cmd, &vk::DebugUtilsLabelEXT::default().label_name(&n)) };
        }
    }
    pub fn label_end(&mut self) {
        if let Some(d) = &self.gpu.debug_dev {
            // SAFETY: recording.
            unsafe { d.cmd_end_debug_utils_label(self.cmd) };
        }
    }
}

fn rect(r: Rect) -> vk::Rect2D {
    vk::Rect2D { offset: vk::Offset2D { x: r.x.max(0), y: r.y.max(0) }, extent: vk::Extent2D { width: r.width, height: r.height } }
}
