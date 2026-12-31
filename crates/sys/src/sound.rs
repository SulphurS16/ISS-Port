//! Windows' own way to a sound device (WASAPI, shared with other programs), with no library between. (On other systems SDL has that part.)
//!
//! Until 2026-12-31 this went through SDL here too. In the owner's port of Shadow of the Colossus, which had it the same way, a player's onboard sound (a Realtek USB codec, which drops out now and then) was gone for
//! a moment three times, SDL never came back from closing it, and the game waited for a device that took nothing any more. Now:
//! - One thread plays. A device that is gone ends it with an error within a moment, and nothing of the game's waits for that (the crate `audio`).
//! - Another looks once a second whether what plays is still the device to play on. It is opened again only when that is another one now: gone, back, or the system's own choice changed. Others may come and go.
//! - A thread that doesn't come back from letting a device go is left alone, and another one plays.
//!
//! (From the owner's First Light port, `crates/sys/src/sound.rs`, of 2026-12-31. It has it from that port, `crates/runtime/src/sound_windows.rs`, d873ed6 to 42d100c, and that from their The Last Guardian port. New
//! here: what is worn on the head, `automatic`.)

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
use windows_sys::Win32::System::Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree};
use windows_sys::Win32::System::Threading::{AvSetMmThreadCharacteristicsW, CreateEventW, GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_TIME_CRITICAL, WaitForSingleObject};
use windows_sys::core::GUID;

const fn id(data1: u32, data2: u16, data3: u16, data4: [u8; 8]) -> GUID {
    GUID { data1, data2, data3, data4 }
}
const ENUMERATOR: GUID = id(0xBCDE_0395, 0xE52F, 0x467C, [0x8E, 0x3D, 0xC4, 0x57, 0x92, 0x91, 0x69, 0x2E]);
const ENUMERATOR_FUNCTIONS: GUID = id(0xA956_64D2, 0x9614, 0x4F35, [0xA7, 0x46, 0xDE, 0x8D, 0xB6, 0x36, 0x17, 0xE6]);
const CLIENT: GUID = id(0x1CB9_AD4C, 0xDBFA, 0x4C32, [0xB1, 0x78, 0xC2, 0xF5, 0x68, 0xA7, 0x03, 0xB2]);
const CLIENT_2: GUID = id(0x7267_78CD, 0xF60A, 0x4EDA, [0x82, 0xDE, 0xE4, 0x76, 0x10, 0xCD, 0x78, 0xAA]);
const RENDER: GUID = id(0xF294_ACFC, 0x3146, 0x4483, [0xA7, 0xBF, 0xAD, 0xDC, 0xA7, 0xC2, 0x60, 0xE2]);
/// Properties of a device: what it is called, and which speakers it has (a group of them and a number in it).
#[repr(C)]
struct Key(GUID, u32);
const NAME: Key = Key(id(0xA45C_254E, 0xDF1C, 0x4EFD, [0x80, 0x20, 0x67, 0xD1, 0x46, 0xA8, 0x50, 0xE0]), 14);
const SPEAKERS: Key = Key(id(0x1DA5_D803, 0xD492, 0x4EDD, [0x8C, 0x23, 0xE0, 0xC0, 0xFF, 0xEE, 0x7F, 0x0E]), 3);
/// What it looks like.
const SHAPE: Key = Key(SPEAKERS.0, 0);
/// Numbers with a point (KSDATAFORMAT_SUBTYPE_IEEE_FLOAT).
const FLOATS: GUID = id(3, 0, 0x10, [0x80, 0, 0, 0xAA, 0, 0x38, 0x9B, 0x71]);
/// It plays (eRender), for whatever isn't speech (eConsole), and is there now (DEVICE_STATE_ACTIVE).
const PLAYS: i32 = 0;
const ORDINARY: i32 = 0;
const THERE: u32 = 1;
/// The device is gone (AUDCLNT_E_DEVICE_INVALIDATED).
const GONE: i32 = 0x8889_0004u32 as i32;

type Result<T> = std::result::Result<T, String>;
/// An object of the system's, let go with this. Its functions by their places in its table.
struct Object(*mut c_void);
impl Drop for Object {
    fn drop(&mut self) {
        // SAFETY: held once by us.
        unsafe { self.function::<unsafe extern "system" fn(*mut c_void) -> u32>(2)(self.0) };
    }
}
impl Object {
    /// # Safety
    /// `F` is what the system's headers have at that place of this object's table.
    unsafe fn function<F: Copy>(&self, place: usize) -> F {
        const { assert!(size_of::<F>() == size_of::<usize>()) };
        // SAFETY: the caller's word.
        unsafe { std::mem::transmute_copy(&*(*(self.0 as *const *const usize)).add(place)) }
    }
    /// Another object that this one gives through a function whose last argument is where it goes.
    fn given(what: &str, f: impl FnOnce(*mut *mut c_void) -> i32) -> Result<Object> {
        let mut o = std::ptr::null_mut();
        good(what, f(&mut o))?;
        if o.is_null() { Err(format!("{what}: nothing came")) } else { Ok(Object(o)) }
    }
}
fn good(what: &str, r: i32) -> Result<()> {
    if r < 0 { Err(if r == GONE { "the device is gone".into() } else { format!("{what}: {r:#x}") }) } else { Ok(()) }
}

/// All devices, and the way to one.
struct Devices(Object);
/// One of them.
struct Device(Object);
impl Devices {
    fn new() -> Result<Devices> {
        // SAFETY: the system's objects on this thread (they may be there already), then a plain one of them.
        unsafe {
            CoInitializeEx(std::ptr::null(), COINIT_MULTITHREADED as u32);
            Object::given("Windows' list of sound devices", |to| CoCreateInstance(&ENUMERATOR, std::ptr::null_mut(), CLSCTX_ALL, &ENUMERATOR_FUNCTIONS, to)).map(Devices)
        }
    }
    /// The system's own choice.
    fn standard(&self) -> Result<Device> {
        // SAFETY: IMMDeviceEnumerator::GetDefaultAudioEndpoint.
        unsafe {
            let f = self.0.function::<unsafe extern "system" fn(*mut c_void, i32, i32, *mut *mut c_void) -> i32>(4);
            Object::given("the system's own sound device", |to| f(self.0.0, PLAYS, ORDINARY, to)).map(Device)
        }
    }
    fn by(&self, word: &str) -> Result<Device> {
        let wide: Vec<u16> = word.encode_utf16().chain([0]).collect();
        // SAFETY: IMMDeviceEnumerator::GetDevice, a text ending in a zero.
        unsafe {
            let f = self.0.function::<unsafe extern "system" fn(*mut c_void, *const u16, *mut *mut c_void) -> i32>(5);
            Object::given("a sound device", |to| f(self.0.0, wide.as_ptr(), to)).map(Device)
        }
    }
    fn all(&self) -> Result<Vec<Device>> {
        // SAFETY: IMMDeviceEnumerator::EnumAudioEndpoints, then the list's GetCount and Item.
        unsafe {
            let f = self.0.function::<unsafe extern "system" fn(*mut c_void, i32, u32, *mut *mut c_void) -> i32>(3);
            let l = Object::given("the sound devices", |to| f(self.0.0, PLAYS, THERE, to))?;
            let mut n = 0;
            good("the sound devices", l.function::<unsafe extern "system" fn(*mut c_void, *mut u32) -> i32>(3)(l.0, &mut n))?;
            let item = l.function::<unsafe extern "system" fn(*mut c_void, u32, *mut *mut c_void) -> i32>(4);
            // (One that goes this very moment is left out.)
            Ok((0..n).filter_map(|i| Object::given("a sound device", |to| item(l.0, i, to)).ok().map(Device)).collect())
        }
    }
}
impl Device {
    /// Windows' own word for it.
    fn word(&self) -> String {
        let mut p: *mut u16 = std::ptr::null_mut();
        // SAFETY: IMMDevice::GetId: a text of the system's, copied and given back.
        unsafe {
            if self.0.function::<unsafe extern "system" fn(*mut c_void, *mut *mut u16) -> i32>(5)(self.0.0, &mut p) < 0 || p.is_null() {
                return String::new();
            }
            let t = text(p);
            CoTaskMemFree(p.cast());
            t
        }
    }
    fn is_there(&self) -> bool {
        let mut s = 0;
        // SAFETY: IMMDevice::GetState.
        unsafe { self.0.function::<unsafe extern "system" fn(*mut c_void, *mut u32) -> i32>(6)(self.0.0, &mut s) >= 0 && s == THERE }
    }
    /// One of its properties: the number of its kind, and what it is (a number, or where a text lies, which is given back).
    fn property<T>(&self, k: &Key, f: impl FnOnce(u16, u64) -> Option<T>) -> Option<T> {
        // SAFETY: IMMDevice::OpenPropertyStore to read, IPropertyStore::GetValue into a PROPVARIANT (24 bytes: its kind, what it is from the eighth on).
        unsafe {
            let open = self.0.function::<unsafe extern "system" fn(*mut c_void, u32, *mut *mut c_void) -> i32>(4);
            let s = Object::given("a device's properties", |to| open(self.0.0, 0, to)).ok()?;
            let mut v = [0u64; 3];
            if s.function::<unsafe extern "system" fn(*mut c_void, *const Key, *mut [u64; 3]) -> i32>(5)(s.0, k, &mut v) < 0 {
                return None;
            }
            let kind = v[0] as u16;
            let r = f(kind, v[1]);
            if kind == TEXT {
                CoTaskMemFree(v[1] as *const c_void);
            }
            r
        }
    }
    fn name(&self) -> String {
        // SAFETY: a text of the system's.
        self.property(&NAME, |kind, v| (kind == TEXT && v != 0).then(|| unsafe { text(v as *const u16) })).unwrap_or_default()
    }
    /// The speakers that are there by Windows' own set-up, a bit for each; 0: nobody told it.
    fn speakers(&self) -> u32 {
        self.property(&SPEAKERS, |kind, v| (kind == NUMBER).then_some(v as u32)).unwrap_or(0)
    }
    /// Headphones or a headset (EndpointFormFactor).
    fn worn(&self) -> bool {
        self.property(&SHAPE, |kind, v| (kind == NUMBER).then_some(v as u32)).is_some_and(|s| matches!(s, 3 | 5))
    }
}
/// Kinds of properties (VT_LPWSTR, VT_UI4).
const TEXT: u16 = 31;
const NUMBER: u16 = 19;
/// # Safety
/// A text of the system's that ends in a zero.
unsafe fn text(p: *const u16) -> String {
    // SAFETY: the caller's word.
    unsafe {
        let n = (0..).take_while(|i| *p.add(*i) != 0).count();
        String::from_utf16_lossy(std::slice::from_raw_parts(p, n))
    }
}

/// The devices that can play, by name and by Windows' own word for each, and which one it would choose.
#[derive(Default, Debug, PartialEq, Eq)]
pub struct There {
    pub all: Vec<(String, String)>,
    pub standard: String,
}
/// What there is now.
pub fn look() -> Result<There> {
    let d = Devices::new()?;
    let all = d.all()?.iter().map(|d| (d.name(), d.word())).filter(|d| !d.0.is_empty()).collect();
    Ok(There { all, standard: d.standard().map(|d| d.word()).unwrap_or_default() })
}
impl There {
    /// The device to play on: the one of that name (or with it in its name), else the system's choice; and whether it is the one that was asked for.
    pub fn choose(&self, want: Option<&str>) -> (String, bool) {
        let want = want.map(str::to_lowercase);
        let named = want.as_ref().and_then(|w| self.all.iter().find(|d| d.0.to_lowercase() == *w).or_else(|| self.all.iter().find(|d| d.0.to_lowercase().contains(w))));
        match named {
            Some(d) => (d.1.clone(), true),
            None => (self.standard.clone(), want.is_none()),
        }
    }
    fn name(&self, word: &str) -> String {
        self.all.iter().find(|d| d.1 == word).map(|d| d.0.clone()).unwrap_or_default()
    }
}

/// The device that plays: Windows' word for it, whether it is the one that was asked for, or the system's own choice.
#[derive(Clone)]
struct Playing {
    word: String,
    asked: bool,
    own: bool,
}
impl Playing {
    /// Whether it still is the one to play on. (One that only stands in for another never is.)
    fn still(&self, d: &Devices) -> bool {
        if self.own { d.standard().is_ok_and(|d| d.word() == self.word) } else { self.asked && d.by(&self.word).is_ok_and(|d| d.is_there()) }
    }
}
static NOW: Mutex<Option<Playing>> = Mutex::new(None);
/// What the thread that looks saw last.
static SEEN: Mutex<Option<Arc<There>>> = Mutex::new(None);
fn watch() {
    static ON: AtomicBool = AtomicBool::new(false);
    if ON.swap(true, Relaxed) {
        return;
    }
    let looks = || {
        let d = Devices::new().ok();
        loop {
            std::thread::sleep(Duration::from_secs(1));
            // (All of them are looked at only when what plays isn't it any more: that takes 5 ms with ten devices.)
            let plays = NOW.lock().unwrap().clone();
            if plays.zip(d.as_ref()).is_some_and(|(p, d)| p.still(d)) {
                // (What was seen while it flickered no longer counts.)
                *SEEN.lock().unwrap() = None;
                continue;
            }
            if let Ok(t) = look() {
                *SEEN.lock().unwrap() = Some(Arc::new(t));
            }
        }
    };
    if std::thread::Builder::new().name("sound devices".into()).spawn(looks).is_err() {
        ON.store(false, Relaxed);
    }
}

/// A device that plays.
pub struct Opened {
    pub name: String,
    /// It is the one that was asked for.
    pub asked: bool,
    pub channels: usize,
    /// What it has itself: channels, samples a second, how many it takes at once.
    pub device: (usize, u32, u32),
}
/// As many channels as are heard: those of the device, but no more than there are speakers. (A screen or a receiver can take eight channels where only two speakers stand, and what comes from the middle and the sides was
/// never heard there. But what is `worn` on the head has two speakers always: where it takes eight channels Windows or its own driver makes sound from all around of them, and nothing is lost.)
fn automatic(has: usize, speakers: u32, worn: bool) -> usize {
    let speakers = if worn { 0 } else { speakers };
    let (back, side) = (speakers & 0x30 != 0, speakers & 0x600 != 0);
    match has {
        8.. if speakers == 0 || back && side => 8,
        6.. if speakers == 0 || back || side => 6,
        _ => 2,
    }
}
/// `ISS_SOUND_LOSES=<seconds>[,stuck]`, a test: a device that is gone after so long, or (`stuck`) takes nothing any more for five seconds.
fn loses() -> Option<(Duration, bool)> {
    let v = std::env::var("ISS_SOUND_LOSES").ok()?;
    let (s, how) = v.split_once(',').unwrap_or((&v, ""));
    Some((Duration::from_secs_f32(s.trim().parse().ok()?), how.trim() == "stuck"))
}

/// WAVEFORMATEXTENSIBLE, as it lies in memory.
#[repr(C, packed)]
struct Format {
    tag: u16,
    channels: u16,
    rate: u32,
    bytes_a_second: u32,
    bytes_a_sample: u16,
    bits: u16,
    more: u16,
    bits_that_count: u16,
    speakers: u32,
    kind: GUID,
}
struct Event(HANDLE);
impl Drop for Event {
    fn drop(&mut self) {
        // SAFETY: ours.
        unsafe { CloseHandle(self.0) };
    }
}
/// Fills in samples of so many channels.
pub type Mix<'a> = &'a mut dyn FnMut(&mut [f32], usize);
/// Tells when it goes: made after what it is told of, so before that.
struct Leaves<'a>(&'a mut dyn FnMut());
impl Drop for Leaves<'_> {
    fn drop(&mut self) {
        (self.0)();
    }
}

/// Plays what `mix` fills in on the device `want` names (None: the system's own choice), in `channels` channels (None: as many as are heard there) and `rate` samples a second, until `other` says that something else
/// is wanted, or the device to play on is another one now: Ok. Err: it can't, or it is gone. `opened` is told when it plays, `leaves` before the device is let go.
pub fn play(want: Option<&str>, channels: Option<usize>, rate: u32, mix: Mix, opened: &mut dyn FnMut(&Opened), other: &mut dyn FnMut() -> bool, leaves: &mut dyn FnMut()) -> Result<()> {
    let there = look()?;
    let (word, asked) = there.choose(want);
    *SEEN.lock().unwrap() = None;
    *NOW.lock().unwrap() = Some(Playing { word: word.clone(), asked, own: want.is_none() });
    watch();
    let devices = Devices::new()?;
    let device = if word.is_empty() { devices.standard()? } else { devices.by(&word)? };
    // SAFETY: as the system's headers have it: IMMDevice::Activate, then the functions of IAudioClient, IAudioClient2 and IAudioRenderClient by their places, with pointers to what lives here.
    unsafe {
        type Ask = unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> i32;
        type Number = unsafe extern "system" fn(*mut c_void, *mut u32) -> i32;
        type Plain = unsafe extern "system" fn(*mut c_void) -> i32;
        let activate = device.0.function::<unsafe extern "system" fn(*mut c_void, *const GUID, u32, *const c_void, *mut *mut c_void) -> i32>(3);
        let client = Object::given("the device", |to| activate(device.0.0, &CLIENT, CLSCTX_ALL, std::ptr::null(), to))?;
        // (For Windows' own sorting of programs: a game, AudioCategory_GameMedia.)
        let ask = client.function::<Ask>(0);
        if let Ok(c) = Object::given("the device", |to| ask(client.0, &CLIENT_2, to)) {
            let about: [u32; 4] = [16, 0, 7, 0];
            c.function::<unsafe extern "system" fn(*mut c_void, *const [u32; 4]) -> i32>(16)(c.0, &about);
        }
        let mut own: *mut Format = std::ptr::null_mut();
        good("the device's own way", client.function::<unsafe extern "system" fn(*mut c_void, *mut *mut Format) -> i32>(8)(client.0, &mut own))?;
        let (has, its_rate) = if own.is_null() { (2, rate) } else { ((*own).channels as usize, (*own).rate) };
        CoTaskMemFree(own.cast());
        let n = channels.unwrap_or_else(|| automatic(has, device.speakers(), device.worn()));
        // Front left and right; with the centre, the deep one and the sides; with the back as well.
        let speakers = match n {
            8 => 0x63F,
            6 => 0x60F,
            _ => 0x3,
        };
        let format = Format { tag: 0xFFFE, channels: n as u16, rate, bytes_a_second: rate * 4 * n as u32, bytes_a_sample: 4 * n as u16, bits: 32, more: 22, bits_that_count: 32, speakers, kind: FLOATS };
        // (Room for 40 ms; how much of it is used is decided below. It tells by an event when it wants more. Another rate or number of channels is Windows' to turn into the device's.)
        const SHARED: i32 = 0;
        const BY_EVENT: u32 = 0x0004_0000;
        const TURNED: u32 = 0x8000_0000 | 0x0800_0000;
        let begin = client.function::<unsafe extern "system" fn(*mut c_void, i32, u32, i64, i64, *const Format, *const GUID) -> i32>(3);
        good("the device's way with this sound", begin(client.0, SHARED, BY_EVENT | TURNED, 400_000, 0, &format, std::ptr::null()))?;
        let event = Event(CreateEventW(std::ptr::null(), 0, 0, std::ptr::null()));
        good("the device's event", client.function::<unsafe extern "system" fn(*mut c_void, HANDLE) -> i32>(13)(client.0, event.0))?;
        let serves = client.function::<Ask>(14);
        let render = Object::given("the device's room", |to| serves(client.0, &RENDER, to))?;
        let (mut total, mut period) = (0, 0i64);
        good("the device's room", client.function::<Number>(4)(client.0, &mut total))?;
        good("the device's steps", client.function::<unsafe extern "system" fn(*mut c_void, *mut i64, *mut i64) -> i32>(9)(client.0, &mut period, std::ptr::null_mut()))?;
        // (In samples: what the device takes at a time, 10 ms as a rule.)
        let period = ((period.max(0) as u64 * rate as u64 / 10_000_000) as u32).clamp(rate / 1000, (total / 2).max(rate / 1000));
        // It waits on the device's event and mixes a piece each time: before everything else, or a busy processor leaves the device without data.
        SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL);
        let (mut index, pro) = (0, "Pro Audio\0".encode_utf16().collect::<Vec<u16>>());
        AvSetMmThreadCharacteristicsW(pro.as_ptr(), &mut index);
        good("the device's start", client.function::<Plain>(10)(client.0))?;
        let stop = || client.function::<Plain>(11)(client.0);
        opened(&Opened { name: there.name(&word), asked, channels: n, device: (has, its_rate, period) });
        let _leaves = Leaves(leaves);
        let (waits, room, filled) = (client.function::<Number>(6), render.function::<unsafe extern "system" fn(*mut c_void, u32, *mut *mut f32) -> i32>(3), render.function::<unsafe extern "system" fn(*mut c_void, u32, u32) -> i32>(4));
        // Two pieces are kept ready, so that a sound is heard soon; more on a PC that was late with them.
        let mut ready = (2 * period).min(total);
        let mut buf = vec![0f32; total as usize * n];
        let (begun, loses) = (Instant::now(), loses());
        let (mut elsewhere, mut looked, mut taken) = (0u32, Instant::now(), Instant::now());
        loop {
            WaitForSingleObject(event.0, 100);
            if other() {
                stop();
                return Ok(());
            }
            // (Seen twice, so that a device that flickers settles first.)
            if looked.elapsed() >= Duration::from_secs(1) {
                looked = Instant::now();
                let seen = SEEN.lock().unwrap().clone();
                let now = seen.map(|s| s.choose(want).0).filter(|s| !s.is_empty());
                elsewhere = if now.is_some_and(|now| now != word) { elsewhere + 1 } else { 0 };
                if elsewhere >= 2 {
                    stop();
                    return Ok(());
                }
            }
            match loses {
                Some((after, true)) if begun.elapsed() > after && begun.elapsed() < after + Duration::from_secs(5) => continue,
                Some((after, false)) if begun.elapsed() > after => return good("a test", GONE),
                _ => {}
            }
            let mut waiting = 0;
            good("what waits for the device", waits(client.0, &mut waiting))?;
            if waiting == 0 && begun.elapsed() > Duration::from_secs(1) && ready < total {
                ready = (ready + period / 2).min(total);
            }
            let k = ready.saturating_sub(waiting);
            if k == 0 {
                // (One that takes nothing any more and doesn't say why.)
                if taken.elapsed() > Duration::from_secs(4) {
                    return Err("the device takes nothing any more".into());
                }
                continue;
            }
            taken = Instant::now();
            let out = &mut buf[..k as usize * n];
            mix(out, n);
            let mut to = std::ptr::null_mut();
            good("the device's room", room(render.0, k, &mut to))?;
            std::ptr::copy_nonoverlapping(out.as_ptr(), to, out.len());
            good("the device's room", filled(render.0, k, 0))?;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_format_is_as_long_as_windows_has_it() {
        assert_eq!((size_of::<Format>(), size_of::<Key>()), (40, 20));
    }
    #[test]
    fn no_more_channels_than_speakers() {
        // (Nothing known: as many as the device has.)
        assert_eq!([1, 2, 6, 8].map(|n| automatic(n, 0, false)), [2, 2, 6, 8]);
        // All of 7.1; 5.1 with its pair at the sides or at the back; two speakers behind a device that takes eight.
        assert_eq!([0x63F, 0x60F, 0x3F, 0x3].map(|s| automatic(8, s, false)), [8, 6, 6, 2]);
        assert_eq!(automatic(2, 0x63F, false), 2);
        // Headphones for which Windows makes 7.1 of two speakers, and plain ones.
        assert_eq!([8, 2].map(|n| automatic(n, 0x3, true)), [8, 2]);
    }
    #[test]
    fn the_device_asked_for_or_the_systems_own() {
        let d = |n: &str, i: &str| (n.to_string(), i.to_string());
        let mut t = There { all: vec![d("Speakers (Realtek USB2.0 Audio)", "a"), d("Headphones (Realtek USB2.0 Audio)", "b"), d("VG27B (NVIDIA High Definition Audio)", "c")], standard: "c".into() };
        assert_eq!(t.choose(None), ("c".into(), true));
        assert_eq!(t.choose(Some("headphones (realtek usb2.0 audio)")), ("b".into(), true));
        assert_eq!(t.choose(Some("VG27B")), ("c".into(), true));
        // Another one goes or comes: nothing changes for this one.
        t.all.remove(0);
        assert_eq!(t.choose(Some("Headphones (Realtek USB2.0 Audio)")), ("b".into(), true));
        // It goes itself: the system's own until it is back.
        t.all.remove(0);
        assert_eq!(t.choose(Some("Headphones (Realtek USB2.0 Audio)")), ("c".into(), false));
        assert_eq!(t.name("c"), "VG27B (NVIDIA High Definition Audio)");
    }
    /// What this PC has, and how long a look takes. Nothing is played. (`cargo test -p sys -- --ignored --nocapture what_this_pc`.)
    #[test]
    #[ignore]
    fn what_this_pc_has() {
        let (t, d) = (look().unwrap(), Devices::new().unwrap());
        for x in d.all().unwrap() {
            println!("{}: speakers {:#x}{}{}", x.name(), x.speakers(), if x.worn() { ", worn" } else { "" }, if x.word() == t.standard { ", the system's own choice" } else { "" });
        }
        let from = Instant::now();
        (0..50).for_each(|_| _ = look().unwrap());
        println!("{} devices, {:.2} ms a look", t.all.len(), from.elapsed().as_secs_f64() * 1e3 / 50.0);
        for own in [true, false] {
            let (p, from) = (Playing { word: t.standard.clone(), asked: true, own }, Instant::now());
            (0..50).for_each(|_| assert!(p.still(&d)));
            println!("{:.2} ms whether it is still that one", from.elapsed().as_secs_f64() * 1e3 / 50.0);
        }
    }
}
