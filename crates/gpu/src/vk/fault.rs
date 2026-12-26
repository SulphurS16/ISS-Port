//! What is known when the device is lost: the address its programs reached for, and what lies there or lay there.

use super::Gpu;
use crate::gpu_log;
use ash::vk;
use parking_lot::Mutex;
use std::collections::{BTreeMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering::*};

/// Called once when the device is lost: whoever recorded its work may know more.
pub static TELL_MORE: std::sync::OnceLock<fn()> = std::sync::OnceLock::new();

#[derive(Default)]
pub(crate) struct Fault {
    get: Option<vk::PFN_vkGetDeviceFaultInfoEXT>,
    /// Buffers with addresses: where, how long, of which kind.
    there: Mutex<BTreeMap<u64, (u64, &'static str)>>,
    gone: Mutex<VecDeque<(u64, u64, &'static str)>>,
    said: AtomicBool,
    /// Whom to call then (`Gpu::when_lost`).
    then: std::sync::OnceLock<fn()>,
    /// Whom to call when the driver finds no memory for what has to be done (`Gpu::when_none_left`), and whether that was.
    short: std::sync::OnceLock<fn()>,
    told: AtomicBool,
}

/// Everything's place on the card, where the device tells (`GPU_ADDRESSES`): where, how long, what; the same of what is gone.
static PLACES: Mutex<BTreeMap<u64, (u64, String)>> = Mutex::new(BTreeMap::new());
static LEFT: Mutex<VecDeque<(u64, u64, String)>> = Mutex::new(VecDeque::new());

static NAMES: Mutex<BTreeMap<String, String>> = Mutex::new(BTreeMap::new());
fn named(what: &str) -> String {
    NAMES.lock().get(what).map_or(what.into(), |n| format!("{what} ({n})"))
}
pub(crate) fn call(image: u64, name: &str) {
    if !PLACES.lock().is_empty() {
        NAMES.lock().insert(format!("IMAGE {image:#x}"), name.into());
    }
}

static PIPELINES: Mutex<BTreeMap<u64, String>> = Mutex::new(BTreeMap::new());
pub(crate) fn call_pipeline(raw: u64, name: String) {
    PIPELINES.lock().insert(raw, name);
}

/// The device tells that something got a place, or lost it.
pub(crate) fn placed(address: u64, size: u64, what: String, here: bool) {
    if here {
        PLACES.lock().insert(address, (size, what));
    } else {
        let what = named(&PLACES.lock().remove(&address).map_or(what, |x| x.1));
        let mut l = LEFT.lock();
        l.push_back((address, size, what));
        if l.len() > 20_000 {
            l.pop_front();
        }
    }
}
fn place(a: u64) -> String {
    let l = PLACES.lock();
    if l.is_empty() {
        return String::new();
    }
    let here: Vec<_> = l.range(..=a).rev().take(64).filter(|(b, x)| a < *b + x.0).map(|(b, x)| format!("byte {} of {} at {b:#x}", a - b, named(&x.1))).take(4).collect();
    let gone: Vec<_> = LEFT.lock().iter().rev().enumerate().filter(|(_, x)| (x.0..x.0 + x.1).contains(&a)).map(|(i, x)| format!("byte {} of {} at {:#x}, gone {i} ago", a - x.0, x.2, x.0)).take(4).collect();
    let near = l.range(..=a).next_back().map(|(b, x)| format!("before it {} at {b:#x}, {} long", x.1, x.0)).into_iter().chain(l.range(a..).next().map(|(b, x)| format!("behind it {} at {b:#x}", x.1)));
    let all: Vec<String> = if here.is_empty() && gone.is_empty() { near.collect() } else { here.into_iter().chain(gone).collect() };
    format!("; {}", all.join("; "))
}

impl Fault {
    /// `known`: the device tells (`VK_EXT_device_fault`).
    pub fn new(instance: &ash::Instance, dev: &ash::Device, known: bool) -> Fault {
        // SAFETY: the extension's own function by its name.
        let get = known.then(|| unsafe { instance.get_device_proc_addr(dev.handle(), c"vkGetDeviceFaultInfoEXT".as_ptr()) }).flatten();
        // SAFETY: the name's own type.
        Fault { get: get.map(|f| unsafe { std::mem::transmute::<unsafe extern "system" fn(), vk::PFN_vkGetDeviceFaultInfoEXT>(f) }), ..Default::default() }
    }
    pub(crate) fn is_lost(&self) -> bool {
        self.said.load(Relaxed)
    }
    pub fn made(&self, address: u64, size: u64, what: &'static str) {
        if address != 0 {
            self.there.lock().insert(address, (size, what));
        }
    }
    pub fn freed(&self, address: u64) {
        if address == 0 {
            return;
        }
        if let Some((size, what)) = self.there.lock().remove(&address) {
            let mut g = self.gone.lock();
            g.push_back((address, size, what));
            if g.len() > 2000 {
                g.pop_front();
            }
        }
    }
    fn what(&self, a: u64) -> String {
        let l = self.there.lock();
        let before = l.range(..=a).next_back().map(|(b, (n, w))| (*b, *n, *w));
        if let Some((b, n, w)) = before.filter(|x| a < x.0 + x.1) {
            return format!("byte {} of a buffer of {n} ({w})", a - b);
        }
        if let Some(x) = self.gone.lock().iter().rev().find(|x| (x.0..x.0 + x.1).contains(&a)) {
            return format!("byte {} of a buffer of {} that is gone ({})", a - x.0, x.1, x.2);
        }
        before.map_or("before all buffers".into(), |(b, n, w)| format!("{} bytes behind the end of a buffer of {n} ({w})", a - b - n))
    }
}

impl Gpu {
    /// What to do once the device is lost: whoever notices it says what is known, then `f` is called on a thread of its own (the one that notices it may
    /// hold a queue). Nothing that waits for the device's work would ever go on by itself.
    pub fn when_lost(&self, f: fn()) {
        let _ = self.fault.then.set(f);
    }
    /// What to do once the driver has found no memory for work that has to be done, however often it was asked: `f` is called once, on a thread of its own.
    pub fn when_none_left(&self, f: fn()) {
        let _ = self.fault.short.set(f);
    }
    pub(crate) fn none_left(&self) {
        if self.fault.told.swap(true, Relaxed) {
            return;
        }
        gpu_log!(2, "the driver has had no memory for {} seconds", super::commands::PATIENT.as_secs());
        if let Some(f) = self.fault.short.get().copied() {
            let _ = std::thread::Builder::new().name("no memory".into()).spawn(f);
        }
    }
    /// For a test of that: as if it were lost now.
    pub fn as_if_lost(&self) {
        self.lost();
    }
    /// The device is lost: says what it knows of it, once.
    pub(crate) fn lost(&self) {
        if self.fault.said.swap(true, Relaxed) {
            return;
        }
        self.tell_lost();
        if let Some(f) = self.fault.then.get().copied() {
            let _ = std::thread::Builder::new().name("lost".into()).spawn(f);
        }
    }
    fn tell_lost(&self) {
        if let Some(f) = TELL_MORE.get() {
            f();
        }
        let Some(get) = self.fault.get else { return gpu_log!(2, "the device is lost; it doesn't say why") };
        let mut n = vk::DeviceFaultCountsEXT::default();
        // SAFETY: the extension's two-step question, with room for as much as it says.
        unsafe {
            let _ = get(self.dev.handle(), &mut n, std::ptr::null_mut());
            let mut at = vec![vk::DeviceFaultAddressInfoEXT::default(); n.address_info_count as usize];
            let mut own = vec![vk::DeviceFaultVendorInfoEXT::default(); n.vendor_info_count as usize];
            n.vendor_binary_size = 0;
            let mut info = vk::DeviceFaultInfoEXT { p_address_infos: at.as_mut_ptr(), p_vendor_infos: own.as_mut_ptr(), ..Default::default() };
            let _ = get(self.dev.handle(), &mut n, &mut info);
            gpu_log!(2, "the device is lost: {}", std::ffi::CStr::from_ptr(info.description.as_ptr()).to_string_lossy());
            for a in at.iter().take(n.address_info_count as usize) {
                // (Some name the place in a program that did it, not what it wanted to read.)
                use vk::DeviceFaultAddressTypeEXT as T;
                let program = [T::INSTRUCTION_POINTER_UNKNOWN, T::INSTRUCTION_POINTER_INVALID, T::INSTRUCTION_POINTER_FAULT].contains(&a.address_type);
                let what = if program { "a place in a program".into() } else { self.fault.what(a.reported_address) + &place(a.reported_address) };
                gpu_log!(2, "  {:?} at {:#x} (to {:#x}): {what}", a.address_type, a.reported_address, a.address_precision);
            }
            // (The last program each stage of either queue had begun or was done with.)
            if let Some(m) = &self.marks {
                let queues = [Some((*self.queue.lock(), "drawing's queue")), self.side.as_ref().map(|s| (*s.0.lock(), "the queue beside it"))];
                for (queue, name) in queues.into_iter().flatten() {
                    let mut l = vec![vk::CheckpointDataNV::default(); m.get_queue_checkpoint_data_len(queue)];
                    m.get_queue_checkpoint_data(queue, &mut l);
                    if l.is_empty() {
                        gpu_log!(2, "  {name} was at nothing");
                    }
                    for x in &l {
                        let p = x.p_checkpoint_marker as u64;
                        gpu_log!(2, "  {name}: {:?} was at {}", x.stage, PIPELINES.lock().get(&p).map_or(format!("pipeline {p:#x}"), |n| n.clone()));
                    }
                }
            }
            for v in own.iter().take(n.vendor_info_count as usize) {
                gpu_log!(2, "  {} ({:#x}, {:#x})", std::ffi::CStr::from_ptr(v.description.as_ptr()).to_string_lossy(), v.vendor_fault_code, v.vendor_fault_data);
            }
        }
    }
}
