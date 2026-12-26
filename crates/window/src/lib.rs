//! The port's window, through SDL 3: the same on every system. What draws in it comes from outside (`surface`).
//!
//! All of this belongs to the thread the process began with: some systems let no other have windows.

pub mod pads;

use sdl3_sys::everything::*;
use std::ffi::{CStr, CString};

pub struct Wish<'a> {
    pub title: &'a str,
    /// In pixels, until it is put somewhere (`Window::put`).
    pub size: (u32, u32),
    /// For test runs: behind all other windows and kept there, never in front, never with the keyboard or the mouse; the screen
    /// saver is left alone.
    pub behind: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Event {
    /// The player wants it closed.
    Close,
    /// Another size, in pixels.
    Size(u32, u32),
    /// In front or no longer.
    Front(bool),
    /// A key by its place (USB's numbers), SDL's bits of Shift and the like; `again`: held for so long that it repeats.
    Key { place: u32, mods: u16, down: bool, again: bool },
    /// The mouse: where it is in the window, and how far it moved, in its own counts while it turns the camera (`Window::raw_mouse`).
    Mouse { at: (f32, f32), by: (f32, f32) },
    /// 1 left, 2 the middle one, 3 right, 4 and 5 at the side.
    Button { number: u8, down: bool },
    /// Notches of the wheel, up is more.
    Wheel(f32),
    PadCame(u32),
    PadWent(u32),
    /// A button of a controller went down (its bit in `pads::Stand`).
    PadButton { pad: u32, button: u8 },
}

pub struct Window {
    raw: *mut SDL_Window,
    behind: bool,
}

fn error(what: &str) -> String {
    // SAFETY: SDL's own text, copied at once.
    format!("{what}: {}", unsafe { CStr::from_ptr(SDL_GetError()) }.to_string_lossy())
}

pub use sdl::{How, Mode, Screen, languages, message};
/// What stands on each key of the player's keyboard, by its place: asked by the window's thread when the window comes and whenever another keyboard is chosen, for whoever wants to know.
static SIGNS: std::sync::Mutex<Vec<Option<String>>> = std::sync::Mutex::new(Vec::new());
fn learn_signs() {
    *SIGNS.lock().unwrap() = (0..256).map(sdl::sign).collect();
}
pub fn sign(place: u16) -> Option<String> {
    SIGNS.lock().unwrap().get(place as usize)?.clone()
}
/// The screens there are, each with what it can be set to, the system's main one first. (Before the first window too.)
pub fn screens() -> Vec<(Screen, Vec<Mode>)> {
    // SAFETY: the video part is counted, and let go again.
    unsafe {
        if !SDL_InitSubSystem(SDL_INIT_VIDEO) {
            return Vec::new();
        }
        let l = sdl::screens().into_iter().map(|s| (s.modes(), s)).map(|(m, s)| (s, m)).collect();
        SDL_QuitSubSystem(SDL_INIT_VIDEO);
        l
    }
}

impl Window {
    /// Puts it on a screen: in a frame, over all of it, or with the screen set to a size and rate of its own.
    pub fn put(&self, on: &Screen, how: How) -> Result<(), String> {
        // SAFETY: ours, there as long as this is.
        unsafe { sdl::Window::of(self.raw.cast()) }.put(on, how)
    }
    /// The mouse's pointer in its middle.
    pub fn mouse_to_the_middle(&self) {
        // SAFETY: as above.
        unsafe { sdl::Window::of(self.raw.cast()) }.mouse_to_the_middle();
    }
    /// Pictures a second its display shows, in thousandths (0: not known).
    pub fn rate(&self) -> u32 {
        // SAFETY: SDL's own description of the mode, copied at once.
        unsafe { SDL_GetCurrentDisplayMode(SDL_GetDisplayForWindow(self.raw)).as_ref() }.map_or(0, |m| (m.refresh_rate as f64 * 1e3).round() as u32)
    }
    /// Whether the display it is on is set to HDR in the system. (What the graphics driver offers doesn't say so: NVIDIA's offers HDR for every display that could.)
    pub fn hdr(&self) -> bool {
        // SAFETY: the window's own properties.
        unsafe { SDL_GetBooleanProperty(SDL_GetWindowProperties(self.raw), SDL_PROP_WINDOW_HDR_ENABLED_BOOLEAN, false) }
    }
    /// Of a display set to HDR: how bright the system has ordinary white there, and the brightest there is, in nits. (Of any other: 80 and 80.)
    pub fn light(&self) -> (f32, f32) {
        // SAFETY: the window's own properties; SDL answers with the value given where it has none.
        let (white, over) = unsafe {
            let p = SDL_GetWindowProperties(self.raw);
            (SDL_GetFloatProperty(p, SDL_PROP_WINDOW_SDR_WHITE_LEVEL_FLOAT, 1.0), SDL_GetFloatProperty(p, SDL_PROP_WINDOW_HDR_HEADROOM_FLOAT, 1.0))
        };
        (white * 80.0, white * over.max(1.0) * 80.0)
    }
    pub fn open(w: &Wish) -> Result<Window, String> {
        let title = CString::new(w.title).map_err(|e| e.to_string())?;
        // SAFETY: SDL's own rules: this thread alone uses its video part.
        unsafe {
            if w.behind {
                SDL_SetHint(SDL_HINT_WINDOW_ACTIVATE_WHEN_SHOWN, c"0".as_ptr());
                SDL_SetHint(SDL_HINT_WINDOW_ACTIVATE_WHEN_RAISED, c"0".as_ptr());
                SDL_SetHint(SDL_HINT_VIDEO_ALLOW_SCREENSAVER, c"1".as_ptr());
            }
            // (What a controller says while another program is in front is for that one. The mouse's own counts, untouched by the system's speed for the pointer.)
            SDL_SetHint(SDL_HINT_JOYSTICK_ALLOW_BACKGROUND_EVENTS, c"0".as_ptr());
            SDL_SetHint(SDL_HINT_MOUSE_RELATIVE_SYSTEM_SCALE, c"0".as_ptr());
            if !SDL_InitSubSystem(SDL_INIT_VIDEO) {
                return Err(error("no display"));
            }
            // (Test runs never look at the player's devices.)
            if !w.behind {
                SDL_InitSubSystem(SDL_INIT_GAMEPAD);
            }
            let mut flags = SDL_WINDOW_VULKAN | SDL_WINDOW_HIDDEN | SDL_WINDOW_HIGH_PIXEL_DENSITY;
            flags |= if w.behind { SDL_WINDOW_NOT_FOCUSABLE | SDL_WINDOW_UTILITY } else { SDL_WINDOW_RESIZABLE };
            let raw = SDL_CreateWindow(title.as_ptr(), w.size.0 as i32, w.size.1 as i32, flags);
            if raw.is_null() {
                return Err(error("no window"));
            }
            let win = Window { raw, behind: w.behind };
            if w.behind {
                behind::keep(raw);
            }
            SDL_ShowWindow(raw);
            if w.behind {
                behind::put(raw);
            }
            learn_signs();
            Ok(win)
        }
    }

    /// Makes more of them from any thread, for as long as the window is there.
    pub fn surfaces(&self) -> Surfaces {
        Surfaces(self.raw as usize)
    }
    pub fn size(&self) -> (u32, u32) {
        let (mut w, mut h) = (0, 0);
        // SAFETY: our window.
        unsafe { SDL_GetWindowSizeInPixels(self.raw, &mut w, &mut h) };
        (w.max(0) as u32, h.max(0) as u32)
    }

    /// Whether what the player types is for this window. (Test runs' windows never are in front.)
    pub fn in_front(&self) -> bool {
        // SAFETY: our window.
        !self.behind && unsafe { SDL_GetWindowFlags(self.raw) }.0 & SDL_WINDOW_INPUT_FOCUS.0 != 0
    }
    /// The mouse is this window's alone, stays where it is and tells its bare movement; or is the system's pointer again.
    pub fn raw_mouse(&self, on: bool) {
        // SAFETY: our window.
        unsafe { SDL_SetWindowRelativeMouseMode(self.raw, on) };
    }
    /// Shows the system's pointer over the window, or hides it.
    pub fn pointer(&self, shows: bool) {
        // SAFETY: plain calls.
        unsafe { if shows { SDL_ShowCursor() } else { SDL_HideCursor() } };
    }

    /// Waits for something to happen, so many milliseconds at most, and tells all there is.
    pub fn events(&self, most: u32, mut tell: impl FnMut(Event)) {
        // SAFETY: an event is plain data; SDL says which part of it counts.
        unsafe {
            let mut e: SDL_Event = std::mem::zeroed();
            let mut more = SDL_WaitEventTimeout(&mut e, most as i32);
            while more {
                match SDL_EventType(e.r#type) {
                    SDL_EVENT_QUIT | SDL_EVENT_WINDOW_CLOSE_REQUESTED => tell(Event::Close),
                    SDL_EVENT_WINDOW_PIXEL_SIZE_CHANGED => tell(Event::Size(e.window.data1.max(0) as u32, e.window.data2.max(0) as u32)),
                    SDL_EVENT_WINDOW_FOCUS_GAINED if !self.behind => tell(Event::Front(true)),
                    SDL_EVENT_WINDOW_FOCUS_LOST if !self.behind => tell(Event::Front(false)),
                    SDL_EVENT_KEYMAP_CHANGED => learn_signs(),
                    _ if self.behind => {}
                    SDL_EVENT_KEY_DOWN | SDL_EVENT_KEY_UP => tell(Event::Key { place: e.key.scancode.0 as u32, mods: e.key.r#mod.0, down: e.key.down, again: e.key.repeat }),
                    SDL_EVENT_MOUSE_MOTION => tell(Event::Mouse { at: (e.motion.x, e.motion.y), by: (e.motion.xrel, e.motion.yrel) }),
                    SDL_EVENT_MOUSE_BUTTON_DOWN | SDL_EVENT_MOUSE_BUTTON_UP => tell(Event::Button { number: e.button.button, down: e.button.down }),
                    SDL_EVENT_MOUSE_WHEEL => tell(Event::Wheel(e.wheel.y)),
                    SDL_EVENT_GAMEPAD_ADDED => tell(Event::PadCame(e.gdevice.which.0)),
                    SDL_EVENT_GAMEPAD_REMOVED => tell(Event::PadWent(e.gdevice.which.0)),
                    SDL_EVENT_GAMEPAD_BUTTON_DOWN => tell(Event::PadButton { pad: e.gbutton.which.0, button: e.gbutton.button }),
                    _ => {}
                }
                more = SDL_PollEvent(&mut e);
            }
        }
    }
}
/// A window's surfaces of Vulkan's.
#[derive(Clone, Copy)]
pub struct Surfaces(usize);
impl Surfaces {
    /// Both as plain numbers, an instance and what comes back.
    pub fn one(self, instance: u64) -> Result<u64, String> {
        let mut s: VkSurfaceKHR = unsafe { std::mem::zeroed() };
        // SAFETY: the instance is the caller's, the window ours. (SDL hands both on to the driver, with the system's own name of the window.)
        if unsafe { SDL_Vulkan_CreateSurface(self.0 as *mut SDL_Window, instance as usize as VkInstance, std::ptr::null(), &mut s) } { Ok(s as u64) } else { Err(error("no surface")) }
    }
}
impl Drop for Window {
    fn drop(&mut self) {
        // SAFETY: ours, used no more.
        unsafe {
            SDL_DestroyWindow(self.raw);
            SDL_QuitSubSystem(SDL_INIT_VIDEO);
        }
    }
}

/// Keeps a window behind all others, whatever moves it among them, and deaf to the mouse. (SDL has nothing for that.)
#[cfg(windows)]
mod behind {
    use super::*;
    use std::sync::atomic::{AtomicIsize, Ordering::Relaxed};
    use windows_sys::Win32::Foundation::*;
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    static BEFORE: AtomicIsize = AtomicIsize::new(0);

    fn handle(w: *mut SDL_Window) -> HWND {
        // SAFETY: our window's properties.
        unsafe { SDL_GetPointerProperty(SDL_GetWindowProperties(w), SDL_PROP_WINDOW_WIN32_HWND_POINTER, std::ptr::null_mut()) }
    }
    unsafe extern "system" fn messages(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        // SAFETY: as the system gives them; SDL's own function does the rest.
        unsafe {
            match m {
                WM_MOUSEACTIVATE => return MA_NOACTIVATEANDEAT as LRESULT,
                WM_NCHITTEST => return HTTRANSPARENT as LRESULT,
                WM_ACTIVATE | WM_KEYDOWN | WM_SYSKEYDOWN | WM_KEYUP | WM_SYSKEYUP | WM_CHAR | WM_INPUT | WM_MOUSEFIRST..=WM_MOUSELAST => return 0,
                WM_WINDOWPOSCHANGING => {
                    let p = &mut *(l as *mut WINDOWPOS);
                    p.hwndInsertAfter = HWND_BOTTOM;
                    p.flags = p.flags & !SWP_NOZORDER | SWP_NOACTIVATE;
                }
                _ => {}
            }
            CallWindowProcW(std::mem::transmute::<isize, WNDPROC>(BEFORE.load(Relaxed)), h, m, w, l)
        }
    }
    pub fn keep(w: *mut SDL_Window) {
        // SAFETY: our window, made by this thread.
        unsafe { BEFORE.store(SetWindowLongPtrW(handle(w), GWLP_WNDPROC, messages as *const () as isize), Relaxed) };
    }
    pub fn put(w: *mut SDL_Window) {
        // SAFETY: as above.
        unsafe { SetWindowPos(handle(w), HWND_BOTTOM, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE) };
    }
}
#[cfg(not(windows))]
mod behind {
    use super::*;
    // (Where windows order themselves, one that can't have the focus stays where it is put.)
    pub fn keep(_: *mut SDL_Window) {}
    pub fn put(_: *mut SDL_Window) {}
}
