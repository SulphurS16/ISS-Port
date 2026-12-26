//! Textures and targets: made from the console's descriptions, filled from its layout of pixels, numbered for the programs.
//!
//! Every texture has an entry in the card's table of images for each of its levels; its number goes into the T# and travels
//! with every copy of it (see `shaders`). Views share the image of the texture they look at.

use crate::sharp::{self, Kind};
use crate::tiling;
use gpu::{Buffer, Commands, Format, FormatClass, Gpu, IDENTITY, Image, ImageDesc, ImageKind, Region, Slots, View, ViewDesc, ViewKind, usage};
use parking_lot::{Mutex, RwLock};
use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};

/// What a texture is made for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Use {
    /// Read; its pixels come from the game's memory.
    File,
    /// Read, and written by compute programs.
    Written,
    Color,
    Depth,
}

type TargetKey = (u32, u32, u32, Format);

pub struct Texture {
    pub name: String,
    pub image: Arc<Image>,
    /// What compute programs write in place of a depth image, which they can't write (`Textures::settle_depth`).
    pub beside: Option<Arc<Image>>,
    pub slots: Slots,
    _views: Vec<View>,
    targets: Mutex<Vec<(TargetKey, Box<View>)>>,
    /// Its views once more, in the format that turns display values into light (`Textures::twin`).
    twins: std::sync::OnceLock<Vec<View>>,
    pub use_: Use,
    /// The T# as it was when the texture was made.
    pub t: sharp::Texture,
    pub format: Format,
    /// So many of the texture's largest levels aren't there (`Textures::reduced`): the image's first one is this one of the game's.
    pub less: u32,
}

impl Texture {
    pub fn is_depth(&self) -> bool {
        self.image.desc.usage & usage::DEPTH != 0
    }
    /// A view to draw into: a level, layers, a format of the image's family.
    pub fn target(&self, mip: u32, layer: u32, layers: u32, format: Format) -> Result<&View, String> {
        let key = (mip, layer, layers, format);
        let mut l = self.targets.lock();
        if !l.iter().any(|x| x.0 == key) {
            // (One that is read meanwhile is to say both.)
            let own = if self.image.desc.usage & usage::OWN != 0 { usage::OWN | usage::SAMPLED } else { 0 };
            let d = ViewDesc { kind: if layers > 1 { ViewKind::D2Array } else { ViewKind::D2 }, format, mip, mips: 1, layer, layers, stencil: false, swizzle: IDENTITY, usage: if self.is_depth() { usage::DEPTH } else { usage::COLOR } | own };
            l.push((key, Box::new(self.image.gpu().view(&self.image, &d)?)));
        }
        let v: *const View = &*l.iter().find(|x| x.0 == key).unwrap().1;
        // SAFETY: boxed, and never taken out while the texture lives.
        Ok(unsafe { &*v })
    }
}

struct Copy {
    image: Arc<Image>,
    region: Region,
    from: Arc<Buffer>,
    at: u64,
}

/// Work that goes in front of the next lists, in this order.
#[derive(Default)]
pub(crate) struct Waiting {
    /// Images nobody has touched yet.
    new: Vec<Arc<Image>>,
    /// Pixels on their way.
    copies: Vec<Copy>,
    /// Whole textures copied into layers of others.
    layers: Vec<(Arc<Texture>, u32, Arc<Texture>)>,
}
impl Waiting {
    pub(crate) fn is_empty(&self) -> bool {
        self.new.is_empty() && self.copies.is_empty() && self.layers.is_empty()
    }
}

pub struct Textures {
    g: &'static Gpu,
    all: RwLock<Vec<Option<Arc<Texture>>>>,
    /// Numbers of textures given back.
    numbers: Mutex<Numbers>,
    frame: AtomicU64,
    waiting: Mutex<Waiting>,
    /// For each entry of the card's table the image it shows.
    shown: Box<[AtomicU64]>,
    /// The image its twin shows, where it has one.
    twinned: Box<[AtomicU64]>,
    /// Large textures out of files come without their largest level, for cards with little memory. (Set before the first is made.)
    pub reduced: AtomicBool,
}

/// All layers the memory of a texture holds (faces counted).
pub fn layers_of(t: &sharp::Texture) -> u32 {
    match t.kind {
        Kind::D3 => 1,
        Kind::Cube => (t.last_layer + 1).next_multiple_of(6).max(6),
        _ => (t.last_layer + 1).max(1),
    }
}
/// The slices of one of its levels.
pub fn slices_of(t: &sharp::Texture, mip: u32) -> u32 {
    if t.kind == Kind::D3 { (t.depth >> mip).max(1) } else { layers_of(t) }
}
/// Its levels in the console's layout.
pub fn levels_of(t: &sharp::Texture) -> Vec<tiling::MipLevel> {
    let (bytes, block) = sharp::texel(t.data);
    let (slices, kind) = match t.kind {
        Kind::D3 => (t.depth, tiling::Slices::Deep),
        Kind::Cube => (layers_of(t), tiling::Slices::Cube),
        _ => (layers_of(t), tiling::Slices::Layers),
    };
    tiling::mip_levels(t.width, t.height, t.pitch, block, bytes * 8, t.tiling, t.padded, t.last_mip + 1, slices, kind)
}

/// Families of the targets that draws of this engine read while they draw to them, on the console a matter of course: colours of four channels with 8 and with
/// 16 bits (the surfaces, by the decals drawn onto them; light, by see-through things), and depth. (`Caps::loops`; found by `Context::reads_own`, which tells of
/// others.)
const LOOPED: [Format; 3] = [Format(27), Format(9), Format(19)];
/// Whether a texture out of a file can do without its largest level: what is on surfaces, compressed in blocks, with levels down to small ones, its sides whole
/// pairs of blocks, so that the next level is exactly half. (What the interface is made of has no such levels, and what is seen in reflections is asked for
/// by the levels' numbers. After the owner's First Light port, 812bc9a.)
fn can_be_less(t: &sharp::Texture) -> bool {
    let block = t.format().is_some_and(|f| f.is_block());
    block && matches!(t.kind, Kind::D2 | Kind::D2Array) && t.last_mip >= 4 && t.width.max(t.height) >= 1024 && t.width.is_multiple_of(8) && t.height.is_multiple_of(8)
}
/// Frames a texture given back is kept for: lists recorded before may still name it.
const KEPT: u64 = 6;
/// Frames its number rests after that: pixels for a texture let go may still come, and must not find another one under its number.
const RESTS: u64 = 600;

/// The numbers of textures given back, each with a frame.
#[derive(Default)]
struct Numbers {
    /// Those whose texture is still kept, since when.
    kept: VecDeque<(u64, u32)>,
    /// Those whose texture is gone, since when: for new textures.
    rested: VecDeque<(u64, u32)>,
}
impl Numbers {
    fn give(&mut self, id: u32, now: u64) {
        self.kept.push_back((now, id));
    }
    /// Those whose texture may go now. They are nobody's until `gone` says that it has gone. (They stayed on offer meanwhile until 2026-12-23: a
    /// texture another thread made in that moment could get such a number and went with the old one. Found in the owner's SOTC port, d9a8986.)
    fn due(&mut self, now: u64) -> Vec<u32> {
        let n = self.kept.iter().take_while(|x| x.0 + KEPT <= now).count();
        self.kept.drain(..n).map(|x| x.1).collect()
    }
    fn gone(&mut self, ids: &[u32], now: u64) {
        self.rested.extend(ids.iter().map(|&i| (now, i)));
    }
    /// One for a new texture. None: a number nobody had yet.
    fn take(&mut self, now: u64) -> Option<u32> {
        let ready = self.rested.front().is_some_and(|x| x.0 + RESTS <= now);
        if ready { self.rested.pop_front().map(|x| x.1) } else { None }
    }
}

impl Textures {
    pub fn new(g: &'static Gpu) -> Textures {
        g.empty_slots(0, g.table_size());
        // (The first sixteen stay empty: a T# nobody gave a texture leads there, with whatever level it names first.)
        std::mem::forget(g.slots(16));
        Textures { g, all: RwLock::new(vec![None]), numbers: Mutex::default(), frame: AtomicU64::new(0), waiting: Mutex::default(), shown: (0..g.table_size()).map(|_| AtomicU64::new(0)).collect(), twinned: (0..g.table_size()).map(|_| AtomicU64::new(0)).collect(), reduced: AtomicBool::new(false) }
    }

    /// The texture with a number (0: none).
    #[inline]
    pub fn get(&self, id: u32) -> Option<Arc<Texture>> {
        self.all.read().get(id as usize)?.clone()
    }
    pub fn len(&self) -> usize {
        self.all.read().iter().flatten().count()
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    pub fn each(&self, mut f: impl FnMut(u32, &Arc<Texture>)) {
        for (i, t) in self.all.read().iter().enumerate() {
            if let Some(t) = t {
                f(i as u32, t);
            }
        }
    }

    /// All that isn't out of a file: targets, and what compute programs write.
    pub fn made(&self) -> Vec<Arc<Texture>> {
        self.all.read().iter().flatten().filter(|t| t.use_ != Use::File).cloned().collect()
    }

    fn keep(&self, t: Texture) -> u32 {
        let t = Some(Arc::new(t));
        let number = self.numbers.lock().take(self.frame.load(Relaxed));
        let mut all = self.all.write();
        match number {
            Some(i) => {
                all[i as usize] = t;
                i
            }
            None => {
                all.push(t);
                all.len() as u32 - 1
            }
        }
    }
    /// The game gave a texture back; lists of the last frames may still name it.
    pub fn drop(&self, id: u32) {
        if self.get(id).is_some() {
            self.numbers.lock().give(id, self.frame.load(Relaxed));
        }
    }
    /// A frame has ended: textures given back long enough ago go.
    pub fn frame(&self) {
        let now = self.frame.fetch_add(1, Relaxed) + 1;
        let due = self.numbers.lock().due(now);
        if due.is_empty() {
            return;
        }
        let old: Vec<_> = {
            let mut all = self.all.write();
            due.iter().map(|&i| all[i as usize].take()).collect()
        };
        // (Their entries in the card's table are free again once the card is done with them. They show nothing from now on, whoever has them next: `whose`.)
        for t in old.iter().flatten() {
            (t.slots.first..t.slots.first + t.slots.count).for_each(|i| self.shown[i as usize].store(0, Relaxed));
        }
        drop(old);
        self.numbers.lock().gone(&due, now);
    }

    /// A texture as its T# describes it, `layers` (faces counted) deep in memory; `whole`: with its largest level whatever the player chose. Returns its number;
    /// what belongs into the T#'s last word is `number_for`. `stencil`: a depth image with one beside its depths. (On the card it takes twice the room.)
    pub fn make(&self, name: &str, t: sharp::Texture, layers: u32, use_: Use, stencil: bool, beside: bool, whole: bool) -> Result<u32, String> {
        let format = if use_ == Use::Depth { if stencil { Format(20) } else { Format::D32F } } else { t.format().ok_or_else(|| format!("{name}: no format for {}/{}", t.data, t.number))? };
        let block = format.is_block();
        // (Targets and what programs write are looked at in other formats of the same family too.)
        let made = if use_ == Use::File || format.srgb_pair().is_none() && format.family() == format { format } else { format.family() };
        let mut u = usage::SAMPLED;
        if use_ == Use::Color {
            u |= usage::COLOR;
        }
        if use_ == Use::Depth {
            u |= usage::DEPTH;
        } else if use_ != Use::File && !block {
            u |= usage::STORAGE;
        }
        if u & (usage::COLOR | usage::DEPTH) != 0 && self.g.caps.loops && LOOPED.contains(&made.family()) {
            u |= usage::OWN;
        }
        let deep = t.kind == Kind::D3;
        let less = (!whole && use_ == Use::File && self.reduced.load(Relaxed) && can_be_less(&t)) as u32;
        let d = ImageDesc {
            kind: if deep { ImageKind::D3 } else { ImageKind::D2 },
            format: made,
            width: t.width >> less,
            height: t.height >> less,
            depth: if deep { t.depth } else { 1 },
            layers: if deep { 1 } else { layers.max(1) },
            mips: t.last_mip + 1 - less,
            samples: 1,
            usage: u,
            cube: t.kind == Kind::Cube,
        };
        let image = Arc::new(self.g.image(&d).map_err(|e| format!("{name}: {e}"))?);
        self.g.call(&image, name);
        let beside = if beside && use_ == Use::Depth { Some(Arc::new(self.g.image(&ImageDesc { format: Format(41), usage: usage::SAMPLED | usage::STORAGE, ..d })?)) } else { None };
        {
            let mut w = self.waiting.lock();
            w.new.push(image.clone());
            w.new.extend(beside.clone());
        }
        self.add(name, t, image, beside, use_, format, false, less)
    }

    /// Another look at a texture: its levels, layers, format, or a depth texture's stencil.
    pub fn view(&self, name: &str, of: u32, t: sharp::Texture) -> Result<u32, String> {
        let p = self.get(of).ok_or_else(|| format!("{name}: a view of a texture that isn't there"))?;
        let stencil = p.is_depth() && t.data == 1;
        let format = if p.is_depth() { p.format } else { t.format().ok_or_else(|| format!("{name}: no format for {}/{}", t.data, t.number))? };
        self.add(name, t, p.image.clone(), p.beside.clone(), p.use_, format, stencil, p.less)
    }

    #[allow(clippy::too_many_arguments)]
    fn add(&self, name: &str, t: sharp::Texture, image: Arc<Image>, beside: Option<Arc<Image>>, use_: Use, format: Format, stencil: bool, less: u32) -> Result<u32, String> {
        let (d, (first, layers), read) = Self::reads(&t, &image, use_);
        // (An entry for each of the game's levels: where one isn't there, the next smaller one stands in.)
        let slots = self.g.slots(d.mips + less)?;
        let (mut views, mut puts) = (Vec::new(), Vec::new());
        // (Levels above the first one shown may still come, as they are loaded: every level has its entry from the start.)
        let from = if use_ == Use::File { 0 } else { t.first_mip };
        let last_mip = t.last_mip.min(d.mips + less - 1);
        for mip in from..=last_mip {
            let (entry, mip, last_mip) = (slots.first + mip, mip.saturating_sub(less), last_mip - less);
            for &(kind, n) in &read {
                let v = ViewDesc { kind, format, mip, mips: last_mip + 1 - mip, layer: first, layers: n, stencil, swizzle: t.swizzle(), usage: usage::SAMPLED };
                puts.push((entry, views.len(), false));
                views.push(self.g.view(&image, &v)?);
            }
            let store = if d.usage & usage::STORAGE != 0 && !stencil { Some(&image) } else { beside.as_ref() };
            if let Some(i) = store {
                // (No card stores to sRGB: the same bytes without it.)
                let f = if i.desc.usage & usage::DEPTH == 0 && Arc::ptr_eq(i, &image) { format.srgb_pair().map_or(format, |p| p.0) } else { i.desc.format };
                let kinds: &[ViewKind] = if t.kind == Kind::D3 { &[ViewKind::D3] } else { &[ViewKind::D2, ViewKind::D2Array] };
                for &kind in kinds {
                    let n = if kind == ViewKind::D2Array { layers } else { 1 };
                    let v = ViewDesc { kind, format: f, mip, mips: 1, layer: first, layers: n, stencil: false, swizzle: IDENTITY, usage: usage::STORAGE };
                    puts.push((entry, views.len(), true));
                    views.push(self.g.view(i, &v)?);
                }
            }
        }
        let l: Vec<_> = puts.iter().map(|&(at, v, w)| (at, &views[v], w)).collect();
        self.g.put(&l);
        for i in slots.first..slots.first + slots.count {
            self.shown[i as usize].store(Arc::as_ptr(&image) as u64, Relaxed);
            self.twinned[i as usize].store(0, Relaxed);
        }
        Ok(self.keep(Texture { name: name.to_string(), image, beside, slots, _views: views, targets: Mutex::default(), twins: Default::default(), use_, t, format, less }))
    }

    /// Which image a T# with this number shows: the same for all that look at one image (and for what programs write in place of
    /// a depth image).
    #[inline]
    pub fn whose(&self, number: u32) -> u64 {
        self.shown.get(number as usize).map_or(0, |x| x.load(Relaxed))
    }

    /// The name of the texture a T# with this number shows.
    pub fn called(&self, number: u32) -> String {
        let mut name = format!("image {number:#x}");
        self.each(|_, t| {
            if (t.slots.first..t.slots.first + t.slots.count).contains(&number) {
                name = t.name.clone();
            }
        });
        name
    }

    /// Sees to it that the entry of a T# with this number has its twin: the same image, turned from display values into light
    /// before it is filtered (the console's samplers can ask for that).
    pub fn twin(&self, number: u32) {
        // (Told by the image shown, which costs no search, whether this was done.)
        let Some(done) = self.twinned.get(number as usize) else { return };
        let image = self.whose(number);
        if image == 0 || done.load(Relaxed) == image {
            return;
        }
        done.store(image, Relaxed);
        let Some((x, _)) = self.by_number(number) else { return };
        x.twins.get_or_init(|| {
            let (d, layers, read) = Self::reads(&x.t, &x.image, x.use_);
            let f = x.format.srgb_pair().filter(|_| !x.is_depth()).map_or(x.format, |p| p.1);
            let (mut views, mut puts) = (Vec::new(), Vec::new());
            let last_mip = x.t.last_mip.min(d.mips + x.less - 1);
            for mip in if x.use_ == Use::File { 0 } else { x.t.first_mip }..=last_mip {
                let (entry, mip, last_mip) = (x.slots.first + mip, mip.saturating_sub(x.less), last_mip - x.less);
                for &(kind, n) in &read {
                    let v = ViewDesc { kind, format: f, mip, mips: last_mip + 1 - mip, layer: layers.0, layers: n, stencil: false, swizzle: x.t.swizzle(), usage: usage::SAMPLED };
                    match self.g.view(&x.image, &v) {
                        Ok(v) => {
                            puts.push((entry, views.len()));
                            views.push(v);
                        }
                        Err(e) => gpu::say(2, &format!("{}, as light: {e}", x.name)),
                    }
                }
            }
            self.g.put_twins(&puts.iter().map(|&(at, v)| (at, &views[v])).collect::<Vec<_>>());
            views
        });
    }
    /// The first layer and how many a description shows, and the kinds of views it is read through.
    fn reads(t: &sharp::Texture, image: &Image, use_: Use) -> (ImageDesc, (u32, u32), Vec<(ViewKind, u32)>) {
        let d = image.desc;
        let (first, last) = (t.first_layer.min(d.layers - 1), t.last_layer.min(d.layers - 1));
        let layers = if t.kind == Kind::Cube { (last + 1 - first).max(6).min(d.layers) / 6 * 6 } else { last.max(first) + 1 - first };
        let read = match t.kind {
            Kind::D3 => vec![(ViewKind::D3, 1)],
            Kind::Cube if d.cube && layers >= 6 => vec![(ViewKind::Cube, 6), (ViewKind::CubeArray, layers)],
            _ if use_ == Use::File && layers == 1 => vec![(ViewKind::D2, 1)],
            _ => vec![(ViewKind::D2, 1), (ViewKind::D2Array, layers)],
        };
        (d, (first, layers), read)
    }

    /// Whether one of these numbers shows the image a texture has: it itself, or another made of the same image.
    pub fn shows(&self, t: &Arc<Texture>, numbers: &[u32]) -> bool {
        let has = |t: &Texture| numbers.iter().any(|n| n.wrapping_sub(t.slots.first) < t.slots.count);
        !numbers.is_empty() && (has(t) || self.all.read().iter().flatten().any(|o| o.use_ != Use::File && Arc::ptr_eq(&o.image, &t.image) && has(o)))
    }

    /// The texture a T# with this number shows, and which of its levels.
    pub fn by_number(&self, number: u32) -> Option<(Arc<Texture>, u32)> {
        let mut found = None;
        self.each(|_, t| {
            if (t.slots.first..t.slots.first + t.slots.count).contains(&number) {
                found = Some((t.clone(), number - t.slots.first));
            }
        });
        found
    }

    /// What goes into the last word of a texture's T#: programs add the first level the T# names.
    pub fn number_for(&self, id: u32) -> u32 {
        self.get(id).map_or(0, |t| t.slots.first)
    }

    /// Sends levels of a texture to the card. `surface`: where the texture's largest level would begin in the console's
    /// layout (the levels asked for must be there).
    ///
    /// # Safety
    /// The memory of those levels is readable.
    pub unsafe fn upload(&self, id: u32, surface: *const u8, levels: std::ops::RangeInclusive<u32>) -> Result<u64, String> {
        let x = self.get(id).ok_or("pixels for a texture that isn't there")?;
        let l = levels_of(&x.t);
        let mut parts = Vec::new();
        for mip in levels {
            let Some(m) = l.get(mip as usize) else { continue };
            for k in 0..slices_of(&x.t, mip) {
                // SAFETY: the caller's word.
                parts.push((mip, k, unsafe { surface.add((m.offset + m.slice_bytes * k as u64) as usize) }));
            }
        }
        // SAFETY: the caller's word.
        unsafe { self.upload_slices(id, &parts) }
    }
    /// The same for single slices: level, layer (of a deep texture: how deep) and where its pixels begin.
    ///
    /// # Safety
    /// The memory of those slices is readable.
    pub unsafe fn upload_slices(&self, id: u32, parts: &[(u32, u32, *const u8)]) -> Result<u64, String> {
        let x = self.get(id).ok_or("pixels for a texture that isn't there")?;
        let (t, d) = (&x.t, x.image.desc);
        let bytes = sharp::texel(t.data).0;
        let deep = d.kind == ImageKind::D3;
        let l = levels_of(t);
        let parts: Vec<_> = parts.iter().filter(|p| p.0 >= x.less).copied().collect();
        let (mut places, mut size) = (Vec::with_capacity(parts.len()), 0u64);
        for (mip, layer, _) in &parts {
            let m = l.get(*mip as usize).ok_or("a level that isn't there")?;
            if *layer >= if deep { (d.depth >> mip).max(1) } else { d.layers } {
                return Err(format!("{}: slice {layer} of level {mip} isn't there: {d:?}", x.name));
            }
            places.push(size);
            size = (size + (m.width * m.height * bytes) as u64).next_multiple_of(16);
        }
        if size == 0 {
            return Ok(0);
        }
        let b = Arc::new(self.g.staging_buffer(size)?);
        // SAFETY: the buffer is new and mapped; the source by the caller's word.
        let out = unsafe { std::slice::from_raw_parts_mut(b.ptr(), size as usize) };
        let mut copies = Vec::with_capacity(parts.len());
        for (&(mip, layer, from), &at) in parts.iter().zip(&places) {
            let m = &l[mip as usize];
            let src = unsafe { std::slice::from_raw_parts(from, m.slice_bytes as usize) };
            let dst = &mut out[at as usize..at as usize + (m.width * m.height * bytes) as usize];
            tiling::detile_slice(src, dst, m.width, m.height, m.pitch, m.pheight, bytes * 8, m.mode);
            if let Some(bits) = sharp::biased(t.data, t.number) {
                for (b, x) in dst.iter_mut().zip(bits.to_le_bytes().into_iter().cycle()) {
                    *b ^= x;
                }
            }
            let px = [(t.width >> mip).max(1), (t.height >> mip).max(1), 1];
            let (layer, z) = if deep { (0, layer) } else { (layer, 0) };
            copies.push(Copy { image: x.image.clone(), region: Region { mip: mip - x.less, layer, layers: 1, offset: [0, 0, z as i32], size: px }, from: b.clone(), at });
        }
        self.waiting.lock().copies.extend(copies);
        Ok(size)
    }

    /// Copies all of a texture into a layer (or cube) of another, before the next lists.
    pub fn copy_into_layer(&self, to: u32, layer: u32, from: u32) {
        if let (Some(a), Some(b)) = (self.get(to), self.get(from)) {
            self.waiting.lock().layers.push((a, layer, b));
        }
    }

    pub(crate) fn take_work(&self) -> Waiting {
        std::mem::take(&mut *self.waiting.lock())
    }
    /// Taken, but not recorded: in front of what waits by now.
    pub(crate) fn once_more(&self, mut l: Waiting) {
        let mut w = self.waiting.lock();
        l.new.append(&mut w.new);
        l.copies.append(&mut w.copies);
        l.layers.append(&mut w.layers);
        *w = l;
    }
    /// Records it: new images made ready, pixels copied.
    pub(crate) fn work(&self, c: &mut Commands, w: &Waiting) {
        if w.is_empty() {
            return;
        }
        let Waiting { new: images, copies, layers } = w;
        // (Textures written anew may still be read by the lists before.)
        c.buffers(gpu::Access::All, gpu::Access::CopyTo);
        for i in images {
            c.image(i, gpu::Access::Nothing, gpu::Access::CopyTo);
        }
        c.barriers();
        for i in images {
            // (What isn't drawn or loaded yet is black, not what lay there before.)
            let d = i.desc;
            if d.usage & usage::DEPTH != 0 {
                for mip in 0..d.mips {
                    c.clear_depth(i, mip, 0, d.layers, Some(0.0), Some(0));
                }
            } else if d.format.class() != FormatClass::Block {
                for mip in 0..d.mips {
                    c.clear_image(i, mip, 0, d.layers, [0.0; 4], false);
                }
            }
        }
        if !images.is_empty() && !copies.is_empty() {
            c.buffers(gpu::Access::CopyTo, gpu::Access::CopyTo);
            c.barriers();
        }
        for x in copies {
            c.copy_to_image(&x.from, x.at, 0, 0, &x.image, &x.region, false);
        }
        for (to, layer, from) in layers {
            c.buffers(gpu::Access::CopyTo, gpu::Access::CopyFrom);
            c.buffers(gpu::Access::CopyTo, gpu::Access::CopyTo);
            c.barriers();
            crate::context::copy_levels(c, to, *layer, from);
        }
        c.buffers(gpu::Access::CopyTo, gpu::Access::All);
        for i in images.iter().filter(|i| i.apart()) {
            c.image(i, gpu::Access::CopyTo, gpu::Access::All);
        }
    }

    /// A draw reads what it draws to, and the image wasn't made for that: told once for each format, so that it gets into `LOOPED`.
    #[cold]
    pub fn found_looped(&self, t: &Texture, by: &str) {
        static FOUND: Mutex<Vec<Format>> = Mutex::new(Vec::new());
        let mut l = FOUND.lock();
        if !l.contains(&t.format.family()) {
            l.push(t.format.family());
            gpu::say(1, &format!("targets of the format {:?} are read by their own passes ({}, by {by})", t.format, t.name));
        }
    }

    /// A program is about to read what this number shows: told, a few times, if that is no picture (any more). It would read nothing there, or whatever picture gets
    /// the number next. (The first sixteen are nobody's on purpose.)
    pub fn known(&self, number: u32, by: &str) {
        if number < 16 || number == shaders::ANY || self.whose(number) != 0 {
            return;
        }
        static TOLD: Mutex<Vec<String>> = Mutex::new(Vec::new());
        let mut l = TOLD.lock();
        if l.len() < 20 && !l.iter().any(|x| x == by) {
            l.push(by.to_string());
            gpu::say(1, &format!("FAULT: {by} reads number {number}, which is no picture's"));
        }
    }

    /// The image a T# with this number shows, if a program that writes to it has to take it out of a layout of its own first (`Image::apart`).
    pub fn apart(&self, number: u32) -> Option<Arc<Image>> {
        if self.g.caps.one_layout || !self.g.caps.loops {
            return None;
        }
        self.by_number(number).map(|x| x.0.image.clone()).filter(|i| i.apart())
    }

    /// What programs wrote beside a depth texture becomes its depth (and the other way round with `back`).
    pub fn settle_depth(&self, c: &mut Commands, x: &Texture, back: bool) -> Result<(), String> {
        let Some(b) = &x.beside else { return Ok(()) };
        let d = x.image.desc;
        let size = (d.width * d.height * 4) as u64 * d.layers as u64;
        let between = self.g.buffer(size)?;
        let r = Region { mip: 0, layer: 0, layers: d.layers, offset: [0; 3], size: [d.width, d.height, 1] };
        let (from, to) = if back { (&x.image, b) } else { (b, &x.image) };
        c.buffers(gpu::Access::All, gpu::Access::CopyFrom);
        c.barriers();
        c.copy_from_image(from, &r, &between, 0, false);
        c.buffers(gpu::Access::CopyTo, gpu::Access::CopyFrom);
        c.barriers();
        c.copy_to_image(&between, 0, 0, 0, to, &r, false);
        c.buffers(gpu::Access::CopyTo, gpu::Access::All);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Only what is on surfaces does without its largest level.
    #[test]
    fn what_can_be_less() {
        let t = |w: u32, h: u32, last_mip: u32, data: u8, kind| sharp::Texture { width: w, height: h, last_mip, data, kind, ..sharp::Texture::read(&[0; 8]) };
        let bc7 = 41;
        assert!(can_be_less(&t(2048, 1024, 11, bc7, Kind::D2)) && can_be_less(&t(1024, 1024, 10, bc7, Kind::D2Array)));
        for x in [t(512, 512, 9, bc7, Kind::D2), t(2048, 2048, 0, bc7, Kind::D2), t(1024, 1024, 10, bc7, Kind::Cube), t(1024, 1024, 10, 10, Kind::D2), t(1024, 1028, 10, bc7, Kind::D2)] {
            assert!(!can_be_less(&x), "{x:?}");
        }
    }

    /// A number is offered again only when its texture has gone and it has rested, and never to two.
    #[test]
    fn numbers_come_back_late() {
        let mut n = Numbers::default();
        n.give(7, 10);
        n.give(8, 11);
        assert_eq!(n.due(10 + KEPT - 1), [] as [u32; 0]);
        let due = n.due(10 + KEPT);
        assert_eq!(due, [7]);
        // (Between being due and being gone: nobody's.)
        assert_eq!(n.take(10 + KEPT + 10 * RESTS), None);
        assert_eq!(n.due(10 + KEPT), [] as [u32; 0]);
        n.gone(&due, 14);
        assert_eq!(n.take(14 + RESTS - 1), None);
        assert_eq!(n.take(14 + RESTS), Some(7));
        assert_eq!(n.take(14 + RESTS), None);
        assert_eq!(n.due(100), [8]);
    }
}
