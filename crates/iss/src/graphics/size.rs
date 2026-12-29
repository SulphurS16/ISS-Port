//! How large the picture is: the size that is shown, and the one the scene is drawn as.
//!
//! The engine works every other size out from these two (0x1eff00, on a PS4 1920x1080 for both): its thirteen kinds of targets, whole, half, quarter
//! and smaller, the tiles of the blur. The interface is laid out in a space of its own (1920x1080 at 0x1d0ccc0), so menus come out as they were, only
//! finer; for a screen of another shape that space becomes wider or higher, and every camera's view with it.
//!
//! **A scene of another size than what is shown.** The engine takes the memory of its targets for the largest size each may have, and has a function
//! that describes all of them anew for the size there is now (0x18e210; its own use for that is the PS4 Pro). Both descriptions are kept, the one for
//! the scene and the one for what is shown, and put in place where a frame goes from one to the other: it begins its 41 passes one after another in
//! one function (0x198a70), each taking its targets then.
//! - With an upscaler (`resolve`) that is behind pass 29, where everything is lit and nothing is blurred yet: from there on all the engine does, blur,
//!   bright parts, the picture for the display, it does at the size shown, with that size's numbers in its constants. What those passes look back at is
//!   the lit picture, its depth and its motion: these three are brought over (`resolve::commands`).
//! - Without one, and where the scene is larger than what is shown, it is behind pass 32: the finished picture is scaled (`scaled`), and the interface
//!   drawn on it at full size.
//!
//! **Any size at any time.** On the PS4 the targets' memory is taken once, for the largest size each may have. Here a target is a picture on the card, and its
//! address in the game's memory only its name: so they get names of the port's own (`name`), a range with no memory behind it that has room for the largest
//! there can be, and the game's block keeps what they took of it.

use super::calls::rd;
use super::{core, pictures};
use crate::say;
use gnm::gpu::{Access, Submission};
use gnm::own::Own;
use gnm::textures::Texture;
use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};

pub(super) static SCALE: Own = Own::new("the finished picture scaled", include_bytes!("../../programs/scale.spv"));

/// What is shown, and what the scene is drawn as.
pub type Sizes = ((u32, u32), (u32, u32));
/// Those the frame at hand has. They change only as a frame begins (`begins`), to what was asked for last: all of a frame has the same, and the engine hears of a change before it settles what this frame
/// takes over from the one before. (Until 2026-12-29 they changed at any moment. In the middle of a frame the engine didn't know of it any more and mixed the first picture of the new size half and half with the
/// one before it, which was empty: for one picture the scene had half its light, wherever a setting was changed while playing. `local/run/sc6`.)
static WISHED: Mutex<Sizes> = Mutex::new(((1920, 1080), (1920, 1080)));
static ASKED: Mutex<Sizes> = Mutex::new(((1920, 1080), (1920, 1080)));
/// The engine has begun a frame.
static BEGUN: AtomicBool = AtomicBool::new(false);
/// The largest size anything may have: a screen of 7680x4320 with the scene twice as fine. (Four layers of eight bytes a point of it, the most a set
/// has, still have a size the engine can count: 32 bits.)
pub const MOST: (u32, u32) = (15360, 8640);
/// The scene, in percent of what is shown.
static PERCENT: Mutex<f64> = Mutex::new(100.0);

/// By the settings. (`ISS_SIZE=2560x1440`; `ISS_RENDER=67`: the scene at so many percent of it each way; for tests, before the game begins.)
pub fn start() {
    let size = |name| std::env::var(name).ok().and_then(|v| v.split_once('x').and_then(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?))));
    let s = crate::settings::sizes();
    let shown: (u32, u32) = size("ISS_SIZE").unwrap_or(s.0);
    let percent = std::env::var("ISS_RENDER").ok().and_then(|v| v.parse().ok()).unwrap_or(s.1);
    if !choose(shown, percent) {
        choose((1920, 1080), 100.0);
    }
}
/// So many percent of a size each way, to whole pairs of points.
fn of(shown: (u32, u32), percent: f64) -> (u32, u32) {
    let of = |n: u32| (n as f64 * percent.clamp(25.0, 200.0) / 200.0).round() as u32 * 2;
    (of(shown.0), of(shown.1))
}
pub fn wished() -> Sizes {
    *WISHED.lock().unwrap()
}
/// The scene at so many percent of what is shown each way, from the next frame on. False: larger than anything may be.
pub fn scene(percent: f64) -> bool {
    let shown = ASKED.lock().unwrap().0;
    choose(shown, percent)
}
/// What is shown, from the next frame on. False: as above.
pub fn show(shown: (u32, u32)) -> bool {
    let percent = *PERCENT.lock().unwrap();
    choose(shown, percent)
}
fn choose(shown: (u32, u32), percent: f64) -> bool {
    let s = of(shown, percent);
    if shown.0.max(s.0) > MOST.0 || shown.1.max(s.1) > MOST.1 {
        say!("no pictures of {}x{} with the scene at {percent} %: at most {}x{}", shown.0, shown.1, MOST.0, MOST.1);
        return false;
    }
    *PERCENT.lock().unwrap() = percent;
    *ASKED.lock().unwrap() = (shown, s);
    if !BEGUN.load(Relaxed) {
        *WISHED.lock().unwrap() = (shown, s);
    }
    true
}
/// Where the targets' names are: addresses that nothing lies at, from here to the end of what a description can hold (40 bits).
const NAMES: u64 = 0x78_0000_0000;
const NAMES_END: u64 = 0x100_0000_0000;
static NEXT: AtomicU64 = AtomicU64::new(NAMES);
thread_local! {
    /// Targets are being made.
    static MAKES: Cell<bool> = const { Cell::new(false) };
}
/// Pieces the engine takes from the card's block meanwhile are targets'.
pub fn named<T>(f: impl FnOnce() -> T) -> T {
    let before = MAKES.replace(true);
    let r = super::behind::names(f);
    MAKES.set(before);
    r
}
/// The name for a target's piece. None: no target is being made, or there are no names left. (All are made at the engine's start and stay.)
pub fn name(size: u64, align: u64) -> Option<u64> {
    if !MAKES.get() {
        return None;
    }
    let begin = |v: u64| v.next_multiple_of(align.max(0x1_0000));
    let r = NEXT.fetch_update(Relaxed, Relaxed, |v| Some(begin(v) + size).filter(|e| *e <= NAMES_END));
    r.ok().map(begin)
}
/// Where all names of pictures begin that nothing lies at: these, and before them the finer shadow maps' (`shadows`).
pub const ALL_NAMES: u64 = 0x70_0000_0000;
/// Whether an address is one of those.
pub fn is_name(at: u64) -> bool {
    (ALL_NAMES..NAMES_END).contains(&at)
}

/// The larger of the two each way: every whole picture of a frame is one of them.
pub fn largest() -> (u32, u32) {
    let (a, b) = wished();
    (a.0.max(b.0), a.1.max(b.1))
}
/// Whether an upscaler brings the scene up to the size shown: smaller, not larger.
pub fn smaller() -> bool {
    let (shown, scene) = wished();
    scene.0 < shown.0
}

/// The engine's thirteen sizes, in its order: what is shown; the scene, twice; half of it; a quarter (480x270 at least), and that halved four times;
/// the blur's tiles; the scene, twice; half of it.
fn kinds((shown, scene): Sizes) -> [(u32, u32); 13] {
    let half = (scene.0 >> 1, scene.1 >> 1);
    let quarter = ((scene.0 >> 2).max(480), (scene.1 >> 2).max(270));
    let less = |n: u32| (quarter.0 >> n, quarter.1 >> n);
    [shown, scene, scene, half, quarter, less(1), less(2), less(3), less(4), (half.0.div_ceil(20), half.1.div_ceil(20)), scene, scene, half]
}

/// The interface's space: its size, then how far it stays away from the edges.
const SPACE: u32 = 0x1d0ccc0;
/// That space for a picture: 1080 high at the least and 1920 wide at the least.
fn space((w, h): (u32, u32)) -> (i32, i32) {
    let shape = w as f64 / h as f64;
    if shape >= 16.0 / 9.0 { ((1080.0 * shape).round() as i32, 1080) } else { (1920, (1920.0 / shape).round() as i32) }
}

/// The engine's renderer: the two sizes at its beginning (the scene's 12 bytes in), the thirteen, the largest each of them may become.
const RENDERER: u32 = 0xf1bcd0;
const SCENE: usize = 0xc;
/// Whether the sizes have changed with this frame (a byte): what the card measured or kept at the old ones is nothing to go by. (The engine clears it.)
const CHANGED: usize = 0xdf0f04;
/// Its two sets for the display.
const DISPLAY: [usize; 2] = [0x8c4, 0x1050];
const KINDS: usize = 0xdf0f14;
const LARGEST: usize = 0xdf0f7c;
/// The object that holds nearly all of the engine's sets of targets; the one the interface is drawn into, on the finished picture; the one with how far
/// everything moved; the object that says which one has the lit picture (its place 16 bytes in). A set's bytes, and where in it a colour's, a depth's
/// description lie and which depth it is.
const TARGETS: u32 = 0xe682b0;
pub const PICTURE: u32 = 0xf1d4b0;
/// The context the engine draws in once a frame's passes are begun.
const BEHIND: u32 = 0xf2bae0;
const MOTION: u32 = 0xe77444;
const LIT: u32 = 0xe682a8;
const SET: usize = 0x78c;
pub const COLOR: usize = 0x28;
const DEPTH: usize = 0x74;
const DEPTH_AT: usize = 0x784;
const EACH: usize = 0xd0;

host::theirs! {
    all_again: 0x18e210, fn(usize);
    draw_to: 0x11f910, fn(usize, usize, usize);
    /// Has jobs run once a group of others is done (at once, if it is).
    behind: 0x244840, fn(usize, usize);
    /// A piece of one of the engine's memories: bytes, alignment, what for. A buffer's description: where, bytes an element, how many; its kind of memory.
    piece: 0x59d50, fn(usize, u64, u64, u64) -> u64;
    buffer: 0x61e260, fn(usize, u64, u32, u32);
    buffer_kind: 0x61e0c0, fn(usize, u32);
}
/// How many tiles of 128 x 72 the engine measures a picture's brightness in.
fn tiles((w, h): (u32, u32)) -> u32 {
    (w + 127) / 128 * ((h + 71) / 72)
}

/// Every word of the engine's that differs between the two sizes: where it lies, for the scene, for what is shown.
type Words = Vec<(usize, [u32; 2])>;
struct Both {
    sizes: Sizes,
    all: Words,
    /// Of these, those of the set the interface is drawn into; and its colour as it is described for each.
    picture: Words,
    colors: [[u32; 16]; 2],
}
static BOTH: Mutex<Option<Both>> = Mutex::new(None);
/// The sizes everything is described for now.
static ARE: Mutex<Sizes> = Mutex::new(((1920, 1080), (1920, 1080)));
/// All sets are to be described anew although the sizes stay: in HDR what is shown has other formats.
static ANEW: AtomicBool = AtomicBool::new(false);
pub fn anew() {
    ANEW.store(true, Relaxed);
}
/// While all sets are described anew: which they are.
static SETS: Mutex<Option<Vec<usize>>> = Mutex::new(None);

#[derive(Clone, Copy, PartialEq)]
pub enum For {
    Scene = 0,
    Shown = 1,
}
/// Writes the words for one of the two.
///
/// # Safety
/// On the engine's main thread; the engine's own places.
unsafe fn write(l: &Words, f: For) {
    for (at, w) in l {
        // SAFETY: the caller's word.
        unsafe { (*at as *mut u32).write(w[f as usize]) };
    }
}
/// Puts every size and every set of targets in place for one of the two. (Nothing where they are the same.)
///
/// # Safety
/// On the engine's main thread, between two of a frame's passes.
pub unsafe fn put(f: For) {
    if let Some(b) = BOTH.lock().unwrap().as_ref() {
        // SAFETY: the caller's word.
        unsafe { write(&b.all, f) };
    }
}

/// Both descriptions, by the engine's own function.
///
/// # Safety
/// On the engine's main thread, before a frame's passes.
unsafe fn describe(s: Sizes) -> Both {
    let r = host::at(RENDERER);
    // SAFETY: the engine's renderer and sets, all of them there since its start.
    let version = |scene| unsafe {
        (r as *mut (u32, u32)).write(s.0);
        ((r + SCENE) as *mut (u32, u32)).write(scene);
        ((r + KINDS) as *mut [(u32, u32); 13]).write(kinds((s.0, scene)));
        *SETS.lock().unwrap() = Some(vec![]);
        theirs::all_again()(host::at(TARGETS));
        again(host::at(PICTURE));
        let sets = SETS.lock().unwrap().take().unwrap_or_default();
        let words = |at: usize, n: usize| (0..n).map(move |k| at + 4 * k).map(|a| (a, rd::<u32>(a)));
        words(r + SCENE, 2).chain(words(r + KINDS, 26)).chain(sets.into_iter().flat_map(|s| words(s, SET / 4))).collect::<Vec<_>>()
    };
    pictures::anew();
    let shown = version(s.0);
    let scene = version(s.1);
    // (Those of sizes that are no more: gone, once nothing on its way needs them.)
    let was = std::mem::replace(&mut *ARE.lock().unwrap(), s);
    super::between::alone(|| {
        super::frame::done_so_far();
        pictures::only_the_new(&[kinds((was.0, was.0)), kinds(was)].concat());
        super::tiles::room_for(s.1);
    });
    // SAFETY: as above. (The display's own only change with what is shown; the interface's space with its shape.)
    unsafe {
        DISPLAY.iter().for_each(|d| again(r + d));
        ((r + CHANGED) as *mut u8).write(1);
        (host::at(SPACE) as *mut (i32, i32)).write(space(s.0));
        crate::hud::again();
    }
    let mut all: Words = scene.iter().zip(&shown).filter(|(a, b)| a.0 == b.0 && a.1 != b.1).map(|(a, b)| (a.0, [a.1, b.1])).collect();
    all.sort_unstable_by_key(|w| w.0);
    all.dedup_by_key(|w| w.0);
    let p = host::at(PICTURE);
    let picture: Words = all.iter().filter(|w| (p..p + SET).contains(&w.0)).copied().collect();
    let color = |l: &[(usize, u32)]| {
        let i = l.iter().position(|w| w.0 == p + COLOR).unwrap_or(0);
        std::array::from_fn(|k| l.get(i + k).map_or(0, |w| w.1))
    };
    say!("the picture is {}x{}, the scene {}x{}; {} of the engine's words go with that", s.0.0, s.0.1, s.1.0, s.1.1, all.len());
    Both { sizes: s, all, picture, colors: [color(&scene), color(&shown)] }
}

/// Jobs that were to run before all passes have begun: the group they wait for, and they.
static EARLY: Mutex<Vec<(usize, usize)>> = Mutex::new(Vec::new());
host::for_game! {
    /// A mirror image is drawn by jobs that begin as soon as it is known what it shows (0x3bfb90, 0x5974f0), while the main thread is still beginning later
    /// passes. By then the size shown may be in place for those: a job that took its targets just then drew into pictures of that size, and what it was to
    /// draw was missing in the water and on wet ground, in one frame of five on a busy PC (found 2026-12-24). So they wait until the scene's size is
    /// back for good (`fill`).
    /// The sun's shadow maps are drawn by such jobs as well (0x43c780). The maps have sizes of their own, but behind each round the same job puts what the sun sees over the whole picture
    /// (0x43c600): there the light on a tower was gone for single pictures, or fell where it never does, the more often the longer frames took (found 2026-12-28 by the last tour).
    fn early(group: usize, jobs: usize) {
        if BOTH.lock().unwrap().as_ref().is_some_and(|b| !b.all.is_empty()) {
            EARLY.lock().unwrap().push((group, jobs));
        } else {
            theirs::behind()(group, jobs);
        }
    }
}

/// The lit picture, its depth and its motion as the passes behind the switch have them.
#[derive(Clone)]
pub struct Shown {
    pub lit: Arc<Texture>,
    pub depth: Arc<Texture>,
    pub motion: Arc<Texture>,
}
static SHOWN: Mutex<Option<Shown>> = Mutex::new(None);
/// Whether the frame at hand went over behind its finished picture.
static APART: AtomicBool = AtomicBool::new(false);
/// Those of the frame at hand, if it went over to the size shown with an upscaler.
pub fn shown() -> Option<Shown> {
    SHOWN.lock().unwrap().clone()
}
/// Behind pass 29: from here on an upscaler's picture, at the size shown.
///
/// # Safety
/// On the engine's main thread, at the end of that pass's beginning.
pub unsafe fn over() {
    if !smaller() {
        return;
    }
    // SAFETY: the engine's own sets, as it has just had them described.
    unsafe {
        put(For::Shown);
        // (`ISS_LATE_SIZES=1`, a test: they stay for ten milliseconds more. Whatever takes a size meanwhile that it shouldn't comes out wrong each time.)
        static LATE: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| std::env::var("ISS_LATE_SIZES").is_ok_and(|v| v == "1"));
        if *LATE {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let lit: usize = rd(rd::<usize>(host::at(LIT)) + 0x10);
        let depth = rd::<i32>(lit + DEPTH_AT);
        let l = (|| {
            Some(Shown {
                lit: pictures::color(&rd(lit + COLOR))?.0,
                depth: (depth >= 0).then(|| pictures::depth(&rd(lit + DEPTH + depth as usize * EACH)))??.0,
                motion: pictures::color(&rd(host::at(MOTION) + COLOR))?.0,
            })
        })();
        if l.is_none() {
            say!("the scene has no pictures at the size shown");
        }
        *SHOWN.lock().unwrap() = l;
    }
}

/// Whether this frame's sizes are others than the last one's.
fn changes(s: Sizes) -> bool {
    // (As at the engine's start, and nothing has changed since: none.)
    let as_ever = s.0 == s.1 && BOTH.lock().unwrap().is_none() && *ARE.lock().unwrap() == s;
    ANEW.load(Relaxed) || !as_ever && BOTH.lock().unwrap().as_ref().is_none_or(|b| b.sizes != s)
}
/// A frame has begun. Where its sizes are others, the engine hears of it now, before it settles whether its edges are smoothed with the picture before: else it took
/// for that whatever was drawn at the new size last, an older place's picture for a moment.
pub fn begins() {
    BEGUN.store(true, Relaxed);
    let asked = *ASKED.lock().unwrap();
    *WISHED.lock().unwrap() = asked;
    if changes(asked) {
        // SAFETY: a byte of the engine's renderer, on its main thread. (It takes it back as the next frame begins.)
        unsafe { ((host::at(RENDERER) + CHANGED) as *mut u8).write(1) };
    }
}
/// The first frame with the sizes there are now. What an earlier one was drawn into is gone: no picture between it and the next can be drawn from its lists any more (`between`).
static SINCE: AtomicU64 = AtomicU64::new(0);
pub fn since() -> u64 {
    SINCE.load(Relaxed)
}
/// All sets were described anew for the frame at hand, whose passes haven't begun.
static NEW: AtomicBool = AtomicBool::new(false);
/// The frame at hand takes its sizes, before anything in it is worked out from them: as its lists begin (0x41b8d0). There the engine settles how it gets from the camera to a point of the picture for its lamps
/// (0x16bfd0), and the light's step looks for them in its tiles by that. (Until 2026-12-29 they were taken as the passes begin, a little later: in the first picture of every new size the lamps stood where they
/// had been in the old one, and nearly none gave any light. The change of an upscaler or a render scale while playing showed it. `local/run/sc2`, `sc7`.)
pub fn settle() {
    let s = wished();
    if !changes(s) {
        return;
    }
    ANEW.store(false, Relaxed);
    SINCE.store(super::frame::handed_over() + 1, Relaxed);
    // SAFETY: the engine's main thread, before the frame's passes.
    let b = unsafe { describe(s) };
    *BOTH.lock().unwrap() = Some(b);
    NEW.store(true, Relaxed);
}

host::for_game! {
    /// The engine opens the display and settles its sizes.
    fn sizes(renderer: usize) {
        own::sizes()(renderer);
        let s = wished();
        *ARE.lock().unwrap() = s;
        // SAFETY: the engine's renderer.
        unsafe {
            (renderer as *mut (u32, u32)).write(s.0);
            ((renderer + SCENE) as *mut (u32, u32)).write(s.1);
            ((renderer + KINDS) as *mut [(u32, u32); 13]).write(kinds(s));
            ((renderer + LARGEST) as *mut [(u32, u32); 13]).write(kinds((MOST, MOST)));
            // (Its margins to the sides and above, sixteen points at least, stay what they are.)
            (host::at(SPACE) as *mut (i32, i32)).write(space(s.0));
            crate::hud::again();
        }
    }
    /// The programs that work on whole pictures are made ready. The buffers for the brightness of a picture's tiles have room for 25 x 25, a PS4 Pro's at
    /// the most: beyond that nothing was written, and the engine added up what lay behind them.
    fn measures(o: usize) {
        own::measures()(o);
        let n = tiles(MOST);
        if n > 625 {
            for at in [0x23c, 0x250].map(|d| o + d) {
                theirs::buffer()(at, theirs::piece()(host::at(0xe0ca70), 4 * n as u64, 4, 0xe), 4, n);
                theirs::buffer_kind()(at, 0x6f);
            }
        }
    }
    /// The engine adds up what the card measured of a picture's brightness two frames ago, tile by tile, as many as the picture has now. Where that has another
    /// size since (an upscaler begins or ends, and the scene is smaller than what is shown), it added up a part of them or old ones, and the picture went dark
    /// for a second or two while the exposure followed. So it is told that nothing was measured yet, as it does itself where a size of its own changes.
    fn brightness(picture: usize, a: usize, context: usize, out: *mut f32) -> u8 {
        static LAST: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        // SAFETY: the engine's: a target's description, its width and height in the third word; how many measurements there are.
        unsafe {
            let size = rd::<u32>(picture + 8) & 0xfff_ffff;
            if LAST.swap(size, Relaxed) != size {
                (host::at(0xe5e8c0) as *mut u32).write(0);
            }
        }
        let there_is = own::brightness()(picture, a, context, out);
        if there_is != 0 {
            // SAFETY: the engine's place for it, just written.
            unsafe { *out = super::eye::measured(*out) };
        }
        there_is
    }
    /// A set of targets is described anew.
    fn again(set: usize) {
        own::again()(set);
        if let Some(l) = SETS.lock().unwrap().as_mut() {
            l.push(set);
        }
    }
    /// The engine begins a frame's passes, one after another.
    fn passes(frame: usize, context: usize) {
        core().programs.plays();
        *SHOWN.lock().unwrap() = None;
        // (While something loads other loops of the engine's draw, which never come by the lists.)
        settle();
        let new = NEW.swap(false, Relaxed);
        if !new && BOTH.lock().unwrap().is_none() {
            return own::passes()(frame, context);
        }
        // SAFETY: as above.
        unsafe { put(For::Scene) };
        own::passes()(frame, context);
        // (As the frame began (0x1f0be0) the engine aimed the context it draws in behind all passes at the finished picture, by its old description. What comes there without aiming itself went into a picture
        // nobody looks at any more: the black cover that opens at the end of a load. With an upscaler or a render scale the first picture of a place stood there bare, then the cover came and opened.
        // Found 2026-12-28 by the last tour.)
        if new {
            theirs::draw_to()(host::at(BEHIND), host::at(PICTURE), 0);
        }
    }
    /// All passes have begun: jobs on other threads fill them now. What is drawn into the scene's passes is of the scene's size; the interface comes last, on
    /// the finished picture. (Settled before the first of those jobs runs: those of the mirror images are let go here too, `early`.)
    fn fill(renderer: usize, jobs: usize) {
        if let Some(b) = BOTH.lock().unwrap().as_ref() {
            // SAFETY: the engine's main thread, at the end of the function that begins the passes.
            unsafe {
                write(&b.all, For::Scene);
                write(&b.picture, For::Shown);
            }
        }
        std::mem::take(&mut *EARLY.lock().unwrap()).into_iter().for_each(|(group, jobs)| theirs::behind()(group, jobs));
        super::contexts::passes_begin(renderer, jobs);
    }
    /// Behind the finished picture (pass 33, the map's): a scene of another size that no upscaler brought over goes over here.
    fn finished(context: usize) {
        let apart = {
            let (shown, scene) = wished();
            shown != scene && SHOWN.lock().unwrap().is_none()
        };
        APART.store(apart, Relaxed);
        if apart {
            // SAFETY: the engine's main thread, between two passes.
            unsafe { put(For::Shown) };
        }
        own::finished()(context);
        if apart {
            theirs::draw_to()(context, host::at(PICTURE), 0);
        }
    }
}
host::for_game! {
    /// The engine fills three of its targets with nought by the processor when it makes them: there is no memory behind a name, and a new picture is empty.
    fn emptied(to: *mut u8, v: i32, n: usize) -> *mut u8 {
        if !is_name(to as u64) {
            // SAFETY: the engine's own memory, as it asked.
            unsafe { std::ptr::write_bytes(to, v as u8, n) };
        }
        to
    }
}
pub fn calls() -> Vec<host::Call> {
    let emptied = [0x18f817, 0x471f4e, 0x471fe9].map(|at| host::Call { at, from: 0x9843b0, ours: emptied as *const () as usize });
    let early = [0x3bfe60, 0x597759, 0x43c9b9].map(|at| host::Call { at, from: 0x244840, ours: early as *const () as usize });
    emptied.into_iter().chain(early).collect()
}
host::ours! {
    sizes(also): 0x1eff00, fn(usize), sizes;
    again(also): 0x300b00, fn(usize), again;
    measures(also): 0x172320, fn(usize), measures;
    brightness(also): 0x171610, fn(usize, usize, usize, *mut f32) -> u8, brightness;
    passes(also): 0x198a70, fn(usize, usize), passes;
    fill: 0x1f2d70, fn(usize, usize), fill;
    finished(also): 0x195840, fn(usize), finished;
}

/// Whether the frame at hand has its finished picture scaled.
pub fn apart() -> bool {
    APART.load(Relaxed)
}
/// It is handed over. (While something is loaded the engine shows frames without any passes, only the interface on the finished picture: nothing goes over in
/// those.)
pub fn handed_over() {
    APART.store(false, Relaxed);
    *SHOWN.lock().unwrap() = None;
}
/// The finished picture of the frame at hand and the one at the size shown it is brought to, where it is.
pub fn finished_ones() -> Option<[Arc<Texture>; 2]> {
    if !apart() {
        return None;
    }
    let c = BOTH.lock().unwrap().as_ref().map(|b| b.colors)?;
    Some([pictures::color(&c[0])?.0, pictures::color(&c[1])?.0])
}
/// The commands that bring the one to the other.
pub fn scaled([from, to]: &[Arc<Texture>; 2]) -> Result<Option<Submission>, String> {
    let g = core().g;
    let Some(p) = SCALE.pipeline(g) else { return Err("the port's own programs aren't there".into()) };
    let (a, b) = (from.image.desc, to.image.desc);
    let mut k = g.commands()?;
    k.buffers(Access::All, Access::All);
    k.barriers();
    k.writing(&[&to.image], |k| k.compute(p, &[a.width, a.height, b.width, b.height, from.slots.first, to.slots.first], b.width.div_ceil(8), b.height.div_ceil(8), 1));
    k.buffers(Access::Storage, Access::All);
    Ok(Some(k.finish()))
}

#[cfg(test)]
mod tests {
    use super::{MOST, NAMES, is_name, kinds, name, named, of, space, tiles};
    /// As the engine works them out for a PS4.
    #[test]
    fn a_ps4s_sizes_come_out() {
        let p = (1920, 1080);
        assert_eq!(kinds((p, p)), [p, p, p, (960, 540), (480, 270), (240, 135), (120, 67), (60, 33), (30, 16), (48, 27), p, p, (960, 540)]);
        assert_eq!(kinds(((2560, 1440), (1280, 720)))[4], (480, 270));
    }
    #[test]
    fn a_ps4_pro_fills_its_tiles() {
        assert_eq!([(1920, 1080), (3200, 1800), (3840, 2160), (5120, 1440)].map(tiles), [225, 625, 900, 800]);
    }
    #[test]
    fn targets_have_names_of_their_own() {
        assert_eq!(name(256, 256), None);
        // (As many as the engine makes, each as large as it can be.)
        let most = MOST.0 as u64 * MOST.1 as u64 * 8;
        assert!(most * 4 < 1 << 32 && of((7680, 4320), 200.0) == MOST);
        let l: Vec<u64> = named(|| (0..100).map(|_| name(most, 256).unwrap()).collect());
        assert!(l[0] >= NAMES && l.windows(2).all(|w| w[1] >= w[0] + most && is_name(w[1]) && w[1] % 0x1_0000 == 0));
        assert_eq!(name(256, 256), None);
    }
    #[test]
    fn the_interface_has_room_on_every_screen() {
        assert_eq!([(1920, 1080), (2560, 1440), (2560, 1080), (1280, 800)].map(space), [(1920, 1080), (1920, 1080), (2560, 1080), (1920, 1200)]);
    }
}
