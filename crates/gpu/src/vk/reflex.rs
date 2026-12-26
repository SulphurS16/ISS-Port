//! NVIDIA's Reflex (`VK_NV_low_latency2`): the driver says when a frame is to begin, so late that its pictures don't stand in line, and is told where each frame is. Its calls are the
//! swapchain's, so they go through whoever holds that (`Swapchain`): the driver takes one call on a swapchain at a time.
//!
//! (From the owner's Bloodborne port, `crates/gpu/src/vk/latency.rs`.)

use super::{Gpu, err};
use crate::Swapchain;
use ash::vk;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::Duration;

/// Where a frame is. (Told by the number its picture is presented with.)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    /// The game begins it, and reads the controls.
    Begin,
    Input,
    /// The game has handed it over.
    Ended,
    /// Its last commands go to the card, and have gone.
    SubmitBegin,
    SubmitEnd,
    /// Its picture is handed to the window, and was.
    PresentBegin,
    PresentEnd,
}
/// The device's part: the functions, and the count the driver moves on when a frame is to begin.
pub(crate) struct Reflex {
    of: ash::nv::low_latency2::Device,
    count: Mutex<Option<vk::Semaphore>>,
    asked: AtomicU64,
}
impl Reflex {
    pub(crate) fn new(of: ash::nv::low_latency2::Device) -> Reflex {
        Reflex { of, count: Mutex::new(None), asked: AtomicU64::new(0) }
    }
}

impl Swapchain {
    /// Whether the driver says when frames begin, and whether it keeps the card's clock up for that; for this swapchain and those made after it.
    pub fn reflex(&mut self, mode: Option<bool>) {
        self.reflex = mode;
        self.reflex_again();
    }
    pub(crate) fn reflex_again(&self) {
        let Some(r) = self.reflexes() else { return };
        let info = vk::LatencySleepModeInfoNV::default().low_latency_mode(self.reflex.is_some()).low_latency_boost(self.reflex == Some(true));
        // SAFETY: a swapchain made for it.
        if let Err(e) = unsafe { r.of.set_latency_sleep_mode(self.raw, Some(&info)) } {
            crate::gpu_log!(1, "Reflex's mode isn't taken: {e}");
        }
    }
    fn reflexes(&self) -> Option<&'static Reflex> {
        self.gpu.reflex.as_ref().filter(|_| self.raw != vk::SwapchainKHR::null())
    }
    /// The next frame is to begin: the driver counts on once it may. What to wait for (`Gpu::reflex_waits`), with the swapchain free again. None: it doesn't say.
    pub fn reflex_asks(&self) -> Option<u64> {
        let r = self.reflexes()?;
        let mut count = r.count.lock().unwrap();
        let semaphore = match *count {
            Some(s) => s,
            None => {
                let mut kind = vk::SemaphoreTypeCreateInfo::default().semaphore_type(vk::SemaphoreType::TIMELINE);
                // SAFETY: a new semaphore of our own.
                let s = err("Reflex's count", unsafe { self.gpu.dev.create_semaphore(&vk::SemaphoreCreateInfo::default().push_next(&mut kind), None) });
                *count.insert(s.inspect_err(|e| crate::say(2, e)).ok()?)
            }
        };
        let n = r.asked.fetch_add(1, Relaxed) + 1;
        // SAFETY: a swapchain made for it; the count is ours and only goes on.
        unsafe { r.of.latency_sleep(self.raw, &vk::LatencySleepInfoNV::default().signal_semaphore(semaphore).value(n)) }.ok()?;
        Some(n)
    }
    /// Tells the driver where a frame is: `number`, the one its picture is presented with.
    pub fn reflex_mark(&self, number: u64, at: Mark) {
        let Some(r) = self.reflexes() else { return };
        use vk::LatencyMarkerNV as M;
        let marker = match at {
            Mark::Begin => M::SIMULATION_START,
            Mark::Input => M::INPUT_SAMPLE,
            Mark::Ended => M::SIMULATION_END,
            Mark::SubmitBegin => M::RENDERSUBMIT_START,
            Mark::SubmitEnd => M::RENDERSUBMIT_END,
            Mark::PresentBegin => M::PRESENT_START,
            Mark::PresentEnd => M::PRESENT_END,
        };
        // SAFETY: a swapchain made for it.
        unsafe { r.of.set_latency_marker(self.raw, &vk::SetLatencyMarkerInfoNV::default().present_id(number).marker(marker)) };
    }
}
impl Gpu {
    /// Until the driver says that the frame asked for may begin, so long at most. False: it didn't say.
    pub fn reflex_waits(&self, n: u64, most: Duration) -> bool {
        let Some(s) = self.reflex.as_ref().and_then(|r| *r.count.lock().unwrap()) else { return false };
        // SAFETY: our own semaphore.
        unsafe { self.dev.wait_semaphores(&vk::SemaphoreWaitInfo::default().semaphores(&[s]).values(&[n]), most.as_nanos() as u64) }.is_ok()
    }
}
