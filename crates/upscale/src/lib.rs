//! Vendor upscalers -- NVIDIA DLSS, AMD FSR, Intel XeSS -- behind one interface: the picture at one size, where each point was
//! the frame before and its depth go in, the picture at the same or a larger size comes out. The backends (`dlss`, `fsr`, `xess`)
//! come from the owner's Shadow of the Colossus port by way of their Demon's Souls port (docs/PROVENANCE.md).
//!
//! The vendors' libraries are looked for in the folders given to `set_folders`: AMD's signed `amd_fidelityfx_loader_vk.dll` and
//! `amd_fidelityfx_upscaler_vk.dll`, Intel's `libxess.dll`, NVIDIA's `nvngx_dlss.dll` (with the driver's NGX). They are the
//! owner's, never in Git. Everything here is an extra: without a library, or on a device or system it isn't made for, the method
//! says why it can't and the game goes on without.
//!
//! (The makers' libraries keep their own licenses. The port's, the GNU GPL, has an additional permission to be combined with DLSS
//! and XeSS: docs/license.md.)

use ash::vk;
use std::ffi::{CStr, CString, c_void};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

#[macro_export]
#[doc(hidden)]
macro_rules! say {
    ($($a:tt)*) => { gpu::say(0, &format!($($a)*)) };
}
#[macro_export]
#[doc(hidden)]
macro_rules! complain {
    ($($a:tt)*) => { gpu::say(1, &format!($($a)*)) };
}

pub mod dlss;
pub mod fsr;
#[cfg(windows)]
mod queues;
pub mod xess;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Method {
    Off = 0,
    Dlss = 1,
    Fsr = 2,
    Xess = 3,
}

impl Method {
    pub fn parse(s: &str) -> Option<Method> {
        Some(match s {
            "off" => Method::Off,
            "dlss" => Method::Dlss,
            "fsr" => Method::Fsr,
            "xess" => Method::Xess,
            _ => return None,
        })
    }

    pub fn vendor_name(self) -> &'static str {
        match self {
            Method::Off => "none",
            Method::Dlss => "NVIDIA DLSS",
            Method::Fsr => "AMD FSR",
            Method::Xess => "Intel XeSS",
        }
    }

    /// The method's native mode's name.
    pub fn name(self) -> &'static str {
        match self {
            Method::Off => "off",
            Method::Dlss => "DLAA",
            Method::Fsr => "FSR Native AA",
            Method::Xess => "XeSS Native AA",
        }
    }

    /// The method's name for a render size and an output size: the native
    /// mode's at the same size, else the quality mode the ratio is
    /// ("DLSS Quality": 1/1.5).
    pub fn name_for(self, render: (u32, u32), output: (u32, u32)) -> String {
        let r = render.0 as f32 / output.0.max(1) as f32;
        if r >= 0.99 || self == Method::Off {
            return self.name().to_string();
        }
        let short = match self {
            Method::Dlss => "DLSS",
            Method::Fsr => "FSR",
            Method::Xess => "XeSS",
            Method::Off => "off",
        };
        let mode = match r {
            r if r >= 0.72 => "Ultra Quality",
            r if r >= 0.62 => "Quality",
            r if r >= 0.54 => "Balanced",
            r if r >= 0.42 => "Performance",
            _ => "Ultra Performance",
        };
        format!("{short} {mode}")
    }
}

static GPU: OnceLock<&'static gpu::Gpu> = OnceLock::new();
/// The renderer's side of it (`queues.rs`, `fsr.rs`).
pub(crate) fn gpu() -> Option<&'static gpu::Gpu> {
    GPU.get().copied()
}
/// The device the libraries work on.
pub(crate) struct Device {
    pub instance: ash::Instance,
    pub pdev: vk::PhysicalDevice,
    pub device: ash::Device,
}
static DEVICE: OnceLock<Device> = OnceLock::new();
pub(crate) fn device() -> &'static Device {
    DEVICE.get().expect("a device for the upscalers")
}
/// Takes the device the port has opened.
pub fn attach(g: &'static gpu::Gpu) {
    let _ = GPU.set(g);
    let r = g.raw();
    let _ = DEVICE.set(Device { instance: r.instance.clone(), pdev: r.physical, device: r.device.clone() });
}

/// Who keeps note of the steps around the making of the device.
pub trait Notes: Sync {
    /// It is about to be made with what DLSS asks for, where NVIDIA's driver may end the program. And: that is over, one way or the other.
    fn begins(&self);
    fn over(&self);
    /// One is left out of this run, and why.
    fn left_out(&self, m: Method, why: &str);
}
/// What the libraries that are there want of the device before it is opened, and what is done where it can't be made so.
///
/// (NVIDIA's driver says no now and then to a device with what DLSS asks for, "Initialization of an object has failed", where it said yes a moment before: seen by players of the owner's Demon's Souls port with
/// drivers of the RTX 50. So it is asked up to three times. Then the device is made without that, then without Intel's as well; AMD's asks for nothing. After that port, 11f11376 and ee2faa7f.)
pub struct Wishes(pub &'static dyn Notes);
/// How often NVIDIA's driver has said no, and the pauses before it is asked again.
static NOES: AtomicU32 = AtomicU32::new(0);
const AGAIN_AFTER: [u64; 2] = [250, 1000];
impl gpu::Extras for Wishes {
    fn instance(&self) -> Vec<CString> {
        dlss::extensions().0.into_iter().chain(xess::instance_extensions()).collect()
    }
    fn device(&self, i: vk::Instance, p: vk::PhysicalDevice) -> Vec<CString> {
        dlss::extensions().1.into_iter().chain(xess::device_extensions(i, p)).collect()
    }
    fn features(&self, i: vk::Instance, p: vk::PhysicalDevice) -> Vec<(vk::StructureType, *const c_void)> {
        let mut l = xess::device_features(i, p);
        if available(Method::Fsr).is_ok() {
            l.extend(fsr::features());
        }
        l
    }
    /// (`ISS_DLSS_DEVICE`, tests: `refuse`, as if NVIDIA's driver said no; `refuse2`, twice and then yes; `crash`, as if it ended the program; `hold`, time to end it from outside. `ISS_XESS_DEVICE=refuse`: no
    /// with XeSS's as well.)
    fn making(&self, with: &[&CStr], make: &mut dyn FnMut()) {
        let test = |k: &str| std::env::var(k).unwrap_or_default();
        if asks(Method::Xess) && test("ISS_XESS_DEVICE") == "refuse" {
            return;
        }
        if !with.contains(&c"VK_NVX_binary_import") {
            return make();
        }
        self.0.begins();
        match test("ISS_DLSS_DEVICE").as_str() {
            "refuse" => {}
            "refuse2" if NOES.load(Relaxed) < 2 => {}
            "crash" => std::process::abort(),
            "hold" => std::thread::sleep(std::time::Duration::from_secs(30)),
            _ => make(),
        }
        self.0.over();
    }
    /// The one that asks for the most is left out next.
    fn less(&self, why: &str) -> bool {
        let Some(m) = [Method::Dlss, Method::Xess].into_iter().find(|m| asks(*m)) else { return false };
        if m == Method::Dlss
            && let Some(&ms) = AGAIN_AFTER.get(NOES.fetch_add(1, Relaxed) as usize)
        {
            complain!("the graphics driver said no to the device with what DLSS asks for ({why}): it is asked again in {ms} ms");
            std::thread::sleep(std::time::Duration::from_millis(ms));
            return true;
        }
        refuse(m, why);
        self.0.left_out(m, why);
        true
    }
}

/// Where the libraries lie, and a folder NVIDIA's may keep files in.
static FOLDERS: OnceLock<(Vec<std::path::PathBuf>, std::path::PathBuf)> = OnceLock::new();
pub fn set_folders(libraries: Vec<std::path::PathBuf>, files: std::path::PathBuf) {
    let _ = FOLDERS.set((libraries, files));
}
fn folders() -> Vec<std::path::PathBuf> {
    FOLDERS.get().map(|f| f.0.clone()).unwrap_or_default()
}
pub(crate) fn ngx_dir() -> std::path::PathBuf {
    FOLDERS.get().map(|f| f.1.clone()).unwrap_or_else(std::env::temp_dir)
}

/// The program's folder.
pub(crate) fn exe_dir() -> Option<std::path::PathBuf> {
    std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.to_path_buf()))
}

/// Methods this run goes without, and why: the device is made without what they ask for, so they can't be had before the next start.
static REFUSED: std::sync::Mutex<Vec<(Method, String)>> = std::sync::Mutex::new(Vec::new());
pub fn refuse(m: Method, why: &str) {
    complain!("{} is left out this time: {why}", m.vendor_name());
    REFUSED.lock().unwrap_or_else(|e| e.into_inner()).push((m, why.to_string()));
}
pub fn refused(m: Method) -> Option<String> {
    REFUSED.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|r| r.0 == m).map(|r| r.1.clone())
}
/// Whether one asks for something of the device that is made next.
pub fn asks(m: Method) -> bool {
    refused(m).is_none()
        && match m {
            Method::Dlss => !dlss::extensions().1.is_empty(),
            Method::Xess => folders().iter().any(|d| d.join("libxess.dll").is_file()),
            _ => false,
        }
}

/// Why one can't be had now, where the player can do something about it: it stands in the lists all the same.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Lack {
    /// NVIDIA's own file for DLSS isn't there, on a card that can do it.
    File,
    /// The device couldn't be made with it: the next start may try it again.
    Start,
}
pub fn lack(m: Method) -> Option<Lack> {
    match m {
        Method::Dlss if refused(m).is_none() => available(m).is_err_and(|why| why == NO_FILE).then_some(Lack::File),
        _ => refused(m).map(|_| Lack::Start),
    }
}

/// Whether `m` can run on this PC as far as can be told before its first
/// use: its libraries are present, and for DLSS an NVIDIA graphics card
/// whose driver has NGX. Err: why not.
pub fn available(m: Method) -> Result<(), String> {
    if let Some(why) = refused(m) {
        return Err(why);
    }
    let has = |name: &str| folders().iter().any(|d| d.join(name).is_file());
    match m {
        Method::Off => Ok(()),
        Method::Fsr => {
            if has("amd_fidelityfx_loader_vk.dll") && has("amd_fidelityfx_upscaler_vk.dll") {
                microsofts(&has)
            } else {
                Err("AMD FSR's libraries are not in the upscalers folder".into())
            }
        }
        Method::Xess => {
            if has("libxess.dll") {
                microsofts(&has)
            } else {
                Err("Intel XeSS's libxess.dll is not in the upscalers folder".into())
            }
        }
        Method::Dlss => {
            let Some(c) = DEVICE.get() else { return Err("the graphics device is not started yet".into()) };
            if unsafe { c.instance.get_physical_device_properties(c.pdev) }.vendor_id != 0x10DE {
                return Err("NVIDIA DLSS needs an NVIDIA RTX graphics card".into());
            }
            if !dlss::has_ngx() {
                return Err("this NVIDIA driver has no NGX (DLSS needs an RTX card and a recent driver)".into());
            }
            if has_dlss_file() { Ok(()) } else { Err(NO_FILE.into()) }
        }
    }
}

/// What AMD's and Intel's libraries are built upon: Microsoft's runtime for C++, which nearly every PC has from some other program, but a fresh Windows doesn't. (From the owner's First Light port,
/// ecb6602.)
fn microsofts(beside: &dyn Fn(&str) -> bool) -> Result<(), String> {
    if !cfg!(windows) {
        return Ok(());
    }
    let system = std::env::var_os("SystemRoot").map(|r| std::path::Path::new(&r).join("System32"));
    let lacks = |n: &str| !beside(n) && system.as_ref().is_some_and(|s| !s.join(n).is_file());
    match ["msvcp140.dll", "vcruntime140.dll", "vcruntime140_1.dll"].into_iter().find(|n| lacks(n)) {
        None => Ok(()),
        Some(n) => Err(format!("it needs Microsoft's Visual C++ runtime, which this PC lacks ({n})")),
    }
}

/// NVIDIA's own library for DLSS, which isn't part of the port: the player has it from NVIDIA.
const NVIDIAS_FILE: &str = "nvngx_dlss.dll";
const NO_FILE: &str = "NVIDIA's nvngx_dlss.dll is not in the upscalers folder";
/// Whether NVIDIA's own file for DLSS is there.
pub fn has_dlss_file() -> bool {
    exe_dir().into_iter().chain(folders()).any(|d| d.join(NVIDIAS_FILE).is_file())
}

/// A vendor library from the upscalers folders, loaded (kept for the
/// session), its folder searched for its own dependencies.
pub(crate) fn load_library(name: &str) -> Result<isize, String> {
    let dirs = folders();
    for d in &dirs {
        let p = d.join(name);
        if p.is_file() {
            return load_path(&p);
        }
    }
    Err(format!("{name} not found in {}", dirs.iter().map(|d| d.display().to_string()).collect::<Vec<_>>().join(", ")))
}

/// A library by its path, loaded for the session, its folder searched for its own dependencies.
#[cfg(windows)]
pub(crate) fn load_path(p: &std::path::Path) -> Result<isize, String> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::System::LibraryLoader::{LOAD_LIBRARY_SEARCH_DEFAULT_DIRS, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LoadLibraryExW};
    let w: Vec<u16> = p.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    // SAFETY: a path ending in a zero; the library is a vendor's, its initializers theirs.
    let h = unsafe { LoadLibraryExW(w.as_ptr(), std::ptr::null_mut(), LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_DEFAULT_DIRS) };
    if h.is_null() {
        return Err(format!("{} would not load ({})", p.display(), std::io::Error::last_os_error()));
    }
    crate::say!("upscaler: {} loaded", p.display());
    Ok(h as isize)
}
/// A library by its path, loaded for the session (the system's loader finds what it needs beside it through its own search path).
#[cfg(not(windows))]
pub(crate) fn load_path(p: &std::path::Path) -> Result<isize, String> {
    // SAFETY: the library is a vendor's, its initializers theirs.
    let l = unsafe { libloading::os::unix::Library::new(p) }.map_err(|e| format!("{} would not load ({e})", p.display()))?;
    crate::say!("upscaler: {} loaded", p.display());
    Ok(l.into_raw() as isize)
}

/// An export of a library `load_library` gave.
#[cfg(windows)]
pub(crate) fn symbol(lib: isize, name: &str) -> Result<*const std::ffi::c_void, String> {
    use windows_sys::Win32::System::LibraryLoader::GetProcAddress;
    let c = std::ffi::CString::new(name).unwrap();
    // SAFETY: a module `load_path` loaded and keeps; the name ends in a zero.
    match unsafe { GetProcAddress(lib as _, c.as_ptr() as *const u8) } {
        Some(f) => Ok(f as *const std::ffi::c_void),
        None => Err(format!("no {name} export")),
    }
}
/// An export of a library `load_library` gave.
#[cfg(not(windows))]
pub(crate) fn symbol(lib: isize, name: &str) -> Result<*const std::ffi::c_void, String> {
    // SAFETY: the handle `load_path` gave, kept for the session (never closed: the library stays as long as the program).
    let l = std::mem::ManuallyDrop::new(unsafe { libloading::os::unix::Library::from_raw(lib as *mut std::ffi::c_void) });
    let c = std::ffi::CString::new(name).unwrap();
    // SAFETY: only the address is taken; the caller gives it its type.
    unsafe { l.get::<*const std::ffi::c_void>(c.as_bytes_with_nul()) }.map(|s| *s).map_err(|_| format!("no {name} export"))
}

/// C's `wchar_t`: 16 bits on Windows, 32 elsewhere.
#[cfg(windows)]
pub(crate) type WChar = u16;
#[cfg(not(windows))]
pub(crate) type WChar = u32;

/// A path as the vendors' libraries take it: `wchar_t`s, ending in a zero.
pub(crate) fn wide(s: &std::ffi::OsStr) -> Vec<WChar> {
    #[cfg(windows)]
    let w: Vec<WChar> = std::os::windows::ffi::OsStrExt::encode_wide(s).collect();
    #[cfg(not(windows))]
    let w: Vec<WChar> = s.to_string_lossy().chars().map(|c| c as WChar).collect();
    w.into_iter().chain(std::iter::once(0)).collect()
}

// ---------------------------------------------------------------------------
// What a backend gets

#[derive(Clone, Copy, Debug)]
pub struct Img {
    pub image: vk::Image,
    pub view: vk::ImageView,
    pub format: vk::Format,
    /// The image's extent (may exceed the render size: padded targets).
    pub width: u32,
    pub height: u32,
}

impl Img {
    pub fn of(i: &gpu::Image, v: &gpu::View) -> Img {
        Img { image: i.raw().0, view: v.raw(), format: i.raw().1, width: i.desc.width, height: i.desc.height }
    }
}

/// What a vendor upscaler gets each frame; images in the general layout.
pub struct Frame<'a> {
    pub color: &'a Img,
    /// The motion in pixels, previous minus current (times `mv_scale`).
    pub mv: &'a Img,
    /// The depth as R32F, reversed (1 near, 0 far).
    pub depth: &'a Img,
    /// R8: where the history is to be trusted less (FSR's reactive mask,
    /// XeSS's responsive mask, DLSS's bias towards the current colour).
    pub mask: Option<&'a Img>,
    /// One point (R32F): what the picture's light is multiplied by to be shown (`Key::exposed`).
    pub exposure: Option<&'a Img>,
    /// The image it writes.
    pub output: &'a Img,
    /// The render size (the inputs' region) and the output size.
    pub size: (u32, u32),
    pub out_size: (u32, u32),
    pub jitter: (f32, f32),
    pub mv_scale: (f32, f32),
    pub reset: bool,
    pub dt_ms: f32,
    /// The camera's planes, and its vertical field of view in radians.
    pub near: f32,
    pub far: f32,
    pub fov_y: f32,
    /// How many metres one of the world's units is.
    pub metres: f32,
}

/// How a backend is made: the render and output sizes and its input (LDR:
/// the finished picture, not the lit scene).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Key {
    pub render: (u32, u32),
    pub output: (u32, u32),
    pub ldr: bool,
    /// Each frame brings its exposure (`Frame::exposure`); else the method finds one of its own.
    pub exposed: bool,
    /// Each frame brings its mask (`Frame::mask`).
    pub masked: bool,
    /// DLSS's model, by its preset's number (0: NVIDIA's choice for each mode).
    pub preset: u32,
}

pub trait Backend: Send {
    fn evaluate(&mut self, cb: vk::CommandBuffer, f: &Frame) -> Result<(), String>;
}

/// The render sizes (the smallest, the largest) `m` takes for a result of `output` in the mode `render` stands for; None: any. It may take
/// a while the first time (the library starts): for a thread of its own.
pub fn range(m: Method, render: (u32, u32), output: (u32, u32)) -> Result<Option<((u32, u32), (u32, u32))>, String> {
    match m {
        Method::Dlss => dlss::range(render, output).map(Some),
        Method::Xess => xess::range(render, output),
        _ => Ok(None),
    }
}

pub fn make(m: Method, k: Key) -> Result<Box<dyn Backend>, String> {
    match m {
        Method::Fsr => Ok(Box::new(fsr::Fsr::new(k)?)),
        Method::Dlss => Ok(Box::new(dlss::Dlss::new(k)?)),
        Method::Xess => Ok(Box::new(xess::Xess::new(k)?)),
        Method::Off => Err("no upscaler".into()),
    }
}
