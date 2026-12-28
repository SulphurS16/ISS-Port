//! The finished picture made crisper, before the interface is drawn over it: how much is the player's choice (`graphics.sharpening`). It is a step of the
//! port's own behind the engine's last pass on the scene, in pictures between frames as well (`between`, `Step::Crisp`).
//!
//! (After the owner's First Light port, `crates/upscale/src/sharpen.rs`.)

use super::calls::rd;
use super::resolve::{LAY, Ours};
use super::{core, pictures};
use gnm::gpu::{Access, Submission};
use gnm::own::Own;
use gnm::textures::Texture;
use std::sync::{Arc, Mutex};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

pub(super) static CRISP: Own = Own::new("the picture made crisper", include_bytes!("../../programs/crisp.spv"));
/// In hundredths.
static BY: AtomicU32 = AtomicU32::new(0);
pub fn set(hundredths: u32) {
    BY.store(hundredths.min(100), Relaxed);
}
pub fn on() -> bool {
    BY.load(Relaxed) > 0
}
/// The picture on its way.
static OURS: Mutex<Option<Ours>> = Mutex::new(None);

/// The picture of the frame at hand that is made crisper, where one is.
pub fn picture() -> Option<Arc<Texture>> {
    if !on() {
        return None;
    }
    // SAFETY: the engine's description of the picture the interface is drawn on, as it is behind the scene.
    let w: [u32; 16] = unsafe { rd(host::at(super::size::PICTURE) + super::size::COLOR) };
    pictures::color(&w).map(|t| t.0)
}
/// The commands for it, behind everything that belongs to the scene.
pub fn commands(picture: &Arc<Texture>) -> Result<Option<Submission>, String> {
    let by = BY.load(Relaxed);
    if by == 0 {
        return Ok(None);
    }
    let d = picture.image.desc;
    let mut o = OURS.lock().unwrap();
    let new = o.as_ref().is_none_or(|o| (o.image.desc.width, o.image.desc.height) != (d.width, d.height));
    if new {
        *o = Some(Ours::new(d.format, (d.width, d.height))?);
    }
    let (Some(ours), Some(crisp), Some(lay)) = (o.as_ref(), CRISP.pipeline(core().g), LAY.pipeline(core().g)) else { return Err("the port's own programs aren't there".into()) };
    let groups = [d.width.div_ceil(8), d.height.div_ceil(8)];
    let mut k = core().g.commands()?;
    k.buffers(Access::All, Access::All);
    if new {
        k.image(&ours.image, Access::Nothing, Access::Storage);
    }
    k.barriers();
    k.compute(crisp, &[d.width, d.height, picture.slots.first, ours.slots.first, (by as f32 / 100.0).to_bits()], groups[0], groups[1], 1);
    k.buffers(Access::Storage, Access::All);
    k.barriers();
    k.writing(&[&picture.image], |k| k.compute(lay, &[d.width, d.height, ours.slots.first, picture.slots.first], groups[0], groups[1], 1));
    k.buffers(Access::Storage, Access::All);
    Ok(Some(k.finish()))
}
