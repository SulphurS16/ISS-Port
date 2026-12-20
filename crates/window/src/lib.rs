//! The port's window, through SDL 3: the same on every system. What draws in it comes from outside (`surface`).
//!
//! All of this belongs to the thread the process began with: some systems let no other have windows.

use sdl3_sys::everything::*;
use std::ffi::{CStr, CString};

pub struct Wish<'a> {
    pub title: &'a str,
    /// In pixels.
    pub size: (u32, u32),
    /// For test runs: behind all other windows and kept there, never in front, never with the keyboard or the mouse; the screen
    /// saver is left alone.
    pub behind: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// The player wants it closed.
    Close,
    /// Another size, in pixels.
    Size(u32, u32),
    /// In front or no longer.
    Front(bool),
}

pub struct Window {
    raw: *mut SDL_Window,
    behind: bool,
}

fn error(what: &str) -> String {
    // SAFETY: SDL's own text, copied at once.
    format!("{what}: {}", unsafe { CStr::from_ptr(SDL_GetError()) }.to_string_lossy())
}

impl Window {
    pub fn open(w: &Wish) -> Result<Window, String> {
        let title = CString::new(w.title).map_err(|e| e.to_string())?;
        // SAFETY: SDL's own rules: this thread alone uses its video part.
        unsafe {
            if w.behind {
                SDL_SetHint(SDL_HINT_WINDOW_ACTIVATE_WHEN_SHOWN, c"0".as_ptr());
                SDL_SetHint(SDL_HINT_WINDOW_ACTIVATE_WHEN_RAISED, c"0".as_ptr());
                SDL_SetHint(SDL_HINT_VIDEO_ALLOW_SCREENSAVER, c"1".as_ptr());
            }
            if !SDL_InitSubSystem(SDL_INIT_VIDEO) {
                return Err(error("no display"));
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
            Ok(win)
        }
    }

    /// A surface of Vulkan's for it; both as plain numbers, an instance and what comes back.
    pub fn surface(&self, instance: u64) -> Result<u64, String> {
        let mut s: VkSurfaceKHR = unsafe { std::mem::zeroed() };
        // SAFETY: the instance is the caller's, the window ours.
        if unsafe { SDL_Vulkan_CreateSurface(self.raw, instance as usize as VkInstance, std::ptr::null(), &mut s) } { Ok(s as u64) } else { Err(error("no surface")) }
    }
    pub fn size(&self) -> (u32, u32) {
        let (mut w, mut h) = (0, 0);
        // SAFETY: our window.
        unsafe { SDL_GetWindowSizeInPixels(self.raw, &mut w, &mut h) };
        (w.max(0) as u32, h.max(0) as u32)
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
                    _ => {}
                }
                more = SDL_PollEvent(&mut e);
            }
        }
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
