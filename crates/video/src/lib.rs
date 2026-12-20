//! Pictures out of H.264 streams. The decoder is FFmpeg's, in a small library of its own beside the program (`tools/video`).

use std::ffi::{CStr, c_char, c_int};
use std::path::Path;
use std::sync::OnceLock;

#[repr(C)]
struct RawPicture {
    plane: [*const u8; 3],
    stride: [i32; 3],
    width: i32,
    height: i32,
    time: i64,
    full_range: i32,
    interlaced: i32,
}
#[repr(C)]
struct Raw {
    _a: [u8; 0],
}
struct Library {
    open: unsafe extern "C" fn(c_int) -> *mut Raw,
    close: unsafe extern "C" fn(*mut Raw),
    feed: unsafe extern "C" fn(*mut Raw, *const u8, c_int, i64) -> c_int,
    take: unsafe extern "C" fn(*mut Raw, *mut RawPicture) -> c_int,
    reset: unsafe extern "C" fn(*mut Raw),
    about: unsafe extern "C" fn() -> *const c_char,
}
static LIBRARY: OnceLock<Library> = OnceLock::new();

/// The library's file name on this system.
pub const FILE: &str = if cfg!(windows) {
    "h264.dll"
} else if cfg!(target_os = "macos") {
    "libh264port.dylib"
} else {
    "libh264port.so"
};
/// Loads the library from a folder; what it was built with.
pub fn load(folder: &Path) -> Result<String, String> {
    if LIBRARY.get().is_none() {
        let l = sys::library::open(&folder.join(FILE))?;
        let get = |n: &str| l.get(n).ok_or(format!("{FILE} has no {n}"));
        // SAFETY: the functions of `tools/video/h264.c`, as declared there; the library stays loaded.
        let l = unsafe {
            Library {
                open: std::mem::transmute::<usize, unsafe extern "C" fn(c_int) -> *mut Raw>(get("h264_open")?),
                close: std::mem::transmute::<usize, unsafe extern "C" fn(*mut Raw)>(get("h264_close")?),
                feed: std::mem::transmute::<usize, unsafe extern "C" fn(*mut Raw, *const u8, c_int, i64) -> c_int>(get("h264_feed")?),
                take: std::mem::transmute::<usize, unsafe extern "C" fn(*mut Raw, *mut RawPicture) -> c_int>(get("h264_take")?),
                reset: std::mem::transmute::<usize, unsafe extern "C" fn(*mut Raw)>(get("h264_reset")?),
                about: std::mem::transmute::<usize, unsafe extern "C" fn() -> *const c_char>(get("h264_about")?),
            }
        };
        let _ = LIBRARY.set(l);
    }
    let l = LIBRARY.get().expect("loaded above");
    // SAFETY: a text of the library's.
    Ok(unsafe { CStr::from_ptr((l.about)()) }.to_string_lossy().into_owned())
}

/// A picture: brightness, then the two colours at half the size each way.
pub struct Picture<'a> {
    pub width: usize,
    pub height: usize,
    /// What was given with the coded picture.
    pub time: i64,
    planes: [(&'a [u8], usize); 3],
}
impl Picture<'_> {
    /// Writes it as the game has it: all of the brightness, then both colours in turn, so many bytes a line. False: no room.
    pub fn write(&self, to: &mut [u8], pitch: usize, height: usize) -> bool {
        if pitch < self.width || to.len() < pitch * height + pitch * height.div_ceil(2) {
            return false;
        }
        let (light, colour) = to.split_at_mut(pitch * height);
        let ((y, ys), (u, us), (v, vs)) = (self.planes[0], self.planes[1], self.planes[2]);
        for (line, to) in light.chunks_exact_mut(pitch).enumerate().take(self.height.min(height)) {
            to[..self.width].copy_from_slice(&y[line * ys..][..self.width]);
        }
        let w = self.width / 2;
        for (line, to) in colour.chunks_exact_mut(pitch).enumerate().take(self.height.min(height) / 2) {
            let (u, v) = (&u[line * us..][..w], &v[line * vs..][..w]);
            for (to, (u, v)) in to.as_chunks_mut::<2>().0.iter_mut().zip(u.iter().zip(v)) {
                *to = [*u, *v];
            }
        }
        true
    }
}

pub enum Took<'a> {
    Picture(Picture<'a>),
    /// It needs more of the stream.
    Nothing,
    /// After the end was told: there are no more.
    End,
    Damaged(i32),
}
pub struct Decoder(*mut Raw);
// SAFETY: used by one thread at a time (`&mut`).
unsafe impl Send for Decoder {}
impl Decoder {
    pub fn new(threads: i32) -> Option<Decoder> {
        // SAFETY: the library's own function.
        let d = unsafe { (LIBRARY.get()?.open)(threads) };
        (!d.is_null()).then_some(Decoder(d))
    }
    fn library(&self) -> &'static Library {
        LIBRARY.get().expect("there is a decoder")
    }
    /// One coded picture, with a number of the caller's that comes back with the picture. False: pictures have to be taken first.
    pub fn feed(&mut self, data: &[u8], time: i64) -> Result<bool, i32> {
        if data.is_empty() {
            return Ok(true);
        }
        // SAFETY: ours, and the library copies the data.
        match unsafe { (self.library().feed)(self.0, data.as_ptr(), data.len() as c_int, time) } {
            0 => Ok(true),
            1 => Ok(false),
            e => Err(e),
        }
    }
    /// The stream has ended: what is still inside comes out.
    pub fn end(&mut self) {
        // SAFETY: as above.
        unsafe { (self.library().feed)(self.0, std::ptr::null(), 0, 0) };
    }
    pub fn take(&mut self) -> Took<'_> {
        let mut p = RawPicture { plane: [std::ptr::null(); 3], stride: [0; 3], width: 0, height: 0, time: 0, full_range: 0, interlaced: 0 };
        // SAFETY: as above.
        match unsafe { (self.library().take)(self.0, &mut p) } {
            0 => Took::Nothing,
            1 if p.stride.iter().all(|s| *s > 0) => {
                let lines = [p.height as usize, (p.height as usize).div_ceil(2), (p.height as usize).div_ceil(2)];
                // SAFETY: the decoder's planes, there until it is called again (the borrow says so).
                let planes = std::array::from_fn(|i| unsafe { (std::slice::from_raw_parts(p.plane[i], p.stride[i] as usize * lines[i]), p.stride[i] as usize) });
                Took::Picture(Picture { width: p.width as usize, height: p.height as usize, time: p.time, planes })
            }
            2 => Took::End,
            e => Took::Damaged(e),
        }
    }
    pub fn reset(&mut self) {
        // SAFETY: as above.
        unsafe { (self.library().reset)(self.0) }
    }
}
impl Drop for Decoder {
    fn drop(&mut self) {
        // SAFETY: as above; nobody uses it any more.
        unsafe { (self.library().close)(self.0) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_is_written_as_the_game_has_it() {
        // Four by two, with lines of six bytes and colours of three.
        let (y, u, v) = ([1, 2, 3, 4, 0, 0, 5, 6, 7, 8, 0, 0], [10, 11, 0], [20, 21, 0]);
        let p = Picture { width: 4, height: 2, time: 0, planes: [(&y, 6), (&u, 3), (&v, 3)] };
        let mut to = [9; 15];
        assert!(p.write(&mut to, 5, 2));
        assert_eq!(to, [1, 2, 3, 4, 9, 5, 6, 7, 8, 9, 10, 20, 11, 21, 9]);
        assert!(!p.write(&mut to, 3, 2) && !p.write(&mut to[..14], 5, 2));
    }
}
