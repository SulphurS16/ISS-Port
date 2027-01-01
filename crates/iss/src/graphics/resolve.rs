//! Edges smoothed by NVIDIA's DLSS, AMD's FSR or Intel's XeSS in place of the game's own smoothing over two frames, at the picture's own size or from a
//! smaller scene.
//!
//! They keep a memory of the pictures before and want each drawn from a slightly different place. So the camera is shifted by up to half a point,
//! another way every time (`shifted`; the game's own shift is a quarter point, two ways in turns, for its own smoothing, which rests). Their work
//! goes in where everything is lit and nothing is blurred yet: behind the game's pass 29 (how far everything moved), in front of 30 (depth of
//! field, blur). They get the lit picture as it is, its depth, and where each point was in the picture before (`programs/resolve.comp`); what they
//! make goes in place of the lit picture, and the rest of the frame goes on from there. Where the scene is smaller than what is shown, the engine's own
//! targets are that large from there on (`size`), and the depth and the motion are brought over too. Surfaces read their textures as fine as the
//! size shown needs (`Gpu::surfaces`).
//!
//! Some way in front of that (`hold`), tiny lamps far brighter than white, which the shifted camera hits in one picture and misses in the next, are held
//! steady by a memory of the port's own (`programs/hold.comp`): the game's depth of field with its spots of light is pass 20, before the upscaler.
//!
//! **Pictures between frames** (`between`) have the same step, one after another: all pictures shown are one line, the game's and those between, and
//! each is told how far everything went since the one before it, whichever that was. So the memory goes on through all of them.
//!
//! A frame without motion (a screen without a world) has nothing for it: from the next one on the camera isn't shifted and the game smooths, until one
//! has. The engine settles its own smoothing anew each frame, so that comes back by itself.
//!
//! **XeSS's picture is softer than the game's own**, and is made as fine as that before anything else is done with it (`programs/fine.comp`). DLSS's and FSR's need nothing of the kind here.
//!
//! The vendors' libraries are the crate `upscale`'s (from the owner's other ports). Where one is missing, or doesn't suit the card, it says why and
//! the game smooths its edges itself.

use super::camera::Camera;
use super::calls::rd;
use super::core;
use crate::say;
use gnm::gpu::{Access, Compare, Format, Image, ImageDesc, ImageKind, Load, Pass, Pipeline, PipelineDesc, RasterState, Rect, Slots, StencilFace, Submission, Topology, View, ViewDesc, ViewKind, Viewport, usage};
use gnm::own::Own;
use gnm::textures::Texture;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::*};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
pub use upscale::Method;
use upscale::{Backend, Frame, Img, Key};

pub(super) static OWN: [&Own; 6] = [&INPUTS, &MASK, &HOLD, &LAY, &FINE, &OVER];
static INPUTS: Own = Own::new("the upscalers' inputs", include_bytes!("../../programs/resolve.spv"));
static MASK: Own = Own::new("what the upscalers are to look at anew", include_bytes!("../../programs/mask.spv"));
static HOLD: Own = Own::new("the lamps held steady", include_bytes!("../../programs/hold.spv"));
pub(super) static LAY: Own = Own::new("the upscaler's picture", include_bytes!("../../programs/lay.spv"));
static FINE: Own = Own::new("XeSS's picture made as fine as the game's own", include_bytes!("../../programs/fine.spv"));
static OVER: Own = Own::new("the scene at the size shown", include_bytes!("../../programs/over.spv"));

/// What is chosen, by its number.
static CHOSEN: AtomicU32 = AtomicU32::new(0);
/// Whether the frame at hand is smoothed that way: settled when its view is set.
static NOW: AtomicBool = AtomicBool::new(false);
/// Whether the upscaler is there, and whether the last frame had what it takes. (Screens without a world have no motion: nothing is shifted there.)
static READY: AtomicBool = AtomicBool::new(false);
static FED: AtomicBool = AtomicBool::new(true);

/// What works in the place of the one that is chosen, where that can't be had (`fails`); `NOBODY`: that one works itself.
static STANDS_IN: AtomicU32 = AtomicU32::new(NOBODY);
const NOBODY: u32 = u32::MAX;
fn of(n: u32) -> Method {
    [Method::Off, Method::Dlss, Method::Fsr, Method::Xess][n as usize & 3]
}
/// The one that works.
pub fn method() -> Method {
    of(match STANDS_IN.load(Relaxed) {
        NOBODY => CHOSEN.load(Relaxed),
        n => n,
    })
}
/// None works, though one is chosen: the scene has the size it has without one.
pub fn none_instead() -> bool {
    STANDS_IN.load(Relaxed) == Method::Off as u32
}
pub fn choose(m: Method) {
    let another = CHOSEN.swap(m as u32, Relaxed) != m as u32;
    if another {
        say!("edges are smoothed by {}", if m == Method::Off { "the game itself" } else { m.name() });
    }
    if STANDS_IN.swap(NOBODY, Relaxed) == Method::Off as u32 {
        crate::settings::sizes_again();
    }
}
/// (`ISS_UPSCALE=dlss`, `fsr` or `xess`, for tests: from the start.)
pub fn start() {
    if let Some(n) = std::env::var("ISS_MASK").ok().and_then(|v| v.parse().ok()) {
        STRONG.store(n, Relaxed);
    }
    if let Some(m) = std::env::var("ISS_UPSCALE").ok().and_then(|v| Method::parse(&v)) {
        choose(m);
    }
}
/// Whether the frame at hand is.
pub fn on() -> bool {
    NOW.load(Relaxed)
}

/// Whether it would be, if the frame has what it takes.
pub fn wanted() -> bool {
    READY.load(Relaxed)
}
/// The frame has what it takes, or not.
pub fn fed(yes: bool) {
    static TOLD: AtomicU32 = AtomicU32::new(0);
    if FED.swap(yes, Relaxed) != yes && TOLD.fetch_add(1, Relaxed) < 20 {
        say!("{} {}", method().name(), if yes { "goes on" } else { "rests: the picture has no motion of its own" });
    }
}

/// An image of the port's own, read and written by its programs.
pub(super) struct Ours {
    pub image: Image,
    view: View,
    pub slots: Slots,
}
impl Ours {
    pub fn new(format: Format, (w, h): (u32, u32)) -> Result<Ours, String> {
        let g = core().g;
        let use_ = usage::SAMPLED | usage::STORAGE;
        let image = g.image(&ImageDesc { kind: ImageKind::D2, format, width: w, height: h, depth: 1, layers: 1, mips: 1, samples: 1, usage: use_, cube: false })?;
        let view = g.view(&image, &ViewDesc { kind: ViewKind::D2, format, mip: 0, mips: 1, layer: 0, layers: 1, stencil: false, swizzle: gnm::gpu::IDENTITY, usage: use_ })?;
        let slots = g.slots(1)?;
        g.put(&[(slots.first, &view, false), (slots.first, &view, true)]);
        Ok(Ours { image, view, slots })
    }
    fn img(&self) -> Img {
        Img::of(&self.image, &self.view)
    }
}
struct Made {
    method: Method,
    key: Key,
    backend: Box<dyn Backend>,
    depth: Ours,
    motion: Ours,
    output: Ours,
    /// The same made finer, where the method's picture is softer than the game's own.
    fine: Option<Ours>,
    /// The memory of tiny lamps, as the picture before left it and as this one does, in turns; and the lit picture with them held.
    lamps: [Ours; 2],
    turn: usize,
    held: Ours,
    /// The lit picture before rain, smoke and other flat particles were drawn into it; how much they changed each point of it, in this picture and in the one before, in turns
    /// (`step`); where the upscaler is to go by the present picture.
    kept: Ours,
    shares: [Ours; 2],
    step: usize,
    mask: Ours,
    /// The images are as they were made; nothing went through the upscaler yet, nor through the memory.
    new: bool,
    fresh: bool,
    empty: bool,
}
struct Making {
    method: Method,
    key: Key,
    thread: JoinHandle<Result<Box<dyn Backend>, String>>,
}
/// The makers' libraries aren't made for two threads at once: one is made after another, let go and at work so. (Intel's takes more than a second to begin; whoever
/// goes through the choices faster than that had it at work twice.)
static ONE: Mutex<()> = Mutex::new(());
fn one_at_a_time() -> std::sync::MutexGuard<'static, ()> {
    ONE.lock().unwrap_or_else(|e| e.into_inner())
}
/// The upscalers asked for so far: what is no longer wished for when its turn comes isn't made.
static WISHES: AtomicU32 = AtomicU32::new(0);
/// Lets go of what isn't used any more, once no recording names any of it and the card is through with it, apart from the frames: another one may be under way. (By the count of submissions until
/// 2026-12-28: eight more, which with pictures between frames is hardly two frames.)
struct Old(Option<Made>);
impl Drop for Old {
    fn drop(&mut self) {
        let m = self.0.take();
        let _ = std::thread::Builder::new().name("upscaler".into()).spawn(move || {
            let _one = one_at_a_time();
            drop(m);
        });
    }
}
#[derive(Default)]
struct State {
    made: Option<Made>,
    making: Option<Making>,
    /// Views of the lit pictures it was given.
    views: Vec<(Arc<Texture>, View)>,
}
static STATE: Mutex<Option<State>> = Mutex::new(None);

/// The upscaler for a scene of this size and a picture of that, made on a thread of its own when it is first asked for (that takes a while). False: not
/// there yet.
fn ready(size: (u32, u32), output: (u32, u32)) -> bool {
    let m = method();
    let mut s = STATE.lock().unwrap();
    let s = s.get_or_insert_default();
    let g = core().g;
    if m == Method::Off {
        if let Some(x) = s.made.take() {
            g.let_go(Old(Some(x)));
        }
        return false;
    }
    let key = Key { render: size, output, ldr: false, exposed: false, masked: true, preset: 0 };
    if s.made.as_ref().is_some_and(|x| (x.method, x.key) == (m, key)) {
        return true;
    }
    if let Some(x) = s.made.take() {
        g.let_go(Old(Some(x)));
    }
    let making = match s.making.take() {
        Some(x) if (x.method, x.key) == (m, key) => x,
        other => {
            // (One of another kind or size still under way: let go once it is there.)
            if let Some(x) = other {
                std::thread::spawn(move || {
                    let made = x.thread.join();
                    let _one = one_at_a_time();
                    drop(made);
                });
            }
            let wish = WISHES.fetch_add(1, Relaxed) + 1;
            let make = move || {
                let _one = one_at_a_time();
                if WISHES.load(Relaxed) != wish {
                    return Err("another one is wished for".into());
                }
                upscale::available(m)?;
                upscale::make(m, key)
            };
            match std::thread::Builder::new().name("upscaler".into()).spawn(make) {
                Ok(thread) => Making { method: m, key, thread },
                Err(e) => return fails(m, &e.to_string()),
            }
        }
    };
    if !making.thread.is_finished() {
        s.making = Some(making);
        return false;
    }
    let backend = match making.thread.join() {
        Ok(Ok(b)) => b,
        Ok(Err(e)) => return fails(m, &e),
        Err(_) => return fails(m, "its making ended early"),
    };
    let ours = || {
        let four = |size| Ours::new(Format::RGBA16F, size);
        let one = || Ours::new(R8, size);
        let fine = if m == Method::Xess { Some(four(output)?) } else { None };
        Ok::<_, String>((Ours::new(Format::R32F, size)?, Ours::new(Format::RG16F, size)?, (four(output)?, fine), four(size)?, [four(size)?, four(size)?], four(size)?, [one()?, one()?], one()?))
    };
    match ours() {
        Ok((depth, motion, (output, fine), held, lamps, kept, shares, mask)) => {
            say!("{} is ready: {}x{} from {}x{}", m.name_for(size, key.output), key.output.0, key.output.1, size.0, size.1);
            s.made = Some(Made { method: m, key, backend, depth, motion, output, fine, lamps, turn: 0, held, kept, shares, step: 0, mask, new: true, fresh: true, empty: true });
            true
        }
        Err(e) => fails(m, &e),
    }
}
/// It can't be had: AMD's, which every card can do, works in its place, or the game smooths its edges itself. The player's choice stays, and is tried again at the next start or once it is chosen again. (Until 2026-12-31
/// the setting went back to off.)
fn fails(m: Method, why: &str) -> bool {
    let other = if m != Method::Fsr && upscale::available(Method::Fsr).is_ok() { Method::Fsr } else { Method::Off };
    say!("{} can't smooth the edges: {why}; {}", m.vendor_name(), if other == Method::Off { "the game does it itself" } else { "FSR does it" });
    let chosen = of(CHOSEN.load(Relaxed));
    // (Another one was chosen meanwhile.)
    if chosen == Method::Off || m != method() {
        return false;
    }
    STANDS_IN.store(other as u32, Relaxed);
    told(chosen, other);
    if other == Method::Off {
        // (The scene has the size it has without one again: a smaller one would only be stretched. By a thread of its own, for whoever asks is at a frame.)
        std::thread::spawn(crate::settings::sizes_again);
    }
    false
}
/// Another one works in the place of the one that was chosen, or none: the player is told once for each.
fn told(chosen: Method, works: Method) {
    static LAST: Mutex<Option<(Method, Method)>> = Mutex::new(None);
    if LAST.lock().unwrap().replace((chosen, works)) == Some((chosen, works)) || NEXT.load(Relaxed) & 1 << chosen as u32 != 0 {
        return;
    }
    let of = |t: &str, m: Method| config::texts::fill(t, &[m.vendor_name()]);
    let instead = if works == Method::Off { config::texts::say("It stays off for now.").to_string() } else { of("{} is used instead.", works) };
    crate::notice::say(vec![of("{} can't be used here.", chosen), instead]);
}
/// The player has the next start try one again as if nothing had been. Until then another goes on in its place.
static NEXT: AtomicU32 = AtomicU32::new(0);
pub fn next_time(m: Method) {
    NEXT.fetch_or(1 << m as u32, Relaxed);
    if m == Method::Dlss {
        config::trials::Trials::at(&crate::places::get().made).again(config::trials::DLSS);
    }
}
/// The one a setting's word names, where the device was made without it and the player hasn't said yet what is to be done about it.
pub fn left_out(word: &str) -> Option<Method> {
    Method::parse(word).filter(|m| upscale::lack(*m) == Some(upscale::Lack::Start) && NEXT.load(Relaxed) & 1 << *m as u32 == 0)
}

// --- The camera's shift ----------------------------------------------------------------------------------------------------------------------

/// Whether the engine smooths over two frames (a byte): off while an upscaler does the work.
const OVER_TWO: u32 = 0xda07f9;
/// Two numbers of the picture's evenly spread ones, in parts of a point around its middle, another pair each time.
pub fn shift(size: (u32, u32)) -> [f64; 2] {
    static TURN: AtomicU32 = AtomicU32::new(0);
    // (The smaller the scene, the more places it takes until each point shown was hit well.)
    let by = super::size::wished().0.0 as f32 / size.0.max(1) as f32;
    let [x, y] = spread(TURN.fetch_add(1, Relaxed), (8.0 * by * by).ceil().clamp(16.0, 80.0) as u32);
    [2.0 * x / size.0.max(1) as f64, -2.0 * y / size.1.max(1) as f64]
}
/// The shifts of the frame at hand and of the next one, and the size they are for.
///
/// In every frame the engine already works out what the next one takes for its camera before: this camera, with the shift the next frame will have (0x581240, what lies
/// at +0x380 of the view), so that what moved is measured without any shift. Its own smoothing goes to and fro between two, so it takes the one the view still has from
/// the frame before. Here each frame has another one, so it is given the next frame's then. (Until 2026-12-24 it wasn't: how far people and things moved was off by up
/// to a point, another one in each frame, for all the upscalers go by; and in pictures between that camera wasn't known for what it is, so Delsin was drawn there
/// blurred by the camera's turn.)
static SHIFTS: Mutex<Option<([[f64; 2]; 2], (u32, u32))>> = Mutex::new(None);
/// Of a view: the picture's bounds, with the shift in them.
const BOUNDS: usize = 0x5ac;
fn bounds([x, y]: [f64; 2]) -> [f32; 4] {
    let (x, y) = (x as f32, y as f32);
    [-1.0 - x, -1.0 - y, 1.0 - x, 1.0 - y]
}
/// The engine is about to work that out for the main view.
///
/// # Safety
/// The engine's own view, on the thread that works on it.
pub unsafe fn looks_ahead(view: usize) {
    let mut s = SHIFTS.lock().unwrap();
    let Some((l, size)) = s.as_mut().filter(|_| on()) else { return };
    *l = [l[1], shift(*size)];
    // SAFETY: the caller's word. (The frame's own bounds are set right behind it: `view_set`.)
    unsafe { *((view + BOUNDS) as *mut [f32; 4]) = bounds(l[1]) };
}
/// Halton's row for 2 and 3, so many of it round and round, from -0.5 to 0.5.
fn spread(turn: u32, many: u32) -> [f64; 2] {
    let row = |mut i: u32, base: u32| {
        let (mut f, mut r) = (1.0, 0.0);
        while i > 0 {
            f /= base as f64;
            r += f * (i % base) as f64;
            i /= base;
        }
        r
    };
    let i = turn % many + 1;
    [row(i, 2) - 0.5, row(i, 3) - 0.5]
}
host::theirs! {
    /// Sets the main view's bounds (left, bottom, right, top, in halves of the picture) and what follows from them.
    set_bounds: 0x581a50, fn(usize, *const [f32; 4]);
    /// Has the card note when it gets here, for one of the engine's own measures.
    note: 0x196ea0, fn(usize, usize);
    /// Draws how far the camera took every point (the renderer, the frame's context, the view); then the next target; how depth is tested.
    by_camera: 0x1936d0, fn(usize, usize, usize);
    draw_to: 0x11f910, fn(usize, usize, usize);
    depth_state: 0x622bb0, fn(usize, u32);
}
host::for_game! {
    /// Whether things draw how far they moved: the engine asks for that where it smooths over two frames or blurs what moves. An upscaler needs it too.
    fn wants_motion() -> u8 {
        if on() { 1 } else { own::wants_motion()() }
    }
    /// The step in front of that, which asks the same: for an upscaler it is done in any case, as the engine has it.
    fn motion(context: usize) {
        if !on() {
            return own::motion()(context);
        }
        /// Tested against (nearer or as near), not written.
        const DEPTH: u32 = 6 << 4 | 2;
        // SAFETY: the engine's own objects and functions, in its own order; the context's depth state and the mark that it was set.
        unsafe {
            if rd::<i32>(host::at(0x7d3f7b0)) < 1 {
                theirs::note()(host::at(0x7d3f7b8), context);
            }
            theirs::by_camera()(host::at(0xe682b0), context, rd(host::at(0x7f2d2b8)));
            theirs::draw_to()(context, host::at(0xe77444), 0);
            *((context + 0xde58) as *mut u32) = DEPTH;
            *((context + 0xde60) as *mut u8) |= 0x10;
            theirs::depth_state()(context + 8, DEPTH);
            super::size::over();
        }
    }
}
host::ours! {
    wants_motion(also): 0x193690, fn() -> u8, wants_motion;
    motion(also): 0x193d00, fn(usize), motion;
}
/// With how many looks along their slant surfaces are to be read at least (1: as the game asks).
static LOOKS: AtomicU32 = AtomicU32::new(1);
pub fn looks(least: u32) {
    LOOKS.store(least.clamp(1, 16), Relaxed);
}
/// The engine has set the main view up for a frame. Where an upscaler smooths it, its shift is ours. (`view`: the view's object.)
///
/// # Safety
/// On the engine's main thread, right behind its own function.
pub unsafe fn view_set(view: usize, size: (u32, u32)) {
    let smaller = super::size::smaller();
    let ready = view != 0 && ready(size, if smaller { super::size::wished().0 } else { size });
    let on = ready && FED.load(Relaxed);
    READY.store(ready, Relaxed);
    NOW.store(on, Relaxed);
    // (Textures as fine as the size shown wants them, where an upscaler makes that of it.)
    let by = if on && smaller { (size.0 as f32 / super::size::wished().0.0 as f32).log2() } else { 0.0 };
    let looks = LOOKS.load(Relaxed);
    static AS: [AtomicU32; 2] = [AtomicU32::new(0), AtomicU32::new(1)];
    if AS[0].swap(by.to_bits(), Relaxed) != by.to_bits() || AS[1].swap(looks, Relaxed) != looks {
        AS[1].store(looks, Relaxed);
        say!("surfaces read their textures {:.2} levels finer from now on, with {looks} looks along their slant at least", -by);
        let g = core().g;
        super::between::alone(|| {
            super::frame::done_so_far();
            g.surfaces(by, looks as u8)
        })
        .unwrap_or_else(|e| say!("textures stay as they are: {e}"));
    }
    let mut s = SHIFTS.lock().unwrap();
    if !on {
        *s = None;
        return;
    }
    // (Just come on, or for another size: from here on.)
    let now = match s.as_ref().filter(|s| s.1 == size) {
        Some((l, _)) => l[0],
        None => {
            let l = [shift(size), shift(size)];
            *s = Some((l, size));
            l[0]
        }
    };
    // SAFETY: the engine's own switch and function.
    unsafe {
        *(host::at(OVER_TWO) as *mut u8) = 0;
        theirs::set_bounds()(view, &bounds(now));
    }
}

// --- The step --------------------------------------------------------------------------------------------------------------------------------

/// What a frame has for it: the lit picture, its depth, where everything moved.
#[derive(Clone)]
pub struct Inputs {
    pub lit: Arc<Texture>,
    pub depth: Arc<Texture>,
    pub motion: Arc<Texture>,
    /// The same at the size shown, where that is another.
    pub over: Option<super::size::Shown>,
    /// Flat particles are drawn into it (`keep` comes before them).
    pub flat: bool,
}
/// A picture to be smoothed.
pub struct Picture {
    pub from: Camera,
    /// The cameras of the game's frame before, since which its motion counts, and of the picture before.
    pub game: Camera,
    pub before: Camera,
    /// How much of what things did since that frame they did since the picture before.
    pub part: f64,
    /// The time since the picture before, in milliseconds.
    pub ms: f32,
    /// It has nothing to do with the picture before.
    pub cut: bool,
}

impl Made {
    /// Their first use: into the layout every image here keeps.
    fn ready(&mut self, c: &mut gnm::gpu::Commands) {
        if std::mem::take(&mut self.new) {
            for x in [&self.depth, &self.motion, &self.output, &self.held, &self.kept, &self.mask].into_iter().chain(&self.fine).chain(&self.lamps).chain(&self.shares) {
                c.image(&x.image, Access::Nothing, Access::Storage);
            }
        }
        c.barriers();
    }
}
/// The engine's exposure as it is now.
fn exposure() -> f32 {
    const EXPOSURE: u32 = 0xe7f514;
    // SAFETY: a number of the engine's.
    let e: f32 = unsafe { rd(host::at(EXPOSURE)) };
    if e.is_finite() { e.clamp(1e-3, 1e4) } else { 1.0 }
}
/// What is far brighter than white, in the lit picture's numbers: white is about 1.3 when multiplied by the exposure.
fn extreme() -> f32 {
    40.0 / exposure()
}
/// How far XeSS's picture is made finer, in hundredths (`finer <hundredths>` in a list of steps, to compare; 0: as it comes).
pub static FINER: AtomicU32 = AtomicU32::new(80);
/// The commands that hold its tiny lamps steady, behind everything that shines by itself and in front of the depth of field.
pub fn hold(i: &Inputs, p: &Picture) -> Result<Option<Submission>, String> {
    let mut s = STATE.lock().unwrap();
    let Some(m) = s.as_mut().and_then(|s| s.made.as_mut()) else { return Ok(None) };
    let (g, size) = (core().g, m.key.render);
    if (i.lit.image.desc.width, i.lit.image.desc.height) != size {
        return Ok(None);
    }
    let (Some(hold), Some(lay)) = (HOLD.pipeline(g), LAY.pipeline(g)) else { return Err("the port's own programs aren't there".into()) };
    let mut c = g.commands()?;
    c.buffers(Access::All, Access::All);
    m.ready(&mut c);
    let groups = [size.0.div_ceil(8), size.1.div_ceil(8)];
    m.turn ^= 1;
    let mut words = [0u32; 21];
    words.iter_mut().zip(p.from.since(&p.before)).for_each(|(w, x)| *w = x.to_bits());
    let memory = [m.turn ^ 1, m.turn].map(|k| m.lamps[k].slots.first);
    words[12..].copy_from_slice(&[size.0, size.1, i.lit.slots.first, i.depth.slots.first, memory[0], memory[1], m.held.slots.first, extreme().to_bits(), (p.cut || m.empty) as u32]);
    c.compute(hold, &words, groups[0], groups[1], 1);
    c.buffers(Access::Storage, Access::All);
    c.barriers();
    c.writing(&[&i.lit.image], |c| c.compute(lay, &[size.0, size.1, m.held.slots.first, i.lit.slots.first], groups[0], groups[1], 1));
    c.buffers(Access::Storage, Access::All);
    m.empty = false;
    Ok(Some(c.finish()))
}
/// The commands that keep the lit picture as it is before rain, smoke and other flat particles are drawn into it.
pub fn keep(i: &Inputs) -> Result<Option<Submission>, String> {
    let mut s = STATE.lock().unwrap();
    let Some(m) = s.as_mut().and_then(|s| s.made.as_mut()) else { return Ok(None) };
    let (g, size) = (core().g, m.key.render);
    if (i.lit.image.desc.width, i.lit.image.desc.height) != size {
        return Ok(None);
    }
    let Some(lay) = LAY.pipeline(g) else { return Err("the port's own programs aren't there".into()) };
    let mut c = g.commands()?;
    c.buffers(Access::All, Access::All);
    m.ready(&mut c);
    c.compute(lay, &[size.0, size.1, i.lit.slots.first, m.kept.slots.first], size.0.div_ceil(8), size.1.div_ceil(8), 1);
    c.buffers(Access::Storage, Access::All);
    Ok(Some(c.finish()))
}
/// For tests: `fed mask`, `fed picture`: what is shown in place of what an upscaler that enlarges makes, point for point: the mask, or the lit picture as it is
/// before the flat particles.
pub static INSTEAD: AtomicU32 = AtomicU32::new(0);
/// How much of a change those particles make from picture to picture counts for the upscalers, in percent. (`fed tell <percent>` in a list of steps, `ISS_MASK` from the start. 0: they aren't
/// told, as before 2026-12-24; 100000: of everything, everywhere.)
pub static STRONG: AtomicU32 = AtomicU32::new(400);
fn strong() -> f32 {
    STRONG.load(Relaxed) as f32 / 100.0
}
/// One number a point, from 0 to 1.
const R8: Format = Format(61);
/// The commands that smooth it, behind everything that is lit.
pub fn commands(i: &Inputs, p: &Picture) -> Result<Option<Submission>, String> {
    let mut s = STATE.lock().unwrap();
    let g = core().g;
    // (Without an upscaler's picture a frame that has gone over to the size shown still needs one: the scene's own, larger.)
    let plain = || i.over.as_ref().map(|o| over(g.commands()?, i, o, 0)).transpose();
    let Some(s) = s.as_mut() else { return plain() };
    let State { made: Some(m), views, .. } = s else { return plain() };
    let size = m.key.render;
    let goes = i.over.as_ref().map_or(size, |o| (o.lit.image.desc.width, o.lit.image.desc.height));
    if (i.lit.image.desc.width, i.lit.image.desc.height) != size || m.key.output != goes {
        return plain();
    }
    let (Some(inputs), Some(mask), Some(lay)) = (INPUTS.pipeline(g), MASK.pipeline(g), LAY.pipeline(g)) else { return Err("the port's own programs aren't there".into()) };
    if !views.iter().any(|v| Arc::ptr_eq(&v.0, &i.lit)) {
        let d = i.lit.image.desc;
        views.retain(|v| Arc::strong_count(&v.0) > 1);
        views.push((i.lit.clone(), g.view(&i.lit.image, &ViewDesc { kind: ViewKind::D2, format: d.format, mip: 0, mips: 1, layer: 0, layers: 1, stencil: false, swizzle: gnm::gpu::IDENTITY, usage: usage::SAMPLED })?));
    }
    let lit = views.iter().find(|v| Arc::ptr_eq(&v.0, &i.lit)).map(|v| Img::of(&v.0.image, &v.1)).ok_or("the lit picture has no view")?;
    let mut c = g.commands()?;
    c.buffers(Access::All, Access::All);
    m.ready(&mut c);
    let groups = [size.0.div_ceil(8), size.1.div_ceil(8)];
    let mut words = [0u32; 32];
    for (k, x) in p.from.since(&p.game).into_iter().chain(p.from.since(&p.before)).enumerate() {
        words[k] = x.to_bits();
    }
    let same = p.game == p.before && p.part == 1.0;
    words[24..].copy_from_slice(&[size.0, size.1, i.depth.slots.first, i.motion.slots.first, m.depth.slots.first, m.motion.slots.first, (p.part as f32).to_bits(), same as u32]);
    c.compute(inputs, &words, groups[0], groups[1], 1);
    c.buffers(Access::Storage, Access::All);
    c.barriers();
    let strong = if i.flat { strong() } else { 0.0 };
    m.step ^= 1;
    let [now, last] = [m.step, m.step ^ 1].map(|k| m.shares[k].slots.first);
    let known = !(p.cut || m.fresh) as u32;
    c.compute(mask, &[size.0, size.1, m.kept.slots.first, i.lit.slots.first, last, m.motion.slots.first, now, m.mask.slots.first, strong.to_bits(), known], groups[0], groups[1], 1);
    c.buffers(Access::Storage, Access::All);
    c.barriers();
    let (depth, motion, output, mask) = (m.depth.img(), m.motion.img(), m.output.img(), m.mask.img());
    let f = Frame {
        color: &lit,
        mv: &motion,
        depth: &depth,
        mask: Some(&mask),
        exposure: None,
        output: &output,
        size,
        out_size: m.key.output,
        jitter: p.from.off(size),
        mv_scale: (1.0, 1.0),
        reset: p.cut || m.fresh,
        dt_ms: p.ms,
        near: 10.0,
        far: 1e7,
        fov_y: p.from.angle(),
        metres: 0.01,
    };
    // (`ISS_FED=1`, a test: what the upscaler is told, frame by frame.)
    static TOLD: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| std::env::var("ISS_FED").is_ok_and(|v| v == "1"));
    if *TOLD {
        let shift = p.from.shift.map(|s| s * 1e3);
        say!("fed: {:?} drawn {:.3} {:.3} points off (shift {:.3?}), {:.1} ms, sees {:.2} degrees{}{}{}", size, f.jitter.0, f.jitter.1, shift, f.dt_ms, f.fov_y.to_degrees(), if f.reset { ", anew" } else { "" }, if same { "" } else { ", its own way" }, if i.over.is_some() { ", over" } else { "" });
    }
    let mut r = Ok(());
    // (An old one may just be let go. After the owner's The Last Guardian port.)
    let one = one_at_a_time();
    // (The makers' libraries take it in the general layout.)
    c.writing(&[&i.lit.image], |c| c.lend(|cb| r = m.backend.evaluate(cb, &f)));
    r.map_err(|e| format!("{e} (drawn {:.3} {:.3} points off, {:.1} ms, sees {:.1} degrees)", f.jitter.0, f.jitter.1, f.dt_ms, f.fov_y.to_degrees()))?;
    drop(one);
    m.fresh = false;
    c.buffers(Access::All, Access::All);
    let mut made = &m.output;
    let by = FINER.load(Relaxed) as f32 / 100.0;
    if let (Some(finer), Some(fine), true) = (&m.fine, FINE.pipeline(g), by > 0.0) {
        c.barriers();
        let (w, h) = m.key.output;
        c.compute(fine, &[w, h, m.output.slots.first, finer.slots.first, exposure().to_bits(), by.to_bits()], w.div_ceil(8), h.div_ceil(8), 1);
        c.buffers(Access::Storage, Access::All);
        made = finer;
    }
    if let Some(o) = &i.over {
        let picture = match INSTEAD.load(Relaxed) {
            1 => &m.mask,
            2 => &m.kept,
            _ => made,
        };
        return over(c, i, o, picture.slots.first).map(Some);
    }
    c.barriers();
    c.writing(&[&i.lit.image], |c| c.compute(lay, &[size.0, size.1, made.slots.first, i.lit.slots.first], groups[0], groups[1], 1));
    c.buffers(Access::Storage, Access::All);
    Ok(Some(c.finish()))
}
/// What the passes behind the switch to the size shown look back at: the lit picture (`made`: an upscaler's; 0: the scene's own, larger), its motion and
/// its depth.
fn over(mut c: gnm::gpu::Commands, i: &Inputs, o: &super::size::Shown, made: u32) -> Result<Submission, String> {
    let g = core().g;
    let Some(p) = OVER.pipeline(g) else { return Err("the port's own programs aren't there".into()) };
    let (a, b) = (i.lit.image.desc, o.lit.image.desc);
    c.buffers(Access::All, Access::All);
    c.barriers();
    let words = [a.width, a.height, b.width, b.height, made, i.lit.slots.first, i.motion.slots.first, o.lit.slots.first, o.motion.slots.first];
    c.writing(&[&o.lit.image, &o.motion.image], |c| c.compute(p, &words, b.width.div_ceil(8), b.height.div_ceil(8), 1));
    // The depth is drawn: programs can't write to such a picture.
    let depth = o.depth.image.desc.format;
    let drawn = drawn(depth);
    let all = Rect { x: 0, y: 0, width: b.width, height: b.height };
    c.begin(&Pass { colors: [const { None }; 8], depth: Some((o.depth.target(0, 0, 1, depth)?, Load::Discard, Load::Clear([0.0; 4]), false)), width: b.width, height: b.height, layers: 1 });
    c.pipeline(drawn.as_ref().map_err(|e| e.clone())?);
    c.topology(Topology::Triangles);
    c.viewports(&[Viewport { x: 0.0, y: 0.0, width: b.width as f32, height: b.height as f32, min: 0.0, max: 1.0 }], &[all]);
    c.plain_state();
    let face = StencilFace { ops: [0; 3], compare: 7 };
    c.raster(&RasterState { cull_front: false, cull_back: false, front_ccw: false, clamp: false, bias: [0.0; 3], depth_test: true, depth_write: true, depth_compare: Compare::Always, stencil: false, stencil_read: 255, stencil_write: 255, front: face, back: face, stencil_ref: 0, own: 0, bounds: None }, None);
    c.words(0, &[a.width, a.height, b.width, b.height, i.depth.slots.first]);
    c.draw(3, 1, 0, 0);
    c.end();
    c.buffers(Access::All, Access::All);
    Ok(c.finish())
}
/// The depth brought to the size shown. (All of the engine's scenes have theirs in one format: made at the start with the port's other programs.)
fn drawn(depth: Format) -> &'static Result<Pipeline, String> {
    static DRAWN: Mutex<Vec<(Format, &'static Result<Pipeline, String>)>> = Mutex::new(Vec::new());
    let mut l = DRAWN.lock().unwrap();
    if let Some(p) = l.iter().find(|x| x.0 == depth) {
        return p.1;
    }
    let make = || {
        let g = core().g;
        let module = |b: &[u8]| g.module(&b.as_chunks::<4>().0.iter().map(|w| u32::from_le_bytes(*w)).collect::<Vec<_>>());
        let (v, f) = (module(include_bytes!("../../programs/over.vert.spv"))?, module(include_bytes!("../../programs/over.frag.spv"))?);
        g.graphics(&PipelineDesc { vertex: Some(&v), pixel: Some(&f), constants: [&[]; 2], topology: Topology::Triangles, blend: Default::default(), colors: [Format(0); 8], depth, samples: 1, wireframe: false, clamp_depth: false, alpha_to_coverage: false, undrawn: false, coarse: false })
    };
    l.push((depth, Box::leak(Box::new(make()))));
    l[l.len() - 1].1
}
/// The same ahead of play.
pub(super) fn drawn_ahead() {
    // (With marks beside the depth and without.)
    [Format::D32F, Format(20)].into_iter().for_each(|f| _ = drawn(f));
}
/// It can't be used any more: the game smooths its edges itself again.
pub fn failed(why: &str) {
    fails(method(), why);
}

#[cfg(test)]
mod tests {
    #[test]
    fn shifts_are_spread_evenly() {
        let l: Vec<[f64; 2]> = (0..16).map(|i| super::spread(i, 16)).collect();
        assert!(l.iter().flatten().all(|x| x.abs() <= 0.5));
        let middle = |k: usize| l.iter().map(|x| x[k]).sum::<f64>() / 16.0;
        assert!(middle(0).abs() < 0.05 && middle(1).abs() < 0.05, "{} {}", middle(0), middle(1));
        // No two the same, and round and round.
        assert!((0..16).all(|i| (0..i).all(|j| l[i] != l[j])) && super::spread(16, 16) == l[0]);
    }
}
