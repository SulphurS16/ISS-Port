//! The finished picture in the window: scaled to fit, black where the window is wider or higher than it.
//!
//! The window's images are asked for ahead and drawn on once the window has given them back, which the processor looks at, for a moment at most: nothing of the
//! card's ever waits for the window. A thread of its own hands each picture to the display, so whoever draws never waits for that either. When the
//! display takes no pictures (it sleeps, the PC is locked, the window is small), the game goes on and none are shown until it does again. With V-Sync another thread
//! hears when each picture is on the screen, where the device can tell (`line`).
//!
//! **When each is handed over.** With V-Sync and as many pictures as the display takes: at once, in their order; the display's own steps are the most even there are. Otherwise at its moment
//! (`moments`), once the card is through with it. While a place is loaded one for each of the display's steps, whatever is ready then.
//!
//! (After the owner's First Light port, `crates/screen/src/window.rs`.)

use super::line::{Handed, Line, Place};
use super::moments::{Evenly, Moments};
use super::{bend, core, hdr};
use crate::{begins, say};
use gnm::gpu::{Access, Image, Mark, Present, Refusal, Region, Surface, Swapchain};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Condvar, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

/// For tests: as if the display took no pictures (`asleep` in a script).
pub static ASLEEP: AtomicBool = AtomicBool::new(false);
/// To compare, `turns off` in a script: no picture waits longer than one step, as until 2026-12-29 (`moments`).
pub static TURNS: AtomicBool = AtomicBool::new(true);
/// For tests, whose window lies behind all others, where the system takes few of its pictures (`ISS_PRETENDS=<rate>`): with V-Sync a display that isn't there takes one at each of its steps, in their
/// order, as a real one would, while the window itself waits for nothing. (From the owner's First Light port, 34255c2.)
static PRETENDS: std::sync::LazyLock<Option<f64>> = std::sync::LazyLock::new(|| std::env::var("ISS_PRETENDS").ok()?.parse().ok().filter(|r| *r > 1.0));
/// So long a frame waits for one of the window's images: longer than any display takes for a picture.
const PATIENCE: Duration = Duration::from_millis(150);
/// So long nobody hears of a picture on its way before the display counts as taking none.
const SILENCE: Duration = Duration::from_millis(250);

/// The driver refuses the window's pictures, one after the other: how many so far, how often the images were made again for it, when the next try may be.
#[derive(Default)]
struct Trouble {
    row: u32,
    tries: u32,
    next: Option<Instant>,
}
/// So many refused in a row are no chance any more.
const ROW: u32 = 3;
type Surfaces = Box<dyn Fn() -> Result<Surface, String> + Send + Sync>;

/// What the threads that show and that listen share with who draws.
struct Screen {
    /// Makes one for the window: again whenever the driver has lost it.
    surface: Surfaces,
    lost: AtomicBool,
    /// Pictures refused as they were handed over, since one was taken.
    refused: AtomicU32,
    images: Mutex<Swapchain>,
    /// Pictures drawn, in their order, and how many aren't handed over yet.
    drawn: Mutex<VecDeque<Drawn>>,
    more: Condvar,
    open: AtomicU32,
    /// Pictures shown: the frames, those between; and how many were ready later than they were to be shown, where they have a moment.
    counts: [AtomicU64; 3],
    evenly: Mutex<Evenly>,
    /// The pictures in line for the display, with V-Sync.
    line: (Mutex<Line>, Condvar),
    /// With V-Sync the display took a picture: when, in microseconds since `began`. (0: it doesn't pace anything now.)
    took: AtomicU64,
    began: Instant,
    drawing: Mutex<Drawing>,
}
/// What whoever draws knows of the window.
struct Drawing {
    /// While a place is loaded: when the next picture is taken.
    next: Instant,
    asked_hdr: Instant,
    /// The display took no picture for so long that nobody waits for it any more.
    rests: bool,
    trouble: Trouble,
}
/// A picture drawn into one of the window's images.
struct Drawn {
    /// The images' version, which of them, the submission that draws it.
    version: u64,
    image: usize,
    submission: u64,
    of: Place,
    /// The moment it shows, and whether it is held for that; whether it goes out at once, for the makers' own ways of low latency.
    moment: Instant,
    held: bool,
    at_once: bool,
    film: Option<(usize, i64)>,
    /// (`outside::told`)
    told: i64,
}
static SCREEN: OnceLock<Screen> = OnceLock::new();
/// The window's size as it was last told; its images are of another one, or wrong otherwise; how frames wait for the display.
static SIZE: [AtomicU32; 2] = [AtomicU32::new(0), AtomicU32::new(0)];
static STALE: AtomicBool = AtomicBool::new(false);
/// (`finished off` in a list of steps, to compare: whether a picture is handed over only once the card has finished it, `Screen::run`.)
pub static FINISHED: AtomicBool = AtomicBool::new(true);
static MODE: Mutex<Present> = Mutex::new(Present::Wait);
/// Whether pictures really wait for the display's steps: a driver may not have the way asked for.
static WAITS: AtomicBool = AtomicBool::new(true);
/// The display's step, in nanoseconds.
static STEP: AtomicU64 = AtomicU64::new(16_666_667);
/// The game's frames so far.
static FRAME: AtomicU64 = AtomicU64::new(0);
pub fn frame() -> u64 {
    FRAME.load(Relaxed)
}

pub fn open(surface: Surfaces, size: (u32, u32), mode: Present) -> Result<(), String> {
    let g = core().g;
    let mut c = g.swapchain(surface()?, size, mode, false)?;
    c.reflex(*REFLEX.lock().unwrap());
    WAITS.store(c.mode == Present::Wait, Relaxed);
    hdr::taken(|| c.offers_hdr10());
    sized(size.0, size.1);
    STALE.store(false, Relaxed);
    *MODE.lock().unwrap() = mode;
    let screen = Screen {
        surface,
        lost: AtomicBool::new(false),
        refused: AtomicU32::new(0),
        images: Mutex::new(c),
        drawn: Mutex::default(),
        more: Condvar::new(),
        open: AtomicU32::new(0),
        counts: Default::default(),
        evenly: Mutex::default(),
        line: (Mutex::new(Line::new()), Condvar::new()),
        took: AtomicU64::new(0),
        began: Instant::now(),
        drawing: Mutex::new(Drawing { next: Instant::now(), asked_hdr: Instant::now(), rests: false, trouble: Trouble::default() }),
    };
    let s = SCREEN.get_or_init(|| screen);
    std::thread::Builder::new().name("shows".into()).spawn(move || s.run()).map_err(|e| e.to_string())?;
    if let Some(rate) = *PRETENDS {
        say!("a display that isn't there takes {rate} pictures a second with V-Sync");
        std::thread::Builder::new().name("on no screen".into()).spawn(move || s.pretend(rate)).map_err(|e| e.to_string())?;
    } else if g.caps.present_wait {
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
/// For tests: as if the driver had lost the window's surface (`surface` in a script).
pub fn lose() {
    if let Some(s) = SCREEN.get() {
        s.lost.store(true, Relaxed);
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
        show(p, crate::even::time_of(n).unwrap_or_else(Instant::now), (n, 0));
    }
}
/// Shows a picture that is drawn by what the card already has to do. `moment`: the one it shows; `of`: its place among all. False: there is nothing to show it on.
pub fn show(p: &Image, moment: Instant, of: Place) -> bool {
    let Some(s) = SCREEN.get() else { return false };
    s.show(p, moment, of).unwrap_or_else(|e| {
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
    /// One of the display's steps.
    fn a_step(&self) -> Duration {
        Duration::from_nanos(STEP.load(Relaxed))
    }
    /// Pictures that were drawn and don't come to the window any more.
    fn forget_drawn(&self) {
        let mut d = self.drawn.lock().unwrap();
        self.open.fetch_sub(d.len() as u32, Relaxed);
        d.clear();
    }
    /// Shows a picture (`show_now`), and sees to it that a window whose pictures are refused gets others. (From the owner's First Light port. In their Demon's Souls port a player's driver refused them
    /// for 24 seconds while the card worked on, and the game went on behind a picture that stood still.)
    fn show(&self, p: &Image, moment: Instant, of: Place) -> Result<bool, String> {
        let mut d = self.drawing.lock().unwrap();
        let r = self.show_now(&mut d, p, moment, of);
        let handed = self.refused.load(Relaxed);
        let row = if r.is_err() { d.trouble.row.max(handed) + 1 } else { handed };
        if row > 0 {
            self.make_again(&mut d.trouble, row);
        } else if r == Ok(true) && d.trouble.row > 0 {
            say!("the window takes pictures again, after {} refused", d.trouble.row);
            d.trouble = Trouble::default();
        }
        // (Told in the log as it is dealt with.)
        if r.is_err() && row > ROW { Ok(false) } else { r }
    }
    /// `row` pictures in a row are refused by now: the images are made again, later for a new surface, at longer and longer intervals.
    fn make_again(&self, t: &mut Trouble, row: u32) {
        t.row = row;
        if row < ROW || t.next.is_some_and(|n| Instant::now() < n) {
            return;
        }
        t.tries += 1;
        t.next = Some(Instant::now() + Duration::from_secs(1 << t.tries.min(5)).min(Duration::from_secs(30)));
        say!("the window takes no pictures, {row} in a row were refused: made again (try {})", t.tries);
        self.lost.store(t.tries > 1, Relaxed);
        STALE.store(true, Relaxed);
    }
    fn show_now(&self, d: &mut Drawing, p: &Image, moment: Instant, of: Place) -> Result<bool, String> {
        let between = of.1 != 0;
        let size = (SIZE[0].load(Relaxed), SIZE[1].load(Relaxed));
        if size.0 == 0 || size.1 == 0 {
            return Ok(false);
        }
        // (While a place is loaded no frame waits for the display. It gets one for each of its steps, evenly spaced: whichever it had room for came two close together, then none. And no more than the player's
        // limit allows: until 2026-12-31 a limit of 60 showed as many as the display takes on every loading screen, a player's report on the owner's Demon's Souls port.)
        let hurried = crate::packages::hurries();
        if hurried {
            let now = Instant::now();
            if now < d.next {
                return Ok(false);
            }
            d.next = (d.next + self.a_step().max(crate::display::least_step())).max(now);
        }
        // (A picture between that finds no image for long isn't worth waiting for: the next one comes.)
        let asked = Instant::now();
        let until = asked + if hurried || d.rests { Duration::ZERO } else if between { PATIENCE / 3 } else { PATIENCE };
        // (Images for the pictures between, which wait for their moment. As many all the time: with their number, which goes by the room there is, the window's images were made again in the middle of
        // play.)
        let more = if super::between::may() { 2 } else { 0 };
        let (mut images, next) = loop {
            let Some(mut images) = self.images(until) else { return Ok(d.nothing(hurried || between)) };
            // (The display may be switched to HDR and back while the game runs.)
            if d.asked_hdr.elapsed() > Duration::from_secs(2) {
                d.asked_hdr = Instant::now();
                hdr::taken(|| images.offers_hdr10());
            }
            // (The driver has lost its surface, as when another program takes the screen for itself or the driver begins anew.)
            if self.lost.swap(false, Relaxed) {
                say!("the window's surface is lost: another one is made");
                images.resurface((self.surface)()?);
                STALE.store(true, Relaxed);
            }
            // (The window's pictures are of the game's kind: it is in HDR only where the display takes that.)
            let wide = hdr::wide();
            if STALE.swap(false, Relaxed) || images.hdr.is_some() != wide || images.more < more {
                // (What was drawn into the old images goes with them.)
                self.forget_drawn();
                self.line.0.lock().unwrap().given_up();
                images.more = more;
                let mode = *MODE.lock().unwrap();
                if !images.resize(size, mode, wide)? {
                    // (Nothing to be seen of it: asked again with the next picture.)
                    STALE.store(true, Relaxed);
                    return Ok(false);
                }
                WAITS.store(images.mode == Present::Wait, Relaxed);
            }
            // (A pretended display has no more room than a real one: its line and what is drawn for it take the images.)
            let full = PRETENDS.is_some() && images.mode == Present::Wait && self.open.load(Relaxed) as usize + self.line.0.lock().unwrap().on_the_way.len() + 2 > images.images.len();
            match if ASLEEP.load(Relaxed) || full { Ok(None) } else { images.take() } {
                Ok(Some(i)) => break (images, i),
                Ok(None) => {}
                Err(Refusal::Changed) => STALE.store(true, Relaxed),
                Err(Refusal::Lost) => self.lost.store(true, Relaxed),
                Err(Refusal::Other(e)) => return Err(e),
            }
            let late = Instant::now() >= until;
            // (Where none ever came the way they are asked for there is another: Intel's.)
            if late && !hurried && !between && !full && !ASLEEP.load(Relaxed) && images.another_way() {
                STALE.store(true, Relaxed);
                return Ok(false);
            }
            // (The thread that shows needs them meanwhile: it is what gives images back.)
            drop(images);
            if late {
                return Ok(d.nothing(hurried || between));
            }
            std::thread::sleep(Duration::from_micros(200));
        };
        crate::slowed::waited(crate::slowed::At::Image, asked);
        if std::mem::take(&mut d.rests) {
            say!("the display takes pictures again");
        }
        let (next, wait) = (next.index, next.wait);
        let (i, to) = (&images.images[next], &images.views[next]);
        let (p_, w) = ((p.desc.width, p.desc.height), (i.desc.width, i.desc.height));
        let place = fit(p_, w);
        let (light, way) = (bend::now(), bend::way(p, next, i.desc.format));
        let g = core().g;
        let seen = SEEN.lock().unwrap().take().and_then(|name| Seen::new(name, i.desc).map_err(|e| say!("the window isn't written down: {e}")).ok());
        // (The window's image is taken: it has to be given back drawn, and where our program can't do it with a copy.)
        let l = g.surely(gnm::gpu::For::Once, &|k| {
            let does = if way.is_ok() { (Access::Read, Access::Color) } else { (Access::CopyFrom, Access::CopyTo) };
            k.buffers(Access::All, does.0);
            k.taken(i, does.1);
            k.barriers();
            match &way {
                Ok(way) => {
                    bend::show(k, way, p_, to, w, place, light);
                    if let Some(s) = &seen {
                        k.image(&s.image, Access::Nothing, Access::Color);
                        k.barriers();
                        bend::show(k, way, p_, &s.view, w, place, light);
                        k.image(&s.image, Access::Color, Access::CopyFrom);
                        k.barriers();
                        k.copy_from_image(&s.image, &Region { mip: 0, layer: 0, layers: 1, offset: [0; 3], size: [w.0, w.1, 1] }, &s.to, 0, false);
                        k.buffers(Access::CopyTo, Access::Seen);
                    }
                }
                Err(_) => {
                    k.clear_image(i, 0, 0, 1, [0.0; 4], false);
                    k.image(i, Access::CopyTo, Access::CopyTo);
                    k.barriers();
                    let whole = Region { mip: 0, layer: 0, layers: 1, offset: [0; 3], size: [p_.0, p_.1, 1] };
                    k.blit(p, &whole, i, &Region { offset: place.0, size: place.1, ..whole }, place.1 != whole.size);
                }
            }
            k.image(i, does.1, Access::Present);
            k.buffers(does.0, Access::All);
        });
        if let Err(e) = way {
            static TOLD: AtomicU32 = AtomicU32::new(0);
            if TOLD.fetch_add(1, Relaxed) < 4 {
                say!("the picture is copied into the window as the game wrote it: {e}");
            }
        }
        let mut l = vec![l];
        let took = crate::slowed::shows(&mut l);
        let submission = g.submit_to_window(l, wait, images.signal(next))?;
        crate::slowed::shown(took, submission);
        wait.into_iter().for_each(|s| images.waits(s, submission));
        if let Some(s) = seen {
            s.write(submission);
        }
        let version = images.version;
        drop(images);
        // (The makers' own ways of beginning frames late count on pictures going out at once.)
        let at_once = matches!(begins::way(), begins::Way::Reflex | begins::Way::Boost | begins::Way::AntiLag);
        let held = !hurried && !at_once;
        self.open.fetch_add(1, Relaxed);
        self.drawn.lock().unwrap().push_back(Drawn { version, image: next, submission, of, moment, held, at_once, film: crate::movies::on_the_screen(), told: super::outside::told() });
        self.more.notify_one();
        Ok(true)
    }
    /// Hands the pictures over, each when it is to be seen.
    fn run(&self) {
        let (mut number, mut moments, mut rate) = (0, Moments::new(), Rate::default());
        let mut before: Option<Instant> = None;
        loop {
            let p = {
                let mut q = self.drawn.lock().unwrap();
                loop {
                    match q.pop_front() {
                        Some(p) => break p,
                        None => q = self.more.wait(q).unwrap(),
                    }
                }
            };
            let between = p.of.1 != 0;
            // (With V-Sync and as many as the display takes, its own steps are the most even there are.)
            let paced = WAITS.load(Relaxed) && (rate.fills(self.a_step()) || self.tied());
            let mut late = false;
            // (Behind a limit from outside each goes as soon as it is ready: that lets them go evenly by itself. Held for its moment besides, a picture that waited for the one before it at that limit counts as one that needed
            // so long, all later ones wait longer, and what is learned of the limit works against it.)
            if p.held && !paced && super::outside::each().is_none() {
                core().g.wait(p.submission);
                let (ready, step) = (Instant::now(), before.map_or(Duration::ZERO, |b| p.moment.saturating_duration_since(b)));
                let needed = ready.saturating_duration_since(p.moment);
                let turn = moments.turn(needed, step, if TURNS.load(Relaxed) { super::between::pictures() } else { 1 });
                late = turn == needed;
                sys::time::sleep_until(p.moment + turn);
            }
            // (**Finished first**, wherever the display has a queue of its own: what other programs draw on a picture as it is handed over, RivaTuner's overlay for one, comes under it else
            // (`Swapchain::present`). What has to go out at once goes behind the work that draws it, on the same queue, as in most games. From the owner's First Light port, f074c12, which had the wait from
            // here: with Reflex, V-Sync's own steps and on loading screens pictures still went out unfinished until 2026-12-30.)
            let apart = FINISHED.load(Relaxed) && core().g.shows_beside();
            if apart && !p.at_once {
                core().g.wait(p.submission);
            }
            before = Some(p.moment);
            // When it goes out: once the window has it. (Whoever holds pictures does so in that very call.)
            let now;
            {
                let mut images = self.images.lock().unwrap();
                // (Drawn for a window that has changed since: that image is gone. Taken from the line before it could be forgotten with the others.)
                if images.version != p.version {
                    self.open.fetch_sub(1, Relaxed);
                    continue;
                }
                number = number_of(p.of).max(number + 1);
                let reflex = matches!(begins::way(), begins::Way::Reflex | begins::Way::Boost);
                if reflex {
                    images.reflex_mark(number, Mark::PresentBegin);
                }
                begins::presents(number);
                let began = Instant::now();
                let went = images.present(p.image, number, apart && p.at_once, &super::outside::hold);
                now = Instant::now();
                super::outside::handed(began, now, images.mode == Present::Wait, p.told);
                crate::slowed::waited(crate::slowed::At::Handing, began);
                if reflex {
                    images.reflex_mark(number, Mark::PresentEnd);
                }
                let mut told = false;
                if went.is_ok() {
                    self.refused.store(0, Relaxed);
                }
                match went {
                    Ok(()) if images.mode == Present::Wait => {
                        self.took.store(self.began.elapsed().as_micros() as u64, Relaxed);
                        if images.tells() || PRETENDS.is_some() {
                            told = true;
                            self.line.0.lock().unwrap().on_the_way.push_back(Handed { number, of: p.of, at: Instant::now(), moment: p.moment, film: p.film });
                            self.line.1.notify_all();
                        }
                    }
                    Ok(()) => self.took.store(0, Relaxed),
                    Err(Refusal::Changed) => STALE.store(true, Relaxed),
                    Err(Refusal::Lost) => self.lost.store(true, Relaxed),
                    Err(Refusal::Other(e)) => {
                        if self.refused.fetch_add(1, Relaxed) < ROW {
                            say!("the window: {e}");
                        }
                    }
                }
                if !told {
                    self.evenly.lock().unwrap().picture(p.moment, now, p.film);
                }
            }
            self.open.fetch_sub(1, Relaxed);
            if PRETENDS.is_none() || !WAITS.load(Relaxed) {
                crate::hitches::picture(now, p.of.1);
            }
            rate.picture(now);
            crate::meter::picture(now);
            self.counts[between as usize].fetch_add(1, Relaxed);
            self.counts[2].fetch_add(late as u64, Relaxed);
        }
    }
    /// The pretended display: at each of its steps the first picture in line comes onto it.
    fn pretend(&self, rate: f64) {
        let step = Duration::from_secs_f64(1.0 / rate);
        let mut next = Instant::now();
        loop {
            next = (next + step).max(Instant::now() - step);
            sys::time::sleep_until(next);
            let h = self.line.0.lock().unwrap().came(next, step);
            if let Some(h) = h {
                crate::hitches::picture(next, h.of.1);
                self.evenly.lock().unwrap().picture(h.moment, next, h.film);
            }
            self.line.1.notify_all();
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
                        Some(x) => break (x.number, x.at),
                        None => l = self.line.1.wait(l).unwrap(),
                    }
                }
            };
            let there = self.images.lock().unwrap().on_screen(number);
            let mut l = self.line.0.lock().unwrap();
            // (Another window's images since, or none on the way any more.)
            if l.on_the_way.front().is_none_or(|x| x.number != number) {
                continue;
            }
            match there {
                Some(true) => {
                    let now = Instant::now();
                    if let Some(h) = l.came(now, self.a_step()) {
                        self.evenly.lock().unwrap().picture(h.moment, now, h.film);
                    }
                }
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
    /// Whether the display paces the frames by when each begins (`begin`): then a picture goes out as soon as it is there. Held for its moment besides, each wait fed the other: the pictures were held for
    /// as long as the slowest of the last ones had needed, and the next frame waited until an earlier one was on the screen. After a few late frames, as where a part of the city comes in, all came late,
    /// for seconds. (Found by the owner's SOTC port, 443beee: half the display's rate for five to eight seconds. 2026-12-28.)
    fn tied(&self) -> bool {
        let all = crate::display::limit() >= 1e9 / STEP.load(Relaxed) as f64 - 0.5;
        all && begins::way() == begins::Way::Own && super::between::pictures() == 1 && self.line.0.lock().unwrap().holds()
    }
    /// With V-Sync the display takes a picture at each of its steps now.
    fn paces(&self) -> bool {
        let took = self.took.load(Relaxed);
        took != 0 && self.began.elapsed().as_micros() as u64 <= took + 100_000
    }
}
/// How many pictures a second went out lately, and whether that is as many as the display takes.
#[derive(Default)]
struct Rate {
    last: VecDeque<Instant>,
    fills: bool,
}
impl Rate {
    fn picture(&mut self, now: Instant) {
        // (Something was loaded: counted anew.)
        if self.last.back().is_some_and(|b| now.saturating_duration_since(*b) > Duration::from_millis(100)) {
            self.last.clear();
        }
        self.last.push_back(now);
        if self.last.len() > 48 {
            self.last.pop_front();
        }
    }
    fn fills(&mut self, step: Duration) -> bool {
        if let (Some(a), Some(b), n @ 16..) = (self.last.front(), self.last.back(), self.last.len()) {
            let each = b.saturating_duration_since(*a) / (n as u32 - 1);
            // (What it was stays where it wouldn't come.)
            self.fills = each < step.mul_f32(if self.fills { 1.08 } else { 1.03 });
        }
        self.fills
    }
}
/// For tests: the next picture once more, just as the window gets it, into an image of the port's own and from there into `<own folder>/<name>.png` (`window <name>` in a script).
static SEEN: Mutex<Option<String>> = Mutex::new(None);
pub fn seen(name: &str) {
    *SEEN.lock().unwrap() = Some(name.into());
}
struct Seen {
    name: String,
    image: Image,
    view: gnm::gpu::View,
    to: gnm::gpu::Buffer,
}
impl Seen {
    fn new(name: String, d: gnm::gpu::ImageDesc) -> Result<Seen, String> {
        use gnm::gpu::{ViewDesc, ViewKind, usage};
        let g = core().g;
        let image = g.image(&gnm::gpu::ImageDesc { usage: usage::COLOR, ..d })?;
        let view = g.view(&image, &ViewDesc { kind: ViewKind::D2, format: d.format, mip: 0, mips: 1, layer: 0, layers: 1, stencil: false, swizzle: gnm::gpu::IDENTITY, usage: usage::COLOR })?;
        Ok(Seen { name, image, view, to: g.readback_buffer(d.width as u64 * d.height as u64 * 4)? })
    }
    fn write(self, submission: u64) {
        std::thread::spawn(move || {
            let (w, h) = (self.image.desc.width, self.image.desc.height);
            if !core().g.wait(submission) {
                return;
            }
            // SAFETY: the card is done with the buffer, which has four bytes for each point.
            let mut px = unsafe { std::slice::from_raw_parts(self.to.ptr(), w as usize * h as usize * 4) }.to_vec();
            if self.image.desc.format == gnm::gpu::Format::BGRA8 {
                px.as_chunks_mut::<4>().0.iter_mut().for_each(|p| p.swap(0, 2));
            }
            let r = std::fs::write(crate::places::get().own.join(format!("{}.png", self.name)), super::frame::png(w, h, &px));
            say!("the window as {}{}", self.name, r.map_or_else(|e| format!(" can't be written: {e}"), |()| String::new()));
        });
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

/// Whether the display holds the frames now, by V-Sync: then they need no limit as high as its rate. (Two clocks that nearly agree, a limit of 166 on a display of 165.08, show a frame twice now and
/// then or have one too many in line.)
pub fn paces() -> bool {
    SCREEN.get().is_some_and(Screen::paces)
}
/// The pretended display's rate, in thousandths.
pub fn pretended() -> Option<u32> {
    PRETENDS.map(|r| (r * 1e3) as u32)
}
/// Pictures handed over that aren't on the screen yet, where that is known (V-Sync), and those drawn for it that wait to be handed over.
pub fn in_line() -> [usize; 2] {
    SCREEN.get().map_or([0; 2], |s| [s.line.0.lock().unwrap().on_the_way.len(), s.open.load(Relaxed) as usize])
}
/// How pictures come to the window now, in words, for the log.
pub fn how() -> String {
    let hz = 1e9 / STEP.load(Relaxed).max(1) as f64;
    let waits = match *MODE.lock().unwrap() {
        Present::Wait => "V-Sync on",
        Present::Newest => "V-Sync fast",
        Present::Immediate => "V-Sync off",
    };
    let limit = crate::display::limit();
    let limit = if limit < f64::MAX { format!(", a limit of {limit:.0}") } else { String::new() };
    let outside = super::outside::rate().map_or(String::new(), |r| format!(", one from outside of {r:.0}"));
    format!("{waits} at {hz:.0} Hz{limit}{outside}")
}
/// The display's rate.
pub fn rate(rate: f64) {
    STEP.store((1e9 / rate.clamp(20.0, 1000.0)) as u64, Relaxed);
}
/// The next frame is about to begin: with V-Sync this waits until no more pictures than need to stand in line for the display (`line`), where the device tells that.
/// `pictures`: shown from one frame to the next.
pub fn begin(pictures: u32) {
    let Some(s) = SCREEN.get() else { return };
    let step = s.a_step();
    if !s.paces() {
        return;
    }
    // (Longer than it can take: then none comes, as while something is loaded without a picture, and nobody waits until one does.)
    let until = Instant::now() + step * 3 + Duration::from_millis(5);
    let mut l = s.line.0.lock().unwrap();
    while !l.quiet && s.open.load(Relaxed) as usize + l.on_the_way.len() > l.most(pictures) {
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
/// Pictures shown since this was last asked, for the log: frames, pictures between them, how many were ready too late; how evenly they came.
pub fn shown() -> Option<String> {
    let s = SCREEN.get()?;
    let [a, b, c] = std::array::from_fn(|i| s.counts[i].swap(0, Relaxed));
    Some(format!("{a} and {b} between them ({c} late){}", s.evenly.lock().unwrap().told()))
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_full_display_is_known() {
        use super::Rate;
        use std::time::{Duration, Instant};
        let (step, mut now, mut r) = (Duration::from_micros(6058), Instant::now(), Rate::default());
        let mut run = |r: &mut Rate, each: f32, n: u32| (0..n).for_each(|_| { now += step.mul_f32(each); r.picture(now) });
        run(&mut r, 1.0, 60);
        assert!(r.fills(step));
        run(&mut r, 1.06, 60);
        assert!(r.fills(step));
        run(&mut r, 1.5, 60);
        assert!(!r.fills(step));
        run(&mut r, 1.06, 60);
        assert!(!r.fills(step));
    }
    #[test]
    fn pictures_fit() {
        use super::fit;
        assert_eq!(fit((1920, 1080), (1920, 1080)), ([0; 3], [1920, 1080, 1]));
        assert_eq!(fit((1920, 1080), (2560, 1440)), ([0; 3], [2560, 1440, 1]));
        assert_eq!(fit((1920, 1080), (3440, 1440)), ([440, 0, 0], [2560, 1440, 1]));
        assert_eq!(fit((1920, 1080), (1280, 1024)), ([0, 152, 0], [1280, 720, 1]));
    }
}
