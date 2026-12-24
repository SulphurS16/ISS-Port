//! The finished picture in the window: scaled to fit, black where the window is wider or higher than it.

use super::{bend, core, hdr};
use crate::say;
use gnm::gpu::{Access, Commands, Image, Present, Presented, Region, Submission, Surface, Swapchain};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::time::{Duration, Instant};

static SCREEN: Mutex<Option<Swapchain>> = Mutex::new(None);
/// The window's size as it was last told, and whether that is new.
static SIZE: [AtomicU32; 2] = [AtomicU32::new(0), AtomicU32::new(0)];
static CHANGED: AtomicBool = AtomicBool::new(false);

pub fn open(s: Surface, size: (u32, u32), mode: Present) -> Result<(), String> {
    let c = core().g.swapchain(s, size, mode, false)?;
    hdr::TAKEN.store(c.offers_hdr10(), Relaxed);
    sized(size.0, size.1);
    CHANGED.store(false, Relaxed);
    *SCREEN.lock().unwrap() = Some(c);
    Ok(())
}
/// How frames wait for the display.
pub fn mode(m: Present) {
    if let Some(c) = SCREEN.lock().unwrap().as_mut()
        && c.mode != m
    {
        c.mode = m;
        CHANGED.store(true, Relaxed);
    }
}
pub fn sized(w: u32, h: u32) {
    SIZE[0].store(w, Relaxed);
    SIZE[1].store(h, Relaxed);
    CHANGED.store(true, Relaxed);
}

/// Where a place in the window lies on the picture shown in it: in parts of its height from its middle, right and up.
pub fn on_picture(at: (f32, f32)) -> Option<[f32; 2]> {
    let w = (SIZE[0].load(Relaxed), SIZE[1].load(Relaxed));
    if w.0 == 0 || w.1 == 0 {
        return None;
    }
    let ([x, y, _], [a, b, _]) = fit(super::size::wished().0, w);
    let (a, b) = (a as f32, b as f32);
    Some([(at.0 - x as f32 - a / 2.0) / b, (y as f32 + b / 2.0 - at.1) / b])
}
/// Where a picture goes in a window: as large as it fits, in the middle.
fn fit(p: (u32, u32), w: (u32, u32)) -> ([i32; 3], [u32; 3]) {
    let (pw, ph, ww, wh) = (p.0 as u64, p.1 as u64, w.0 as u64, w.1 as u64);
    let (a, b) = if pw * wh > ph * ww { (ww, (ph * ww + pw / 2) / pw) } else { ((pw * wh + ph / 2) / ph, wh) };
    let (a, b) = (a.clamp(1, ww), b.clamp(1, wh));
    ([((ww - a) / 2) as i32, ((wh - b) / 2) as i32, 0], [a as u32, b as u32, 1])
}

/// Puts a picture on the window's next one, waiting for that if need be (`patient`). None: there is no window to show it in now, or none free.
pub fn draw(p: &Image, l: &mut Vec<Submission>, patient: bool) -> Option<Presented> {
    let mut s = SCREEN.lock().unwrap();
    let c = s.as_mut()?;
    // (The display may be switched to HDR and back while the game runs.)
    static ASKED: Mutex<Option<Instant>> = Mutex::new(None);
    let mut asked = ASKED.lock().unwrap();
    if asked.is_none_or(|t| t.elapsed() > Duration::from_secs(2)) {
        *asked = Some(Instant::now());
        hdr::TAKEN.store(c.offers_hdr10(), Relaxed);
    }
    drop(asked);
    // (The window's pictures are of the game's kind: it is in HDR only where the display takes that.)
    let wide = hdr::on() && hdr::TAKEN.load(Relaxed);
    if CHANGED.swap(false, Relaxed) || c.hdr.is_some() != wide {
        let size = (SIZE[0].load(Relaxed), SIZE[1].load(Relaxed));
        match c.resize(size, c.mode, wide) {
            Ok(true) => {}
            // (Nothing to be seen of it: asked again with the next change.)
            Ok(false) => return None,
            Err(e) => {
                say!("the window's pictures can't be made: {e}");
                return None;
            }
        }
    }
    let to = match c.acquire(patient) {
        Ok(Some(p)) => p,
        Ok(None) => {
            if patient {
                CHANGED.store(true, Relaxed);
            }
            return None;
        }
        Err(e) => {
            say!("the window gives no picture: {e}");
            return None;
        }
    };
    let i = &c.images[to.index];
    let (d, w) = (p.desc, (i.desc.width, i.desc.height));
    let (at, size) = fit((d.width, d.height), w);
    let whole = Region { mip: 0, layer: 0, layers: 1, offset: [0; 3], size: [d.width, d.height, 1] };
    let put = |k: &mut Commands, p: &Image| k.blit(p, &whole, i, &Region { offset: at, size, ..whole }, size != [d.width, d.height, 1]);
    let mut k = core().g.commands().map_err(|e| say!("the picture can't be shown: {e}")).ok()?;
    k.buffers(Access::All, Access::CopyFrom);
    k.image(i, Access::Nothing, Access::CopyTo);
    k.barriers();
    if size[0] != w.0 || size[1] != w.1 {
        k.clear_image(i, 0, 0, 1, [0.0; 4], false);
        k.image(i, Access::CopyTo, Access::CopyTo);
        k.barriers();
    }
    match bend::now() {
        Some(gamma) => bend::through(&mut k, p, to.index, gamma, put).map_err(|e| say!("the picture can't be shown: {e}")).ok()?,
        None => put(&mut k, p),
    }
    k.image(i, Access::CopyTo, Access::Present);
    k.buffers(Access::CopyFrom, Access::All);
    l.push(k.finish());
    Some(to)
}
pub fn present(p: Presented) {
    if let Some(c) = SCREEN.lock().unwrap().as_mut() {
        match c.present(p) {
            Ok(true) => crate::meter::picture(std::time::Instant::now()),
            Ok(false) => CHANGED.store(true, Relaxed),
            Err(e) => say!("the picture isn't shown: {e}"),
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn pictures_fit() {
        use super::fit;
        assert_eq!(fit((1920, 1080), (1920, 1080)), ([0; 3], [1920, 1080, 1]));
        assert_eq!(fit((1920, 1080), (2560, 1440)), ([0; 3], [2560, 1440, 1]));
        assert_eq!(fit((1920, 1080), (3440, 1440)), ([440, 0, 0], [2560, 1440, 1]));
        assert_eq!(fit((1920, 1080), (1280, 1024)), ([0, 152, 0], [1280, 720, 1]));
    }
}
