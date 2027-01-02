//! The layer on Vulkan 1.3.

mod anti_lag;
mod apart;
mod binary;
mod commands;
mod fault;
mod memory;
mod open;
mod pipeline;
mod query;
mod rays;
mod reflex;
mod resources;
mod rest;
mod spread;
#[cfg(test)]
mod tries;
mod swapchain;

pub use anti_lag::Step as LagStep;
pub use apart::TRIED as NUMBERS_TRIED;
pub use binary::SAYS_COMPILED;
pub use commands::{Commands, For, Pass, Piece, Submission, WHOLE_STOPS};
pub use fault::TELL_MORE;
pub use memory::{ASKED, MappedRange, Memory, SPARING};
pub use pipeline::{Module, Part, Pipeline};
pub use query::{Query, Work};
pub use rays::{Tree, TreeSize, Triangles, place};
/// What one piece of work on the device signals and another waits for.
pub type Semaphore = vk::Semaphore;
pub use reflex::Mark;
pub use resources::{Buffer, GLOBALS_BYTES, Image, SAMPLER_TWINS, Slots, View};
pub use spread::Parts;
pub use swapchain::{Present, Refusal, Surface, Swapchain};

use crate::{Caps, gpu_log};
use ash::{khr, vk};
use parking_lot::{Condvar, Mutex};
use std::ffi::{CStr, CString, c_char};
use std::sync::atomic::{AtomicU64, Ordering::*};

/// The device. Made once and kept for the program's life, so everything holds a plain reference to it.
pub struct Gpu {
    _entry: ash::Entry,
    pub(crate) instance: ash::Instance,
    pub(crate) pdev: vk::PhysicalDevice,
    pub(crate) dev: ash::Device,
    pub(crate) swap: khr::swapchain::Device,
    /// To see memory of the process (`Caps::import`).
    pub(crate) host_memory: Option<HostMemory>,
    pub(crate) dynamic: ash::ext::extended_dynamic_state3::Device,
    pub(crate) loops: ash::ext::attachment_feedback_loop_dynamic_state::Device,
    /// Only to be called with `Caps::rays`.
    pub(crate) trees: khr::acceleration_structure::Device,
    pub(crate) surface: khr::surface::Instance,
    debug: Option<(ash::ext::debug_utils::Instance, vk::DebugUtilsMessengerEXT)>,
    pub(crate) debug_dev: Option<ash::ext::debug_utils::Device>,
    /// The card keeps a mark of the last program each of its stages came by (`GPU_ADDRESSES`).
    pub(crate) marks: Option<ash::nv::device_diagnostic_checkpoints::Device>,
    queue: Mutex<vk::Queue>,
    /// A queue of the same family that only hands pictures to the display, where there is one to spare: that may wait for the display.
    shows: Option<Mutex<vk::Queue>>,
    /// Says when a picture is on the screen (`Caps::present_wait`).
    pub(crate) on_screen: Option<khr::present_wait::Device>,
    /// NVIDIA's and AMD's own ways of beginning a frame late (`Caps::reflex`, `Caps::anti_lag`).
    pub(crate) reflex: Option<reflex::Reflex>,
    pub(crate) anti_lag: Option<anti_lag::Update>,
    /// Relates the device's time to the system's (`Gpu::calibrated`).
    pub(crate) calibrated: Option<(khr::calibrated_timestamps::Device, Vec<vk::TimeDomainKHR>)>,
    pub(crate) family: u32,
    pub caps: Caps,
    pub(crate) memory: memory::Allocator,
    pub(crate) table: resources::Table,
    pub(crate) layout: vk::PipelineLayout,
    pub(crate) cache: vk::PipelineCache,
    /// Compiled pipelines kept by the port (`binary`), where the device can.
    pub(crate) binaries: Option<binary::Binaries>,
    /// The same where the driver hands none out.
    pub(crate) apart: Option<binary::Apart>,
    /// What the driver crashed on, and what it is compiling now.
    pub(crate) guard: crate::guard::Guard,
    pub(crate) queries: query::Queries,
    /// Counts submissions: its value is the last one the device finished.
    timeline: vk::Semaphore,
    /// The numbers of submissions on both queues, one count, and those not finished yet.
    pub(crate) open: open::Open,
    /// A second queue, for work beside drawing (the PS4's compute queue), with its own count.
    pub(crate) side: Option<(Mutex<vk::Queue>, vk::Semaphore)>,
    /// The second queue's family: one for compute alone where the device has one, else drawing's own; whether it keeps time.
    pub(crate) side_family: u32,
    pub(crate) side_times: bool,
    /// A third queue that only copies, with a count of its own, where the device has a family for that alone, and that family: the parts of the device it runs on do nothing else (`submit_copies`).
    pub(crate) copier: Option<(Mutex<vk::Queue>, vk::Semaphore)>,
    pub(crate) copier_family: u32,
    /// The families buffers are shared by, where there are several.
    shares: Vec<u32>,
    /// The last submission of copies, and the last one drawing waited for.
    pub(crate) copies_last: (AtomicU64, AtomicU64),
    pub(crate) stock_copies: Mutex<commands::Stock>,
    /// A queue of that family that only puts memory behind buffers (`spread`).
    pub(crate) binds: Option<Mutex<vk::Queue>>,
    /// Recordings to be used again; those for the second queue where it is of a family of its own.
    pub(crate) stock: Mutex<commands::Stock>,
    pub(crate) stock_beside: Mutex<commands::Stock>,
    /// (`seen`.)
    seen: [std::sync::OnceLock<Option<vk::CommandBuffer>>; 2],
    /// The last submission on the second queue, and the last one drawing waited for.
    pub(crate) side_last: (AtomicU64, AtomicU64),
    /// The last of another queue's work each has waited for (`has_to_wait`): the second queue for what drawing's put onto the card and for copies, the one for copies for the second.
    pub(crate) waited: [AtomicU64; 3],
    /// The last submission on drawing's queue that put data onto the card (`Submission::as_uploads`).
    pub(crate) uploads_last: AtomicU64,
    /// Work beside drawing is missing: what goes by it is left out up to the next drawing. Submissions that went without their work, the last few.
    pub(crate) missing_beside: std::sync::atomic::AtomicBool,
    pub(crate) left_out: Mutex<std::collections::VecDeque<u64>>,
    /// How often the driver had no memory for a recording or a submission.
    pub(crate) shorts: AtomicU64,
    finished: AtomicU64,
    /// What to free once the device has passed a submission.
    garbage: rest::Rest<Garbage>,
    /// How many recordings there are.
    recordings: std::sync::atomic::AtomicUsize,
    /// Asks the cleaner to look what the device is done with.
    clean: (Mutex<bool>, Condvar),
    pub(crate) fault: fault::Fault,
    /// Buffers may have nothing behind them, and reads there give zeros.
    pub(crate) sparse: bool,
    /// Memory full of zeros stands there all the same (`spread`), which the device can show in several places.
    pub(crate) aliased: bool,
    pub(crate) zeros: std::sync::OnceLock<Option<spread::Zeros>>,
    /// The step that hands pieces of memory to their places (`hands`).
    hands: std::sync::OnceLock<Option<Pipeline>>,
    /// Its driver only pretends such a card (tests without one): nothing can be sent to it, and what is counts as done.
    pretended: bool,
}

// SAFETY: Vulkan's objects may be used from any thread; those that need one user at a time are behind locks.
unsafe impl Send for Gpu {}
unsafe impl Sync for Gpu {}

/// What libraries of other makers want of a device before it is opened (`Gpu::new`): given where it has it.
pub trait Extras {
    fn instance(&self) -> Vec<CString>;
    fn device(&self, i: vk::Instance, p: vk::PhysicalDevice) -> Vec<CString>;
    /// Structures of features by their type, alive as long as the library.
    fn features(&self, i: vk::Instance, p: vk::PhysicalDevice) -> Vec<(vk::StructureType, *const std::ffi::c_void)>;
    /// Around the one call that makes the device; `with`: the extensions it is made with, everybody's. (Some have the driver do more in it than make a device.)
    fn making(&self, _with: &[&CStr], make: &mut dyn FnMut()) {
        make();
    }
    /// The device couldn't be made with what they ask for. Whether it is to be tried once more on the same card, as they ask now: with less, or with the same after a while.
    fn less(&self, _why: &str) -> bool {
        false
    }
}
pub struct Raw<'a> {
    pub instance: &'a ash::Instance,
    pub physical: vk::PhysicalDevice,
    pub device: &'a ash::Device,
}

/// The one function of `VK_EXT_external_memory_host`.
pub(crate) struct HostMemory {
    device: vk::Device,
    get: vk::PFN_vkGetMemoryHostPointerPropertiesEXT,
}
impl HostMemory {
    /// # Safety
    /// As the interface says.
    pub unsafe fn get_memory_host_pointer_properties(&self, kind: vk::ExternalMemoryHandleTypeFlags, p: *const std::ffi::c_void, out: &mut vk::MemoryHostPointerPropertiesEXT) -> Result<(), vk::Result> {
        unsafe { (self.get)(self.device, kind, p, out) }.result()
    }
}

pub(crate) enum Garbage {
    Image(vk::Image, Memory),
    View(vk::ImageView),
    /// Entries of the table.
    Slots(u32, u32),
    /// With its address.
    Buffer(vk::Buffer, Memory, u64),
    Pipeline(vk::Pipeline, Vec<std::sync::Arc<Part>>),
    Tree(vk::AccelerationStructureKHR),
    /// Somebody else's: it goes as it is dropped.
    Other(Box<dyn std::any::Any + Send>),
}

/// Where the compiled pipelines are kept (`binary`), and whether this program may add to them (no two may at once); set before `Gpu::new`. None: not kept.
pub static BINARIES: Mutex<Option<(std::path::PathBuf, bool)>> = Mutex::new(None);

/// A structure with one switch, for extensions newer than the bindings.
#[repr(C)]
struct Switch {
    ty: i32,
    next: *mut std::ffi::c_void,
    on: u32,
    /// Further switches some of them have, off.
    more: [u32; 3],
}
impl Switch {
    fn new(ty: i32) -> Switch {
        Switch { ty, next: std::ptr::null_mut(), on: 0, more: [0; 3] }
    }
}

pub(crate) fn err<T>(what: &str, r: Result<T, vk::Result>) -> Result<T, String> {
    r.map_err(|e| format!("{what}: {e}"))
}

unsafe extern "system" fn on_message(sev: vk::DebugUtilsMessageSeverityFlagsEXT, _ty: vk::DebugUtilsMessageTypeFlagsEXT, d: *const vk::DebugUtilsMessengerCallbackDataEXT, _u: *mut std::ffi::c_void) -> vk::Bool32 {
    static SEEN: Mutex<Vec<(i32, u32)>> = Mutex::new(Vec::new());
    // SAFETY: the device's message, valid during the call, with what hangs on it.
    unsafe {
        let mut n = (*d).p_next as *const vk::BaseInStructure;
        while !n.is_null() {
            if (*n).s_type == vk::StructureType::DEVICE_ADDRESS_BINDING_CALLBACK_DATA_EXT {
                let b = &*(n as *const vk::DeviceAddressBindingCallbackDataEXT);
                let what = if (*d).object_count == 0 { "something".into() } else { format!("{:?} {:#x}", (*(*d).p_objects).object_type, (*(*d).p_objects).object_handle) };
                fault::placed(b.base_address, b.size, what, b.binding_type == vk::DeviceAddressBindingTypeEXT::BIND);
                return vk::FALSE;
            }
            n = (*n).p_next;
        }
    }
    if !sev.intersects(vk::DebugUtilsMessageSeverityFlagsEXT::ERROR | vk::DebugUtilsMessageSeverityFlagsEXT::WARNING) {
        return vk::FALSE;
    }
    // SAFETY: the layer's message, valid during the call.
    let (id, text) = unsafe { ((*d).message_id_number, if (*d).p_message.is_null() { "".into() } else { CStr::from_ptr((*d).p_message).to_string_lossy() }) };
    let mut seen = SEEN.lock();
    let n = match seen.iter_mut().find(|x| x.0 == id) {
        Some(x) => {
            x.1 += 1;
            x.1
        }
        None => {
            seen.push((id, 1));
            1
        }
    };
    drop(seen);
    if n <= 3 {
        gpu_log!(if sev.contains(vk::DebugUtilsMessageSeverityFlagsEXT::ERROR) { 2 } else { 1 }, "validation ({n}): {text}");
    }
    vk::FALSE
}

/// A driver loaded itself, without Vulkan's loader in between, for tests (`GPU_DRIVER=<its library>`): AMD's, told to pretend one of its cards
/// (`AMDVLK_NULL_GPU=NAVI21:gfx1030`), makes programs that way on a PC without such a card. (From the owner's First Light port, 143a4ae.)
///
/// # Safety
/// The library of a Vulkan driver.
unsafe fn without_loader(file: &std::ffi::OsStr) -> Result<ash::Entry, String> {
    // SAFETY: the caller's promise; it stays loaded.
    unsafe {
        let l: &'static libloading::Library = Box::leak(Box::new(libloading::Library::new(file).map_err(|e| format!("{file:?}: {e}"))?));
        let get: libloading::Symbol<vk::PFN_vkGetInstanceProcAddr> = l.get(b"vk_icdGetInstanceProcAddr\0").map_err(|e| format!("{file:?}: {e}"))?;
        Ok(ash::Entry::from_static_fn(ash::StaticFn { get_instance_proc_addr: *get }))
    }
}
/// Extras this run does without (`GPU_WITHOUT=robust,parts,...`; between the names a comma, a plus or a space), to try the fallbacks on a device that has them. `all`: whatever a card that is there to
/// buy or stands in players' PCs may lack, at once, as on the barest one the port takes (`all,-parts`: all but that one).
fn without(what: &str) -> bool {
    std::env::var("GPU_WITHOUT").is_ok_and(|v| left_out(&v, what))
}
/// These every maker's cards have whose driver does Vulkan 1.3 (LunarG's desktop baseline of 2024, made of the reports players sent in): `all` leaves them on, and they are off only when named.
/// Without `import` there is no port; without `nan` programs that count on numbers that are none go wrong, far trees at night among them.
const ALL_HAVE: [&str; 6] = ["import", "nan", "quads", "dual_source", "exact", "wide_fill"];
fn left_out(list: &str, what: &str) -> bool {
    let names = || list.split([',', '+', ' ']);
    let has = |w: &str| names().any(|x| x == w);
    has(what) || has("all") && !ALL_HAVE.contains(&what) && !names().any(|x| x.strip_prefix('-') == Some(what))
}

impl Gpu {
    /// Opens the best device. `cache`: the pipeline cache kept from earlier runs. One that can't be made with what `extras` ask for is made with less, on the same card (`Extras::less`): until 2026-12-31 the
    /// game didn't start at all where a driver refused what NVIDIA's DLSS wants. (After the owner's ports of Demon's Souls, 11f11376, and Shadow of the Colossus, 510de63.)
    pub fn new(cache: &[u8], validate: bool, extras: Option<&dyn Extras>) -> Result<&'static Gpu, String> {
        // (The vendors' libraries go by Vulkan's loader.)
        let extras = extras.filter(|_| std::env::var_os("GPU_DRIVER").is_none());
        loop {
            let asked = std::cell::Cell::new(false);
            match Gpu::open(cache, validate, extras, &asked) {
                // (Only where it was the device itself that couldn't be made: no other fault is theirs.)
                Err(e) if asked.get() && extras.is_some_and(|x| x.less(&e)) => {}
                r => return r,
            }
        }
    }
    /// `asked`: the driver was asked for the device, and didn't make it.
    fn open(cache: &[u8], validate: bool, extras: Option<&dyn Extras>, asked: &std::cell::Cell<bool>) -> Result<&'static Gpu, String> {
        // SAFETY: Vulkan's own rules, followed throughout this function.
        unsafe {
            let entry = match std::env::var_os("GPU_DRIVER") {
                None => ash::Entry::load().map_err(|e| format!("no Vulkan: {e}"))?,
                Some(f) => without_loader(&f)?,
            };
            let app = vk::ApplicationInfo::default().api_version(vk::API_VERSION_1_3).application_name(c"native").engine_name(c"native");
            let have: Vec<vk::ExtensionProperties> = entry.enumerate_instance_extension_properties(None).unwrap_or_default();
            let has = |n: &CStr| have.iter().any(|e| e.extension_name_as_c_str() == Ok(n));
            let mut exts: Vec<*const c_char> = Vec::new();
            for n in [khr::surface::NAME, khr::win32_surface::NAME, khr::xlib_surface::NAME, khr::wayland_surface::NAME, ash::ext::metal_surface::NAME, ash::ext::swapchain_colorspace::NAME] {
                if has(n) {
                    exts.push(n.as_ptr());
                }
            }
            // (`GPU_ADDRESSES=1`, for looking for faults: where everything lies on the card, so that a lost device can say what it
            // reached for.)
            let addresses = std::env::var("GPU_ADDRESSES").is_ok_and(|v| v == "1");
            // (For development: labels in the commands, which profilers show, with `GPU_LABELS=1`.)
            let labels = has(ash::ext::debug_utils::NAME) && std::env::var_os("GPU_LABELS").is_some();
            let debug = has(ash::ext::debug_utils::NAME) && (validate || addresses);
            if debug || labels {
                exts.push(ash::ext::debug_utils::NAME.as_ptr());
            }
            let more: Vec<CString> = extras.map(|e| e.instance()).unwrap_or_default();
            for e in &more {
                if has(e) && !exts.iter().any(|&p| CStr::from_ptr(p) == e.as_c_str()) {
                    exts.push(e.as_ptr());
                }
            }
            let mut flags = vk::InstanceCreateFlags::empty();
            if has(khr::portability_enumeration::NAME) {
                exts.push(khr::portability_enumeration::NAME.as_ptr());
                flags |= vk::InstanceCreateFlags::ENUMERATE_PORTABILITY_KHR;
            }
            let layer = c"VK_LAYER_KHRONOS_validation".as_ptr();
            let layers: Vec<*const c_char> = if validate && entry.enumerate_instance_layer_properties().unwrap_or_default().iter().any(|l| l.layer_name_as_c_str() == Ok(c"VK_LAYER_KHRONOS_validation")) { vec![layer] } else { vec![] };
            if validate && layers.is_empty() {
                gpu_log!(1, "no validation layer found");
            }
            let instance = entry.create_instance(&vk::InstanceCreateInfo::default().application_info(&app).enabled_extension_names(&exts).enabled_layer_names(&layers).flags(flags), None).map_err(|e| format!("Vulkan instance: {e}"))?;
            let debug = if debug {
                let d = ash::ext::debug_utils::Instance::new(&entry, &instance);
                let info = vk::DebugUtilsMessengerCreateInfoEXT::default()
                    .message_severity(vk::DebugUtilsMessageSeverityFlagsEXT::WARNING | vk::DebugUtilsMessageSeverityFlagsEXT::ERROR | if addresses { vk::DebugUtilsMessageSeverityFlagsEXT::INFO } else { Default::default() })
                    .message_type(
                        vk::DebugUtilsMessageTypeFlagsEXT::VALIDATION
                            | vk::DebugUtilsMessageTypeFlagsEXT::GENERAL
                            | vk::DebugUtilsMessageTypeFlagsEXT::PERFORMANCE
                            | if addresses { vk::DebugUtilsMessageTypeFlagsEXT::DEVICE_ADDRESS_BINDING } else { Default::default() },
                    )
                    .pfn_user_callback(Some(on_message));
                d.create_debug_utils_messenger(&info, None).ok().map(|m| (d, m))
            } else {
                None
            };
            // The device: one that does Vulkan 1.3 with what the base path needs, a discrete one before an integrated one.
            let mut best: Option<(u32, vk::PhysicalDevice, u32)> = None;
            // (A pretended card has none: taken for one that does everything, where such a card is asked for.)
            let families_of = |p: vk::PhysicalDevice| {
                let all = vk::QueueFlags::GRAPHICS | vk::QueueFlags::COMPUTE | vk::QueueFlags::TRANSFER;
                let l = instance.get_physical_device_queue_family_properties(p);
                if l.is_empty() && std::env::var_os("GPU_DEVICE").is_some() { vec![vk::QueueFamilyProperties { queue_flags: all, queue_count: 1, ..Default::default() }] } else { l }
            };
            for p in err("devices", instance.enumerate_physical_devices())? {
                let props = instance.get_physical_device_properties(p);
                let name = props.device_name_as_c_str().unwrap_or(c"?").to_string_lossy().into_owned();
                if props.api_version < vk::API_VERSION_1_3 {
                    gpu_log!(0, "{name}: Vulkan {}.{} only", vk::api_version_major(props.api_version), vk::api_version_minor(props.api_version));
                    continue;
                }
                let fam = families_of(p).iter().position(|q| q.queue_flags.contains(vk::QueueFlags::GRAPHICS | vk::QueueFlags::COMPUTE));
                let Some(fam) = fam else { continue };
                let wanted = std::env::var("GPU_DEVICE").is_ok_and(|v| name.to_lowercase().contains(&v.to_lowercase()));
                let score = match props.device_type {
                    vk::PhysicalDeviceType::DISCRETE_GPU => 3,
                    vk::PhysicalDeviceType::INTEGRATED_GPU => 2,
                    vk::PhysicalDeviceType::VIRTUAL_GPU => 1,
                    _ => 0,
                } + if wanted { 100 } else { 0 };
                if best.is_none_or(|b| score > b.0) {
                    best = Some((score, p, fam as u32));
                }
            }
            let (_, pdev, family) = best.ok_or("no graphics device with Vulkan 1.3")?;
            let dev_exts: Vec<vk::ExtensionProperties> = instance.enumerate_device_extension_properties(pdev).unwrap_or_default();
            // (A card its driver only pretends, for its compiler to be tried without one: it tells everything of itself, but has nothing to send work to.)
            let pretended = instance.get_physical_device_queue_family_properties(pdev).is_empty();
            let dhas = |n: &CStr| dev_exts.iter().any(|e| e.extension_name_as_c_str() == Ok(n));
            let mut f_border = vk::PhysicalDeviceCustomBorderColorFeaturesEXT::default();
            let mut f_robust = vk::PhysicalDeviceRobustness2FeaturesEXT::default();
            let mut f_parts = vk::PhysicalDeviceGraphicsPipelineLibraryFeaturesEXT::default();
            let mut f_dynamic = vk::PhysicalDeviceExtendedDynamicState3FeaturesEXT::default();
            let mut f_numbers = vk::PhysicalDevicePresentIdFeaturesKHR::default();
            let mut f_waits = vk::PhysicalDevicePresentWaitFeaturesKHR::default();
            let mut f_slopes = vk::PhysicalDeviceComputeShaderDerivativesFeaturesNV::default();
            let mut f_corners = vk::PhysicalDeviceFragmentShaderBarycentricFeaturesKHR::default();
            let mut f_meet = Switch::new(1000434000); // VkPhysicalDeviceShaderMaximalReconvergenceFeaturesKHR
            let mut f_layout = Switch::new(1000527000); // VkPhysicalDeviceUnifiedImageLayoutsFeaturesKHR
            let mut f13 = vk::PhysicalDeviceVulkan13Features::default();
            let mut f12 = vk::PhysicalDeviceVulkan12Features::default();
            let mut f11 = vk::PhysicalDeviceVulkan11Features::default();
            let mut f2 = vk::PhysicalDeviceFeatures2::default().push_next(&mut f11).push_next(&mut f12).push_next(&mut f13);
            if dhas(ash::ext::robustness2::NAME) {
                f2 = f2.push_next(&mut f_robust);
            }
            if dhas(ash::ext::custom_border_color::NAME) {
                f2 = f2.push_next(&mut f_border);
            }
            let parts = dhas(ash::ext::graphics_pipeline_library::NAME) && dhas(khr::pipeline_library::NAME) && !without("parts");
            if parts {
                f2 = f2.push_next(&mut f_parts);
            }
            let dynamic = dhas(ash::ext::extended_dynamic_state3::NAME) && !without("dynamic");
            if dynamic {
                f2 = f2.push_next(&mut f_dynamic);
            }
            // (Taken by the upscalers' programs where it is there; the same structure under its first name.)
            const SLOPES: &CStr = c"VK_KHR_compute_shader_derivatives";
            let slopes = dhas(SLOPES) && !without("slopes");
            if slopes {
                f2 = f2.push_next(&mut f_slopes);
            }
            let present_wait = dhas(khr::present_id::NAME) && dhas(khr::present_wait::NAME) && !without("present_wait");
            if present_wait {
                f2 = f2.push_next(&mut f_numbers).push_next(&mut f_waits);
            }
            let mut f_lag = anti_lag::Features::new(false);
            let lag = dhas(anti_lag::NAME) && !without("anti_lag");
            if lag {
                f2 = f2.push_next(&mut f_lag);
            }
            let corners = dhas(khr::fragment_shader_barycentric::NAME) && !without("corners");
            if corners {
                f2 = f2.push_next(&mut f_corners);
            }
            let mut f_coarse = vk::PhysicalDeviceFragmentShadingRateFeaturesKHR::default();
            let coarse = dhas(khr::fragment_shading_rate::NAME) && !without("coarse");
            if coarse {
                f2 = f2.push_next(&mut f_coarse);
            }
            const RAYS: [&CStr; 3] = [khr::acceleration_structure::NAME, khr::ray_query::NAME, khr::deferred_host_operations::NAME];
            let (mut f_trees, mut f_rays) = (vk::PhysicalDeviceAccelerationStructureFeaturesKHR::default(), vk::PhysicalDeviceRayQueryFeaturesKHR::default());
            let rays = RAYS.iter().all(|n| dhas(n)) && !without("rays");
            if rays {
                f2 = f2.push_next(&mut f_trees).push_next(&mut f_rays);
            }
            const LOOPS: &CStr = ash::ext::attachment_feedback_loop_layout::NAME;
            const LOOPS_TOLD: &CStr = ash::ext::attachment_feedback_loop_dynamic_state::NAME;
            let (mut f_loops, mut f_told) = (vk::PhysicalDeviceAttachmentFeedbackLoopLayoutFeaturesEXT::default(), vk::PhysicalDeviceAttachmentFeedbackLoopDynamicStateFeaturesEXT::default());
            let loops = dhas(LOOPS) && !without("loops");
            let loops_told = loops && dhas(LOOPS_TOLD) && !without("loops_told");
            if loops {
                f2 = f2.push_next(&mut f_loops);
            }
            if loops_told {
                f2 = f2.push_next(&mut f_told);
            }
            const MEET: &CStr = c"VK_KHR_shader_maximal_reconvergence";
            const LAYOUT: &CStr = c"VK_KHR_unified_image_layouts";
            let (meet, layout) = (dhas(MEET) && !without("reconverge"), dhas(LAYOUT) && !without("layout"));
            // (`GPU_COLD=1` tries a first start: nothing kept is used.)
            let keep = dhas(binary::NAME) && dhas(khr::maintenance5::NAME) && BINARIES.lock().is_some() && !without("binaries") && !std::env::var("GPU_COLD").is_ok_and(|v| v == "1");
            let (mut f_binary, mut f_m5) = (Switch::new(binary::FEATURES), Switch::new(1000470000));
            // (Structures this version of the bindings doesn't know: put in front of the chain by hand.)
            let mut chain = f2.p_next;
            if meet {
                f_meet.next = chain;
                chain = &raw mut f_meet as *mut _;
            }
            if layout {
                f_layout.next = chain;
                chain = &raw mut f_layout as *mut _;
            }
            if keep {
                f_binary.next = chain;
                f_m5.next = &raw mut f_binary as *mut _;
                chain = &raw mut f_m5 as *mut _;
            }
            f2.p_next = chain;
            instance.get_physical_device_features2(pdev, &mut f2);
            let f = f2.features;
            let mut p_float = vk::PhysicalDeviceFloatControlsProperties::default();
            let mut p_driver = vk::PhysicalDeviceDriverProperties::default();
            let mut p_number = vk::PhysicalDeviceIDProperties::default();
            let mut p_parts = vk::PhysicalDeviceGraphicsPipelineLibraryPropertiesEXT::default();
            let mut p_coarse = vk::PhysicalDeviceFragmentShadingRatePropertiesKHR::default();
            let mut p_host = vk::PhysicalDeviceExternalMemoryHostPropertiesEXT::default();
            let mut p_lanes = vk::PhysicalDeviceSubgroupProperties::default();
            let mut p_sizes = vk::PhysicalDeviceSubgroupSizeControlProperties::default();
            let mut p_index = vk::PhysicalDeviceDescriptorIndexingProperties::default();
            let (mut p_piece, mut p_buffer) = (vk::PhysicalDeviceMaintenance3Properties::default(), vk::PhysicalDeviceMaintenance4Properties::default());
            let mut p2 = vk::PhysicalDeviceProperties2::default().push_next(&mut p_float).push_next(&mut p_driver).push_next(&mut p_number).push_next(&mut p_lanes).push_next(&mut p_sizes).push_next(&mut p_index).push_next(&mut p_piece).push_next(&mut p_buffer);
            let host = dhas(ash::ext::external_memory_host::NAME) && !without("import");
            if host {
                p2 = p2.push_next(&mut p_host);
            }
            if parts {
                p2 = p2.push_next(&mut p_parts);
            }
            if coarse {
                p2 = p2.push_next(&mut p_coarse);
            }
            let mut p_trees = vk::PhysicalDeviceAccelerationStructurePropertiesKHR::default();
            if rays {
                p2 = p2.push_next(&mut p_trees);
            }
            let mut p_binary = binary::Properties::new();
            if keep {
                p_binary.next = p2.p_next;
                p2.p_next = &raw mut p_binary as *mut _;
            }
            instance.get_physical_device_properties2(pdev, &mut p2);
            let limits = p2.properties.limits;
            // (Which driver and card compiled what: the mark of the store of compiled pipelines.)
            let p = &p2.properties;
            let identity = [&p.vendor_id.to_le_bytes()[..], &p.device_id.to_le_bytes(), &p.driver_version.to_le_bytes(), &p.pipeline_cache_uuid].concat();
            let binds = families_of(pdev)[family as usize].queue_flags.contains(vk::QueueFlags::SPARSE_BINDING);
            let sparse = f.sparse_binding != 0 && f.sparse_residency_buffer != 0 && p2.properties.sparse_properties.residency_non_resident_strict != 0 && binds && !without("sparse");
            // (`GPU_ZEROS=1` or `0`: with them or without, to try it.)
            let (maker, device) = (p2.properties.vendor_id, p2.properties.device_id);
            let aliased = sparse && f.sparse_residency_aliased != 0 && std::env::var("GPU_ZEROS").map_or(maker != 0x10DE, |v| v == "1");
            let name = p2.properties.device_name_as_c_str().unwrap_or(c"?").to_string_lossy().into_owned();
            let missing: Vec<&str> = [
                ("dynamic rendering", f13.dynamic_rendering),
                ("synchronization2", f13.synchronization2),
                ("descriptor indexing", f12.descriptor_indexing),
                ("partially bound descriptors", f12.descriptor_binding_partially_bound),
                ("runtime descriptor arrays", f12.runtime_descriptor_array),
                ("updates after binding", f12.descriptor_binding_sampled_image_update_after_bind & f12.descriptor_binding_storage_image_update_after_bind & f12.descriptor_binding_update_unused_while_pending),
                ("addresses of buffers", f12.buffer_device_address),
                ("timeline semaphores", f12.timeline_semaphore),
                ("queries reset by the processor", f12.host_query_reset),
                ("independent blending", f.independent_blend),
                ("indirect draws that begin at any instance", f.draw_indirect_first_instance),
                ("the base instance in programs", f11.shader_draw_parameters),
                ("block-compressed textures", f.texture_compression_bc),
                ("writes to images of any format", f.shader_storage_image_write_without_format),
                ("64-bit integers in shaders", f.shader_int64),
                ("clip distances", f.shader_clip_distance),
            ]
            .iter()
            .filter(|x| x.1 == vk::FALSE)
            .map(|x| x.0)
            .collect();
            if !missing.is_empty() {
                return Err(format!("{name} lacks: {}", missing.join(", ")));
            }
            let mem_props = instance.get_physical_device_memory_properties(pdev);
            let direct = mem_props.memory_types_as_slice().iter().filter(|t| t.property_flags.contains(vk::MemoryPropertyFlags::DEVICE_LOCAL | vk::MemoryPropertyFlags::HOST_VISIBLE)).map(|t| mem_props.memory_heaps[t.heap_index as usize].size).max().unwrap_or(0);
            let robust = f_robust.robust_buffer_access2 != 0 && f_robust.null_descriptor != 0 && !without("robust");
            let caps = Caps {
                driver: format!("{} {}", p_driver.driver_name_as_c_str().unwrap_or(c"?").to_string_lossy(), p_driver.driver_info_as_c_str().unwrap_or(c"?").to_string_lossy()),
                name,
                made_by: binary::sum_of(&identity),
                dual_source: f.dual_src_blend != 0 && !without("dual_source"),
                wide_fill: f.fill_mode_non_solid != 0 && !without("wide_fill"),
                anisotropy: if f.sampler_anisotropy != 0 { limits.max_sampler_anisotropy } else { 1.0 },
                storage_read_any: f.shader_storage_image_read_without_format != 0,
                flush_denormals: p_float.shader_denorm_flush_to_zero_float32 != 0 && !without("denormals"),
                keeps_nan: p_float.shader_signed_zero_inf_nan_preserve_float32 != 0 && !without("nan"),
                quads: p_lanes.supported_operations.contains(vk::SubgroupFeatureFlags::QUAD) && p_lanes.supported_stages.contains(vk::ShaderStageFlags::FRAGMENT) && !without("quads"),
                custom_border: f_border.custom_border_color_without_format != 0 && f_border.custom_border_colors != 0 && !without("border"),
                robust,
                uniform_align: limits.min_uniform_buffer_offset_alignment.max(16),
                storage_align: limits.min_storage_buffer_offset_alignment.max(16),
                direct_memory: if without("direct") { 0 } else { direct },
                number: (p_number.device_luid_valid != 0).then_some(p_number.device_luid),
                largest: p_piece.max_memory_allocation_size.min(p_buffer.max_buffer_size),
                video_memory: mem_props.memory_heaps_as_slice().iter().filter(|h| h.flags.contains(vk::MemoryHeapFlags::DEVICE_LOCAL)).map(|h| h.size).max().unwrap_or(0),
                discrete: instance.get_physical_device_properties(pdev).device_type == vk::PhysicalDeviceType::DISCRETE_GPU,
                timestamps_ns: limits.timestamp_period as f64,
                exact_samples: f.occlusion_query_precise != 0 && !without("exact"),
                counts: f.pipeline_statistics_query != 0 && !without("counts"),
                parts: parts && f_parts.graphics_pipeline_library != 0 && p_parts.graphics_pipeline_library_fast_linking != 0 && p_parts.graphics_pipeline_library_independent_interpolation_decoration != 0,
                // (Intel's: `swapchain`.)
                window_by_card: maker == 0x8086,
                across: maker == 0x10DE && !without("across"),
                // (`GPU_HANDS_OUT=0|1`: the other way, to compare.)
                hands_out: std::env::var("GPU_HANDS_OUT").map_or(maker != 0x10DE, |v| v != "0"),
                present_wait: f_numbers.present_id != 0 && f_waits.present_wait != 0,
                reflex: f_numbers.present_id != 0 && f_waits.present_wait != 0 && dhas(ash::nv::low_latency2::NAME) && !without("reflex"),
                anti_lag: lag && f_lag.anti_lag != 0 || anti_lag::pretended(),
                depth_bounds: f.depth_bounds != 0 && !without("depth_bounds"),
                dynamic_clamp: dynamic && f_dynamic.extended_dynamic_state3_depth_clamp_enable != 0 && f.depth_clamp != 0,
                barycentric: f_corners.fragment_shader_barycentric != 0,
                blends: std::env::var("GPU_BLENDS").map_or(maker == 0x1002, |v| v != "0"),
                merges: std::env::var("GPU_MERGES").map_or(if maker == 0x10DE { device >= 0x2B80 } else { maker != 0x1002 }, |v| v != "0"),
                coarse: {
                    let can = f_coarse.pipeline_fragment_shading_rate != 0 && f_coarse.primitive_fragment_shading_rate != 0 && f_coarse.attachment_fragment_shading_rate != 0 && p_coarse.fragment_shading_rate_non_trivial_combiner_ops != 0;
                    let (least, most) = (p_coarse.min_fragment_shading_rate_attachment_texel_size, p_coarse.max_fragment_size);
                    let tile = least.width.max(least.height).max(8);
                    if can && tile <= 16 && most.width.min(most.height) >= 2 { tile } else { 0 }
                },
                lanes: if f13.subgroup_size_control != 0 && p_sizes.required_subgroup_size_stages.contains(vk::ShaderStageFlags::COMPUTE) { (p_sizes.min_subgroup_size, p_sizes.max_subgroup_size) } else { (p_lanes.subgroup_size, p_lanes.subgroup_size) },
                usual_lanes: p_lanes.subgroup_size,
                reconverge: f_meet.on != 0,
                // (NVIDIA's cards have 48 KB of it, AMD's 32, as the least Vulkan 1.3 asks for is 16.)
                group_memory: limits.max_compute_shared_memory_size.min(if without("group_memory") { 32 << 10 } else { u32::MAX }),
                import: if host { p_host.min_imported_host_pointer_alignment } else { 0 },
                one_layout: f_layout.on != 0,
                loops: loops && f_loops.attachment_feedback_loop_layout != 0,
                loops_told: loops_told && f_loops.attachment_feedback_loop_layout != 0 && f_told.attachment_feedback_loop_dynamic_state != 0,
                rays: rays && f_trees.acceleration_structure != 0 && f_rays.ray_query != 0,
                scratch_align: (p_trees.min_acceleration_structure_scratch_offset_alignment as u64).max(16),
            };
            if std::env::var_os("GPU_DEVICE").is_some() {
                gpu_log!(0, "{caps:?}");
            }
            let mut want = vk::PhysicalDeviceFeatures {
                sparse_binding: sparse as u32,
                sparse_residency_buffer: sparse as u32,
                sparse_residency_aliased: aliased as u32,
                draw_indirect_first_instance: f.draw_indirect_first_instance,
                robust_buffer_access: f.robust_buffer_access,
                image_cube_array: f.image_cube_array,
                independent_blend: 1,
                dual_src_blend: f.dual_src_blend,
                multi_draw_indirect: f.multi_draw_indirect,
                depth_clamp: f.depth_clamp,
                depth_bias_clamp: f.depth_bias_clamp,
                fill_mode_non_solid: f.fill_mode_non_solid,
                depth_bounds: f.depth_bounds,
                sampler_anisotropy: f.sampler_anisotropy,
                texture_compression_bc: 1,
                occlusion_query_precise: f.occlusion_query_precise,
                pipeline_statistics_query: f.pipeline_statistics_query,
                vertex_pipeline_stores_and_atomics: f.vertex_pipeline_stores_and_atomics,
                fragment_stores_and_atomics: f.fragment_stores_and_atomics,
                shader_image_gather_extended: f.shader_image_gather_extended,
                shader_storage_image_read_without_format: f.shader_storage_image_read_without_format,
                shader_storage_image_write_without_format: 1,
                shader_clip_distance: 1,
                shader_int64: 1,
                shader_int16: f.shader_int16,
                ..Default::default()
            };
            let mut w13 = vk::PhysicalDeviceVulkan13Features::default().dynamic_rendering(true).synchronization2(true).maintenance4(f13.maintenance4 != 0).subgroup_size_control(f13.subgroup_size_control != 0).compute_full_subgroups(f13.compute_full_subgroups != 0).shader_demote_to_helper_invocation(f13.shader_demote_to_helper_invocation != 0);
            let mut w12 = vk::PhysicalDeviceVulkan12Features::default()
                .descriptor_indexing(true)
                .descriptor_binding_partially_bound(true)
                .descriptor_binding_update_unused_while_pending(true)
                .buffer_device_address(true)
                .descriptor_binding_sampled_image_update_after_bind(true)
                .descriptor_binding_storage_image_update_after_bind(true)
                .runtime_descriptor_array(true)
                .shader_sampled_image_array_non_uniform_indexing(f12.shader_sampled_image_array_non_uniform_indexing != 0)
                .shader_storage_image_array_non_uniform_indexing(f12.shader_storage_image_array_non_uniform_indexing != 0)
                .timeline_semaphore(true)
                .host_query_reset(true)
                .shader_output_layer(f12.shader_output_layer != 0)
                .draw_indirect_count(f12.draw_indirect_count != 0)
                .sampler_filter_minmax(false);
            let mut w11 = vk::PhysicalDeviceVulkan11Features::default().shader_draw_parameters(f11.shader_draw_parameters != 0);
            let mut w_robust = vk::PhysicalDeviceRobustness2FeaturesEXT::default().robust_buffer_access2(robust).null_descriptor(robust).robust_image_access2(robust && f_robust.robust_image_access2 != 0);
            let mut w_border = vk::PhysicalDeviceCustomBorderColorFeaturesEXT::default().custom_border_colors(caps.custom_border).custom_border_color_without_format(caps.custom_border);
            let mut w_dynamic = vk::PhysicalDeviceExtendedDynamicState3FeaturesEXT::default().extended_dynamic_state3_depth_clamp_enable(true);
            let mut w_parts = vk::PhysicalDeviceGraphicsPipelineLibraryFeaturesEXT::default().graphics_pipeline_library(true);
            let mut names: Vec<*const c_char> = vec![];
            let budget = dhas(ash::ext::memory_budget::NAME) && !without("budget");
            for n in [khr::swapchain::NAME, c"VK_KHR_portability_subset", ash::ext::memory_budget::NAME] {
                if dhas(n) {
                    names.push(n.as_ptr());
                }
            }
            let mut w_mutable = vk::PhysicalDeviceMutableDescriptorTypeFeaturesEXT::default().mutable_descriptor_type(true);
            // (Structures of yes and no: where asked for and offered, taken. `at` and `n`: the first one's offset and how many.)
            let join = |to: *mut u8, from: *const u8, have: *const u8, at: usize, n: usize| {
                for o in (0..n).map(|i| at + 4 * i) {
                    if std::ptr::read_unaligned(from.add(o) as *const u32) != 0 && std::ptr::read_unaligned(have.add(o) as *const u32) != 0 {
                        std::ptr::write_unaligned(to.add(o) as *mut u32, 1);
                    }
                }
            };
            for (ty, p) in extras.map(|e| e.features(instance.handle(), pdev)).unwrap_or_default() {
                let n = |size: usize| (size - 16) / 4;
                match ty {
                    vk::StructureType::PHYSICAL_DEVICE_FEATURES_2 => join(&raw mut want as *mut u8, (p as *const u8).add(16), &raw const f as *const u8, 0, std::mem::size_of::<vk::PhysicalDeviceFeatures>() / 4),
                    vk::StructureType::PHYSICAL_DEVICE_VULKAN_1_1_FEATURES => join(&raw mut w11 as *mut u8, p as *const u8, &raw const f11 as *const u8, 16, n(std::mem::size_of::<vk::PhysicalDeviceVulkan11Features>())),
                    vk::StructureType::PHYSICAL_DEVICE_VULKAN_1_2_FEATURES => join(&raw mut w12 as *mut u8, p as *const u8, &raw const f12 as *const u8, 16, n(std::mem::size_of::<vk::PhysicalDeviceVulkan12Features>())),
                    vk::StructureType::PHYSICAL_DEVICE_VULKAN_1_3_FEATURES => join(&raw mut w13 as *mut u8, p as *const u8, &raw const f13 as *const u8, 16, n(std::mem::size_of::<vk::PhysicalDeviceVulkan13Features>())),
                    _ => {}
                }
            }
            // (A second queue for the work the game hands its compute queue, beside drawing: one of a family for compute alone, where there is any. It runs at the same time as drawing. A second one
            // of drawing's own family doesn't: on NVIDIA's cards the two take turns, in slices of up to 0.7 ms, and each frame lost up to 1.5 of its 4.3 ms to standing still. With the other a
            // street ran at 344 frames a second instead of 230, another at 239 instead of 178; with everything on one queue at 268 and 200 (2026-12-25, the PC free, 2560x1440,
            // `local/run/sd-*`). Chosen the other way round until then, by numbers taken beside other programs that drew. `ISS_SIDE`: `0` none, `same` the second of drawing's family.)
            let families = families_of(pdev);
            let alone = families.iter().position(|q| q.queue_flags.contains(vk::QueueFlags::COMPUTE) && !q.queue_flags.contains(vk::QueueFlags::GRAPHICS) && q.queue_count > 0).map(|i| i as u32);
            let second = (families[family as usize].queue_count >= 2).then_some(family);
            let side_family = match std::env::var("ISS_SIDE").unwrap_or_default().as_str() {
                "0" => None,
                "" if without("beside") => None,
                "same" => second,
                _ => alone.or(second),
            };
            let two = side_family == Some(family);
            // (`ISS_DRAW_PRIORITY`: drawing's queue against the second's 1, for trying.)
            let prio = [std::env::var("ISS_DRAW_PRIORITY").ok().and_then(|v| v.parse::<f32>().ok()).unwrap_or(1.0).clamp(0.0, 1.0), 1.0f32, 1.0];
            // (One more only to hand pictures to the display, where the family has one to spare.)
            let shows = 1 + two as u32;
            let shows = (families[family as usize].queue_count > shows && !without("show_queue")).then_some(shows);
            let mut queues = vec![vk::DeviceQueueCreateInfo::default().queue_family_index(family).queue_priorities(&prio[..1 + two as usize + shows.is_some() as usize])];
            // (And one more there, by which memory is put behind buffers: on drawing's queue that stood behind what was being drawn.)
            let binds_too = side_family.is_some_and(|f| f != family && families[f as usize].queue_count >= 2 && families[f as usize].queue_flags.contains(vk::QueueFlags::SPARSE_BINDING) && !without("bind_queue"));
            if let Some(f) = side_family.filter(|&f| f != family) {
                queues.push(vk::DeviceQueueCreateInfo::default().queue_family_index(f).queue_priorities(&prio[1..2 + binds_too as usize]));
            }
            // (And a queue that only copies, on engines of the card that do nothing else: what the processor wrote for a frame goes to the card by it while the one before is drawn. On the queue for
            // compute that was the work of the same cores that draw, 0.4 ms a frame of them waiting for the bus, and small passes beside it took up to five times as long. 2026-12-30.)
            // **On NVIDIA's cards alone**, as are the shorter waits (`WHOLE_STOPS`): what both bring was measured there, and nobody here has another maker's card to see that they bring anything on it. The
            // others keep the ways every one of them has had. (`GPU_WITHOUT=copy_queue,fine_stops`: as they have it.)
            let measured = p.vendor_id == 0x10de;
            WHOLE_STOPS.store(!measured || without("fine_stops"), Relaxed);
            let moving = vk::QueueFlags::VIDEO_DECODE_KHR | vk::QueueFlags::VIDEO_ENCODE_KHR | vk::QueueFlags::OPTICAL_FLOW_NV;
            let copier_family = families
                .iter()
                .position(|q| q.queue_flags.contains(vk::QueueFlags::TRANSFER) && !q.queue_flags.intersects(vk::QueueFlags::GRAPHICS | vk::QueueFlags::COMPUTE | moving) && q.queue_count > 0)
                .map(|i| i as u32)
                .filter(|f| measured && !pretended && *f != family && Some(*f) != side_family && !without("copy_queue"));
            if let Some(f) = copier_family {
                queues.push(vk::DeviceQueueCreateInfo::default().queue_family_index(f).queue_priorities(&prio[1..2]));
            }
            let mut info = vk::DeviceCreateInfo::default().queue_create_infos(&queues).enabled_features(&want).push_next(&mut w11).push_next(&mut w12).push_next(&mut w13);
            if robust {
                names.push(ash::ext::robustness2::NAME.as_ptr());
                info = info.push_next(&mut w_robust);
            }
            if caps.parts {
                names.extend([khr::pipeline_library::NAME.as_ptr(), ash::ext::graphics_pipeline_library::NAME.as_ptr()]);
                info = info.push_next(&mut w_parts);
            }
            let mut w_numbers = vk::PhysicalDevicePresentIdFeaturesKHR::default().present_id(true);
            let mut w_waits = vk::PhysicalDevicePresentWaitFeaturesKHR::default().present_wait(true);
            if caps.present_wait {
                names.extend([khr::present_id::NAME.as_ptr(), khr::present_wait::NAME.as_ptr()]);
                info = info.push_next(&mut w_numbers).push_next(&mut w_waits);
            }
            if caps.reflex {
                names.push(ash::nv::low_latency2::NAME.as_ptr());
            }
            let mut w_lag = anti_lag::Features::new(true);
            if caps.anti_lag && !anti_lag::pretended() {
                names.push(anti_lag::NAME.as_ptr());
                info = info.push_next(&mut w_lag);
            }
            let calibrated = dhas(khr::calibrated_timestamps::NAME) && !without("clocks");
            if calibrated {
                names.push(khr::calibrated_timestamps::NAME.as_ptr());
            }
            if caps.dynamic_clamp {
                names.push(ash::ext::extended_dynamic_state3::NAME.as_ptr());
                info = info.push_next(&mut w_dynamic);
            }
            let mut w_slopes = vk::PhysicalDeviceComputeShaderDerivativesFeaturesNV::default().compute_derivative_group_quads(f_slopes.compute_derivative_group_quads != 0).compute_derivative_group_linear(f_slopes.compute_derivative_group_linear != 0);
            if slopes {
                names.push(SLOPES.as_ptr());
                info = info.push_next(&mut w_slopes);
            }
            let mut w_corners = vk::PhysicalDeviceFragmentShaderBarycentricFeaturesKHR::default().fragment_shader_barycentric(true);
            if caps.barycentric {
                names.push(khr::fragment_shader_barycentric::NAME.as_ptr());
                info = info.push_next(&mut w_corners);
            }
            let mut w_coarse = vk::PhysicalDeviceFragmentShadingRateFeaturesKHR::default().pipeline_fragment_shading_rate(true).primitive_fragment_shading_rate(true).attachment_fragment_shading_rate(true);
            if caps.coarse > 0 {
                names.push(khr::fragment_shading_rate::NAME.as_ptr());
                info = info.push_next(&mut w_coarse);
            }
            let mut w_trees = vk::PhysicalDeviceAccelerationStructureFeaturesKHR::default().acceleration_structure(true);
            let mut w_rays = vk::PhysicalDeviceRayQueryFeaturesKHR::default().ray_query(true);
            if caps.rays {
                names.extend(RAYS.map(|n| n.as_ptr()));
                info = info.push_next(&mut w_trees).push_next(&mut w_rays);
            }
            let mut w_loops = vk::PhysicalDeviceAttachmentFeedbackLoopLayoutFeaturesEXT::default().attachment_feedback_loop_layout(true);
            let mut w_told = vk::PhysicalDeviceAttachmentFeedbackLoopDynamicStateFeaturesEXT::default().attachment_feedback_loop_dynamic_state(true);
            if caps.loops {
                names.push(LOOPS.as_ptr());
                info = info.push_next(&mut w_loops);
            }
            if caps.loops_told {
                names.push(LOOPS_TOLD.as_ptr());
                info = info.push_next(&mut w_told);
            }
            if host {
                names.push(ash::ext::external_memory_host::NAME.as_ptr());
            }
            let (mut w_meet, mut w_layout) = (Switch::new(1000434000), Switch::new(1000527000));
            let (mut w_binary, mut w_m5) = (Switch::new(binary::FEATURES), Switch::new(1000470000));
            let keep = keep && f_binary.on != 0 && f_m5.on != 0;
            // (The driver's own cache isn't needed beside it.)
            let mut w_cache = Switch::new(binary::INTERNAL_CACHE);
            if keep && p_binary.control != 0 {
                w_cache.on = 1;
                w_cache.next = info.p_next as *mut _;
                info.p_next = &raw const w_cache as *const _;
            }
            for (on, name, w) in [(caps.reconverge, MEET, &mut w_meet), (caps.one_layout, LAYOUT, &mut w_layout), (keep, khr::maintenance5::NAME, &mut w_m5), (keep, binary::NAME, &mut w_binary)] {
                if on {
                    names.push(name.as_ptr());
                    w.on = 1;
                    w.next = info.p_next as *mut _;
                    info.p_next = w as *const Switch as *const _;
                }
            }
            if caps.custom_border {
                names.push(ash::ext::custom_border_color::NAME.as_ptr());
                info = info.push_next(&mut w_border);
            }
            // (Why it was lost, should it be.)
            let faults = dhas(ash::ext::device_fault::NAME);
            let mut w_fault = vk::PhysicalDeviceFaultFeaturesEXT::default().device_fault(true);
            if faults {
                names.push(ash::ext::device_fault::NAME.as_ptr());
                info = info.push_next(&mut w_fault);
            }
            let mut w_places = vk::PhysicalDeviceAddressBindingReportFeaturesEXT::default().report_address_binding(true);
            if addresses && debug.is_some() && dhas(ash::ext::device_address_binding_report::NAME) {
                names.push(ash::ext::device_address_binding_report::NAME.as_ptr());
                info = info.push_next(&mut w_places);
            }
            // (And which programs it was at.)
            let marks = addresses && dhas(ash::nv::device_diagnostic_checkpoints::NAME);
            if marks {
                names.push(ash::nv::device_diagnostic_checkpoints::NAME.as_ptr());
            }
            // (What the vendors' libraries ask for beyond that, where the device has it.)
            let more: Vec<CString> = extras.map(|e| e.device(instance.handle(), pdev)).unwrap_or_default();
            for e in &more {
                if dhas(e) && !names.iter().any(|&p| CStr::from_ptr(p) == e.as_c_str()) {
                    names.push(e.as_ptr());
                }
            }
            if names.iter().any(|&p| CStr::from_ptr(p) == ash::ext::mutable_descriptor_type::NAME) {
                info = info.push_next(&mut w_mutable);
            }
            let mut info = info.enabled_extension_names(&names);
            if pretended {
                info = info.queue_create_infos(&[]);
            }
            asked.set(true);
            let mut made = None;
            let mut make = || made = Some(instance.create_device(pdev, &info, None));
            match extras {
                Some(x) => x.making(&names.iter().map(|&p| CStr::from_ptr(p)).collect::<Vec<_>>(), &mut make),
                None => make(),
            }
            let dev = match made {
                Some(Ok(d)) => d,
                r => {
                    // (What a driver that said no left behind may still be looked at, by it or by another program's layer: Vulkan stays loaded.)
                    std::mem::forget(entry.clone());
                    return Err(r.and_then(Result::err).map_or("device: it was refused".into(), |e| format!("device: {e}")));
                }
            };
            asked.set(false);
            let queue = if pretended { vk::Queue::null() } else { dev.get_device_queue(family, 0) };
            let shows = shows.filter(|_| !pretended).map(|i| Mutex::new(dev.get_device_queue(family, i)));
            let on_screen = caps.present_wait.then(|| khr::present_wait::Device::new(&instance, &dev));
            let reflex = caps.reflex.then(|| reflex::Reflex::new(ash::nv::low_latency2::Device::new(&instance, &dev)));
            let anti_lag = if anti_lag::pretended() {
                Some(anti_lag::stand_in as anti_lag::Update)
            } else {
                // (SAFETY: the extension's function by its name, with the type the registry gives it.)
                instance.get_device_proc_addr(dev.handle(), c"vkAntiLagUpdateAMD".as_ptr()).filter(|_| caps.anti_lag).map(|f| std::mem::transmute::<unsafe extern "system" fn(), anti_lag::Update>(f))
            };
            let calibrated = calibrated.then(|| {
                let domains = khr::calibrated_timestamps::Instance::new(&entry, &instance).get_physical_device_calibrateable_time_domains(pdev).unwrap_or_default();
                (khr::calibrated_timestamps::Device::new(&instance, &dev), domains)
            });
            let binaries = if keep { binary::Binaries::new(&instance, &dev, BINARIES.lock().clone(), &identity) } else { None };
            // (Not for what a test wants compiled anew.)
            let cold = std::env::var("GPU_COLD").is_ok_and(|v| v == "1");
            let apart = BINARIES.lock().clone().filter(|_| binaries.is_none() && !cold).map(|p| binary::Apart::new(&dev, &p, &identity));
            if let Some((n, bytes)) = binaries.as_ref().map(|b| b.held()).or(apart.as_ref().map(|b| b.held())) {
                gpu_log!(0, "compiled pipelines kept by the port: {n} ({} MiB){}", bytes >> 20, if apart.is_some() { ", each in a cache of the driver's" } else { "" });
            }
            let driver: String = caps.driver.chars().map(|c| if c.is_ascii_alphanumeric() || c == '.' { c } else { '-' }).collect();
            let driver = format!("{driver}-{:016x}", caps.made_by);
            let guard = crate::guard::Guard::new(BINARIES.lock().clone().filter(|b| b.1).map(|b| b.0), &driver);
            let fault = fault::Fault::new(&instance, &dev, faults);
            let mut ty = vk::SemaphoreTypeCreateInfo::default().semaphore_type(vk::SemaphoreType::TIMELINE);
            let timeline = err("timeline", dev.create_semaphore(&vk::SemaphoreCreateInfo::default().push_next(&mut ty), None))?;
            let side = match side_family.filter(|_| !pretended) {
                Some(f) => {
                    let mut ty = vk::SemaphoreTypeCreateInfo::default().semaphore_type(vk::SemaphoreType::TIMELINE);
                    let s = err("timeline", dev.create_semaphore(&vk::SemaphoreCreateInfo::default().push_next(&mut ty), None))?;
                    gpu_log!(0, "the compute queue's work beside drawing, on a queue of family {f}{}", if f == family { ", drawing's own" } else { ", for compute alone" });
                    Some((Mutex::new(dev.get_device_queue(f, if f == family { 1 } else { 0 })), s))
                }
                None => None,
            };
            let binds = side_family.filter(|_| binds_too && !pretended).map(|f| Mutex::new(dev.get_device_queue(f, 1)));
            let copier = match copier_family {
                Some(f) => {
                    let mut ty = vk::SemaphoreTypeCreateInfo::default().semaphore_type(vk::SemaphoreType::TIMELINE);
                    let s = err("timeline", dev.create_semaphore(&vk::SemaphoreCreateInfo::default().push_next(&mut ty), None))?;
                    gpu_log!(0, "copies on a queue of family {f}, for copies alone");
                    Some((Mutex::new(dev.get_device_queue(f, 0)), s))
                }
                None => None,
            };
            let mut shares = vec![family];
            shares.extend(side_family.filter(|f| !pretended && *f != family));
            shares.extend(copier_family);
            let table = {
                let i = &p_index;
                let read = i.max_descriptor_set_update_after_bind_sampled_images.min(i.max_per_stage_descriptor_update_after_bind_sampled_images);
                let written = i.max_descriptor_set_update_after_bind_storage_images.min(i.max_per_stage_descriptor_update_after_bind_storage_images);
                resources::Table::new(&dev, read, written, i.max_per_stage_update_after_bind_resources.min(i.max_update_after_bind_descriptors_in_all_pools))?
            };
            let queries = query::Queries::new(&dev, caps.counts)?;
            let sets = [table.layout];
            let pc = [vk::PushConstantRange::default().stage_flags(vk::ShaderStageFlags::ALL).size(128)];
            let layout = err("pipeline layout", dev.create_pipeline_layout(&vk::PipelineLayoutCreateInfo::default().set_layouts(&sets).push_constant_ranges(&pc), None))?;
            let cache = match dev.create_pipeline_cache(&vk::PipelineCacheCreateInfo::default().initial_data(cache), None) {
                Ok(c) => c,
                Err(_) => err("pipeline cache", dev.create_pipeline_cache(&vk::PipelineCacheCreateInfo::default(), None))?,
            };
            gpu_log!(0, "{} ({}), {} MiB, {} MiB written directly, at most {} MiB in one", caps.name, caps.driver, caps.video_memory >> 20, caps.direct_memory >> 20, caps.largest >> 20);
            // (Which way it is served, for reports from cards nobody here has. After the owner's SOTC port, 6750128.)
            let yes = |b: bool| if b { "yes" } else { "no" };
            gpu_log!(
                0,
                "  a triangle's corners {}, blended between as on the console {}, pipelines joined {}, kept as binaries {}, lanes {} to {} ({} usually), brought together {}, group memory {} KB, empty descriptors {}, buffers with empty parts {}, borders of any colour {}, numbers that are none kept {}, products and sums in one {}",
                yes(caps.barycentric), yes(caps.blends), yes(caps.parts), yes(binaries.is_some()), caps.lanes.0, caps.lanes.1, caps.usual_lanes, yes(caps.reconverge), caps.group_memory >> 10, yes(caps.robust), yes(sparse), yes(caps.custom_border), yes(caps.keeps_nan), yes(caps.merges)
            );
            gpu_log!(
                0,
                "  one layout {}, read while drawn to {}, told for each draw {}, a second queue {}, the PC's memory read in place {}, told when shown {}, Reflex {}, Anti-Lag 2 {}, the card's clock {}, rays {}",
                yes(caps.one_layout), yes(caps.loops), yes(caps.loops_told), yes(side.is_some()), yes(caps.import != 0), yes(caps.present_wait), yes(caps.reflex), yes(caps.anti_lag), yes(calibrated.is_some()), yes(caps.rays)
            );
            let g: &'static Gpu = Box::leak(Box::new(Gpu {
                swap: khr::swapchain::Device::new(&instance, &dev),
                host_memory: if host { instance.get_device_proc_addr(dev.handle(), c"vkGetMemoryHostPointerPropertiesEXT".as_ptr()).map(|f| HostMemory { device: dev.handle(), get: std::mem::transmute::<unsafe extern "system" fn(), vk::PFN_vkGetMemoryHostPointerPropertiesEXT>(f) }) } else { None },
                dynamic: ash::ext::extended_dynamic_state3::Device::new(&instance, &dev),
                loops: ash::ext::attachment_feedback_loop_dynamic_state::Device::new(&instance, &dev),
                trees: khr::acceleration_structure::Device::new(&instance, &dev),
                surface: khr::surface::Instance::new(&entry, &instance),
                marks: marks.then(|| ash::nv::device_diagnostic_checkpoints::Device::new(&instance, &dev)),
                debug_dev: (debug.is_some() || labels).then(|| ash::ext::debug_utils::Device::new(&instance, &dev)),
                debug,
                memory: memory::Allocator::new(mem_props, true, caps.direct_memory, budget.then(|| (instance.clone(), pdev))),
                _entry: entry,
                instance,
                pdev,
                dev,
                queue: Mutex::new(queue),
                shows,
                on_screen,
                reflex,
                anti_lag,
                calibrated,
                family,
                caps,
                table,
                layout,
                cache,
                binaries,
                apart,
                guard,
                queries,
                timeline,
                open: open::Open::default(),
                side,
                side_family: side_family.unwrap_or(family),
                copier,
                copier_family: copier_family.unwrap_or(family),
                shares,
                copies_last: (AtomicU64::new(0), AtomicU64::new(0)),
                stock_copies: Default::default(),
                binds,
                side_times: side_family.is_some_and(|f| families[f as usize].timestamp_valid_bits > 0),
                stock: Default::default(),
                stock_beside: Default::default(),
                seen: Default::default(),
                side_last: (AtomicU64::new(0), AtomicU64::new(0)),
                waited: Default::default(),
                uploads_last: AtomicU64::new(0),
                missing_beside: Default::default(),
                left_out: Default::default(),
                shorts: AtomicU64::new(0),
                finished: AtomicU64::new(0),
                garbage: rest::Rest::new(),
                recordings: Default::default(),
                clean: (Mutex::new(false), Condvar::new()),
                fault,
                sparse,
                aliased: aliased && !pretended,
                zeros: std::sync::OnceLock::new(),
                hands: std::sync::OnceLock::new(),
                pretended,
            }));
            if g.caps.hands_out {
                g.hands();
            }
            std::thread::Builder::new().name("cleaner".into()).spawn(move || g.cleaner()).map_err(|e| e.to_string())?;
            Ok(g)
        }
    }

    /// The step that hands pieces of memory to their places (`Commands::copy_all`); made as the device is, where it is used.
    fn hands(&'static self) -> Option<&'static Pipeline> {
        let made = || {
            let words: Vec<u32> = include_bytes!("../../programs/hand.spv").as_chunks::<4>().0.iter().map(|b| u32::from_le_bytes(*b)).collect();
            self.module(&words).and_then(|m| self.compute(&m, 0)).map_err(|e| crate::say(2, &format!("the step that hands out: {e}"))).ok()
        };
        self.hands.get_or_init(made).as_ref()
    }
    /// The program ends as it should: what is being compiled now is no sign of a crash.
    pub fn ended(&self) {
        self.guard.ended();
    }
    /// Pipelines made from binaries the port kept, compiled and kept, compiled and not kept (`binary`); None without them.
    pub fn binaries(&self) -> Option<[u64; 3]> {
        self.binaries.as_ref().map(|b| &b.counts).or(self.apart.as_ref().map(|b| &b.counts)).map(|c| c.each_ref().map(|c| c.load(Relaxed)))
    }

    /// Milliseconds making them from binaries took all threads together: reading, unpacking, the driver's binaries, its pipelines.
    pub fn binaries_times(&self) -> [u64; 4] {
        self.binaries.as_ref().map_or([0; 4], |b| b.times.each_ref().map(|c| c.load(Relaxed) / 1000))
    }

    /// The port makes programs its way number `v` from now on; what the store has of other versions goes once this one has asked for all it wants (`settled`).
    pub fn version(&self, v: u64) {
        if let Some(b) = &self.binaries {
            b.version(v);
        }
        if let Some(b) = &self.apart {
            b.version(v);
        }
    }
    /// Whether the store may still hold what older versions made and nobody asks for any more.
    pub fn unsettled(&self) -> bool {
        self.binaries.as_ref().is_some_and(|b| b.unsettled()) || self.apart.as_ref().is_some_and(|b| b.unsettled())
    }
    /// All this version wants ready has been asked for in this run: what older ones left goes. How many pipelines that were.
    pub fn settled(&self) -> usize {
        self.binaries.as_ref().map_or(0, |b| b.settled()) + self.apart.as_ref().map_or(0, |b| b.settled())
    }
    /// What is compiled can't be kept any more: the disk is full, most likely.
    pub fn is_full(&self) -> bool {
        self.binaries.as_ref().is_some_and(|b| b.is_full()) || self.apart.as_ref().is_some_and(|b| b.is_full())
    }
    /// Kept pipelines the driver refused for good, and those it took when it was asked again.
    pub fn refusals(&self) -> [u32; 2] {
        self.binaries.as_ref().map_or([0; 2], |b| b.refusals())
    }

    /// Whether the store has the finished form of that name (`Pipeline::name`).
    pub fn is_kept(&self, name: &[u8]) -> bool {
        self.binaries.as_ref().is_some_and(|b| b.has(name)) || self.apart.as_ref().is_some_and(|b| b.has(name))
    }

    /// The device as the vendors' libraries want it; for nothing else.
    pub fn raw(&self) -> Raw<'_> {
        Raw { instance: &self.instance, physical: self.pdev, device: &self.dev }
    }

    /// What an image is called, for what a lost device tells.
    pub fn call(&self, i: &Image, name: &str) {
        use ash::vk::Handle;
        fault::call(i.raw.as_raw(), name);
    }

    /// What a pipeline is called, for the same.
    pub fn call_pipeline(&self, p: &Pipeline, name: impl FnOnce() -> String) {
        if self.marks.is_some() {
            fault::call_pipeline(ash::vk::Handle::as_raw(p.raw), name());
        }
    }

    /// The pipeline cache, to keep for the next run.
    pub fn cache_data(&self) -> Vec<u8> {
        // SAFETY: the device's own cache. (Intel's driver faulted here on a player's PC as programs were still being compiled into it, 2026-12-30: then it isn't kept. From the owner's Shadow of the
        // Colossus port, 5054254.)
        crate::guard::call(|| unsafe { self.dev.get_pipeline_cache_data(self.cache) }).and_then(|r| r.ok()).unwrap_or_default()
    }

    /// The families of the queues there are, where they differ: buffers are shared by all of them then.
    pub(crate) fn families(&self) -> Option<&[u32]> {
        (self.shares.len() > 1).then_some(&self.shares[..])
    }
    /// Whether work beside drawing goes to a queue for compute alone: nothing in it may use an image or draw then.
    pub fn beside_compute_only(&self) -> bool {
        self.side.is_some() && self.side_family != self.family
    }
    /// Whether there is a queue that only copies (`submit_copies`).
    pub fn copies_apart(&self) -> bool {
        self.copier.is_some()
    }

    /// The number the next submission gets.
    pub fn next_submission(&self) -> u64 {
        self.open.last() + 1
    }

    /// How far a queue is, by its own count. None: the device is lost. (NVIDIA's driver says then that everything is done, by the highest number there is, and whoever waited went on as if nothing had
    /// happened: the owner's Demon's Souls port, c1560a0c.)
    fn count(&self, timeline: vk::Semaphore) -> Option<u64> {
        // SAFETY: the device's own semaphore.
        match unsafe { self.dev.get_semaphore_counter_value(timeline) } {
            Ok(v) if v != u64::MAX => Some(v),
            Err(e) if e != vk::Result::ERROR_DEVICE_LOST => Some(0),
            _ => {
                self.lost();
                None
            }
        }
    }
    /// The last submission before which all are finished, on all queues.
    pub fn finished(&self) -> u64 {
        let main = self.count(self.timeline).unwrap_or(0);
        let [side, copies] = [&self.side, &self.copier].map(|q| q.as_ref().and_then(|(_, s)| self.count(*s)).unwrap_or(0));
        let v = self.open.finished([main, side, copies]);
        self.finished.fetch_max(v, AcqRel).max(v)
    }

    /// For whoever waits for the device by looking at memory: whether it still answers. A lost one is told as anywhere else (`when_lost`).
    pub fn still_there(&self) {
        // SAFETY: the device's own semaphore; nothing is waited for.
        let r = unsafe { self.dev.wait_semaphores(&vk::SemaphoreWaitInfo::default().semaphores(&[self.timeline]).values(&[self.open.last()]), 0) };
        if r == Err(vk::Result::ERROR_DEVICE_LOST) {
            self.lost();
        }
        self.finished();
    }
    /// How far the device is with each queue, for the log: the last number given out, those still open, what each queue's own count says.
    pub fn queues(&self) -> String {
        // SAFETY: the device's own semaphores.
        let count = |s: vk::Semaphore| unsafe { self.dev.get_semaphore_counter_value(s) };
        format!(
            "submissions: {} given out, {}; drawing's queue is at {:?}, the one beside at {:?}, copies at {:?}; the last with data {}, the last beside {}, the last of copies {}",
            self.open.last(),
            self.open.told(),
            count(self.timeline),
            self.side.as_ref().map(|s| count(s.1)),
            self.copier.as_ref().map(|s| count(s.1)),
            self.uploads_last.load(Acquire),
            self.side_last.0.load(Acquire),
            self.copies_last.0.load(Acquire)
        )
    }
    /// Whether the device has finished submission `n`, on the queue it went to.
    pub fn is_done(&self, n: u64) -> bool {
        self.finished.load(Acquire) >= n || self.finished() >= n || self.open.on(n).is_none()
    }
    /// Waits until the device has finished submission `n`, however long that takes: other programs may keep it busy, and who
    /// waits here is about to use or free what the device still reads. False: the device is lost.
    pub fn wait(&self, n: u64) -> bool {
        if self.finished.load(Acquire) >= n {
            return true;
        }
        // (On the queue it went to: one beside drawing is waited for alone. One on neither list is finished.)
        if self.finished() >= n {
            return true;
        }
        let on = match (self.open.on(n), &self.side, &self.copier) {
            (Some(open::BESIDE), Some((_, side)), _) => *side,
            (Some(open::COPIES), _, Some((_, copies))) => *copies,
            (Some(_), ..) => self.timeline,
            (None, ..) => return true,
        };
        let (s, v) = ([on], [n]);
        let begin = std::time::Instant::now();
        let mut slow = false;
        loop {
            // SAFETY: the device's own semaphore.
            match unsafe { self.dev.wait_semaphores(&vk::SemaphoreWaitInfo::default().semaphores(&s).values(&v), 2_000_000_000) } {
                Ok(()) => break,
                Err(vk::Result::TIMEOUT) => {
                    if !slow {
                        gpu_log!(1, "the device has been busy for two seconds (submission {n}, finished {})", self.finished());
                    }
                    slow = true;
                }
                Err(e) => {
                    gpu_log!(2, "waiting for submission {n} (finished {}): {e}", self.finished());
                    if e == vk::Result::ERROR_DEVICE_LOST {
                        self.lost();
                    }
                    return false;
                }
            }
        }
        if slow {
            gpu_log!(1, "the device goes on after {:.1} s", begin.elapsed().as_secs_f64());
        }
        // (A lost one has done everything, by its own word.)
        self.count(on).is_some()
    }

    /// Something is let go: it stays until no recording names it any more (`rest`).
    pub(crate) fn retire(&self, g: Garbage) {
        // (Both queues' submissions count: those behind it are done when these are.)
        self.garbage.put(g, self.open.last() + 2);
    }

    /// The same with something that isn't this crate's: dropped by the cleaner's thread, once no recording names it any more and the device is through with it.
    pub fn let_go(&self, what: impl std::any::Any + Send) {
        self.retire(Garbage::Other(Box::new(what)));
    }

    /// Has what the device no longer uses freed. Called once a frame.
    pub fn collect(&self) {
        *self.clean.0.lock() = true;
        self.clean.1.notify_one();
    }

    /// The cleaner, a thread of its own: both freeing things and making a recording ready to be used again can take longer than
    /// the threads that draw have.
    fn cleaner(&'static self) {
        loop {
            {
                let mut g = self.clean.0.lock();
                while !std::mem::take(&mut *g) {
                    self.clean.1.wait(&mut g);
                }
            }
            self.make_ready();
            self.free_garbage();
            self.memory.tidy(&self.dev);
            self.memory.ahead(&self.dev);
        }
    }
    /// From now on memory lies ready before it is needed (`memory`), so many blocks of 32 MiB for what is on its way to the card among it. The first of it is taken by a thread of its own, at once.
    pub fn keep_ready(&'static self, blocks: usize) {
        self.memory.keep_ready(blocks);
        let _ = std::thread::Builder::new().name("memory ahead".into()).spawn(move || while self.memory.ahead(&self.dev) {});
    }

    /// What was let go and isn't gone yet: waiting for recordings, for the device; how many recordings are neither sent nor thrown away. (What waits and goes on growing is a leak.)
    pub fn resting(&self) -> [usize; 3] {
        self.garbage.count()
    }

    fn free_garbage(&self) {
        let done = self.finished();
        let rest::Due { over, lost } = self.garbage.due(|| self.open.last(), done, std::time::Instant::now());
        if let Some(n) = lost {
            gpu_log!(1, "recording {n} wasn't sent for half a minute: what was let go since doesn't wait for it any longer");
        }
        for g in over {
            // SAFETY: no submission names these any more.
            unsafe {
                match g {
                    Garbage::Image(i, m) => {
                        self.dev.destroy_image(i, None);
                        self.memory.free(&self.dev, m);
                    }
                    Garbage::View(v) => self.dev.destroy_image_view(v, None),
                    Garbage::Slots(first, count) => self.table.free(first, count),
                    Garbage::Buffer(b, m, address) => {
                        self.fault.freed(address);
                        self.dev.destroy_buffer(b, None);
                        self.memory.free(&self.dev, m);
                    }
                    Garbage::Tree(t) => self.trees.destroy_acceleration_structure(t, None),
                    Garbage::Other(x) => drop(x),
                    Garbage::Pipeline(p, parts) => {
                        self.dev.destroy_pipeline(p, None);
                        drop(parts);
                    }
                }
            }
        }
    }

    /// What the system leaves this program of the card's memory, and how much it uses.
    pub fn memory_budget(&self) -> Option<(u64, u64)> {
        self.memory.card_budget()
    }
    /// The blocks of memory by their kind, for test runs.
    pub fn memory_told(&self) -> Vec<String> {
        self.memory.told()
    }
    /// How much memory the card has.
    pub fn memory_of_the_card(&self) -> u64 {
        self.memory.card()
    }
    /// How much of it the system leaves this program, and how much that uses.
    pub fn card_budget(&self) -> Option<(u64, u64)> {
        self.memory.card_budget()
    }
    /// Bytes the system counts of the card's memory for this program beyond our own blocks: what the driver takes for itself.
    pub fn beside(&self) -> Option<i64> {
        self.memory.beside()
    }
    /// Blocks of the card's memory not taken, for the system's budget or a test's limit.
    pub fn memory_refused(&self) -> u64 {
        self.memory.refused.load(std::sync::atomic::Ordering::Relaxed)
    }
    /// Video memory in use by this layer and reserved from the device, in bytes.
    pub fn memory_used(&self) -> (u64, u64) {
        self.memory.used()
    }

    pub fn validating(&self) -> bool {
        self.debug.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::left_out;
    #[test]
    fn what_a_run_does_without() {
        assert!(left_out("robust, parts", "parts") && left_out("nan+robust", "robust") && !left_out("robust,parts", "rays") && !left_out("", "rays"));
        assert!(left_out("all", "rays") && left_out("all,-parts", "rays") && !left_out("all, -parts", "parts"));
        assert!(!left_out("all", "import") && left_out("all,import", "import") && !left_out("all", "nan"));
    }
}
