//! SDL 3: windows, controllers and sound devices, the same on every system. It is built from its own source into the program (`sdl3-sys`).
//!
//! Windows and their events belong to the program's first thread (some systems insist); controllers and sound may be used from any.
//! (From the owner's First Light port, `crates/sdl`, where SDL's library is a file of its own.)

use std::ffi::{CStr, CString, c_char, c_void};
use std::path::PathBuf;

// (Whose build puts the library into the program.)
use sdl3_sys as _;

type Thing = *mut c_void;
type Wanted = unsafe extern "C" fn(Thing, Thing, i32, i32);
type Picked = unsafe extern "C" fn(Thing, *const *const c_char, i32);

macro_rules! functions {
    ($($name:ident = $c:literal, fn($($a:ty),*) $(-> $r:ty)?;)*) => {
        struct Doors { $($name: unsafe extern "C" fn($($a),*) $(-> $r)?,)* }
        static DOORS: Doors = {
            // (SDL's functions by their names, as its headers declare them.)
            unsafe extern "C" { $(#[link_name = $c] fn $name($(_: $a),*) $(-> $r)?;)* }
            Doors { $($name,)* }
        };
    };
}
functions! {
    init = "SDL_Init", fn(u32) -> bool;
    quit = "SDL_Quit", fn();
    error = "SDL_GetError", fn() -> *const c_char;
    hint = "SDL_SetHint", fn(*const c_char, *const c_char) -> bool;
    version = "SDL_GetVersion", fn() -> i32;
    about = "SDL_SetAppMetadata", fn(*const c_char, *const c_char, *const c_char) -> bool;
    window = "SDL_CreateWindow", fn(*const c_char, i32, i32, u64) -> Thing;
    show = "SDL_ShowWindow", fn(Thing) -> bool;
    pixels = "SDL_GetWindowSizeInPixels", fn(Thing, *mut i32, *mut i32) -> bool;
    fullscreen = "SDL_SetWindowFullscreen", fn(Thing, bool) -> bool;
    fullscreen_mode = "SDL_SetWindowFullscreenMode", fn(Thing, *const DisplayMode) -> bool;
    size_is = "SDL_SetWindowSize", fn(Thing, i32, i32) -> bool;
    place_is = "SDL_SetWindowPosition", fn(Thing, i32, i32) -> bool;
    settled = "SDL_SyncWindow", fn(Thing) -> bool;
    displays = "SDL_GetDisplays", fn(*mut i32) -> *mut u32;
    display_name = "SDL_GetDisplayName", fn(u32) -> *const c_char;
    display_room = "SDL_GetDisplayUsableBounds", fn(u32, *mut [i32; 4]) -> bool;
    display_modes = "SDL_GetFullscreenDisplayModes", fn(u32, *mut i32) -> *mut *const DisplayMode;
    display = "SDL_GetDisplayForWindow", fn(Thing) -> u32;
    display_mode = "SDL_GetCurrentDisplayMode", fn(u32) -> *const DisplayMode;
    first_display = "SDL_GetPrimaryDisplay", fn() -> u32;
    desktop_mode = "SDL_GetDesktopDisplayMode", fn(u32) -> *const DisplayMode;
    properties = "SDL_GetWindowProperties", fn(Thing) -> u32;
    pointer = "SDL_GetPointerProperty", fn(u32, *const c_char, Thing) -> Thing;
    display_properties = "SDL_GetDisplayProperties", fn(u32) -> u32;
    yes_or_no = "SDL_GetBooleanProperty", fn(u32, *const c_char, bool) -> bool;
    surface = "SDL_Vulkan_CreateSurface", fn(Thing, Thing, *const c_void, *mut u64) -> bool;
    event = "SDL_WaitEventTimeout", fn(*mut Raw, i32) -> bool;
    hide = "SDL_HideWindow", fn(Thing) -> bool;
    raise = "SDL_RaiseWindow", fn(Thing) -> bool;
    restore = "SDL_RestoreWindow", fn(Thing) -> bool;
    least = "SDL_SetWindowMinimumSize", fn(Thing, i32, i32) -> bool;
    scale = "SDL_GetWindowDisplayScale", fn(Thing) -> f32;
    text_on = "SDL_StartTextInput", fn(Thing) -> bool;
    text_off = "SDL_StopTextInput", fn(Thing) -> bool;
    clipboard = "SDL_GetClipboardText", fn() -> *mut c_char;
    key_there = "SDL_GetKeyFromScancode", fn(i32, u16, bool) -> u32;
    key_called = "SDL_GetKeyName", fn(u32) -> *const c_char;
    icon = "SDL_SetWindowIcon", fn(Thing, Thing) -> bool;
    canvas = "SDL_CreateSurfaceFrom", fn(i32, i32, u32, *const c_void, i32) -> Thing;
    canvas_gone = "SDL_DestroySurface", fn(Thing);
    canvas_of = "SDL_GetWindowSurface", fn(Thing) -> Thing;
    canvas_on = "SDL_BlitSurface", fn(Thing, *const c_void, Thing, *const c_void) -> bool;
    canvas_shows = "SDL_UpdateWindowSurface", fn(Thing) -> bool;
    folder = "SDL_ShowOpenFolderDialog", fn(Picked, Thing, Thing, *const c_char, bool);
    url = "SDL_OpenURL", fn(*const c_char) -> bool;
    push = "SDL_PushEvent", fn(*const Raw) -> bool;
    message = "SDL_ShowSimpleMessageBox", fn(u32, *const c_char, *const c_char, Thing) -> bool;
    cursor_shows = "SDL_ShowCursor", fn() -> bool;
    cursor_hides = "SDL_HideCursor", fn() -> bool;
    relative_mouse = "SDL_SetWindowRelativeMouseMode", fn(Thing, bool) -> bool;
    put_mouse = "SDL_WarpMouseInWindow", fn(Thing, f32, f32);
    pad_open = "SDL_OpenGamepad", fn(u32) -> Thing;
    pad_close = "SDL_CloseGamepad", fn(Thing);
    pad_name = "SDL_GetGamepadName", fn(Thing) -> *const c_char;
    pad_kind = "SDL_GetGamepadType", fn(Thing) -> i32;
    pads_read = "SDL_UpdateGamepads", fn();
    pad_axis = "SDL_GetGamepadAxis", fn(Thing, i32) -> i16;
    pad_button = "SDL_GetGamepadButton", fn(Thing, i32) -> bool;
    pad_touch = "SDL_GetGamepadTouchpadFinger", fn(Thing, i32, i32, *mut bool, *mut f32, *mut f32, *mut f32) -> bool;
    pad_has_sensor = "SDL_GamepadHasSensor", fn(Thing, i32) -> bool;
    pad_sensor_on = "SDL_SetGamepadSensorEnabled", fn(Thing, i32, bool) -> bool;
    pad_sensor = "SDL_GetGamepadSensorData", fn(Thing, i32, *mut f32, i32) -> bool;
    pad_rumble = "SDL_RumbleGamepad", fn(Thing, u16, u16, u32) -> bool;
    pad_light = "SDL_SetGamepadLED", fn(Thing, u8, u8, u8) -> bool;
    sound_open = "SDL_OpenAudioDeviceStream", fn(u32, *const Spec, Option<Wanted>, Thing) -> Thing;
    sound_format = "SDL_GetAudioDeviceFormat", fn(u32, *mut Spec, *mut i32) -> bool;
    sound_goes = "SDL_ResumeAudioStreamDevice", fn(Thing) -> bool;
    sound_put = "SDL_PutAudioStreamData", fn(Thing, *const c_void, i32) -> bool;
    sound_close = "SDL_DestroyAudioStream", fn(Thing);
    sound_list = "SDL_GetAudioPlaybackDevices", fn(*mut i32) -> *mut u32;
    sound_name = "SDL_GetAudioDeviceName", fn(u32) -> *const c_char;
    free = "SDL_free", fn(Thing);
    locales = "SDL_GetPreferredLocales", fn(*mut i32) -> *mut *const [*const c_char; 2];
}
fn sdl() -> &'static Doors {
    &DOORS
}
fn why() -> String {
    // SAFETY: SDL's own text, copied at once.
    unsafe { CStr::from_ptr((sdl().error)()).to_string_lossy().into_owned() }
}
fn c(text: &str) -> CString {
    CString::new(text).unwrap_or_default()
}

/// Which SDL it is.
pub fn version() -> String {
    // SAFETY: a plain question.
    let v = unsafe { (sdl().version)() };
    format!("{}.{}.{}", v / 1_000_000, v / 1000 % 1000, v % 1000)
}

pub const VIDEO: u32 = 0x20;
pub const SOUND: u32 = 0x10;
pub const PADS: u32 = 0x2000;
/// A wish for how SDL behaves, before `start`.
pub fn hint(name: &str, value: &str) {
    // SAFETY: both are copied.
    unsafe { (sdl().hint)(c(name).as_ptr(), c(value).as_ptr()) };
}
/// Starts parts of SDL; by the program's first thread.
pub fn start(name: &str, parts: u32) -> Result<(), String> {
    // SAFETY: as above.
    unsafe {
        (sdl().about)(c(name).as_ptr(), std::ptr::null(), std::ptr::null());
        if (sdl().init)(parts) { Ok(()) } else { Err(why()) }
    }
}
pub fn stop() {
    // SAFETY: nobody uses it any more: the program ends.
    unsafe { (sdl().quit)() }
}

// --- Windows --------------------------------------------------------------------------------------------------------------------

#[derive(Clone, Copy)]
pub struct Window(Thing);
// SAFETY: SDL names a window by this; who may do what with it is said at each function.
unsafe impl Send for Window {}
unsafe impl Sync for Window {}

/// SDL_DisplayMode whole: what is read here, the rate as a fraction, and a pointer of SDL's own.
const MODE_SIZE: usize = 40;
#[repr(C, align(8))]
struct ModeRaw([u8; MODE_SIZE]);
/// SDL_DisplayMode, as far as it is read here.
#[repr(C)]
struct DisplayMode {
    display: u32,
    format: u32,
    size: [i32; 2],
    density: f32,
    rate: f32,
}

impl DisplayMode {
    fn points(&self) -> [u32; 2] {
        self.size.map(|n| (n.max(0) as f32 * self.density.max(1.0)).round() as u32)
    }
}
/// A size and rate a screen can be set to.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Mode {
    pub size: [u32; 2],
    /// Pictures a second.
    pub rate: f32,
}
/// A screen, as it is connected and set now.
#[derive(Clone, PartialEq, Debug)]
pub struct Screen {
    id: u32,
    pub name: String,
    /// The system's main one.
    pub first: bool,
    /// How the desktop has it.
    pub desktop: Mode,
    /// It is set to HDR.
    pub hdr: bool,
}
/// The screens, the system's main one first. By the program's first thread (here and below).
pub fn screens() -> Vec<Screen> {
    let mut n = 0;
    // SAFETY: SDL's lists, copied and given back; its texts are copied at once.
    unsafe {
        let l = (sdl().displays)(&mut n);
        if l.is_null() {
            return Vec::new();
        }
        let main = (sdl().first_display)();
        let one = |id: u32| {
            let m = (sdl().desktop_mode)(id).as_ref()?;
            let name = (sdl().display_name)(id);
            let name = if name.is_null() { String::new() } else { CStr::from_ptr(name).to_string_lossy().trim().to_string() };
            let desktop = Mode { size: m.points(), rate: m.rate };
            let hdr = (sdl().yes_or_no)((sdl().display_properties)(id), c"SDL.display.HDR_enabled".as_ptr(), false);
            (desktop.size[0] >= 320 && desktop.size[1] >= 200).then_some(Screen { id, name, first: id == main, desktop, hdr })
        };
        let mut out: Vec<Screen> = (0..n.max(0) as usize).filter_map(|i| one(*l.add(i))).collect();
        (sdl().free)(l.cast());
        out.sort_by_key(|s| !s.first);
        out
    }
}
impl Screen {
    /// What it can be set to, the largest and quickest first.
    pub fn modes(&self) -> Vec<Mode> {
        self.each_mode(|m| Some(Mode { size: m.points(), rate: m.rate }))
    }
    fn each_mode<T>(&self, mut f: impl FnMut(&DisplayMode) -> Option<T>) -> Vec<T> {
        let mut n = 0;
        // SAFETY: as above.
        unsafe {
            let l = (sdl().display_modes)(self.id, &mut n);
            if l.is_null() {
                return Vec::new();
            }
            let out = (0..n.max(0) as usize).filter_map(|i| (*l.add(i)).as_ref().and_then(&mut f)).collect();
            (sdl().free)(l.cast());
            out
        }
    }
}
/// How a window lies on a screen.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum How {
    /// In a frame of the system's, with so many points inside; smaller where the screen hasn't the room.
    Framed([u32; 2]),
    /// Over the whole screen, which stays as the desktop has it.
    Over,
    /// The screen is the window's alone and set to this, until the window is left.
    Alone(Mode),
}
impl Window {
    /// One that was opened by SDL elsewhere in the program.
    ///
    /// # Safety
    /// It lives as long as this is used.
    pub unsafe fn of(raw: *mut c_void) -> Window {
        Window(raw)
    }
    /// How many pictures a second the display it is on shows (0: not known). By the program's first thread.
    pub fn rate(self) -> f32 {
        // SAFETY: SDL's own memory, read at once.
        unsafe { (sdl().display_mode)((sdl().display)(self.0)).as_ref().map_or(0.0, |m| m.rate) }
    }
    /// A window for Vulkan that can be resized, not shown yet. `quiet`: it never takes the keyboard and stands in no list of windows.
    pub fn new(title: &str, width: i32, height: i32, quiet: bool) -> Result<Window, String> {
        const HIDDEN: u64 = 8;
        const RESIZABLE: u64 = 0x20;
        const ALL_PIXELS: u64 = 0x2000;
        const UTILITY: u64 = 0x2_0000;
        const VULKAN: u64 = 0x1000_0000;
        const NOT_FOCUSABLE: u64 = 0x8000_0000;
        let flags = HIDDEN | RESIZABLE | ALL_PIXELS | VULKAN | if quiet { UTILITY | NOT_FOCUSABLE } else { 0 };
        // SAFETY: the title is copied.
        let w = unsafe { (sdl().window)(c(title).as_ptr(), width, height, flags) };
        if w.is_null() { Err(why()) } else { Ok(Window(w)) }
    }
    /// A window for pictures made by the processor (`picture`): it needs no graphics driver.
    pub fn plain(title: &str, width: i32, height: i32, quiet: bool) -> Result<Window, String> {
        // (Hidden, resizable, all pixels; quiet as above.)
        let flags = 8 | 0x20 | 0x2000 | if quiet { 0x2_0000 | 0x8000_0000 } else { 0 };
        // SAFETY: the title is copied.
        let w = unsafe { (sdl().window)(c(title).as_ptr(), width, height, flags) };
        if w.is_null() { Err(why()) } else { Ok(Window(w)) }
    }
    pub fn show(self) {
        // SAFETY: the window is never closed before the program ends (here and below).
        unsafe { (sdl().show)(self.0) };
    }
    pub fn hide(self) {
        unsafe { (sdl().hide)(self.0) };
    }
    /// Shown again, and in front.
    pub fn raise(self) {
        unsafe {
            (sdl().show)(self.0);
            (sdl().restore)(self.0);
            (sdl().raise)(self.0);
        }
    }
    /// It gets no smaller than this (the desktop's units).
    pub fn at_least(self, width: i32, height: i32) {
        unsafe { (sdl().least)(self.0, width, height) };
    }
    /// How many pixels the system has for a ninety-sixth of an inch where the window is.
    pub fn scale(self) -> f32 {
        let k = unsafe { (sdl().scale)(self.0) };
        if k > 0.0 { k } else { 1.0 }
    }
    /// How large the screen it is on is (the desktop's units).
    pub fn screen_size(self) -> Option<[i32; 2]> {
        // SAFETY: SDL's own memory, read at once.
        unsafe { (sdl().desktop_mode)((sdl().display)(self.0)).as_ref().map(|m| m.size) }
    }
    /// So large inside its frame, in the middle of its screen (the desktop's units).
    pub fn resize(self, width: i32, height: i32) {
        unsafe {
            (sdl().size_is)(self.0, width, height);
            let middle = (0x2FFF_0000 | (sdl().display)(self.0)) as i32;
            (sdl().place_is)(self.0, middle, middle);
        }
    }
    /// What is typed comes as text (`Event::Text`), until told otherwise.
    pub fn typing(self, on: bool) {
        unsafe { if on { (sdl().text_on)(self.0) } else { (sdl().text_off)(self.0) } };
    }
    /// Shows a picture as large as the window's own (`size`): 0xFFRRGGBB a point, rows from the top.
    pub fn picture(self, px: &[u32], w: usize, h: usize) -> bool {
        with(px, w, h, |s| unsafe {
            let to = (sdl().canvas_of)(self.0);
            !to.is_null() && (sdl().canvas_on)(s, std::ptr::null(), to, std::ptr::null()) && (sdl().canvas_shows)(self.0)
        })
    }
    /// The picture on its title bar and the taskbar: 0xAARRGGBB a point.
    pub fn icon(self, px: &[u32], w: usize, h: usize) {
        // (SDL copies it.)
        with(px, w, h, |s| unsafe { (sdl().icon)(self.0, s) });
    }
    /// Has the player pick a folder in the system's own dialog, which begins at `from`. The answer (None: none was picked) comes on a thread of the system's.
    pub fn pick_folder(self, from: Option<&std::path::Path>, done: impl FnOnce(Option<PathBuf>) + Send + 'static) {
        type Done = Box<dyn FnOnce(Option<PathBuf>) + Send>;
        unsafe extern "C" fn picked(done: Thing, l: *const *const c_char, _: i32) {
            // SAFETY: the box given below, once; a list of texts that ends with nothing, or none at all.
            unsafe {
                let done = Box::from_raw(done as *mut Done);
                let first = if l.is_null() { std::ptr::null() } else { *l };
                done((!first.is_null()).then(|| PathBuf::from(CStr::from_ptr(first).to_string_lossy().into_owned())));
            }
        }
        let done: Box<Done> = Box::new(Box::new(done));
        let from = from.and_then(|p| p.to_str()).map(c);
        // SAFETY: the box is given away.
        unsafe { (sdl().folder)(picked, Box::into_raw(done) as Thing, self.0, from.as_ref().map_or(std::ptr::null(), |f| f.as_ptr()), false) };
    }
    /// Its size in pixels. (From any thread: SDL only looks it up.)
    pub fn size(self) -> (u32, u32) {
        let (mut w, mut h) = (0, 0);
        unsafe { (sdl().pixels)(self.0, &mut w, &mut h) };
        (w.max(0) as u32, h.max(0) as u32)
    }
    /// Puts it on a screen in one of the three ways. By the program's first thread.
    pub fn put(self, on: &Screen, how: How) -> Result<(), String> {
        // SDL's word for "in the middle of that screen".
        let middle = (0x2FFF_0000 | on.id) as i32;
        let ok = |r: bool| if r { Ok(()) } else { Err(why()) };
        // SAFETY: the window lives; SDL copies what it is handed.
        unsafe {
            let s = sdl();
            let mode = match how {
                How::Alone(m) => {
                    let mut raw = [0u8; MODE_SIZE];
                    let found = on.each_mode(|o| {
                        (o.points() == m.size && (o.rate - m.rate).abs() < 0.01).then(|| std::ptr::copy_nonoverlapping(o as *const DisplayMode as *const u8, raw.as_mut_ptr(), MODE_SIZE))
                    });
                    if found.is_empty() {
                        return Err(format!("{} has no {}x{} at {:.2}", on.name, m.size[0], m.size[1], m.rate));
                    }
                    Some(ModeRaw(raw))
                }
                _ => None,
            };
            if let How::Framed(size) = how {
                ok((s.fullscreen)(self.0, false))?;
                (s.settled)(self.0);
                // (With the frame's own height and the bars of the desktop left out.)
                let mut room = [0i32; 4];
                let density = (s.desktop_mode)(on.id).as_ref().map_or(1.0, |m| m.density.max(1.0));
                let wants = size.map(|n| n as f32 / density);
                let mut by = 1f32;
                if (s.display_room)(on.id, &mut room) {
                    by = by.min(room[2] as f32 * 0.98 / wants[0]).min(room[3] as f32 * 0.94 / wants[1]);
                }
                ok((s.size_is)(self.0, (wants[0] * by).round() as i32, (wants[1] * by).round() as i32))?;
                return ok((s.place_is)(self.0, middle, middle));
            }
            // (It goes over the screen it is on.)
            if (s.display)(self.0) != on.id {
                (s.fullscreen)(self.0, false);
                (s.settled)(self.0);
                ok((s.place_is)(self.0, middle, middle))?;
                (s.settled)(self.0);
            }
            ok((s.fullscreen_mode)(self.0, mode.as_ref().map_or(std::ptr::null(), |m| m.0.as_ptr() as *const DisplayMode)))?;
            ok((s.fullscreen)(self.0, true))
        }
    }
    /// The mouse kept to the window, its pointer hidden, and its moves told as they come from the device (for looking round).
    pub fn relative_mouse(self, on: bool) {
        unsafe { (sdl().relative_mouse)(self.0, on) };
    }
    /// Puts the mouse's pointer into the middle of the window.
    pub fn mouse_to_the_middle(self) {
        let (w, h) = self.size();
        unsafe { (sdl().put_mouse)(self.0, w as f32 * 0.5, h as f32 * 0.5) };
    }
    /// What Windows calls it; 0 elsewhere.
    pub fn handle(self) -> usize {
        unsafe { (sdl().pointer)((sdl().properties)(self.0), c"SDL.window.win32.hwnd".as_ptr(), std::ptr::null_mut()) as usize }
    }
    /// Its surface for an instance of Vulkan's.
    pub fn surface(self, instance: usize) -> Result<u64, String> {
        let mut s = 0;
        // SAFETY: the caller's instance.
        if unsafe { (sdl().surface)(self.0, instance as Thing, std::ptr::null(), &mut s) } { Ok(s) } else { Err(why()) }
    }
}
/// The languages the player's system speaks, the best first, as in `de-DE` or `fr`.
pub fn languages() -> Vec<String> {
    let mut n = 0;
    // SAFETY: SDL's list, copied and given back.
    unsafe {
        let l = (sdl().locales)(&mut n);
        if l.is_null() {
            return Vec::new();
        }
let text = |p: *const c_char| (!p.is_null()).then(|| CStr::from_ptr(p).to_string_lossy().into_owned());
        let one = |[language, country]: [*const c_char; 2]| text(language).map(|a| text(country).map_or(a.clone(), |b| format!("{a}-{b}")));
        let out = (0..n.max(0) as usize).filter_map(|i| one(**l.add(i))).collect();
        (sdl().free)(l.cast());
        out
    }
}
/// A picture of ours as one of SDL's for the time of `f`.
fn with(px: &[u32], w: usize, h: usize, f: impl FnOnce(Thing) -> bool) -> bool {
    assert!(w > 0 && h > 0 && px.len() >= w * h);
    let kind = if px[..w * h].iter().all(|p| p >> 24 == 255) { 0x1616_1804 } else { 0x1636_2004 };
    // SAFETY: SDL only reads the points, and only until its picture is given back below.
    unsafe {
        let s = (sdl().canvas)(w as i32, h as i32, kind, px.as_ptr() as *const c_void, (w * 4) as i32);
        if s.is_null() {
            return false;
        }
        let r = f(s);
        (sdl().canvas_gone)(s);
        r
    }
}
/// Wakes whoever waits in `next`, from any thread (it gets an `Other`).
pub fn wake() {
    let mut e = Raw([0; 128]);
    // (The first of the numbers SDL leaves to programs.)
    e.0[..4].copy_from_slice(&0x8000u32.to_ne_bytes());
    // SAFETY: SDL copies it.
    unsafe { (sdl().push)(&e) };
}
/// Opens a folder or a page of the web with whatever the player has for it.
pub fn open(what: &str) -> bool {
    // SAFETY: a text.
    unsafe { (sdl().url)(c(what).as_ptr()) }
}
/// A box of the system's with a text, until the player has read it. (For where there is no picture to show it in.)
pub fn message(title: &str, text: &str) -> bool {
    // SAFETY: two texts, no window.
    unsafe { (sdl().message)(0x10, c(title).as_ptr(), c(text).as_ptr(), std::ptr::null_mut()) }
}
/// What stands on a key of the player's keyboard, by its place (USB's number; on the thread that has the window).
pub fn sign(place: u16) -> Option<String> {
    // SAFETY: plain questions; SDL's own text, copied at once.
    unsafe {
        let key = (sdl().key_there)(place as i32, 0, false);
        let name = (sdl().key_called)(key);
        (key != 0 && !name.is_null()).then(|| CStr::from_ptr(name).to_string_lossy().into_owned()).filter(|n| !n.is_empty())
    }
}
/// The text the player has copied somewhere.
pub fn clipboard() -> String {
    // SAFETY: SDL's own text, copied and given back.
    unsafe {
        let p = (sdl().clipboard)();
        if p.is_null() {
            return String::new();
        }
        let t = CStr::from_ptr(p).to_string_lossy().into_owned();
        (sdl().free)(p.cast());
        t
    }
}
pub fn cursor(shows: bool) {
    // SAFETY: plain calls, by the first thread.
    unsafe { if shows { (sdl().cursor_shows)() } else { (sdl().cursor_hides)() } };
}

#[repr(C, align(8))]
struct Raw([u8; 128]);
impl Raw {
    fn get<T: Copy>(&self, at: usize) -> T {
        assert!(at + size_of::<T>() <= 128);
        // SAFETY: within it; plain numbers.
        unsafe { (self.0.as_ptr().add(at) as *const T).read_unaligned() }
    }
}
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// The window is closed, or the system asks for an end.
    Quit,
    /// The window's size in pixels changed, or it has to be drawn again.
    Size,
    Minimized(bool),
    /// The window gets the keyboard, or loses it.
    Focus(bool),
    /// `code`: the key by its place (USB's numbers), `mods`: SDL's bits of shift and the like.
    Key { code: u32, mods: u16, down: bool, again: bool },
    /// The mouse: where it is, and how far it moved.
    Mouse { at: (f32, f32), by: (f32, f32) },
    /// 1 left, 2 middle, 3 right, 4 and 5 at the side.
    Button { number: u8, down: bool },
    Wheel { x: f32, y: f32 },
    /// Letters that were typed (`Window::typing`).
    Text(String),
    /// Screens came, went or were set otherwise.
    Displays,
    PadCame(u32),
    PadWent(u32),
    /// A button of a controller went down (bit `button` of its `Stand`).
    PadButton { pad: u32, button: u8 },
    Other,
}
/// What happens next, waited for at most so many milliseconds. Only for the thread that started SDL.
pub fn next(wait: i32) -> Option<Event> {
    let mut e = Raw([0; 128]);
    // SAFETY: SDL fills it.
    if !unsafe { (sdl().event)(&mut e, wait) } {
        return None;
    }
    Some(match e.get::<u32>(0) {
        0x100 | 0x210 => Event::Quit,
        0x204 | 0x207 => Event::Size,
        0x209 => Event::Minimized(true),
        0x20a | 0x20b => Event::Minimized(false),
        0x20e => Event::Focus(true),
        0x20f => Event::Focus(false),
        k @ (0x300 | 0x301) => Event::Key { code: e.get(24), mods: e.get(32), down: k == 0x300, again: e.get::<u8>(37) != 0 },
        0x400 => Event::Mouse { at: (e.get(28), e.get(32)), by: (e.get(36), e.get(40)) },
        k @ (0x401 | 0x402) => Event::Button { number: e.get(24), down: k == 0x401 },
        0x403 => Event::Wheel { x: e.get(24), y: e.get(28) },
        0x303 => Event::Text(match e.get::<*const c_char>(24) {
            p if p.is_null() => String::new(),
            // SAFETY: SDL's own text, copied before the next event.
            p => unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned(),
        }),
        0x151..=0x15F => Event::Displays,
        0x651 => Event::PadButton { pad: e.get(16), button: e.get(20) },
        0x653 => Event::PadCame(e.get(16)),
        0x654 => Event::PadWent(e.get(16)),
        _ => Event::Other,
    })
}

// --- Controllers ----------------------------------------------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Xbox,
    Ps4,
    Ps5,
    Other,
}
/// How a controller stands. Buttons have a bit each, in SDL's order: south, east, west, north, back, guide, start, left and right stick,
/// left and right shoulder, up, down, left, right of the cross, one more, four paddles, the touchpad.
#[derive(Clone, Copy, Default, Debug)]
pub struct Stand {
    pub buttons: u32,
    /// Left x and y, right x and y (down is more), left and right trigger (0 to the largest).
    pub axes: [i16; 6],
    /// Fingers on the touchpad, from 0 to 1.
    pub fingers: [Option<(f32, f32)>; 2],
    /// Radians a second round its three axes, and metres a second by a second along them.
    pub turning: Option<[f32; 3]>,
    pub pushed: Option<[f32; 3]>,
}
pub struct Pad {
    raw: Thing,
    pub id: u32,
    pub name: String,
    pub kind: Kind,
    sensors: [bool; 2],
}
// SAFETY: SDL locks what it knows of controllers itself.
unsafe impl Send for Pad {}
unsafe impl Sync for Pad {}
const PUSHED: i32 = 1;
const TURNING: i32 = 2;

impl Pad {
    pub fn open(id: u32) -> Result<Pad, String> {
        // SAFETY: closed only when this is dropped (here and below).
        unsafe {
            let raw = (sdl().pad_open)(id);
            if raw.is_null() {
                return Err(why());
            }
            let name = (sdl().pad_name)(raw);
            let name = if name.is_null() { "a controller".into() } else { CStr::from_ptr(name).to_string_lossy().into_owned() };
            let kind = match (sdl().pad_kind)(raw) {
                2 | 3 => Kind::Xbox,
                5 => Kind::Ps4,
                6 => Kind::Ps5,
                _ => Kind::Other,
            };
            let sensors = [TURNING, PUSHED].map(|s| (sdl().pad_has_sensor)(raw, s) && (sdl().pad_sensor_on)(raw, s, true));
            Ok(Pad { raw, id, name, kind, sensors })
        }
    }
    pub fn stand(&self) -> Stand {
        let s = sdl();
        unsafe {
            let buttons = (0..21).filter(|b| (s.pad_button)(self.raw, *b)).fold(0, |a, b| a | 1 << b);
            let axes = std::array::from_fn(|i| (s.pad_axis)(self.raw, i as i32));
            let fingers = std::array::from_fn(|i| {
                let (mut down, mut x, mut y, mut p) = (false, 0.0, 0.0, 0.0);
                ((s.pad_touch)(self.raw, 0, i as i32, &mut down, &mut x, &mut y, &mut p) && down).then_some((x, y))
            });
            let sensor = |there: bool, kind: i32| {
                let mut v = [0f32; 3];
                (there && (s.pad_sensor)(self.raw, kind, v.as_mut_ptr(), 3)).then_some(v)
            };
            Stand { buttons, axes, fingers, turning: sensor(self.sensors[0], TURNING), pushed: sensor(self.sensors[1], PUSHED) }
        }
    }
    /// Shakes it: the large motor and the small one, until told otherwise (at most two seconds).
    pub fn rumble(&self, large: u8, small: u8) {
        unsafe { (sdl().pad_rumble)(self.raw, large as u16 * 257, small as u16 * 257, 2000) };
    }
    pub fn light(&self, [r, g, b]: [u8; 3]) {
        unsafe { (sdl().pad_light)(self.raw, r, g, b) };
    }
}
impl Drop for Pad {
    fn drop(&mut self) {
        unsafe { (sdl().pad_close)(self.raw) }
    }
}
/// Asks all controllers how they stand just now.
pub fn read_pads() {
    // SAFETY: from any thread, as SDL says.
    unsafe { (sdl().pads_read)() }
}

// --- Sound ----------------------------------------------------------------------------------------------------------------------

#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
struct Spec {
    format: u32,
    channels: i32,
    rate: i32,
}
/// Whoever gives a device its samples: called by the device's own thread for so many numbers (all channels together).
pub type Give = fn(&mut [f32]);
/// The default device, whichever that is at the time.
pub const DEFAULT: u32 = 0xFFFF_FFFF;

/// How many channels a device has.
pub fn channels(device: u32) -> Option<u32> {
    let (mut s, mut n) = (Spec::default(), 0);
    // SAFETY: filled by SDL.
    unsafe { (sdl().sound_format)(device, &mut s, &mut n) }.then_some(s.channels.max(1) as u32)
}
/// The devices that can play, by number and name.
pub fn sounds() -> Vec<(u32, String)> {
    let mut n = 0;
    // SAFETY: SDL's list, copied and given back; its texts are copied at once.
    unsafe {
        let l = (sdl().sound_list)(&mut n);
        if l.is_null() {
            return Vec::new();
        }
        let out = (0..n.max(0) as usize).map(|i| *l.add(i)).map(|d| (d, (sdl().sound_name)(d))).map(|(d, t)| (d, if t.is_null() { String::new() } else { CStr::from_ptr(t).to_string_lossy().into_owned() })).collect();
        (sdl().free)(l.cast());
        out
    }
}
pub struct Sound(Thing);
// SAFETY: SDL locks a stream itself.
unsafe impl Send for Sound {}
impl Sound {
    /// Begins to play on a device; SDL goes along when the default device becomes another. Numbers from -1 to 1.
    pub fn open(device: u32, channels: u32, rate: u32, give: Give) -> Result<Sound, String> {
        const F32: u32 = 0x8120;
        unsafe extern "C" fn wanted(give: Thing, stream: Thing, more: i32, _all: i32) {
            // SAFETY: the function handed over below; SDL copies the samples.
            unsafe {
                let give = std::mem::transmute::<Thing, Give>(give);
                let mut room = [0f32; 2048];
                let mut left = more.max(0) as usize / 4;
                while left > 0 {
                    let n = left.min(room.len());
                    give(&mut room[..n]);
                    (sdl().sound_put)(stream, room.as_ptr() as *const c_void, (n * 4) as i32);
                    left -= n;
                }
            }
        }
        let spec = Spec { format: F32, channels: channels as i32, rate: rate as i32 };
        // SAFETY: the function lives as long as the program.
        unsafe {
            let s = (sdl().sound_open)(device, &spec, Some(wanted), give as Thing);
            if s.is_null() || !(sdl().sound_goes)(s) {
                return Err(why());
            }
            Ok(Sound(s))
        }
    }
}
impl Drop for Sound {
    fn drop(&mut self) {
        // SAFETY: made by `open`.
        unsafe { (sdl().sound_close)(self.0) }
    }
}
