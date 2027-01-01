//! Smoke's large squares worked out by blocks of points (`nearer.rs`), but where an outline runs through such a block.
//!
//! Smoke fades out towards what stands in it or behind it, and how far that is differs from one side of an outline to the other. Worked out once for both, the edges of Delsin's head and of every splinter in front of a
//! burning car went up and down in steps of two points, by up to 200 of 255 beside fire (2027-01-01). So in front of the draw a small step looks for outlines in the scene's depths and writes down for each tile of 8 or 16
//! points, as the card has them, whether blocks may be used in it (`programs/outlines.comp`), and of that and what a square says of itself the card takes the smaller. Where an outline is everything goes point by point, as
//! before, and elsewhere the picture is the same within what the card makes of a picture many times enlarged.
//!
//! *Tried and left out*: two rounds of the same draw, one by blocks and one along the outlines, parted by a picture of depths of their own. Exact to the block, but the second round took the card as long to throw away as the
//! first one had saved.
//!
//! It costs a look at every point of the picture and a pass of its own, so it is done only where smoke costs more than that: by the time the draw took in the last frames (`Costs`).

use crate::Core;
use crate::textures::Texture;
use gpu::{Access, Commands, Filter, Format, Image, ImageDesc, ImageKind, Pipeline, SamplerDesc, Slots, View, ViewDesc, ViewKind, Wrap, usage};
use parking_lot::Mutex;
use std::sync::{Arc, OnceLock};

/// An image with a number for each tile of a picture of that size.
pub(crate) struct Rates {
    size: (u32, u32),
    image: Arc<Image>,
    pub(crate) view: View,
    _store: View,
    slots: Slots,
}
#[derive(Default)]
pub struct Blocks {
    held: Mutex<Option<Arc<Rates>>>,
    step: OnceLock<Option<Pipeline>>,
    plain: OnceLock<u32>,
    /// What smoke was last drawn with point by point: the pipeline for blocks is made after it.
    pub(crate) last: Mutex<Option<crate::programs::Key>>,
}

impl Blocks {
    /// Made at the start, where squares can be worked out by blocks: no frame waits for it.
    pub fn prepare(&self, core: &'static Core) -> Option<&Pipeline> {
        let make = || {
            let words: Vec<u32> = include_bytes!("../programs/outlines.spv").as_chunks::<4>().0.iter().map(|b| u32::from_le_bytes(*b)).collect();
            core.g.module(&words).and_then(|m| core.g.compute(&m, 0))
        };
        self.step.get_or_init(|| make().map_err(|e| gpu::say(2, &format!("outlines for smoke: {e}"))).ok()).as_ref()
    }
    /// The image for a scene's depths. None: it can't be had.
    pub(crate) fn rates(&self, core: &'static Core, scene: &Texture) -> Option<Arc<Rates>> {
        let d = scene.image.desc;
        let mut held = self.held.lock();
        if let Some(r) = held.as_ref().filter(|r| r.size == (d.width, d.height)) {
            return Some(r.clone());
        }
        let make = || -> Result<Rates, String> {
            // (One number of eight bits.)
            let format = Format(62);
            let tile = core.g.caps.coarse;
            let use_ = usage::STORAGE | usage::RATE;
            // (A step takes 16 x 16 points at a time, so there may be a tile more than the picture has.)
            let i = core.g.image(&ImageDesc { kind: ImageKind::D2, format, width: d.width.next_multiple_of(16) / tile, height: d.height.next_multiple_of(16) / tile, depth: 1, layers: 1, mips: 1, samples: 1, usage: use_, cube: false })?;
            core.g.call(&i, "how finely smoke is worked out");
            let view = |usage| core.g.view(&i, &ViewDesc { kind: ViewKind::D2, format, mip: 0, mips: 1, layer: 0, layers: 1, stencil: false, swizzle: gpu::IDENTITY, usage });
            let (view, store, slots) = (view(usage::RATE)?, view(usage::STORAGE)?, core.g.slots(1)?);
            core.g.put(&[(slots.first, &store, true)]);
            Ok(Rates { size: (d.width, d.height), image: Arc::new(i), view, _store: store, slots })
        };
        *held = make().map(Arc::new).map_err(|e| gpu::say(2, &format!("outlines for smoke: {e}"))).ok();
        held.clone()
    }
    /// Looks for outlines, outside any pass. `way`: the two numbers that lead from a depth to a distance.
    pub(crate) fn look(&self, core: &'static Core, c: &mut Commands, scene: &Texture, to: &Rates, way: [u32; 2]) {
        let Some(p) = self.prepare(core) else { return };
        let plain = *self.plain.get_or_init(|| {
            let s = SamplerDesc { min: Filter::Nearest, mag: Filter::Nearest, mip: Filter::Nearest, wrap: [Wrap::Clamp; 3], anisotropy: 1, compare: None, bias: 0, min_lod: 0, max_lod: 0, border: [0; 4] };
            core.g.sampler(&s).unwrap_or(0)
        });
        // (What was in it doesn't matter: every tile is written. The pass that read it last is waited for.)
        c.image(&to.image, Access::Nothing, Access::Storage);
        c.buffers(Access::Rate, Access::Storage);
        c.buffers(Access::Depth, Access::Read);
        c.barriers();
        let per = [1.0 / to.size.0 as f32, 1.0 / to.size.1 as f32].map(f32::to_bits);
        let tile = core.g.caps.coarse;
        c.compute(p, &[scene.slots.first, plain, to.slots.first, tile, way[0], way[1], per[0], per[1], crate::nearer::TWO_BY_TWO], to.size.0.div_ceil(16), to.size.1.div_ceil(16), 1);
        c.buffers(Access::Storage, Access::Rate);
        c.buffers(Access::Read, Access::Depth);
    }
}
