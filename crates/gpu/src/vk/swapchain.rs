//! Presenting in a window.
//!
//! The window's images are asked for ahead, with a fence that is looked at and never waited for (`Swapchain::take`): no queue of the device
//! ever waits for the window. (On 2026-12-23 one did, by a semaphore: when the display took no more pictures from a hidden window, every frame
//! behind that wait stood still, and the port gave the card up for lost.) Handing a picture over (`Swapchain::present`) may keep its
//! caller until the display has room. (From the owner's First Light port, `crates/gpu/src/vk/swapchain.rs`, there after their Demon's Souls port.)
//!
//! Intel's driver never signals that fence, or never names an image to somebody who doesn't wait: on the Arc graphics of a Core Ultra 9 185H (101.9261) none of 123 windows' images in a row ever became free, and
//! the screen of a player of the owner's Shadow of the Colossus port stayed black (2026-12-30; the way out is that port's, d873ed6, as First Light has it). There, and wherever not one image came the first way,
//! the card itself waits for them (`Asks::Card`), as in most programs: the piece of work that puts the picture into the window waits for a semaphore, and nothing else does.

use super::resources::{Image, View};
use super::{Gpu, err};
use crate::{Format, IDENTITY, ImageDesc, ImageKind, ViewDesc, ViewKind, gpu_log, usage};
use ash::vk::{self, Handle};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Present {
    /// Wait for the display's refresh.
    Wait,
    /// The newest frame at each refresh.
    Newest,
    /// At once.
    Immediate,
}

/// Who waits until the window has given an image back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Asks {
    /// The processor, by a fence it looks at before anything is drawn there.
    Looks,
    /// The card, by a semaphore.
    Card,
}
/// An image of the window's to draw on.
#[derive(Clone, Copy)]
pub struct Taken {
    pub index: usize,
    /// What the work that draws on it has to wait for first (then told: `Swapchain::waits`).
    pub wait: Option<vk::Semaphore>,
}

pub struct Surface {
    raw: vk::SurfaceKHR,
}
unsafe impl Send for Surface {}

pub struct Swapchain {
    pub(super) gpu: &'static Gpu,
    surface: Surface,
    pub(super) raw: vk::SwapchainKHR,
    /// Whether the driver says when frames begin (`reflex`), and keeps the card's clock up.
    pub(super) reflex: Option<bool>,
    pub images: Vec<Image>,
    /// Each to draw to.
    pub views: Vec<View>,
    /// The window takes HDR pictures: HDR10's curve, or (true) linear light.
    pub hdr: Option<bool>,
    /// By image: signalled by the work that draws it, waited for by its present.
    ready: Vec<vk::Semaphore>,
    /// Signalled once the window gave back the image `asked` names.
    given: vk::Fence,
    asked: Option<usize>,
    asks: Asks,
    /// The semaphores of `Asks::Card`: those nobody uses, those a submission waits for (with its number), all of them.
    spare: Vec<vk::Semaphore>,
    waited: Vec<(u64, vk::Semaphore)>,
    all: Vec<vk::Semaphore>,
    /// The window has given an image before.
    given_any: bool,
    /// Counted at every change: images of an earlier one can't be presented.
    pub version: u64,
    pub width: u32,
    pub height: u32,
    pub mode: Present,
    /// Images beyond the usual number (for pictures between frames, which wait for their moment).
    pub more: u32,
}

impl Gpu {
    /// The instance, for whatever makes surfaces of windows.
    pub fn instance(&self) -> u64 {
        self.instance.handle().as_raw()
    }
    /// A window's surface, made elsewhere for this instance (alive as long as the program).
    pub fn surface(&self, raw: u64) -> Result<Surface, String> {
        let raw = vk::SurfaceKHR::from_raw(raw);
        // SAFETY: plain query.
        if !unsafe { self.surface.get_physical_device_surface_support(self.pdev, self.family, raw) }.unwrap_or(false) {
            return Err("the device can't present in this window".into());
        }
        Ok(Surface { raw })
    }

    pub fn swapchain(&'static self, surface: Surface, size: (u32, u32), mode: Present, hdr: bool) -> Result<Swapchain, String> {
        // SAFETY: a plain fence.
        let given = err("fence", unsafe { self.dev.create_fence(&Default::default(), None) })?;
        // (`GPU_WINDOW=card` or `looks`: one way or the other, to try it.)
        let asks = match std::env::var("GPU_WINDOW").as_deref() {
            Ok("card") => Asks::Card,
            Ok("looks") => Asks::Looks,
            _ if self.caps.window_by_card => Asks::Card,
            _ => Asks::Looks,
        };
        let mut s = Swapchain { gpu: self, surface, raw: vk::SwapchainKHR::null(), reflex: None, images: vec![], views: vec![], hdr: None, ready: vec![], given, asked: None, asks, spare: vec![], waited: vec![], all: vec![], given_any: false, version: 0, width: 0, height: 0, mode, more: 0 };
        s.resize(size, mode, hdr)?;
        Ok(s)
    }
}

impl Swapchain {
    /// Another surface for the same window, after the driver has lost this one. (`resize` makes its images. From the owner's First Light port, 34255c2.)
    pub fn resurface(&mut self, new: Surface) {
        self.quiet();
        self.let_go();
        // SAFETY: nothing uses either any more; the surface was made for this device's instance and is nobody else's.
        unsafe {
            if self.raw != vk::SwapchainKHR::null() {
                self.gpu.swap.destroy_swapchain(std::mem::take(&mut self.raw), None);
            }
            self.gpu.surface.destroy_surface(self.surface.raw, None);
        }
        self.surface = new;
        self.version += 1;
        (self.width, self.height) = (0, 0);
    }
    /// Everything submitted and handed over so far is through: what the window's images were used for is over.
    fn quiet(&mut self) {
        let g = self.gpu;
        if self.asked.take().is_some() {
            // SAFETY: the swapchain's own fence, asked for with that image. (Never given back: a fence of its own from here on.)
            unsafe {
                if g.dev.wait_for_fences(&[self.given], true, 1_000_000_000).is_err() {
                    if let Ok(f) = g.dev.create_fence(&Default::default(), None) {
                        self.given = f;
                    }
                } else {
                    let _ = g.dev.reset_fences(&[self.given]);
                }
            }
        }
        g.wait(g.next_submission() - 1);
        // (Presents are over once an empty submission behind them on their queue is: on the display's, and on the one that draws (`present`, `behind`).)
        for beside in [true, false].into_iter().filter(|b| *b || g.shows_beside()) {
            // SAFETY: the queue is held where it is used, the fence is this function's own.
            unsafe {
                let Ok(f) = g.dev.create_fence(&Default::default(), None) else { return };
                let empty = |q| g.dev.queue_submit(q, &[], f).is_ok();
                if if beside { g.with_shows(empty) } else { g.with_queue(empty) } {
                    let _ = g.dev.wait_for_fences(&[f], true, 5_000_000_000);
                }
                g.dev.destroy_fence(f, None);
            }
        }
    }
    /// The images and what goes with them go, `quiet` by now.
    fn let_go(&mut self) {
        self.views.clear();
        for i in self.images.drain(..) {
            std::mem::forget(i); // (the swapchain's own)
        }
        (self.spare.clear(), self.waited.clear());
        // SAFETY: nothing uses them any more.
        unsafe { self.ready.drain(..).chain(self.all.drain(..)).for_each(|s| self.gpu.dev.destroy_semaphore(s, None)) };
    }

    /// Whether the display takes HDR10 pictures now: it may be switched while the program runs.
    pub fn offers_hdr10(&self) -> bool {
        // SAFETY: asks alone.
        let l = unsafe { self.gpu.surface.get_physical_device_surface_formats(self.gpu.pdev, self.surface.raw) }.unwrap_or_default();
        l.iter().any(|f| f.format == vk::Format::A2B10G10R10_UNORM_PACK32 && f.color_space == vk::ColorSpaceKHR::HDR10_ST2084_EXT)
    }
    /// Made again for a new size or mode; `hdr`: for HDR pictures if the display is set to them. Ok(false): nothing to present on
    /// now (minimized).
    pub fn resize(&mut self, size: (u32, u32), mode: Present, hdr: bool) -> Result<bool, String> {
        let g = self.gpu;
        // SAFETY: the old swapchain goes once nothing uses it.
        unsafe {
            let caps = err("surface capabilities", g.surface.get_physical_device_surface_capabilities(g.pdev, self.surface.raw))?;
            let e = if caps.current_extent.width != u32::MAX { caps.current_extent } else { vk::Extent2D { width: size.0, height: size.1 } };
            if e.width == 0 || e.height == 0 {
                return Ok(false);
            }
            let formats = err("surface formats", g.surface.get_physical_device_surface_formats(g.pdev, self.surface.raw))?;
            let wide = [(vk::Format::A2B10G10R10_UNORM_PACK32, vk::ColorSpaceKHR::HDR10_ST2084_EXT, false), (vk::Format::R16G16B16A16_SFLOAT, vk::ColorSpaceKHR::EXTENDED_SRGB_LINEAR_EXT, true)];
            let wide = if hdr { wide.iter().find_map(|w| formats.iter().find(|f| f.format == w.0 && f.color_space == w.1).map(|f| (f, w.2))) } else { None };
            let plain = |f: &&vk::SurfaceFormatKHR| f.color_space == vk::ColorSpaceKHR::SRGB_NONLINEAR;
            let f = wide.map(|w| w.0).or(formats.iter().filter(plain).find(|f| f.format == vk::Format::B8G8R8A8_UNORM)).or(formats.iter().filter(plain).find(|f| f.format == vk::Format::R8G8B8A8_UNORM)).or(formats.first()).ok_or("the window has no format")?;
            let modes = g.surface.get_physical_device_surface_present_modes(g.pdev, self.surface.raw).unwrap_or_default();
            let want = match mode {
                // (A pretended display takes its pictures by itself, whatever the real one does: `screen::PRETENDS`.)
                Present::Wait if std::env::var_os("ISS_PRETENDS").is_some() => vk::PresentModeKHR::MAILBOX,
                Present::Wait => vk::PresentModeKHR::FIFO,
                Present::Newest => vk::PresentModeKHR::MAILBOX,
                Present::Immediate => vk::PresentModeKHR::IMMEDIATE,
            };
            let pm = if modes.contains(&want) { want } else { vk::PresentModeKHR::FIFO };
            // (One on the screen, one the system holds for the next refresh, one being drawn, and one more: a window that Windows puts together with
            // others keeps its images for more than a refresh. With three, frames that took 9.8 ms came every 13.3 on a 165 Hz display.)
            let n = ((caps.min_image_count + 2).max(4) + self.more).min(if caps.max_image_count == 0 { u32::MAX } else { caps.max_image_count });
            let info = vk::SwapchainCreateInfoKHR::default()
                .surface(self.surface.raw)
                .min_image_count(n)
                .image_format(f.format)
                .image_color_space(f.color_space)
                .image_extent(e)
                .image_array_layers(1)
                .image_usage(vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::TRANSFER_DST)
                .pre_transform(caps.current_transform)
                .composite_alpha(if caps.supported_composite_alpha.contains(vk::CompositeAlphaFlagsKHR::OPAQUE) { vk::CompositeAlphaFlagsKHR::OPAQUE } else { vk::CompositeAlphaFlagsKHR::INHERIT })
                .present_mode(pm)
                .clipped(false)
                .old_swapchain(self.raw);
            let mut late = vk::SwapchainLatencyCreateInfoNV::default().latency_mode_enable(true);
            let info = if g.caps.reflex { info.push_next(&mut late) } else { info };
            self.quiet();
            let made = err("swapchain", g.swap.create_swapchain(&info, None));
            // (Retired by the attempt, whether it came to anything or not.)
            self.let_go();
            if self.raw != vk::SwapchainKHR::null() {
                g.swap.destroy_swapchain(std::mem::take(&mut self.raw), None);
            }
            self.version += 1;
            (self.width, self.height) = (0, 0);
            self.raw = made?;
            let d = ImageDesc { kind: ImageKind::D2, format: match f.format { vk::Format::R8G8B8A8_UNORM => Format::RGBA8, vk::Format::A2B10G10R10_UNORM_PACK32 => Format(24), vk::Format::R16G16B16A16_SFLOAT => Format::RGBA16F, _ => Format::BGRA8 }, width: e.width, height: e.height, depth: 1, layers: 1, mips: 1, samples: 1, usage: usage::COLOR, cube: false };
            for i in err("swapchain images", g.swap.get_swapchain_images(self.raw))? {
                let i = Image::borrowed(g, i, d, f.format);
                self.views.push(g.view(&i, &ViewDesc { kind: ViewKind::D2, format: d.format, mip: 0, mips: 1, layer: 0, layers: 1, stencil: false, swizzle: IDENTITY, usage: usage::COLOR })?);
                self.images.push(i);
                self.ready.push(err("semaphore", g.dev.create_semaphore(&Default::default(), None))?);
            }
            // (What the driver really does: one without "the newest picture at each step" (AMD's on Windows) waits for the display instead, and whoever paces the frames has to know. Until 2026-12-28 it
            // was taken for what had been asked for.)
            let mode = if pm == vk::PresentModeKHR::FIFO { Present::Wait } else { mode };
            (self.width, self.height, self.mode, self.hdr) = (e.width, e.height, mode, wide.map(|w| w.1));
            gpu_log!(0, "swapchain {}x{} {:?} {:?}, {} images, {pm:?}", e.width, e.height, f.format, f.color_space, self.images.len());
            if self.reflex.is_some() {
                self.reflex_again();
            }
            Ok(true)
        }
    }

    /// An image to draw on that the window is done with, or will be before the card comes to it (`Taken::wait`); None: not yet.
    pub fn take(&mut self) -> Result<Option<Taken>, Refusal> {
        if self.asks == Asks::Card {
            return self.by_card();
        }
        self.ask()?;
        let Some(i) = self.asked else { return Ok(None) };
        // SAFETY: the swapchain's own fence. (`GPU_WITHOUT=given`: as if the driver never signalled it.)
        match unsafe { self.gpu.dev.get_fence_status(self.given) }.map(|yes| yes && !super::without("given")) {
            Ok(true) => {}
            Ok(false) => return Ok(None),
            Err(e) => return Err(Refusal::Other(format!("next image: {e}"))),
        }
        // SAFETY: signalled, waited for by nobody.
        unsafe { self.gpu.dev.reset_fences(&[self.given]) }.map_err(|e| Refusal::Other(e.to_string()))?;
        self.asked = None;
        self.given_any = true;
        Ok(Some(Taken { index: i, wait: None }))
    }
    /// The same where the card waits for the image: it is ours as soon as the window names it, and free by the time the card comes to draw there.
    fn by_card(&mut self) -> Result<Option<Taken>, Refusal> {
        if self.images.is_empty() {
            return Ok(None);
        }
        let g = self.gpu;
        let done = g.finished();
        let over = self.waited.extract_if(.., |w| w.0 <= done).map(|w| w.1);
        self.spare.extend(over);
        let s = match self.spare.pop() {
            Some(s) => s,
            None => {
                // SAFETY: plain object creation.
                let s = unsafe { g.dev.create_semaphore(&Default::default(), None) }.map_err(|e| Refusal::Other(e.to_string()))?;
                self.all.push(s);
                s
            }
        };
        // (A driver that names none to somebody who doesn't wait is given half a millisecond.)
        for patience in [0, 500_000] {
            // SAFETY: a semaphore nothing waits for or signals any more.
            match unsafe { g.swap.acquire_next_image(self.raw, patience, s, vk::Fence::null()) } {
                Ok((i, _)) => {
                    self.given_any = true;
                    return Ok(Some(Taken { index: i as usize, wait: Some(s) }));
                }
                Err(vk::Result::TIMEOUT | vk::Result::NOT_READY) => {}
                Err(e) => {
                    self.spare.push(s);
                    return Err(refusal(e, "next image"));
                }
            }
        }
        self.spare.push(s);
        Ok(None)
    }
    /// Submission `n` waits for what an image came with (`Taken::wait`). (One nothing waits for, as nothing came of that picture, can't be used again: it goes with the images.)
    pub fn waits(&mut self, s: vk::Semaphore, n: u64) {
        self.waited.push((n, s));
    }
    /// No image ever came the way they are waited for: the other one from now on, once `resize` has made them anew. False: that is how it is already, or some came.
    pub fn another_way(&mut self) -> bool {
        let other = self.asks == Asks::Looks && !self.given_any;
        if other {
            gpu_log!(1, "the window never gave an image: from now on the card waits for them");
            self.asks = Asks::Card;
        }
        other
    }
    /// Asks for the next image, if none is asked for. (Where the card waits for them, whoever draws the next picture does.)
    fn ask(&mut self) -> Result<(), Refusal> {
        if self.asked.is_some() || self.images.is_empty() || self.asks == Asks::Card {
            return Ok(());
        }
        // SAFETY: the fence is not in use: no image is asked for.
        match unsafe { self.gpu.swap.acquire_next_image(self.raw, 0, vk::Semaphore::null(), self.given) } {
            Ok((i, _)) => self.asked = Some(i as usize),
            Err(vk::Result::TIMEOUT | vk::Result::NOT_READY) => {}
            Err(e) => return Err(refusal(e, "next image")),
        }
        Ok(())
    }
    /// What the work that draws an image has to signal.
    pub fn signal(&self, i: usize) -> vk::Semaphore {
        self.ready[i]
    }

    /// Whether the device can tell when a picture is on the screen.
    pub fn tells(&self) -> bool {
        self.gpu.on_screen.is_some()
    }
    /// Whether the picture with this number is on the screen by now, or was. None: that can't be told.
    pub fn on_screen(&self, number: u64) -> Option<bool> {
        let w = self.gpu.on_screen.as_ref().filter(|_| self.raw != vk::SwapchainKHR::null())?;
        // (Asked without waiting: nothing else may be done with the window's images meanwhile.)
        // SAFETY: the swapchain's own, a number given to `present`.
        match unsafe { w.wait_for_present(self.raw, number, 0) } {
            Ok(()) => Some(true),
            Err(vk::Result::TIMEOUT | vk::Result::NOT_READY) => Some(false),
            Err(_) => None,
        }
    }

    /// Hands an image over, its work submitted. May wait for the display. `number`: the picture's (`on_screen`), each higher than the one before. `behind`: on the queue that drew it, right behind
    /// that; else on the one for the display alone (`Gpu::shows_beside`), and the image has to be finished by then.
    ///
    /// Overlays and recorders of other programs put themselves into this call, and draw on the image or copy it by the queue it is handed over on. RivaTuner's takes the picture for finished once all that
    /// came on that queue before is, and doesn't wait for what the picture itself waits for: one that the other queue still draws comes down on top of the overlay. (Found by the owner in their First
    /// Light port, its f074c12, 2026-12-30.)
    ///
    /// `held`: what such a program does in there first, for tests. It waits with the queue held, as Vulkan wants it: nobody else can hand work to that one meanwhile.
    pub fn present(&mut self, i: usize, number: u64, behind: bool, held: &dyn Fn()) -> Result<(), Refusal> {
        let (w, s, k, n) = ([self.ready[i]], [self.raw], [i as u32], [number]);
        let mut numbers = vk::PresentIdKHR::default().present_ids(&n);
        let info = vk::PresentInfoKHR::default().wait_semaphores(&w).swapchains(&s).image_indices(&k);
        let info = if self.gpu.caps.present_wait { info.push_next(&mut numbers) } else { info };
        let hand = |q| {
            held();
            // SAFETY: the queue is held; the image was taken and drawn.
            unsafe { self.gpu.swap.queue_present(q, &info) }
        };
        let suboptimal = if behind { self.gpu.with_queue(hand) } else { self.gpu.with_shows(hand) }.map_err(|e| refusal(e, "present"))?;
        if suboptimal {
            // (Shown, but not as well as it could be. Some say so for good: made again only for another size.)
            // SAFETY: plain query.
            let now = unsafe { self.gpu.surface.get_physical_device_surface_capabilities(self.gpu.pdev, self.surface.raw) };
            if now.is_ok_and(|c| c.current_extent.width != u32::MAX && (c.current_extent.width, c.current_extent.height) != (self.width, self.height)) {
                return Err(Refusal::Changed);
            }
        }
        // (The next one as soon as the window has it: asked for now, it is there when a frame wants it.)
        self.ask()
    }
}

/// Why the window took nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// It changed: `Swapchain::resize` first.
    Changed,
    /// The driver has lost what stands for the window: `Swapchain::resurface` first.
    Lost,
    Other(String),
}
fn refusal(e: vk::Result, what: &str) -> Refusal {
    match e {
        vk::Result::ERROR_OUT_OF_DATE_KHR | vk::Result::ERROR_FULL_SCREEN_EXCLUSIVE_MODE_LOST_EXT => Refusal::Changed,
        vk::Result::ERROR_SURFACE_LOST_KHR => Refusal::Lost,
        e => Refusal::Other(format!("{what}: {e}")),
    }
}

impl Drop for Swapchain {
    fn drop(&mut self) {
        self.quiet();
        self.let_go();
        // SAFETY: nothing uses them any more. (The window's surface stays with the window.)
        unsafe {
            if self.raw != vk::SwapchainKHR::null() {
                self.gpu.swap.destroy_swapchain(self.raw, None);
            }
            self.gpu.dev.destroy_fence(self.given, None);
        }
    }
}
