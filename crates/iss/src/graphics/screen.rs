//! The finished picture in the window: scaled to fit, black where the window is wider or higher than it.
//!
//! The window's images are asked for ahead and drawn on once the window has given them back, which the processor looks at, for a moment at most: nothing of the
//! card's ever waits for the window. A thread of its own hands each picture to the display at its moment, so whoever draws never waits for that either. When the
//! display takes no pictures (it sleeps, the PC is locked, the window is small), the game goes on and none are shown until it does again. With V-Sync another thread
//! hears when each picture is on the screen, where the device can tell (`line`).
//!
//! (After the owner's First Light port, `crates/screen/src/window.rs`.)

use super::line::{Line, Place};
use super::{bend, core, hdr};
use crate::{begins, say};
use gnm::gpu::{Access, Commands, Image, Mark, Present, Refusal, Region, Surface, Swapchain};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Condvar, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

/// For tests: as if the display took no pictures (`asleep` in a script).
pub static ASLEEP: AtomicBool = AtomicBool::new(false);
/// So long a frame waits for one of the window's images: longer than any display takes for a picture.
const PATIENCE: Duration = Duration::from_millis(150);
/// So long nobody hears of a picture on its way before the display counts as taking none.
const SILENCE: Duration = Duration::from_millis(250);

/// What the threads that show and that listen share with who draws.
struct Screen {
    images: Mutex<Swapchain>,
    /// Pictures drawn, in their order: the images' version, which of them, its moment, and its place among all.
    drawn: Mutex<VecDeque<(u64, usize, Instant, Place)>>,
    more: Condvar,
    /// Pictures shown: the frames, those between; those between that came late (their moment had passed by a millisecond when they were drawn, or the next frame was
    /// there already); and microseconds: the sum of how far each step from one picture to the next was from the one before it.
    counts: [AtomicU64; 4],
    last: Mutex<(Option<Instant>, f64)>,
    /// The pictures in line for the display, with V-Sync; its step in nanoseconds.
    line: (Mutex<Line>, Condvar),
    step: AtomicU64,
    /// With V-Sync the display took a picture: when, in microseconds since `began`. (0: it doesn't pace anything now.)
    took: AtomicU64,
    began: Instant,
    drawing: Mutex<Drawing>,
}
/// What whoever draws knows of the window.
struct Drawing {
    asked_hdr: Instant,
    /// The display took no picture for so long that nobody waits for it any more.
    rests: bool,
}
static SCREEN: OnceLock<Screen> = OnceLock::new();
/// The window's size as it was last told; its images are of another one, or wrong otherwise; how frames wait for the display.
static SIZE: [AtomicU32; 2] = [AtomicU32::new(0), AtomicU32::new(0)];
static STALE: AtomicBool = AtomicBool::new(false);
static MODE: Mutex<Present> = Mutex::new(Present::Wait);
/// The game's frames so far.
static FRAME: AtomicU64 = AtomicU64::new(0);
pub fn frame() -> u64 {
    FRAME.load(Relaxed)
}

pub fn open(s: Surface, size: (u32, u32), mode: Present) -> Result<(), String> {
    let g = core().g;
    let mut c = g.swapchain(s, size, mode, false)?;
    c.reflex(*REFLEX.lock().unwrap());
    hdr::taken(|| c.offers_hdr10());
    sized(size.0, size.1);
    STALE.store(false, Relaxed);
    *MODE.lock().unwrap() = mode;
    let screen = Screen {
        images: Mutex::new(c),
        drawn: Mutex::default(),
        more: Condvar::new(),
        counts: Default::default(),
        last: Mutex::new((None, 0.0)),
        line: (Mutex::new(Line::new()), Condvar::new()),
        step: AtomicU64::new(16_666_667),
        took: AtomicU64::new(0),
        began: Instant::now(),
        drawing: Mutex::new(Drawing { asked_hdr: Instant::now(), rests: false }),
    };
    let s = SCREEN.get_or_init(|| screen);
    std::thread::Builder::new().name("shows".into()).spawn(move || s.run()).map_err(|e| e.to_string())?;
    if g.caps.present_wait {
        std::thread::Builder::new().name("on the screen".into()).spawn(move || s.ask()).map_err(|e| e.to_string())?;
    }
    Ok(())
}
/// What NVIDIA's Reflex is to do (`begins`): nothing, say when frames begin, that with the card's clock kept up. For the window's images now and later.
static REFLEX: Mutex<Option<bool>> = Mutex::new(None);
pub fn reflex(mode: Option<bool>) {
    *REFLEX.lock().unwrap() = mode;
    if let Some(s) = SCREEN.get() {
        s.images.lock().unwrap().reflex(mode);
    }
}
/// The number a picture is handed to the window with: higher for each that comes after another.
pub fn number_of((frame, between): Place) -> u64 {
    frame * 16 + between as u64
}
/// Tells Reflex where a frame is.
pub fn mark(frame: u64, at: Mark) {
    if let Some(s) = SCREEN.get() {
        s.images.lock().unwrap().reflex_mark(number_of((frame, 0)), at);
    }
}
/// Until Reflex says that the next frame may begin, so long at most.
pub fn reflex_waits(most: Duration) {
    let asked = SCREEN.get().and_then(|s| s.images.lock().unwrap().reflex_asks());
    // (The images are free again while it waits.)
    if let Some(n) = asked {
        core().g.reflex_waits(n, most);
    }
}
/// How frames wait for the display.
pub fn mode(m: Present) {
    let mut now = MODE.lock().unwrap();
    if *now != m {
        *now = m;
        STALE.store(true, Relaxed);
    }
}
pub fn sized(w: u32, h: u32) {
    SIZE[0].store(w, Relaxed);
    SIZE[1].store(h, Relaxed);
    STALE.store(true, Relaxed);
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

/// The game's next frame, handed to the card just now, goes to the window.
pub fn show_frame(p: Option<&Image>) {
    let n = FRAME.fetch_add(1, Relaxed) + 1;
    if let Some(p) = p {
        show(p, Instant::now(), (n, 0));
    }
}
/// Shows a picture that is drawn by what the card already has to do, at a moment. `of`: its place among all (one between two frames is left out where no image is
/// free). False: there is nothing to show it on.
pub fn show(p: &Image, when: Instant, of: Place) -> bool {
    let Some(s) = SCREEN.get() else { return false };
    s.show(p, when, of).unwrap_or_else(|e| {
        say!("the picture isn't shown: {e}");
        false
    })
}

impl Screen {
    /// The window's images, while nobody hands one over (that may wait for the display); until then at most.
    fn images(&self, until: Instant) -> Option<MutexGuard<'_, Swapchain>> {
        loop {
            match self.images.try_lock() {
                Ok(g) => return Some(g),
                Err(_) if Instant::now() >= until => return None,
                Err(_) => std::thread::sleep(Duration::from_micros(100)),
            }
        }
    }
    fn show(&self, p: &Image, when: Instant, of: Place) -> Result<bool, String> {
        let between = of.1 != 0;
        let size = (SIZE[0].load(Relaxed), SIZE[1].load(Relaxed));
        if size.0 == 0 || size.1 == 0 {
            return Ok(false);
        }
        let mut d = self.drawing.lock().unwrap();
        // (While a place is loaded no frame waits for the display: one it has no room for isn't shown.)
        let passes = between || crate::packages::hurries();
        let until = Instant::now() + if passes || d.rests { Duration::ZERO } else { PATIENCE };
        // (Images for the pictures between, which wait for their moment.)
        let more = super::between::pictures() - 1;
        let (images, next) = loop {
            let Some(mut images) = self.images(until) else { return Ok(d.nothing(passes)) };
            // (The display may be switched to HDR and back while the game runs.)
            if d.asked_hdr.elapsed() > Duration::from_secs(2) {
                d.asked_hdr = Instant::now();
                hdr::taken(|| images.offers_hdr10());
            }
            // (The window's pictures are of the game's kind: it is in HDR only where the display takes that.)
            let wide = hdr::wide();
            if STALE.swap(false, Relaxed) || images.hdr.is_some() != wide || images.more < more {
                // (What was drawn into the old images goes with them.)
                self.drawn.lock().unwrap().clear();
                self.line.0.lock().unwrap().given_up();
                images.more = more;
                let mode = *MODE.lock().unwrap();
                if !images.resize(size, mode, wide)? {
                    // (Nothing to be seen of it: asked again with the next change.)
                    return Ok(false);
                }
            }
            match if ASLEEP.load(Relaxed) { Ok(None) } else { images.take() } {
                Ok(Some(i)) => break (images, i),
                Ok(None) => {}
                Err(Refusal::Changed) => STALE.store(true, Relaxed),
                Err(Refusal::Other(e)) => return Err(e),
            }
            // (The thread that shows needs them meanwhile: it is what gives images back.)
            drop(images);
            if Instant::now() >= until {
                return Ok(d.nothing(passes));
            }
            std::thread::sleep(Duration::from_micros(200));
        };
        if std::mem::take(&mut d.rests) {
            say!("the display takes pictures again");
        }
        let i = &images.images[next];
        let (p_, w) = (p.desc, (i.desc.width, i.desc.height));
        let (at, size) = fit((p_.width, p_.height), w);
        let whole = Region { mip: 0, layer: 0, layers: 1, offset: [0; 3], size: [p_.width, p_.height, 1] };
        let put = |k: &mut Commands, p: &Image| k.blit(p, &whole, i, &Region { offset: at, size, ..whole }, size != [p_.width, p_.height, 1]);
        let g = core().g;
        let (light, bent) = (bend::now(), Mutex::new(Ok(())));
        // (The window's image is taken: it has to be given back drawn.)
        let l = g.surely(gnm::gpu::For::Once, &|k| {
            k.buffers(Access::All, Access::CopyFrom);
            k.image(i, Access::Nothing, Access::CopyTo);
            k.barriers();
            if size[0] != w.0 || size[1] != w.1 {
                k.clear_image(i, 0, 0, 1, [0.0; 4], false);
                k.image(i, Access::CopyTo, Access::CopyTo);
                k.barriers();
            }
            match light {
                Some(light) => *bent.lock().unwrap() = bend::through(k, p, next, light, put),
                None => put(k, p),
            }
            k.image(i, Access::CopyTo, Access::Present);
            k.buffers(Access::CopyFrom, Access::All);
        });
        bent.into_inner().unwrap()?;
        g.submit_to_window(vec![l], images.signal(next))?;
        let version = images.version;
        drop(images);
        self.drawn.lock().unwrap().push_back((version, next, when, of));
        self.more.notify_one();
        Ok(true)
    }
    /// Hands the pictures over, each at its moment. (One whose moment is still to come goes at once when the next frame's picture is there.)
    fn run(&self) {
        let mut number = 0;
        loop {
            let (version, i, when, of) = {
                let mut q = self.drawn.lock().unwrap();
                loop {
                    let Some(&(_, _, when, _)) = q.front() else {
                        q = self.more.wait(q).unwrap();
                        continue;
                    };
                    let left = when.saturating_duration_since(Instant::now());
                    if left.is_zero() || q.iter().skip(1).any(|x| x.3.1 == 0) {
                        break q.pop_front().unwrap();
                    }
                    // (The system's sleep is good to half a millisecond or so; the rest is waited for awake.)
                    drop(q);
                    if left > Duration::from_micros(1500) {
                        std::thread::sleep((left - Duration::from_millis(1)).min(Duration::from_millis(1)));
                    } else {
                        std::thread::yield_now();
                    }
                    q = self.drawn.lock().unwrap();
                }
            };
            let now = Instant::now();
            let between = of.1 != 0;
            {
                let mut images = self.images.lock().unwrap();
                // (Drawn for a window that has changed since: that image is gone.)
                if images.version != version {
                    continue;
                }
                number = number_of(of).max(number + 1);
                let reflex = matches!(begins::way(), begins::Way::Reflex | begins::Way::Boost);
                if reflex {
                    images.reflex_mark(number, Mark::PresentBegin);
                }
                begins::presents(number);
                let went = images.present(i, number);
                if reflex {
                    images.reflex_mark(number, Mark::PresentEnd);
                }
                match went {
                    Ok(()) if images.mode == Present::Wait => {
                        self.took.store(self.began.elapsed().as_micros() as u64, Relaxed);
                        if images.tells() {
                            self.line.0.lock().unwrap().on_the_way.push_back((number, of, Instant::now()));
                            self.line.1.notify_all();
                        }
                    }
                    Ok(()) => self.took.store(0, Relaxed),
                    Err(Refusal::Changed) => STALE.store(true, Relaxed),
                    Err(Refusal::Other(e)) => say!("the window: {e}"),
                }
            }
            crate::meter::picture(now);
            self.counts[between as usize].fetch_add(1, Relaxed);
            if between && now.saturating_duration_since(when) > Duration::from_millis(1) {
                self.counts[2].fetch_add(1, Relaxed);
            }
            let mut l = self.last.lock().unwrap();
            if let Some(t) = l.0 {
                let step = (now - t).as_secs_f64() * 1e6;
                self.counts[3].fetch_add((step - l.1).abs() as u64, Relaxed);
                l.1 = step;
            }
            l.0 = Some(now);
        }
    }
    /// Asks for each picture on its way whether it is on the screen, one after the other. (One thread alone: the driver tells a second one only at the next
    /// picture. And while nothing else is done with the images.)
    fn ask(&self) {
        loop {
            let (number, since) = {
                let mut l = self.line.0.lock().unwrap();
                loop {
                    match l.on_the_way.front() {
                        Some(x) => break (x.0, x.2),
                        None => l = self.line.1.wait(l).unwrap(),
                    }
                }
            };
            let there = self.images.lock().unwrap().on_screen(number);
            let mut l = self.line.0.lock().unwrap();
            // (Another window's images since, or none on the way any more.)
            if l.on_the_way.front().is_none_or(|x| x.0 != number) {
                continue;
            }
            match there {
                Some(true) => l.came(Instant::now(), Duration::from_nanos(self.step.load(Relaxed))),
                Some(false) if since.elapsed() < SILENCE => {
                    drop(l);
                    std::thread::sleep(Duration::from_micros(200));
                    continue;
                }
                _ => l.given_up(),
            }
            self.line.1.notify_all();
        }
    }
    /// With V-Sync the display takes a picture at each of its steps now.
    fn paces(&self) -> bool {
        let took = self.took.load(Relaxed);
        took != 0 && self.began.elapsed().as_micros() as u64 <= took + 100_000
    }
}
impl Drawing {
    /// No image came: a picture that doesn't wait for one is left out (`passes`); for a frame that waited, the display takes nothing now.
    fn nothing(&mut self, passes: bool) -> bool {
        if !passes && !std::mem::replace(&mut self.rests, true) {
            say!("the display takes no pictures now: the game goes on without showing any");
        }
        false
    }
}

/// `frame` is about to begin: with V-Sync this waits until no more pictures than need to stand in line for the display (`line`), where the device tells that.
/// `pictures`: shown from one frame to the next; `rate`: the display's.
pub fn begin(frame: u64, pictures: u32, rate: f64) {
    let Some(s) = SCREEN.get() else { return };
    let step = Duration::from_secs_f64(1.0 / rate.clamp(20.0, 1000.0));
    s.step.store(step.as_nanos() as u64, Relaxed);
    if !s.paces() {
        return;
    }
    // (Longer than it can take: then none comes, as while something is loaded without a picture, and nobody waits until one does.)
    let until = Instant::now() + step * 3 + Duration::from_millis(5);
    let mut l = s.line.0.lock().unwrap();
    let before = l.before(frame, pictures);
    while !l.quiet && l.seen < before {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            l.quiet = true;
            return;
        }
        l = s.line.1.wait_timeout(l, left).unwrap().0;
    }
}
/// The game's own frames that came onto the screen since this was last asked, and when (with V-Sync, where the device tells).
pub fn came() -> Vec<(u64, Instant)> {
    SCREEN.get().map_or(Vec::new(), |s| std::mem::take(&mut s.line.0.lock().unwrap().came))
}
/// Pictures shown since this was last asked: frames, pictures between them, how many of these came late; and how uneven the steps from one to the next were, in
/// microseconds.
pub fn shown() -> Option<(u64, u64, u64, u64)> {
    let s = SCREEN.get()?;
    let [a, b, c, d] = std::array::from_fn(|i| s.counts[i].swap(0, Relaxed));
    Some((a, b, c, d / (a + b).max(1)))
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
