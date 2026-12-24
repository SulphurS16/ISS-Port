//! The first start: what suits the device (`config::first`) goes by what is asked for here. (From the owner's First Light port, `crates/ifl/src/first.rs`.)

pub use config::first::{Device, choose, said};

/// A device, by what its graphics card says of itself, for a picture of this size.
pub fn of(c: &gnm::gpu::Caps, picture: [u32; 2]) -> Device {
    let upscaler = [("dlss", upscale::Method::Dlss), ("fsr", upscale::Method::Fsr), ("xess", upscale::Method::Xess)].into_iter().find(|m| upscale::available(m.1).is_ok()).map(|m| m.0);
    Device { card: c.name.clone(), discrete: c.discrete, video: c.video_memory >> 20, memory: sys::memory::installed() >> 20, threads: std::thread::available_parallelism().map_or(4, |n| n.get()), picture, upscaler }
}
