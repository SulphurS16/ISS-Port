//! Sony's graphics calls (Gnm) answered natively: the console's descriptions read, the game's memory seen by the card,
//! textures and programs made from what the game loads, its lists recorded as commands of ours.
//!
//! Nothing here knows a game: where its calls come from and what its own objects look like is the port's part.

pub mod arena;
pub mod blocks;
pub mod context;
pub mod crew;
pub mod frames;
pub mod made;
pub mod order;
mod nearer;
pub mod own;
pub mod programs;
pub mod quick;
pub mod quads;
pub mod rays;
pub mod sets;
pub mod sharp;
pub mod space;
pub mod tape;
pub mod textures;
pub mod tiling;
pub mod trail;
pub mod uses;
pub mod watch;

pub use context::{Context, Counts, Place, Slot};
pub use gpu;
pub use shaders;

use gpu::{Gpu, Semaphore, Submission};

/// What every list shares.
pub struct Core {
    pub g: &'static Gpu,
    pub space: space::Space,
    pub textures: textures::Textures,
    /// Rays in the place of some of the frame's steps.
    pub rays: rays::Rays,
    /// Smoke's large squares by blocks of points.
    pub blocks: blocks::Blocks,
    pub arena: arena::Arena,
    frames: std::sync::OnceLock<frames::Frames>,
    /// Threads that make commands of the lists.
    crew: crew::Crew,
    /// What the game's copy programs put where, for the order of compute work.
    pub copies: parking_lot::Mutex<order::Copies>,
    scratch: parking_lot::Mutex<order::Scratch>,
    /// Lists that have been played, for their memory.
    tapes: parking_lot::Mutex<Vec<tape::Tape>>,
    pub programs: &'static programs::Programs,
    /// The console's small shared memory, where programs that append count.
    pub counters: gpu::Buffer,
    pub spots: Spots,
    /// Indices that make two triangles of every four vertices.
    quads: gpu::Buffer,
    /// Lists of the game's own, made into triangles.
    turned_lists: quads::Turned,
    /// Frames so far.
    frame: std::sync::atomic::AtomicU64,
    /// Arguments of draws of quads made into ones of triangles, used round and round, and how many there were.
    turned: (gpu::Buffer, std::sync::atomic::AtomicU32),
    /// Frames are kept to be drawn again. What of them is done again: work whose result has the picture's shape, as the port's part
    /// says it of a size.
    pub keeping: std::sync::atomic::AtomicBool,
    /// Lists say which targets their passes over the whole picture look at.
    pub learning: std::sync::atomic::AtomicBool,
    pub again: std::sync::OnceLock<fn(u32, u32) -> bool>,
    /// Room in the frame's memory for what the port tells the card itself, which goes there with the frame: so many bytes, at multiples of so many; its address, or 0.
    pub room: std::sync::OnceLock<fn(u64, u64) -> u64>,
    /// And which compute programs, by the hash of their code, make something else anew for it than a picture: corners by the bones there are then.
    pub anew: std::sync::OnceLock<fn(u64) -> bool>,
    /// Addresses (from, to) behind which the card may not have memory yet: who is told of every stretch there that compute programs are about to
    /// write, before their commands go to the card.
    #[allow(clippy::type_complexity)]
    pub writes: std::sync::OnceLock<(u64, u64, fn(u64, u64))>,
}
/// A frame that can be drawn again: what is handed in once more (and whether something was left out right before it), its lists, which
/// keep what they draw to.
pub struct Kept {
    pub again: Vec<(Submission, bool)>,
    pub lists: Vec<tape::Tape>,
}
/// As many of them as a few frames will never need.
const TURNED: u32 = 1 << 14;
/// So many quads can be drawn at once: as many particles as the game may have.
const QUADS: u32 = 1 << 17;
/// The indices of the triangles they become, always the same, in the card's own memory.
fn quad_indices(g: &'static Gpu) -> Result<gpu::Buffer, String> {
    let size = QUADS as u64 * 24;
    let (from, to) = (g.staging_buffer(size)?, g.buffer(size)?);
    for i in 0..QUADS as usize {
        // SAFETY: six indices for each quad, in the buffer's own memory.
        unsafe { (from.ptr() as *mut [u32; 6]).add(i).write([0, 1, 2, 0, 2, 3].map(|k| i as u32 * 4 + k)) };
    }
    let c = g.surely(gpu::For::Once, &|c| {
        c.copy_buffer(&from, 0, &to, 0, size);
        c.buffers(gpu::Access::CopyTo, gpu::Access::All);
    });
    g.submit(vec![c], &[], None)?;
    Ok(to)
}

/// How many spots of light the game's depth of field draws, one for each point that is brighter than what lies around it: its program counts them (`COUNTER`) and the count goes into that draw's arguments. Kept aside on the
/// way there, for the log. (That pass isn't there as a rule and covers the whole picture where it is: in the fight with Hank the first attack brings it.)
pub struct Spots {
    /// A word for each of the last frames that counted some, how many frames did, and since this was last asked: how many, the sum, the most.
    seen: gpu::Buffer,
    so_far: std::sync::atomic::AtomicU32,
    told: [std::sync::atomic::AtomicU32; 3],
}
impl Spots {
    /// Where its program counts them, in the counters.
    pub(crate) const COUNTER: u32 = 0x400;
    const KEPT: u32 = 16;
    /// This frame's go here. (What stands there from as many frames ago is looked at first: the card is long through with those.)
    pub(crate) fn place(&self) -> (&gpu::Buffer, u64) {
        use std::sync::atomic::Ordering::Relaxed;
        let n = self.so_far.fetch_add(1, Relaxed);
        if n >= Self::KEPT {
            let was = self.at(n);
            self.told[0].fetch_add(1, Relaxed);
            self.told[1].fetch_add(was, Relaxed);
            self.told[2].fetch_max(was, Relaxed);
        }
        (&self.seen, (n % Self::KEPT) as u64 * 4)
    }
    fn at(&self, n: u32) -> u32 {
        // SAFETY: a word of the buffer, which the processor sees.
        unsafe { self.seen.ptr().cast::<u32>().add((n % Self::KEPT) as usize).read_volatile() }
    }
    /// Frames that drew some since this was last asked, how many on average, and the most.
    pub fn told(&self) -> Option<(u32, f64, u32)> {
        let [n, all, most] = self.told.each_ref().map(|x| x.swap(0, std::sync::atomic::Ordering::Relaxed));
        (n > 0).then(|| (n, all as f64 / n as f64, most))
    }
    /// Frames that drew some so far, and how many the last but a few of them did.
    pub fn lately(&self) -> (u32, u32) {
        let n = self.so_far.load(std::sync::atomic::Ordering::Relaxed);
        (n, if n >= Self::KEPT { self.at(n + Self::KEPT / 2) } else { 0 })
    }
}

impl Core {
    /// `kept`: windows (4 GiB of addresses each) the game's own memory will take; `moves`: its programs that move things, by their slots.
    pub fn new(g: &'static Gpu, kept: std::ops::RangeInclusive<usize>, moves: Option<shaders::Moves>) -> Result<&'static Core, String> {
        trail::start(g);
        let counters = g.buffer(shaders::COUNTERS as u64 * 4)?;
        g.set_counters(&counters);
        own::QUADS.pipeline(g);
        own::STRANDS.pipeline(g);
        own::CAN_BLOCKS.store(g.caps.coarse > 0, std::sync::atomic::Ordering::Relaxed);
        Ok(Box::leak(Box::new(Core {
            g,
            space: space::Space::new(g, kept)?,
            textures: textures::Textures::new(g),
            rays: Default::default(),
            blocks: Default::default(),
            arena: arena::Arena::new(g),
            frames: Default::default(),
            // (The game's own threads keep five busy; a few are enough.)
            crew: crew::Crew::new(std::thread::available_parallelism().map_or(4, |n| n.get()).saturating_sub(6).clamp(1, 7)),
            copies: Default::default(),
            scratch: Default::default(),
            tapes: Default::default(),
            programs: programs::Programs::new(g, moves),
            counters,
            spots: Spots { seen: g.readback_buffer(Spots::KEPT as u64 * 4)?, so_far: Default::default(), told: Default::default() },
            quads: quad_indices(g)?,
            turned_lists: quads::Turned::new(g)?,
            frame: Default::default(),
            turned: (g.buffer(TURNED as u64 * 20)?, Default::default()),
            again: Default::default(),
            room: Default::default(),
            anew: Default::default(),
            writes: Default::default(),
            keeping: Default::default(),
            learning: Default::default(),
        })))
    }

    /// Memory for what each frame tells the card: bytes a frame for small pieces and for large ones. `avoid` keeps the system
    /// from choosing addresses of a window of 4 GiB, by its number, until this is done.
    pub fn start_frames(&self, small: u64, large: u64, avoid: &dyn Fn(u64)) {
        self.frames.get_or_init(|| frames::Frames::new(self.g, &self.space, small, large, avoid));
    }
    #[inline]
    pub fn frames(&self) -> Option<&frames::Frames> {
        self.frames.get()
    }
    /// What waits to be on the card before the next lists, taken now: buffers' data, textures made ready, pixels.
    pub fn uploads(&self) -> Uploads {
        Uploads { frame: self.frames().map(|f| f.copies()).unwrap_or_default(), buffers: self.arena.take_work(), textures: self.textures.take_work() }
    }
    /// The same for work beside drawing: textures wait for drawing's queue where that one is for compute alone.
    pub fn uploads_beside(&self) -> Uploads {
        if !self.g.beside_compute_only() {
            return self.uploads();
        }
        Uploads { frame: self.frames().map(|f| f.copies()).unwrap_or_default(), buffers: self.arena.take_work(), textures: Default::default() }
    }

    /// Commands of a whole frame: its uploads, then its lists in their order (`last`: the one that came with the flip).
    pub fn build(&'static self, u: Uploads, f: tape::Frame, last: Option<tape::Tape>) -> Vec<Submission> {
        self.build_kept(u, f, last).0
    }
    /// The same; the frame is kept where it says so (`Frame::kept`).
    pub fn build_kept(&'static self, u: Uploads, f: tape::Frame, last: Option<tape::Tape>) -> (Vec<Submission>, Option<Kept>) {
        let kept = f.kept;
        let mut out = vec![];
        if !u.frame.is_empty() || !u.buffers.is_empty() || !u.textures.is_empty() {
            let s = self.g.surely(if f.beside { gpu::For::Beside } else { gpu::For::Once }, &|c| {
                trail::name(c, || "sent to the card".to_string());
                if let Some(f) = self.frames() {
                    c.before_copies();
                    f.copy(c, &u.frame);
                    c.behind_copies(gpu::Access::All);
                }
                self.arena.work(&self.space, c, &u.buffers);
                self.textures.work(c, &u.textures);
                trail::named(c);
            });
            // (What couldn't go now goes with the next lists: nobody asks for it again.)
            if s.broken() {
                self.arena.once_more(u.buffers);
                self.textures.once_more(u.textures);
            }
            out.push(s.as_uploads());
        }
        let (l, lists, again) = f.finish(self, last);
        out.extend(l);
        if kept {
            return (out, Some(Kept { again, lists }));
        }
        self.give_back(lists);
        (out, None)
    }
    /// Lists nobody needs any more, for their memory.
    pub fn give_back(&self, lists: Vec<tape::Tape>) {
        let mut t = self.tapes.lock();
        for mut l in lists {
            l.clear();
            t.push(l);
        }
    }
    /// A list with nothing in it but a stretch, for what is put in front of that (`tape::Tape::in_front`).
    pub fn place(&self) -> tape::Tape {
        let mut t = self.tape();
        t.kind(true);
        t.state(Default::default());
        t
    }
    /// A list of one piece of work, after all before it and before all behind it.
    pub fn list(&self, f: impl Fn(&mut gpu::Commands) + Send + Sync + 'static) -> tape::Tape {
        let mut t = self.tape();
        t.buffers(gpu::Access::All, gpu::Access::All);
        t.barriers();
        t.other(f);
        t.buffers(gpu::Access::All, gpu::Access::All);
        t
    }
    /// Submits commands of the port's own that have nothing to do with the second queue's work.
    pub fn submit_apart(&self, l: Vec<Submission>) -> u64 {
        self.g.submit_apart(l).unwrap_or_else(|e| {
            gpu::say(2, &e);
            0
        })
    }
    /// An empty list.
    pub(crate) fn tape(&self) -> tape::Tape {
        let mut t = self.tapes.lock().pop().unwrap_or_default();
        t.part = -1;
        t
    }

    /// A frame has ended: what was given back long enough ago goes.
    pub fn frame(&self) {
        self.frame.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        self.textures.frame();
        self.arena.frame();
        self.g.collect();
    }

    /// How many have ended.
    pub fn frames_so_far(&self) -> u64 {
        self.frame.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Work that uses no image, beside drawing where the card has a second queue (the PS4's compute queue).
    pub fn submit_beside(&self, l: Vec<Submission>) -> u64 {
        if l.is_empty() {
            return 0;
        }
        self.g.submit_beside(l).unwrap_or_else(|e| {
            gpu::say(2, &e);
            0
        })
    }
    /// Data on its way to the card, copied while the frame before is drawn (`Uploads::beside`): by the card's engines for copies where they can be had, else on the second queue.
    pub fn submit_uploads(&'static self, u: Uploads) -> u64 {
        if !self.g.copies_apart() || !COPIES_APART.load(std::sync::atomic::Ordering::Relaxed) {
            let mut f = tape::Frame::default();
            f.beside = true;
            return self.submit_beside(self.build(u, f, None));
        }
        let s = self.g.surely(gpu::For::Copies, &|c| {
            if let Some(f) = self.frames() {
                f.copy(c, &u.frame);
            }
            self.arena.work(&self.space, c, &u.buffers);
        });
        if s.broken() {
            self.arena.once_more(u.buffers);
        }
        self.g.submit_copies(vec![s]).unwrap_or_else(|e| {
            gpu::say(2, &e);
            0
        })
    }
    pub fn submit(&self, l: Vec<Submission>, wait: &[Semaphore], signal: Option<Semaphore>) -> u64 {
        if l.is_empty() && wait.is_empty() && signal.is_none() {
            return 0;
        }
        self.g.submit(l, wait, signal).unwrap_or_else(|e| {
            gpu::say(2, &e);
            0
        })
    }
}

/// (`copies apart|beside` in a script, to compare: by the card's engines for copies, or on the second queue.)
pub static COPIES_APART: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

impl Uploads {
    /// Nothing.
    pub fn none() -> Uploads {
        Uploads { frame: vec![], buffers: vec![], textures: Default::default() }
    }
    /// With the textures that wait by now: for lists meant to go beside drawing that go to its queue after all.
    pub fn with_textures(mut self, c: &Core) -> Uploads {
        if c.g.beside_compute_only() {
            self.textures = c.textures.take_work();
        }
        self
    }
    /// Takes out what goes to memory that nothing under way on the card reads (`free`, by where it goes) and what is written anew each frame: that can be copied beside drawing, before its own
    /// frame begins there. None: there is nothing of the kind.
    pub fn beside(&mut self, free: impl Fn(u64) -> bool) -> Option<Uploads> {
        let goes = |w: &arena::Work| matches!(w, arena::Work::Copy { to, .. } if free(*to));
        // (Zeroes for fresh memory come before what is put there: then all keep their order.)
        if self.buffers.iter().any(|w| !goes(w)) && self.buffers.iter().any(|w| matches!(w, arena::Work::Zero { to, .. } if free(*to))) {
            return None;
        }
        let (buffers, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut self.buffers).into_iter().partition(goes);
        self.buffers = rest;
        let frame = std::mem::take(&mut self.frame);
        (!buffers.is_empty() || !frame.is_empty()).then(|| Uploads { frame, buffers, textures: Default::default() })
    }
}
/// Data on its way to the card (`Core::uploads`).
pub struct Uploads {
    /// Places in the memory for what changes each frame.
    frame: Vec<(u64, u64)>,
    buffers: Vec<arena::Work>,
    textures: textures::Waiting,
}
