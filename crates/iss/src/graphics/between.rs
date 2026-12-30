//! Pictures between the game's own frames, and what they are made of: a frame drawn once more from another camera. The steps kept from the
//! first time (`gnm::Kept`) are handed in again; in front of them what the programs are given is made anew for that camera (`camera`).
//!
//! Where the camera goes on to is known early: the game works it out after the world's update, before anything of the next frame is drawn
//! (`view_set`). So a picture lies exactly between two real ones, and nothing of the camera is guessed. A thread of its own (`run`) takes each frame when it was
//! handed over, waits for that camera and hands the pictures to the card, always in front of the next frame: that one waits until they are on their way (`close`),
//! mostly for nothing, as the game still makes its lists meanwhile. When each is seen, the window decides (`moments`).
//!
//! (Until 2026-12-26 the thread waited for the card to be done with the frame first, and a frame the game handed over before that had none: on a card that others kept busy, or with V-Sync,
//! every second one, now this, now that. The owner saw it as pictures that came choppily though there were more of them.)
//!
//! What moves by itself goes that part of the way from where this frame has it to where the next one has it (`poses`): a figure by its bones, a thing by
//! its place. Which things move, the step says that draws how far everything moved: it is given where each was (all its other steps have the same matrix, to
//! the last bit). What the next frame doesn't see any more goes on as it went. (All did until 2026-12-24: an arm that swings was drawn too long.)
//!
//! A picture follows the one before it, the first the frame itself: for the edges smoothed over two frames, the blur of what moved, the
//! ambient occlusion. What the next frame looks back at is set aside for them and put back after the last: the game's own frames stay as
//! they are.
//!
//! (The ways found by the owner's Bloodborne and Demon's Souls ports, native/between.rs and render/between.rs: docs/PROVENANCE.md.)
//!
//! What a frame has in the renderer's rings is that frame's alone until the one after the next begins, on the processor's side and on the
//! card's: made anew there, nothing has to be put back. (The game begins that one once the card has marked the frame as done; the pictures made
//! of it come after that mark, so it is held until they are done too: `drawn`.) Lamps lie in tables the card works on itself: a small program of ours moves them.
//! Pictures that are drawn once a frame, read, and drawn over in the same frame (the sun's shadow map, over which the rain's is drawn) are
//! kept as they were when they were read.

use super::calls::rd;
use super::camera::{self, Camera, Follow, Kind, VIEW, kind};
use super::{core, crisp, marks, placement, poses, resolve, size};
use crate::{places, say};
use gnm::Kept;
use gnm::gpu::{Access, Buffer, Image, ImageDesc, Region, Submission, usage};
use gnm::tape::{Mark, Tape};
use gnm::textures::Texture;
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::*};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// The engine's main view: a pointer to it.
const MAIN_VIEW: u32 = 0x7f2d2b8;
/// The size it renders at.
const SIZE: u32 = 0xe68a50;

/// The main view as it stands.
fn view() -> Option<Vec<u8>> {
    // SAFETY: the engine's pointer; the object is there from the first level on.
    unsafe {
        let p = rd::<usize>(host::at(MAIN_VIEW));
        (p != 0).then(|| std::slice::from_raw_parts(p as *const u8, VIEW).to_vec())
    }
}
/// The main view's camera, as it stands now.
pub fn camera() -> Option<Camera> {
    Camera::of(&view()?)
}
fn size() -> (u32, u32) {
    // SAFETY: two numbers of the engine's.
    unsafe { rd(host::at(SIZE)) }
}
/// Whether something has the picture's shape: it is the picture, or a smaller one of it.
fn shaped(w: u32, h: u32) -> bool {
    shaped_like(size::largest(), w, h)
}
fn shaped_like((a, b): (u32, u32), w: u32, h: u32) -> bool {
    w <= a && (w as i64 * b as i64 - h as i64 * a as i64).unsigned_abs() * 2 <= 3 * a.max(b) as u64
}

/// The engine's compute programs that put corners in their places by the bones there are (faces, clothes: three outputs, two or one), and those around
/// them: what a face's expressions add to its corners (the bones' program takes those and writes in the same place, so one is never done without the
/// other), which way its surface looks after that, and where its skin is drawn together. Done again for each picture, with the bones as far on as they
/// are in it.
fn skins(code: u64) -> bool {
    matches!(code, 0x703c936e66086c46 | 0x38735510b3cc6135 | 0x546a349829d2951b | 0x76dfbfaa0fbd3007 | 0x71c92892189fff68 | 0xdcffe690d3aa710b)
}

/// A frame that can be drawn again.
pub struct Drawn {
    /// What of it is drawn again, in pieces, each with the port's own step behind it, and what those are given.
    kept: Vec<(Option<Kept>, Option<Step>)>,
    inputs: Option<resolve::Inputs>,
    pub camera: Camera,
    /// The picture's before it.
    pub before: Camera,
    /// That was another place.
    fresh: bool,
    size: (u32, u32),
    /// What its programs were given, as it was noted; from it (`prepare`): what follows the camera (what it is, where, how many numbers), the
    /// things that moved, the bones (where they are now, before, how many numbers).
    marks: Vec<Mark>,
    /// The constants of the steps that draw how far everything moved. Only those say where a thing was: the engine keeps one copy of them for each recording and
    /// writes anew what a program asks for, so in all other steps there still stands where the last thing was that moved, Delsin as a rule. (By that whatever stood
    /// within 3 m of him was sent off in every picture between: lamp posts, window frames.)
    movers: HashSet<u64>,
    blocks: Vec<(Kind, u64, usize)>,
    went: Arc<camera::Moving>,
    /// By where a halo's block stands: the thing it belongs to.
    halos: HashMap<u64, camera::Placed3>,
    bones: Vec<(u64, u64, usize)>,
    /// Lists of lamps' glares: where each is, and whose glares they are.
    glares: Vec<(u64, Vec<Option<camera::Lamp>>)>,
    /// The lights whose maps of shadows are drawn again; what moved in those, and by block where the matrices stand that draw it.
    /// Its figures and its parts that moved, by the engine's own names (`poses`); what each of those is drawn with; by where a figure's bones lie, where the
    /// next frame's do.
    figures: Arc<poses::Figures>,
    moved: Vec<([u32; 12], poses::Part)>,
    named: HashMap<poses::Part, Vec<camera::Drawn>>,
    next: HashMap<u64, u64>,
    /// What of the menus and the HUD it draws; its shapes there, by where the block stands that draws each, where they are and where the next frame has them;
    /// the letters of signs and texts, and by how much they go on.
    hud: marks::Drawn,
    shapes: HashMap<u64, (poses::Part, [f32; 16], Option<[f32; 16]>)>,
    letters: Vec<(u64, Vec<f32>, Option<[f32; 2]>)>,
    lights: Vec<camera::Light>,
    casts: camera::Casts,
    casting: HashMap<u64, Vec<(usize, usize)>>,
    /// Where the hero stands.
    hero: Option<camera::V3>,
    lamps: Lamps,
    /// What its particles are drawn from.
    records: Option<super::both::Records>,
    /// The camera the lamps are for now.
    lit: Camera,
    /// How many copies are made of pictures that are drawn over in the frame (`keep_apart`).
    apart: usize,
    /// What of its rings the processor wrote.
    rings: placement::Processors,
    /// What the port's own steps are given.
    given: Given,
    /// For `ISS_HALVES`: the frame's parts of the rings, everything noted, the blocks made anew last.
    checked: Option<(Vec<(u64, u64)>, Vec<Mark>, Vec<(Kind, u64, Vec<f32>)>)>,
}
/// (`ISS_HALVES=1`, a test: what a picture between was drawn from is read back from the card and held against what it should be.)
static CHECKS: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| std::env::var("ISS_HALVES").is_ok_and(|v| v == "1"));
/// (`ISS_BEFORES=1`, a test: says of every picture between how many blocks have another camera of the frame before than the one known here.)
static BEFORES: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| std::env::var("ISS_BEFORES").is_ok_and(|v| v == "1"));
/// A picture to be made of it.
pub struct Picture {
    pub from: Camera,
    /// The camera of the picture before this one.
    pub before: Camera,
    /// The time from the picture before to the frame's own, over that to this one.
    pub pace: f64,
    /// How far on the way to the next frame it is, and the one before it was; and how long that step is to the last one, for what goes on as it went.
    pub parts: [f64; 2],
    pub goes: f64,
    /// How far the hero has gone from where the frame has him, in each.
    pub hero: Option<[camera::V3; 2]>,
    /// Milliseconds since the picture before.
    pub ms: f32,
}
/// The frame's lamps: the two tables, and how many there are.
#[derive(Clone, Copy, Default)]
struct Lamps {
    tables: [u64; 2],
    n: u32,
}
fn lamps() -> Lamps {
    let (tables, n) = super::both::lamps();
    Lamps { tables, n }
}

/// All that is in a picture's first level.
fn all(i: &Image) -> Region {
    Region { mip: 0, layer: 0, layers: i.desc.layers.max(1), offset: [0; 3], size: [i.desc.width, i.desc.height, 1] }
}
fn copy(c: &mut gnm::gpu::Commands, from: &Image, to: &Image) {
    c.copy_image(from, &all(from), to, &all(to));
}
/// Another picture of the same kind.
fn like(i: &Image) -> Option<Arc<Image>> {
    let g = core().g;
    // (Nothing is drawn to it.)
    let new = g.image(&ImageDesc { usage: i.desc.usage & !usage::OWN, ..i.desc }).inspect_err(|e| say!("no room to keep a picture: {e}")).ok()?;
    core().submit_apart(vec![g.surely(gnm::gpu::For::Once, &|c| {
        c.image(&new, Access::Nothing, Access::CopyTo);
        c.barriers();
    })]);
    Some(Arc::new(new))
}

/// `n` more pictures like this one, the same from frame to frame.
fn room_for(t: &Arc<Texture>, n: usize) -> Option<Vec<Arc<Image>>> {
    static ROOM: Mutex<Vec<(Arc<Texture>, Vec<Arc<Image>>)>> = Mutex::new(Vec::new());
    let mut r = ROOM.lock().unwrap();
    let k = match r.iter().position(|x| Arc::ptr_eq(&x.0, t)) {
        Some(k) => k,
        None => {
            // (Targets nobody else holds any more were made for another size.)
            r.retain(|x| Arc::strong_count(&x.0) > 1);
            r.push((t.clone(), vec![]));
            r.len() - 1
        }
    };
    while r[k].1.len() < n {
        let new = like(&t.image)?;
        r[k].1.push(new);
    }
    Some(r[k].1[..n].to_vec())
}
/// A picture that isn't drawn again with the frame, and where in the frame work that is begins to follow each of its states: list and stretch.
struct States {
    picture: Arc<Texture>,
    at: Vec<(usize, usize)>,
    /// Drawn to since the last of them.
    fresh: bool,
    /// Work that is done again draws to it too, after emptying it (`casts`).
    again: bool,
}
/// The game draws the sun's shadows in three rounds a frame, near, middle and far, all into one picture, and looks at it after each; lamps'
/// shadows take turns the same way. A frame drawn again does the looking again but not the drawing: every state is copied as soon as it is
/// there, and put back in front of the work that follows it when that is done again. (Maps that are drawn again themselves need no copy.) How many copies
/// that takes a frame.
fn keep_apart(lists: &mut Vec<Tape>) -> usize {
    let mut all: Vec<States> = vec![];
    let mut anew: Vec<Arc<Texture>> = vec![];
    for (i, l) in lists.iter().enumerate() {
        for (k, again, pictures) in l.stretches() {
            if let (true, Some(k)) = (again, k) {
                for s in &mut all {
                    // (What was there is gone when it is drawn again.)
                    let first = pictures.iter().find(|p| p.changed().any(|x| Arc::ptr_eq(x, &s.picture)));
                    if std::mem::take(&mut s.fresh) && !first.is_some_and(|p| p.asked && p.emptied) {
                        s.at.push((i, k));
                    }
                }
                for (p, x) in pictures.iter().flat_map(|p| p.changed().map(move |x| (p, x))) {
                    if p.asked {
                        match all.iter_mut().find(|s| Arc::ptr_eq(&s.picture, x)) {
                            Some(s) => s.again = true,
                            None => all.push(States { picture: x.clone(), at: vec![], fresh: false, again: true }),
                        }
                    } else if !anew.iter().any(|y| Arc::ptr_eq(x, y)) {
                        anew.push(x.clone());
                    }
                }
                continue;
            }
            for x in pictures.iter().flat_map(|p| p.changed()) {
                match all.iter_mut().find(|s| Arc::ptr_eq(&s.picture, x)) {
                    Some(s) => s.fresh = true,
                    None => all.push(States { picture: x.clone(), at: vec![], fresh: true, again: false }),
                }
            }
        }
    }
    // (What the repeated work draws to itself is as it leaves it.)
    all.retain(|s| s.at.len() + s.fresh as usize > (!s.again) as usize && !anew.iter().any(|x| Arc::ptr_eq(x, &s.picture)));
    if all.iter().any(|s| s.fresh) {
        // How they are at the frame's end is what the next one finds.
        lists.push(core().place());
        let end = (lists.len() - 1, 0);
        all.iter_mut().filter(|s| s.fresh).for_each(|s| s.at.push(end));
    }
    let across = |from: &Arc<Image>, to: &Arc<Image>| {
        let (from, to) = (from.clone(), to.clone());
        move |c: &mut gnm::gpu::Commands| {
            c.buffers(Access::All, Access::CopyFrom);
            c.buffers(Access::All, Access::CopyTo);
            c.barriers();
            copy(c, &from, &to);
            c.buffers(Access::CopyTo, Access::All);
        }
    };
    let mut copies = 0;
    for s in &all {
        let Some(room) = room_for(&s.picture, s.at.len()) else { continue };
        for (&(i, k), kept) in s.at.iter().zip(&room) {
            lists[i].in_front(k, across(&s.picture.image, kept), across(kept, &s.picture.image));
            copies += 1;
        }
        static SAID: Mutex<Vec<(String, usize)>> = Mutex::new(Vec::new());
        let mut said = SAID.lock().unwrap();
        let it = (s.picture.name.clone(), s.at.len());
        if !said.contains(&it) {
            say!("{} has {} states in a frame, each kept for the pictures between", it.0, it.1);
            said.push(it);
        }
    }
    copies
}

/// What the game's thread knows of a frame as it hands it over. (Its commands may be made when the game is at its next one already, and most of this says something else by then.)
pub struct Now {
    /// The sender makes its commands, and the game goes on meanwhile.
    apart: bool,
    /// All of its lists were noted, and no film covers it: it can be drawn once more.
    whole: bool,
    camera: Option<Camera>,
    size: (u32, u32),
    /// A cut brought it, by the engine's own mark.
    cut: bool,
    marked: bool,
    /// The clocks' steps to it.
    step: f32,
    plain: f32,
    hero: Option<camera::V3>,
    lamps: Lamps,
    records: Option<super::both::Records>,
    lights: Vec<camera::Light>,
    figures: Arc<poses::Figures>,
    moved: Vec<([u32; 12], poses::Part)>,
    hud: marks::Drawn,
    rings: placement::Processors,
    /// For `ISS_HALVES`: the parts of the rings that were sent.
    sent: Vec<(u64, u64)>,
    steps: Steps,
}
impl Now {
    /// On the game's own thread, once a frame is whole.
    pub fn of(apart: bool) -> Now {
        let number = super::frame::handed_over();
        core().again.get_or_init(|| shaped);
        core().anew.get_or_init(|| skins);
        // (Under a film that covers the picture the world may be drawn already: what lies between two such frames is the film's own picture again.)
        let covered = crate::movies::covers();
        let whole = {
            let mut s = STATE.lock().unwrap();
            s.kept = if core().keeping.swap(true, Relaxed) { s.kept + 1 } else { 0 };
            s.kept >= 2 && !covered
        };
        let (cut, marked) = {
            let c = CAME.lock().unwrap();
            (c.step.is_none(), c.marked)
        };
        let (figures, moved) = poses::of_this(number.saturating_sub(1));
        if apart {
            APART_LAST.store(number, Release);
        }
        Now {
            apart,
            whole,
            camera: camera(),
            size: size(),
            cut,
            marked,
            step: clock(),
            plain: plain_clock(),
            hero: hero(),
            lamps: lamps(),
            records: super::both::records(),
            lights: super::casts::lights(),
            figures,
            moved,
            hud: marks::of_this(number, apart),
            rings: placement::Processors::now(),
            sent: if *CHECKS { placement::RINGS_SENT.lock().unwrap().clone() } else { vec![] },
            steps: Steps::now(),
        }
    }
}
/// The last frame whose commands the sender made, or makes, while the game went on.
static APART_LAST: AtomicU64 = AtomicU64::new(0);
/// Which of the port's own steps a frame gets: smoothed by an upscaler (and at which size what comes behind it is), its blur told the camera's way, its finished picture scaled or made crisper (`Given`).
struct Steps {
    smooth: bool,
    over: Option<size::Shown>,
    shutter: bool,
    given: Given,
}
/// What some of them are given: what the frame's own blur is told, the finished picture and the one it is scaled to, the one that is made crisper.
#[derive(Clone, Default)]
struct Given {
    blur: Option<super::shutter::Plan>,
    scaled: Option<[Arc<Texture>; 2]>,
    crisp: Option<Arc<Texture>>,
}
impl Steps {
    /// Of the frame that is handed over now, on the game's thread.
    fn now() -> Steps {
        let given = Given { blur: super::shutter::planned(), scaled: size::finished_ones(), crisp: crisp::picture() };
        Steps { smooth: resolve::wanted(), over: size::shown(), shutter: super::shutter::room(), given }
    }
}

/// Makes a frame's lists into commands, and keeps them to be drawn again. `uploads`: what goes onto the card in front of it; none: all that waits by then.
fn build(mut lists: Vec<Tape>, before: &Camera, now: Now, mut uploads: Option<gnm::Uploads>) -> (Vec<Submission>, Option<Drawn>) {
    let c = core();
    let apart = keep_apart(&mut lists);
    let movers = lists.iter().filter(|t| t.part == MOTION).flat_map(|t| &t.marks).filter(|m| kind(m.what, m.bytes) == Some(Kind::Thing)).map(|m| m.at).collect();
    let marks: Vec<Mark> = lists.iter_mut().flat_map(|t| std::mem::take(&mut t.marks)).collect();
    if !now.apart {
        // (Lists for drawing's queue may use textures the helpers are still unpacking.)
        super::behind::tidy();
    }
    let mut kept = vec![];
    let mut make = |lists: Vec<Tape>| {
        let mut f = gnm::tape::Frame::default();
        f.kept = true;
        lists.into_iter().for_each(|t| f.add(c, t));
        // (What the game has put there since is its next frame's.)
        let u = uploads.take().unwrap_or_else(|| if now.apart { gnm::Uploads::none() } else { c.uploads() });
        c.build_kept(u, f, None)
    };
    let (pieces, inputs) = parted(lists, &now.steps, now.size);
    let line = smooths(&pieces).then(|| next_in_line(before, now.camera.clone()?, now.cut)).flatten();
    let mut l = vec![];
    for (lists, step) in pieces {
        let (some, k) = make(lists);
        l.extend(some);
        l.extend(step.and_then(|s| s.commands(inputs.as_ref(), line.as_ref(), &now.steps.given)));
        kept.push((k, step));
    }
    let Now { camera, figures, moved, hud, lights, hero, lamps, records, rings, sent, size, .. } = now;
    let given = Given { blur: None, ..now.steps.given };
    let (true, Some(camera)) = (kept.iter().any(|k| k.0.is_some()), camera) else { return (l, None) };
    // (What its steps have of the camera before is that one's own then.)
    let before = if now.marked { camera.clone() } else { before.clone() };
    let checked = CHECKS.then(|| (sent, marks.clone(), vec![]));
    (l, Some(Drawn { kept, inputs, lit: camera.clone(), camera, before, fresh: now.cut, size, marks, movers, blocks: vec![], went: Default::default(), halos: HashMap::new(), bones: vec![], glares: vec![], figures, moved, named: HashMap::new(), next: HashMap::new(), hud, shapes: HashMap::new(), letters: vec![], lights, casts: Default::default(), casting: HashMap::new(), hero, lamps, records, apart, rings, given, checked }))
}

/// The port's own steps among a frame's, where an upscaler smooths its edges.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Step {
    /// Tiny lamps are held steady.
    Hold,
    /// The picture is kept as it is before rain, smoke and other flat particles.
    Keep,
    /// The upscaler's work.
    Smooth,
    /// The blur is told the camera's way as it was (`shutter`).
    Shutter,
    /// And the game its own again, behind the blur.
    Back,
    /// The finished picture is brought to the size shown.
    Scale,
    /// It is made crisper.
    Crisp,
}
impl Step {
    fn commands(self, i: Option<&resolve::Inputs>, p: Option<&resolve::Picture>, given: &Given) -> Option<Submission> {
        let r = match self {
            Step::Hold => resolve::hold(i?, p?),
            Step::Keep => resolve::keep(i?),
            Step::Smooth => resolve::commands(i?, p?),
            Step::Shutter | Step::Back => {
                let r = if self == Step::Back { super::shutter::back(i?) } else { super::shutter::commands(i?, super::shutter::Of::Frame(given.blur)) };
                return r.unwrap_or_else(|e| {
                    super::shutter::failed(&e);
                    None
                });
            }
            Step::Scale => return size::scaled(given.scaled.as_ref()?).unwrap_or_else(|e| {
                say!("the picture isn't scaled: {e}");
                None
            }),
            Step::Crisp => return crisp::commands(given.crisp.as_ref()?).unwrap_or_else(|e| {
                say!("the picture isn't made crisper: {e}");
                None
            }),
        };
        r.unwrap_or_else(|e| {
            resolve::failed(&e);
            None
        })
    }
}
/// Whether an upscaler is at work in a frame.
fn smooths<T>(pieces: &[(T, Option<Step>)]) -> bool {
    pieces.iter().any(|p| p.1 == Some(Step::Smooth))
}
/// A frame's lists in pieces, each with the step behind it, and what those steps are given. The upscaler works in front of the game's pass 30 (blur),
/// behind the one that draws how far everything moved; the lamps are held in front of pass 20 (depth of field with its spots of light).
/// Where the scene has another size than what is shown and no upscaler brought it over, the finished picture is scaled in front of the interface; and made
/// crisper there, if the player wants it so.
fn parted(mut lists: Vec<Tape>, steps: &Steps, size: (u32, u32)) -> (Vec<(Vec<Tape>, Option<Step>)>, Option<resolve::Inputs>) {
    /// The last pass that works on the finished picture without the interface.
    const FINISHED: i32 = 32;
    let (scaled, crisp) = (steps.given.scaled.is_some(), steps.given.crisp.is_some());
    if !scaled && !crisp {
        return smoothed(lists, steps, size);
    }
    let Some(k) = lists.iter().rposition(|t| (0..=FINISHED).contains(&t.part)) else { return smoothed(lists, steps, size) };
    let rest = lists.split_off(k + 1);
    let (mut l, i) = smoothed(lists, steps, size);
    if let Some(last) = l.last_mut().filter(|_| scaled) {
        last.1 = Some(Step::Scale);
    }
    if crisp {
        match l.last_mut().filter(|l| l.1.is_none()) {
            Some(last) => last.1 = Some(Step::Crisp),
            None => l.push((vec![], Some(Step::Crisp))),
        }
    }
    l.push((rest, None));
    (l, i)
}
fn smoothed(mut lists: Vec<Tape>, steps: &Steps, size: (u32, u32)) -> (Vec<(Vec<Tape>, Option<Step>)>, Option<resolve::Inputs>) {
    const FIELD: std::ops::RangeInclusive<i32> = 20..=MOTION;
    if !steps.smooth {
        return blurred(lists, steps, size);
    }
    let found = inputs(&lists, steps, size);
    resolve::fed(found.is_some());
    match found.filter(|_| resolve::on()) {
        Some((k, i)) => {
            let behind = lists.split_off(k + 1);
            let field = lists.iter().position(|t| FIELD.contains(&t.part)).unwrap_or(k);
            let mut rest = lists.split_off(field);
            let mut l = vec![(lists, Some(Step::Hold))];
            if i.flat {
                let flat = rest.iter().position(|t| t.part == FLAT).unwrap_or(0);
                let from = rest.split_off(flat);
                l.push((std::mem::replace(&mut rest, from), Some(Step::Keep)));
            }
            l.push((rest, Some(Step::Smooth)));
            // (The game's smoothing rests: nothing behind the blur looks at the motion.)
            if steps.shutter {
                l.push((vec![], Some(Step::Shutter)));
            }
            l.push((behind, None));
            (l, Some(i))
        }
        None => {
            // (What comes next has nothing to do with the last picture it saw.)
            *LINE.lock().unwrap() = None;
            (vec![(lists, None)], None)
        }
    }
}
/// Those of a frame whose edges the game smooths itself, where its blur is to be told the camera's way as it was.
fn blurred(mut lists: Vec<Tape>, steps: &Steps, size: (u32, u32)) -> (Vec<(Vec<Tape>, Option<Step>)>, Option<resolve::Inputs>) {
    let found = steps.shutter.then(|| inputs(&lists, steps, size)).flatten();
    let blur = lists.iter().rposition(|t| t.part == BLUR);
    let (Some((k, i)), Some(blur)) = (found, blur) else { return (vec![(lists, None)], None) };
    if blur <= k {
        return (vec![(lists, None)], None);
    }
    let rest = lists.split_off(blur + 1);
    let blur = lists.split_off(k + 1);
    (vec![(lists, Some(Step::Shutter)), (blur, Some(Step::Back)), (rest, None)], Some(i))
}
/// The pass that blurs by depth and by motion.
const BLUR: i32 = 30;
/// The pass that draws all flat particles.
const FLAT: i32 = 25;
/// The pass that draws how far everything moved.
const MOTION: i32 = 29;
/// What a frame has for it, and the list that draws the last of that.
fn inputs(lists: &[Tape], steps: &Steps, size: (u32, u32)) -> Option<(usize, resolve::Inputs)> {
    let whole = |t: &Arc<Texture>| (t.image.desc.width, t.image.desc.height) == size;
    let k = lists.iter().rposition(|t| t.part == MOTION)?;
    // The motion and the depth it is drawn with; the lit picture: the last one drawn to in whole numbers of light before that. (Several jobs write that pass's lists, and the last may have nothing to draw. Until the
    // evening of 2026-12-28 only that one was asked, and such a frame, one in some hundreds, went without an upscaler or without the camera's own way for its blur.)
    let (motion, depth) = lists[..=k].iter().rev().take_while(|t| t.part == MOTION).flat_map(|t| t.pictures.iter().rev()).find_map(|p| {
        let m = p.written.iter().find(|t| whole(t) && !t.is_depth())?;
        Some((m.clone(), p.written.iter().find(|t| whole(t) && t.is_depth())?.clone()))
    })?;
    let lit = lists[..k].iter().rev().flat_map(|t| t.pictures.iter().rev()).find_map(|p| p.written.iter().find(|t| whole(t) && t.format == gnm::gpu::Format::RGBA16F).cloned())?;
    Some((k, resolve::Inputs { lit, depth, motion, over: steps.over.clone(), flat: lists[..k].iter().any(|t| t.part == FLAT) }))
}
/// The line of pictures an upscaler goes along: the last one, the game's or one between: its camera, how far it was on the way to the game's next, and
/// when the game's last frame came.
static LINE: Mutex<Option<(Camera, f64, Instant)>> = Mutex::new(None);
/// One of the game's own frames, seen `from` there, as the next in that line. `before`: the camera of its frame before; `cut`: a cut brought it.
fn next_in_line(before: &Camera, from: Camera, cut: bool) -> Option<resolve::Picture> {
    let last = LINE.lock().unwrap().replace((from.clone(), 0.0, Instant::now()));
    let (at, part, when) = last.map_or((before.clone(), 0.0, None), |l| (l.0, l.1, Some(l.2)));
    Some(resolve::Picture {
        from,
        game: before.clone(),
        // (The game's last frame, if nothing came between: then it is that one's camera, to the last digit.)
        before: if part == 0.0 { before.clone() } else { at },
        part: 1.0 - part,
        ms: (when.map_or(16.7, |w| w.elapsed().as_secs_f32() * 1e3) * (1.0 - part) as f32).clamp(1.0, 100.0),
        cut: cut || when.is_none(),
    })
}
/// A frame nothing is kept of, with steps of the port's own among its lists: what those take, noted as it is handed over, for whoever makes its commands. (Until the evening of 2026-12-28 the game's own thread
/// made those of every frame with an upscaler, a render scale or sharpening, a millisecond and more in which it did nothing else. And from 2026-12-26 on the frames the sender made went without the camera's way for
/// their blur, and that is how most are played: every quick turn by mouse was smeared again, one picture in eight of a hand's.)
pub struct Parts {
    steps: Steps,
    size: (u32, u32),
    camera: Option<Camera>,
    cut: bool,
}
/// None: it gets none of them.
pub fn parts() -> Option<Parts> {
    // (Wanted, not at work: it is what looks whether a frame has what an upscaler takes that wakes one that rests.)
    (resolve::wanted() || size::apart() || crisp::on() || super::shutter::wanted()).then(|| Parts { steps: Steps::now(), size: size(), camera: camera(), cut: cut() })
}
impl Parts {
    pub fn commands(self, lists: Vec<Tape>, plain: impl FnMut(Vec<Tape>) -> Vec<Submission>) -> Vec<Submission> {
        let before = std::mem::replace(&mut STATE.lock().unwrap().last, self.camera.clone());
        self.behind(before, lists, plain)
    }
    /// The same behind a frame seen from there.
    fn behind(self, before: Option<Camera>, lists: Vec<Tape>, mut plain: impl FnMut(Vec<Tape>) -> Vec<Submission>) -> Vec<Submission> {
        let (pieces, inputs) = parted(lists, &self.steps, self.size);
        let line = smooths(&pieces).then(|| next_in_line(&before?, self.camera?, self.cut)).flatten();
        let mut l = vec![];
        for (lists, step) in pieces {
            l.extend(plain(lists));
            l.extend(step.and_then(|s| s.commands(inputs.as_ref(), line.as_ref(), &self.steps.given)));
        }
        l
    }
}

/// The hero's object, and where it stands in the world.
const HERO: u32 = 0x1d0cfd8;
const PLACE: usize = 0x120;
pub(super) fn hero() -> Option<camera::V3> {
    // SAFETY: the engine's pointer: set when he is made, cleared when he goes.
    unsafe {
        let h = rd::<usize>(host::at(HERO));
        (h != 0).then(|| rd::<[f32; 3]>(h + PLACE).map(|x| x as f64))
    }
}

/// The processor's side of a frame's half of the rings.
///
/// # Safety
/// Only while that half is the frame's: until the one after the next begins.
unsafe fn read<'a>(at: u64, numbers: usize) -> &'a [f32] {
    // SAFETY: the caller's word.
    unsafe { std::slice::from_raw_parts(at as *const f32, numbers) }
}
/// Lists of bones, in the two slots of the step that draws how far everything moved: where they are, and where they were.
const BONES: [u32; 2] = [2 << 24 | 46 << 16 | 0x30, 2 << 24 | 47 << 16 | 0x30];

impl Drawn {
    /// Finds out what of the noted follows the camera, and what moved.
    fn prepare(&mut self) {
        let marks = std::mem::take(&mut self.marks);
        // (Bound again and again: each place once.)
        let mut blocks: HashMap<u64, (Kind, usize)> = HashMap::with_capacity(marks.len());
        let mut last = None;
        for m in marks.iter().filter(|m| self.rings.wrote(m.at) && placement::in_rings(m.at + m.bytes as u64)) {
            let n = m.bytes as usize / 4;
            if let Some(k) = kind(m.what, m.bytes) {
                blocks.entry(m.at).and_modify(|b| b.1 = b.1.max(n)).or_insert((k, n));
            } else if m.what == BONES[0] {
                last = Some((m.at, n));
            } else if m.what == BONES[1]
                && let Some((now, k)) = last.filter(|l| l.1 == n && l.0 != m.at)
                && !self.bones.iter().any(|b| b.0 == now)
            {
                self.bones.push((now, m.at, k));
            }
        }
        // Corners less the camera's place: those drawn with its matrix, bound right before them.
        for (i, m) in marks.iter().enumerate().filter(|(_, m)| m.what == camera::CORNERS && self.rings.wrote(m.at) && placement::in_rings(m.at + m.bytes as u64)) {
            let with = marks[..i].iter().rev().take(4).find(|c| c.what & !0xffff == camera::CONSTANTS | 2 << 24 | 12 << 16 && c.bytes == 0x40);
            // SAFETY: this frame's half of the rings.
            if with.is_some_and(|c| self.camera.draws_with(unsafe { read(c.at, 16) })) {
                blocks.insert(m.at, (Kind::Corners, m.bytes as usize / 4));
            }
        }
        self.blocks = blocks.into_iter().map(|(at, (k, n))| (k, at, n)).collect();
        self.blocks.sort_unstable_by_key(|b| b.1);
        // SAFETY: as above.
        let things: Vec<_> = self.blocks.iter().filter(|b| b.0 == Kind::Thing && self.movers.contains(&b.1)).filter_map(|b| {
            let v = unsafe { read(b.1, b.2) };
            Some((camera::went(v, &self.camera)?, poses::bits(&v[0x10..0x20])))
        }).collect();
        let parts: HashMap<[u32; 12], poses::Part> = std::mem::take(&mut self.moved).into_iter().collect();
        for ((drawn, _), was) in &things {
            if let Some(p) = parts.get(was) {
                self.named.entry(*p).or_default().push(*drawn);
            }
        }
        self.went = Arc::new(things.into_iter().map(|t| t.0).collect());
        // (Not every one of them: a few kinds of shapes are drawn with a matrix of their program's own making.)
        for b in self.blocks.iter().filter(|b| b.0 == Kind::Thing && !self.hud.shapes.is_empty()) {
            let v = unsafe { read(b.1, 16) };
            if let Some(p) = self.hud.shapes.get(&poses::bits(v)) {
                self.shapes.insert(b.1, (*p, v.try_into().expect("sixteen"), None));
            }
        }
        self.letters = self.hud.letters.iter().map(|l| (l.0, l.1)).chain(self.hud.texts.iter().map(|l| (l.0, l.1))).chain(self.hud.in_world.iter().map(|l| (l.0, l.1))).map(|(at, n)| (at, unsafe { read(at, n) }.to_vec(), None)).collect();
        self.follow_glares(&marks);
        self.casts = camera::Casts::new(&self.went, &self.lights, &self.camera);
        for b in self.blocks.iter().filter(|_| self.casts.len() > 0) {
            // (Where matrices stand in a block of this kind, and how far apart.)
            let (first, apart) = match b.0 {
                Kind::Own if b.2 == 0x40 / 4 => (0, usize::MAX),
                Kind::Shapes => (0, 0x48 / 4),
                Kind::Things => (0x24 / 4, 0xd4 / 4),
                Kind::Thing => (0xb0 / 4, usize::MAX),
                _ => continue,
            };
            // SAFETY: as above.
            let v = unsafe { read(b.1, b.2) };
            let l: Vec<(usize, usize)> = (first..v.len().saturating_sub(15)).step_by(apart).filter_map(|i| Some((i, self.casts.find(&v[i..i + 16])?))).collect();
            if !l.is_empty() {
                self.casting.insert(b.1, l);
            }
        }
    }
    /// Lamps with glares: which each glare is of, and how those went that hang on something.
    fn follow_glares(&mut self, marks: &[Mark]) {
        /// Where the lamps were in the last frame looked at, in the world.
        static WERE: Mutex<Vec<camera::V3>> = Mutex::new(Vec::new());
        let lists: Vec<(u64, usize)> = self.blocks.iter().filter(|b| b.0 == Kind::Glows).map(|b| (b.1, b.2)).collect();
        // SAFETY: this frame's half of the rings.
        let read = |at: u64, n: usize| unsafe { read(at, n) };
        let mut lamps: Vec<camera::Lamp> = Vec::new();
        if !lists.is_empty() {
            let shapes = marks.iter().filter(|m| m.what & !0xffff == camera::CONSTANTS | 2 << 24 | 12 << 16 && m.bytes == 0x40 && self.rings.wrote(m.at));
            for l in shapes.filter_map(|m| camera::Lamp::of(read(m.at, 16), &self.camera)) {
                if !lamps.contains(&l) {
                    lamps.push(l);
                }
            }
        }
        let c = self.camera.place;
        let mut were = WERE.lock().unwrap();
        let before: Vec<camera::V3> = were.iter().map(|p| std::array::from_fn(|i| p[i] - c[i])).collect();
        lamps.iter_mut().filter(|l| !l.mirrored).for_each(|l| l.follow(&before, self.went.values()));
        let plain: Vec<camera::Lamp> = lamps.iter().filter(|l| !l.mirrored).copied().collect();
        for l in lamps.iter_mut().filter(|l| l.mirrored) {
            // (Right above or below.)
            if let Some(o) = plain.iter().find(|o| (o.stands[0] - l.stands[0]).hypot(o.stands[1] - l.stands[1]) < 0.5) {
                l.mirrors(o);
            }
        }
        *were = plain.iter().map(|l| std::array::from_fn(|i| l.stands[i] + c[i])).collect();
        self.glares = lists.into_iter().map(|(at, n)| (at, read(at, n).chunks_exact(6).map(|g| camera::whose(g, &lamps, &self.camera)).collect())).collect();
    }
    /// The frame behind it is known (`number`: this one's): where its figures and things go to. What isn't found there goes on as it went, `goes` times as far.
    fn towards(&mut self, number: u64, camera: &Camera, goes: f64) {
        let there = poses::there(number);
        let figures = there.then(|| poses::figures(number)).flatten().unwrap_or_default();
        self.next = self.figures.iter().filter_map(|(f, (at, n))| figures.get(f).filter(|x| x.1 == *n).map(|x| (*at, x.0))).collect();
        poses::with_places(number, there, |now, places| self.go(number, there, now, places, camera, goes));
        // Figures the step that draws how far everything moved leaves out: the next frame has them all the same.
        let known: HashSet<u64> = self.bones.iter().map(|b| b.0).collect();
        self.bones.extend(self.figures.values().filter(|(at, _)| self.next.contains_key(at) && !known.contains(at)).map(|(at, n)| (*at, 0, n * 12)));
        // SAFETY: this frame's half of the rings.
        let halos: Vec<(u64, &[f32])> = self.blocks.iter().filter(|b| b.0 == Kind::Own && b.2 == 0x30).map(|b| (b.1, unsafe { read(b.1, b.2) })).filter(|b| camera::Halos::is_one(b.1)).collect();
        if !halos.is_empty() {
            let things = self.blocks.iter().filter(|b| b.0 == Kind::Thing).filter_map(|b| camera::stands(unsafe { read(b.1, b.2) })).collect();
            let all = camera::Halos::new(&self.camera, things);
            self.halos = halos.iter().filter_map(|(at, v)| Some((*at, *all.whose(v)?))).collect();
        }
    }
    /// The same for what stands in the engine's lists of what is seen: in this frame's, if they are known, and in the next one's.
    fn go(&mut self, number: u64, there: bool, now: Option<&poses::Places>, places: &poses::Places, camera: &Camera, goes: f64) {
        self.shapes.values_mut().for_each(|s| s.2 = places.get(&s.0).copied());
        let ways = self.hud.letters.iter().map(|l| self.hud.way(l.2, number)).chain(self.hud.texts_go(number).into_iter().map(|w| w.filter(|_| there))).chain(self.hud.in_world.iter().map(|l| marks::way_in_world(l.2, &self.camera, camera)));
        self.letters.iter_mut().zip(ways).for_each(|(l, w)| l.2 = w);
        let back = camera::Back::of(&self.camera);
        let mut went: camera::Moving = self.went.iter().map(|(k, w)| (*k, w.times(goes))).collect();
        let mut found = 0;
        for (part, of) in &self.named {
            let Some(rows) = places.get(part) else { continue };
            let next = camera::less(rows, camera, &self.camera);
            for k in of {
                match camera::Went::towards(&back.place(k), &next) {
                    Some(w) => {
                        went.insert(*k, w);
                        found += 1;
                    }
                    // (Put somewhere else by the next frame: it stays until then. Until 2026-12-28 it went on as it had gone.)
                    None => _ = went.entry(*k).and_modify(|w| *w = w.times(0.0)),
                }
            }
        }
        if let Some(now) = now {
            self.unsaid(now, places, camera, &back, &mut went);
        }
        count(FIGURES, self.bones.iter().filter(|b| self.next.contains_key(&b.0)).count() as u64);
        count(FIGURES_ON, self.bones.iter().filter(|b| !self.next.contains_key(&b.0)).count() as u64);
        count(THINGS, found);
        count(THINGS_ON, went.len() as u64 - found.min(went.len() as u64));
        // Lamps go with what they hang on.
        let changed: Vec<(camera::Went, camera::Went)> = self.went.iter().map(|(k, w)| (*w, went[k])).collect();
        let mut plain: Vec<camera::Lamp> = vec![];
        for l in self.glares.iter_mut().flat_map(|g| g.1.iter_mut().flatten()).filter(|l| !l.mirrored) {
            l.with = l.with.and_then(|w| changed.iter().find(|c| c.0 == w).map(|c| c.1));
            plain.push(*l);
        }
        for l in self.glares.iter_mut().flat_map(|g| g.1.iter_mut().flatten()).filter(|l| l.mirrored && l.with.is_some()) {
            match plain.iter().find(|o| (o.stands[0] - l.stands[0]).hypot(o.stands[1] - l.stands[1]) < 0.5) {
                Some(o) => l.mirrors(o),
                None => l.with = l.with.map(|w| w.times(goes)),
            }
        }
        self.casts.go(&went);
        self.went = Arc::new(went);
    }
    /// Things move that no step says of: a car's glass, what rises in a scene, whatever stood still until now. Only two frames' lists of all that is seen show it. (From the owner's First Light port, whose
    /// joints say the same, its d3ee7fe.)
    fn unsaid(&self, now: &poses::Places, next: &poses::Places, camera: &Camera, back: &camera::Back, went: &mut camera::Moving) {
        let (from, to) = (self.camera.place, camera.place);
        let mut moved = Vec::new();
        for (part, b) in next {
            let Some(a) = now.get(part).filter(|_| !self.named.contains_key(part)) else { continue };
            let size = a[..12].iter().fold(1e-3f32, |m, x| m.max(x.abs()));
            let stands = (0..3).all(|i| (b[12 + i] as f64 + to[i] - a[12 + i] as f64 - from[i]).abs() < 0.02) && (0..12).all(|i| i % 4 == 3 || (a[i] - b[i]).abs() < 1e-4 * size);
            if !stands {
                moved.push((camera::less(a, &self.camera, &self.camera), camera::less(b, camera, &self.camera)));
            }
        }
        if moved.is_empty() {
            return;
        }
        // Where everything stands that is drawn, by cells of a tenth of a metre.
        let cell = |p: &[f64; 4], off: [f64; 3]| -> [i32; 3] { std::array::from_fn(|i| ((p[i] + off[i]) / 10.0).floor() as i32) };
        let mut told = HashSet::new();
        let mut grid: HashMap<[i32; 3], Vec<(camera::Drawn, [[f64; 4]; 4])>> = HashMap::new();
        for b in self.blocks.iter().filter(|b| b.0 == Kind::Thing) {
            // SAFETY: this frame's half of the rings.
            let v = unsafe { read(b.1, b.2) };
            let Some(k) = v.get(0x2c..0x3c).filter(|m| !self.camera.draws_with(m)).map(|m| -> camera::Drawn { std::array::from_fn(|i| m[i].to_bits()) }) else { continue };
            if !went.contains_key(&k) && told.insert(k) {
                let m = back.place(&k);
                if m[3][..3].iter().all(|x| x.abs() < 1e7) {
                    grid.entry(cell(&m[3], [0.0; 3])).or_default().push((k, m));
                }
            }
        }
        let mut found = 0;
        for (a, b) in &moved {
            let far = a[3][..3].iter().fold(0.0f64, |m, x| m.max(x.abs()));
            let (near, size) = (0.05 + 2e-5 * far, a[..3].iter().flatten().fold(1e-3f64, |m, x| m.max(x.abs())));
            let same = |m: &[[f64; 4]; 4]| (0..3).all(|i| (m[3][i] - a[3][i]).abs() < near) && (0..3).all(|r| (0..3).all(|c| (m[r][c] - a[r][c]).abs() < 2e-3 * size));
            let mut cells: Vec<_> = (0..8).map(|c| cell(&a[3], std::array::from_fn(|i| if c >> i & 1 == 0 { -near } else { near }))).collect();
            cells.sort_unstable();
            cells.dedup();
            for (k, m) in cells.iter().filter_map(|c| grid.get(c)).flatten().filter(|x| same(&x.1)) {
                if let Some(w) = camera::Went::towards(m, b) {
                    went.insert(*k, w);
                    found += 1;
                }
            }
        }
        count(UNSAID, found);
    }
    /// Its blocks made anew for a picture: each with its place.
    fn blocks(&self, p: &Picture) -> Vec<(Kind, u64, Vec<f32>)> {
        let mut f = Follow::new(&self.camera, &p.from, Some((&self.before, &p.before)), self.size);
        (f.pace, f.blurred, f.went, f.parts) = (p.pace, self.blur(), self.went.clone(), p.parts);
        // SAFETY: this frame's half of the rings.
        let read = |at: u64, n: usize| unsafe { read(at, n) };
        if *BEFORES {
            let l: Vec<String> = self.blocks.iter().filter_map(|b| f.another(b.0, read(b.1, b.2)).map(|d| format!("{:?} {:#x}+{:#x} {d:.4}", b.0, b.1, 4 * b.2))).collect();
            let (a, b) = (self.before.apart(&self.camera), self.camera.apart(&p.from));
            let since = self.blocks.iter().filter(|b| b.0 == Kind::Own && b.2 == 0x18 && f.another(b.0, read(b.1, b.2)).is_none()).count();
            say!(
                "before: {} of {} blocks have another camera, {since} the one known; {}; shifts {:.2?} {:.2?} {:.2?}; from the frame before {:.2} cm {:.3} degrees, to this picture {:.2} cm {:.3} degrees; {}",
                l.len(), self.blocks.len(), if self.fresh { "behind a cut" } else { "no cut" }, self.before.shift.map(|s| s * 1e3), self.camera.shift.map(|s| s * 1e3), p.from.shift.map(|s| s * 1e3), a.0, a.1, b.0, b.1, l.iter().filter(|x| x.starts_with("Own")).take(4).cloned().collect::<Vec<_>>().join(", ")
            );
        }
        let anew = |&(k, at, n): &(Kind, u64, usize)| {
            let mut v = read(at, n).to_vec();
            let known = self.glares.iter().find(|g| k == Kind::Glows && g.0 == at);
            let before = known.map(|_| v.clone());
            let mut did = f.block(k, &mut v);
            if let Some(thing) = self.halos.get(&at) {
                f.halo(&mut v, thing);
                did = true;
            }
            if let Some((_, now, Some(next))) = self.shapes.get(&at)
                && let Some(m) = marks::shape(now, next, &v[0x2c..0x3c], p.parts[0] as f32)
            {
                v[0x2c..0x3c].copy_from_slice(&m);
                did = true;
            }
            // (In a map of shadows: where it is by now.)
            if let Some(l) = self.casting.get(&at) {
                l.iter().for_each(|(i, which)| v[*i..i + 16].copy_from_slice(&self.casts.on(*which, p.parts[0])));
                did = true;
            }
            if let (Some((_, lamps)), Some(before)) = (known, before) {
                for ((v, was), l) in v.chunks_exact_mut(6).zip(before.chunks_exact(6)).zip(lamps) {
                    if let Some(l) = l {
                        v.copy_from_slice(was);
                        f.glare(v, l);
                    }
                }
            }
            did.then_some((k, at, v))
        };
        // (Some thousands of them: whoever has nothing to do takes a share. The game waits for these pictures.)
        const EACH: usize = 256;
        let some: Vec<Mutex<Vec<(Kind, u64, Vec<f32>)>>> = self.blocks.chunks(EACH).map(|_| Mutex::default()).collect();
        crate::jobs::share(some.len(), |i| {
            let r: Vec<_> = self.blocks[i * EACH..self.blocks.len().min((i + 1) * EACH)].iter().filter_map(anew).collect();
            *some[i].lock().unwrap() = r;
        });
        let mut l: Vec<_> = some.into_iter().flat_map(|m| m.into_inner().unwrap()).collect();
        for (at, corners, way) in self.letters.iter().filter_map(|l| Some((l.0, &l.1, l.2?))) {
            let mut v = corners.clone();
            v.chunks_exact_mut(7).for_each(|c| (0..2).for_each(|k| c[k] += p.parts[0] as f32 * way[k]));
            l.push((Kind::Own, at, v));
        }
        for &(now, before, n) in &self.bones {
            let a = read(now, n);
            // (Where they are in the next frame is known, as a rule.)
            if let Some(next) = self.next.get(&now) {
                let next = read(*next, n);
                // (Without a place for those before, nothing draws how far they moved.)
                l.extend([(now, 0), (before, 1)].into_iter().filter(|x| x.0 != 0).map(|(at, k)| (Kind::Own, at, camera::bones_between(a, next, p.parts[k] as f32))));
                continue;
            }
            let b = read(before, n);
            // (The hero's first bone is where he stands. Where he goes is known; what the rest of him does on top of that is foreseen.)
            let hero = p.hero.filter(|_| self.hero.is_some_and(|h| (0..3).all(|k| (a[4 * k + 3] as f64 - h[k]).abs() < 0.5)));
            for (at, k) in [(now, 0), (before, 1)] {
                l.push((Kind::Own, at, camera::bones_on(a, b, (p.parts[k] * p.goes) as f32, hero.map(|h| h[k]))));
            }
        }
        l
    }
    /// How strongly its motion is blurred: for a sixtieth of a second, of the time since the frame before.
    fn blur(&self) -> Option<f32> {
        // SAFETY: as above.
        self.blocks.iter().filter(|b| b.0 == Kind::Own).find_map(|b| camera::blur(unsafe { read(b.1, b.2) }))
    }
    /// The commands that draw it once more.
    pub fn again(&mut self, p: &Picture) -> Result<Vec<Submission>, String> {
        let core = core();
        let (g, to) = (core.g, &p.from);
        let t = Instant::now();
        let blocks = self.blocks(p);
        count(BLOCKS_US, t.elapsed().as_micros() as u64);
        if let Some(c) = &mut self.checked {
            c.2 = blocks.clone();
            told(&blocks);
        }
        let from_lamps = Follow::new(&self.lit, to, None, self.size);
        let size = blocks.iter().map(|b| b.2.len() as u64 * 4).sum::<u64>() + 256;
        let staging = g.staging_buffer(size)?;
        let mut c = g.commands()?;
        c.buffers(Access::All, Access::All);
        c.barriers();
        // How the lamps move, then the blocks.
        let d = from_lamps.moved();
        let change: Vec<f32> = d.iter().chain([&0.0]).chain(from_lamps.points.iter().flatten()).map(|x| *x as f32).collect();
        let mut at = 256u64;
        // SAFETY: the buffer's own memory, as long as asked for above.
        unsafe { std::ptr::copy_nonoverlapping(change.as_ptr(), staging.ptr() as *mut f32, change.len()) };
        let mut copies: Vec<(&'static Buffer, u64, u64, u64)> = vec![];
        for (_, place, v) in &blocks {
            let n = v.len() as u64 * 4;
            // SAFETY: as above.
            unsafe { std::ptr::copy_nonoverlapping(v.as_ptr(), staging.ptr().add(at as usize) as *mut f32, v.len()) };
            if let Some((b, to)) = core.space.find(*place) {
                match copies.last_mut() {
                    Some(l) if std::ptr::eq(l.0, b) && l.1 + l.3 == at && l.2 + l.3 == to => l.3 += n,
                    _ => copies.push((b, at, to, n)),
                }
            }
            at += n;
        }
        for (b, from, to, n) in copies {
            c.copy_buffer(&staging, from, b, to, n);
        }
        c.buffers(Access::CopyTo, Access::All);
        let place = |a: u64| core.space.find(a).map(|(b, at)| b.address + at);
        if let (Some(p), Some(a), Some(b)) = (gnm::own::LAMPS.pipeline(g), place(self.lamps.tables[0]), place(self.lamps.tables[1]))
            && self.lamps.n > 0
        {
            c.barriers();
            let words = |a: u64| [a as u32, (a >> 32) as u32];
            let ([a, b], [l, h], [m, i]) = (words(a), words(b), words(staging.address));
            c.compute(p, &[a, b, l, h, m, i, self.lamps.n], self.lamps.n.div_ceil(64), 1, 1);
            c.buffers(Access::All, Access::All);
        }
        // The particles go on: from where the picture before had them.
        if let Some(r) = self.records
            && let (Some(program), Some(at)) = (gnm::own::WAYS.pipeline(g), place(r.at))
            && p.goes > 0.0
            && p.parts[0] != p.parts[1]
        {
            c.barriers();
            let notes = core.space.ways_of(r.second);
            let words = |a: u64| [a as u32, (a >> 32) as u32];
            let ([a, b], [l, h]) = (words(at), words(notes));
            c.compute(program, &[a, b, l, h, r.most, r.bytes / 4, (((p.parts[0] - p.parts[1]) * p.goes) as f32).to_bits(), (APART.0 as f32).to_bits()], r.most.div_ceil(64), 1, 1);
            c.buffers(Access::All, Access::All);
        }
        self.lit = to.clone();
        let mut out = vec![c.finish()];
        // (Its motion is drawn since the picture before already.)
        let line = resolve::Picture { from: to.clone(), game: p.before.clone(), before: p.before.clone(), part: 1.0, ms: p.ms, cut: false };
        for (kept, step) in &self.kept {
            for (k, (s, gap)) in kept.iter().flat_map(|k| &k.again).enumerate() {
                if *gap && k > 0 {
                    // (What was left out may have ended in the wait this goes on from.)
                    out.push(wait_for_all()?);
                }
                out.push(s.clone());
            }
            if let (Some(Step::Shutter), Some(i)) = (step, &self.inputs) {
                let b = super::shutter::Between { from: &to, before: &p.before, parts: p.parts };
                out.extend(super::shutter::commands(i, super::shutter::Of::Between(b)).unwrap_or_else(|e| {
                    super::shutter::failed(&e);
                    None
                }));
                continue;
            }
            out.extend(step.and_then(|s| s.commands(self.inputs.as_ref(), Some(&line), &self.given)));
        }
        Ok(out)
    }
    /// Its lists aren't needed any more.
    pub fn done(self) {
        self.kept.into_iter().filter_map(|k| k.0).for_each(|k| core().give_back(k.lists));
    }
}
/// Everything before it is done, and seen by everything behind it.
fn wait_for_all() -> Result<Submission, String> {
    static WAIT: OnceLock<Submission> = OnceLock::new();
    if let Some(s) = WAIT.get() {
        return Ok(s.clone());
    }
    let mut c = core().g.commands_again()?;
    c.buffers(Access::All, Access::All);
    Ok(WAIT.get_or_init(|| c.finish().names_nothing()).clone())
}

// --- What a frame looks back at -----------------------------------------------------------------------------------------------------------

/// Targets a frame's repeated steps read before anything in the frame has written them: what the frame before left there. Found by lists that say
/// what they look at, twice a second (a loading screen looks back at less than the world does), and kept as long as the picture has that size.
struct Back {
    size: (u32, u32),
    targets: Vec<(Arc<Texture>, Arc<Image>)>,
    looked: Instant,
}
static BACK: Mutex<Option<Back>> = Mutex::new(None);

/// Keeps that up to date. False: nothing is known yet.
fn know_back(lists: &[Tape], size: (u32, u32)) -> bool {
    /// Frames since lists say what they look at. (Some of a frame's may have been begun before the last one was handed over.)
    static SINCE: AtomicU32 = AtomicU32::new(0);
    let mut b = BACK.lock().unwrap();
    let known = b.as_ref().is_some_and(|b| b.size == size);
    if known && b.as_ref().is_some_and(|b| b.looked.elapsed() < Duration::from_millis(500)) {
        return true;
    }
    core().learning.store(true, Relaxed);
    if SINCE.fetch_add(1, Relaxed) < 2 {
        return known;
    }
    SINCE.store(0, Relaxed);
    core().learning.store(false, Relaxed);
    let ours = |l: &[Arc<Texture>], x: &Arc<Texture>| l.iter().any(|y| Arc::ptr_eq(x, y));
    let all = || lists.iter().flat_map(|t| &t.pictures);
    let mut written: Vec<Arc<Texture>> = vec![];
    let mut back: Vec<Arc<Texture>> = vec![];
    for p in all() {
        for x in p.read.iter().filter(|_| p.again) {
            if !ours(&written, x) && !ours(&back, x) && all().any(|q| q.again && ours(&q.written, x)) {
                back.push(x.clone());
            }
        }
        written.extend(p.written.iter().filter(|x| !ours(&written, x)).cloned().collect::<Vec<_>>());
    }
    let b = match b.as_mut().filter(|_| known) {
        Some(b) => b,
        None => b.insert(Back { size, targets: vec![], looked: Instant::now() }),
    };
    b.looked = Instant::now();
    for t in back.into_iter().filter(|t| !b.targets.iter().any(|x| Arc::ptr_eq(&x.0, t))).collect::<Vec<_>>() {
        say!("a frame looks back at {}", t.name);
        if let Some(i) = room_for(&t, 1).and_then(|mut l| l.pop()) {
            b.targets.push((t, i));
        }
    }
    true
}
/// Commands that set that aside, or put it back.
fn aside(back: bool) -> Result<Submission, String> {
    let mut c = core().g.commands()?;
    c.buffers(Access::All, Access::All);
    c.barriers();
    if let Some(b) = BACK.lock().unwrap().as_ref() {
        for (t, i) in &b.targets {
            if back { copy(&mut c, i, &t.image) } else { copy(&mut c, &t.image, i) }
        }
    }
    c.buffers(Access::CopyTo, Access::All);
    Ok(c.finish())
}

// --- The pictures between ------------------------------------------------------------------------------------------------------------------

/// How many pictures between two frames: 0 none, up to `MOST` that many, `AUTO` as many as there is room for (`Room`).
static MODE: AtomicU32 = AtomicU32::new(0);
pub const MOST: u32 = 3;
pub const AUTO: u32 = 9;
/// So far (centimetres, degrees) a camera goes from one frame to the next as a rule.
const APART: (f64, f64) = (300.0, 20.0);
/// Whether a step of the camera's is a cut to another place: further than that, and much further than the step before it (none: that was one, or nobody knows).
/// By the rule alone a fast flight, or a turn in a slow scene, had no pictures between. (The Demon's Souls port's, `crates/between`.)
fn is_cut(step: (f64, f64), before: Option<(f64, f64)>) -> bool {
    let b = before.unwrap_or_default();
    step.0 > APART.0.max(2.5 * b.0) || step.1 > APART.1.max(2.5 * b.1)
}
/// How the camera of the frame at hand came there from the one before. Nothing: by a cut. Then nothing of the scene goes on either as it went: where it was in
/// the frame before is a place in another scene.
struct Came {
    last: Option<Camera>,
    step: Option<(f64, f64)>,
    /// That step without what the hand did of it; how far the mouse had turned the camera by then.
    own: Option<(f64, f64)>,
    hand: [f64; 2],
    /// The engine itself marked that cut: it takes the frame before as seen from the same place then.
    marked: bool,
}
static CAME: Mutex<Came> = Mutex::new(Came { last: None, step: None, own: None, hand: [0.0; 2], marked: false });
/// What the camera did by itself of a step (centimetres, degrees), less what the mouse did (`hand`, radians): turned by it, it goes round the hero, some five metres off. A quick flick, 20 degrees and more
/// from one frame to the next, was taken for a cut until 2026-12-28: no pictures between, an upscaler that began anew, the engine's own blur. (After the owner's First Light and SOTC ports.)
fn by_itself(s: (f64, f64), hand: f64) -> (f64, f64) {
    ((s.0 - 1000.0 * (hand.min(3.0) / 2.0).sin()).max(0.0), (s.1 - hand.to_degrees()).max(0.0))
}
impl Came {
    fn on(&mut self, now: &Camera, marked: bool) {
        let step = self.last.replace(now.clone()).map(|l| l.apart(now));
        let turned = crate::mouse::turned();
        let before = std::mem::replace(&mut self.hand, turned);
        let hand = (turned[0] - before[0]).hypot(turned[1] - before[1]);
        let own = step.map(|s| by_itself(s, hand)).filter(|s| !marked && !is_cut(*s, self.own));
        (self.step, self.own) = (step.filter(|_| own.is_some()), own);
        self.marked = marked;
    }
}
/// How far the camera goes from one picture to the next now (metres, degrees); nothing over a cut. (For the watch over a run's pictures.)
pub fn step_of_a_picture() -> [f32; 2] {
    let n = pictures().max(1) as f32;
    CAME.lock().unwrap().step.map_or([0.0; 2], |s| [s.0 as f32 / 100.0 / n, s.1 as f32 / n])
}
/// Whether it was a cut that brought the frame at hand.
fn cut() -> bool {
    CAME.lock().unwrap().step.is_none()
}
/// The engine's own mark for one, on its view (0x584370).
const MARK: usize = 0x694;

pub fn set(n: u32) {
    let n = if n == AUTO { n } else { n.min(MOST) };
    if MODE.swap(n, Relaxed) != n {
        RESTS.store(false, Relaxed);
        LEFT_OUT.store(0, Relaxed);
        say!("{} pictures between two frames from now on", if n == AUTO { "as many as there is room for".into() } else { n.to_string() });
    }
}
/// How many are chosen, for a line of text.
pub fn chosen() -> String {
    match MODE.load(Relaxed) {
        AUTO => "as many as there is room for".into(),
        n => n.to_string(),
    }
}
/// Where the camera stands, in centimetres.
pub fn stands() -> Option<[f64; 3]> {
    Some(Camera::of(&view()?)?.place)
}
/// Where the picture is seen from, how much the angle across draws it out, and the engine's mark for a cut (for a test's list, once a frame).
pub fn seen() -> Option<([f64; 3], f64, i32)> {
    let c = Camera::of(&view()?)?;
    // SAFETY: the engine's main view, on its main thread.
    Some((c.place, c.scale[0], unsafe { rd(rd::<usize>(host::at(MAIN_VIEW)) + MARK) }))
}
/// Which way the camera looks: round the axis up, and up from level, in degrees.
pub fn faces() -> Option<[f64; 2]> {
    let a = Camera::of(&view()?)?.own[0];
    Some([a[1].atan2(a[0]).to_degrees(), a[2].clamp(-1.0, 1.0).asin().to_degrees()])
}
/// (`ISS_BETWEEN=1` to 3, or 9 for as many as there is room for, for tests: from the start.)
pub fn start() {
    if let Some(n) = std::env::var("ISS_BETWEEN").ok().and_then(|v| v.parse().ok()) {
        set(n);
    }
}
/// Whether pictures between are being made, or a frame is kept to see whether there is room for some.
pub fn on() -> bool {
    MODE.load(Relaxed) > 0 && !rests()
}
/// Whether there may be some at any time.
pub fn may() -> bool {
    MODE.load(Relaxed) > 0
}
/// There has been room for none for a while (`AUTO`): everything goes on as if the setting were off, until there is. Keeping a frame for pictures that never come has its price: its lists are made into
/// commands in pieces, the next frame can't begin early nor late (`begins`), the makers' own ways of low latency are out, and the game's thread does what the sender's could. (Found 2026-12-28 by the
/// owner's SOTC and Demon's Souls ports, where it cost a tenth of the frames. Every new player has `AUTO`, and the tests that measured had it off.)
pub fn rests() -> bool {
    RESTS.load(Relaxed) && MODE.load(Relaxed) == AUTO
}
static RESTS: AtomicBool = AtomicBool::new(false);
/// After so many frames in a row without one.
const LONG_WITHOUT: u32 = 60;
/// So many there have been.
static LEFT_OUT: AtomicU32 = AtomicU32::new(0);

// --- How many ------------------------------------------------------------------------------------------------------------------------------

/// How long the last frames took, and how many pictures there is room for. (The rule is the owner's Bloodborne and Demon's Souls ports',
/// `Room`, `own_time` and `room` in their between.rs.)
#[derive(Default)]
struct Room {
    /// For each of the last frames: when it was over, the milliseconds the card had worked on frames and on pictures between them by then, how many
    /// of these there were, and the microseconds the game's frames had been held by the display, a limit or the card.
    past: VecDeque<(Instant, f64, f64, u64, u64)>,
    done: (f64, f64, u64),
    /// So many now, and since when another number would have been right.
    number: u32,
    other: Option<Instant>,
    calm: Calm,
    /// What a picture between takes the card, of what a frame does, as it was last measured. (0: not yet.)
    share: f64,
    /// Milliseconds the game takes for a frame where the card doesn't hold it up; what the card takes for a frame, and for a picture between.
    own: f64,
    work: (f64, f64),
    /// Milliseconds from picture to picture with none between, as it was last; when it is to be seen whether more come with them; until when there are none because they brought too little, and how long that is.
    alone: f64,
    looks: Option<Instant>,
    none: Option<(Instant, Duration)>,
}
/// So long after the first of them came it is looked at what they brought, and so many times as many pictures have to be shown.
const LOOKS: Duration = Duration::from_millis(700);
const BRINGS: f64 = 1.15;
/// Frames looked back over.
const PAST: usize = 24;
/// What a picture between is taken to cost the card before one was made, of a frame's work. (Shadows, effects and light are the frame's.)
const ABOUT: f64 = 0.7;
/// How long another number has to be right before it comes. At the edge what a frame takes goes up and down a little, and the number went with it, again and again on a card that is busy. So one that was
/// taken back within ten seconds has to be right for twice as long the next time, up to sixteen seconds, until a number has held for ten. (For more pictures after `More` in the owner's First Light and
/// SOTC ports, for fewer after `Fewer` in their The Last Guardian port, 2026-12-28.)
#[derive(Default)]
struct Calm {
    /// For fewer and for more.
    waits: [Duration; 2],
    /// The last change: when, and which way.
    last: Option<(Instant, bool)>,
}
impl Calm {
    const SHORT: [Duration; 2] = [Duration::from_millis(400), Duration::from_millis(700)];
    const HOLDS: Duration = Duration::from_secs(10);
    fn after(&self, more: bool) -> Duration {
        self.waits[more as usize].max(Calm::SHORT[more as usize])
    }
    fn changes(&mut self, more: bool, now: Instant) {
        if let Some((t, was)) = self.last.replace((now, more))
            && was != more
            && now.saturating_duration_since(t) < Calm::HOLDS
        {
            self.waits[was as usize] = (self.after(was) * 2).min(Duration::from_secs(16));
        }
    }
    fn holds(&mut self, now: Instant) {
        if self.last.is_some_and(|(t, _)| now.saturating_duration_since(t) >= Calm::HOLDS) {
            *self = Calm::default();
        }
    }
}
impl Room {
    /// The card has done a frame in so many milliseconds, or a picture between.
    fn worked(&mut self, frame: Option<f64>, picture: Option<f64>) {
        self.done.0 += frame.unwrap_or(0.0);
        self.done.1 += picture.unwrap_or(0.0);
        self.done.2 += picture.is_some() as u64;
    }
    /// A frame is over: how many pictures after it, at most `limit` a second in all.
    fn frame(&mut self, limit: f64) -> u32 {
        let now = (Instant::now(), self.done.0, self.done.1, self.done.2, crate::display::held_so_far());
        // (Something was loaded, or it stood still: counted anew.)
        if self.past.back().is_some_and(|p| now.0 - p.0 > Duration::from_millis(100)) {
            self.past.clear();
        }
        self.past.push_back(now);
        if self.past.len() <= PAST {
            return self.number;
        }
        let Some(old) = self.past.pop_front() else { return self.number };
        let n = PAST as f64;
        let each = (now.0 - old.0).as_secs_f64() * 1e3 / n;
        let card = (now.1 - old.1) / n;
        let made = now.3 - old.3;
        if made > 4 && card > 0.05 {
            self.share = ((now.2 - old.2) / made as f64 / card).clamp(0.05, 2.0);
        }
        let more = card * if self.share > 0.0 { self.share } else { ABOUT };
        // (What the game needs is what wasn't waited for anything.)
        self.own = (each - (now.4 - old.4) as f64 / 1e3 / n).max(0.5) / if made > 4 { longer(self.number) } else { 1.0 };
        self.work = (card, more);
        let mut right = room(self.number, self.own, self.work, limit);
        // (What they cost differs from PC to PC, and with what else goes on there. So it is seen whether they bring anything; and if not there are none for a while, longer each time.)
        if self.number == 0 {
            (self.alone, self.looks) = (each, None);
            if self.none.is_some_and(|x| now.0 < x.0) {
                right = 0;
            }
        } else if self.looks.is_some_and(|t| now.0 >= t) {
            self.looks = None;
            if self.alone > 0.0 && each / (self.number + 1) as f64 * BRINGS > self.alone {
                let wait = self.none.map_or(Duration::from_secs(20), |x| (x.1 * 2).min(Duration::from_secs(320)));
                say!("{} pictures between two frames brought {:.2} times as many as none: none for {} s", self.number, self.alone * (self.number + 1) as f64 / each, wait.as_secs());
                self.none = Some((now.0 + wait, wait));
                (self.number, self.other) = (0, None);
                return 0;
            }
            self.none = None;
        }
        // (Soon fewer, more only after a while: the number is to stay the same while the player looks about.)
        let more = right > self.number;
        if right == self.number {
            self.other = None;
            self.calm.holds(now.0);
        } else if now.0 - *self.other.get_or_insert(now.0) >= if !more && far_too_many(self.number, self.own, self.work) { Duration::from_millis(120) } else { self.calm.after(more) } {
            self.calm.changes(more, now.0);
            if self.number == 0 {
                self.looks = Some(now.0 + LOOKS);
            }
            (self.number, self.other) = (right, None);
        }
        self.number
    }
}
/// Those there are hold the game's own frames up far more than they may: then there are fewer soon, however restless that is.
fn far_too_many(now: u32, own: f64, work: (f64, f64)) -> bool {
    let own = own.max(work.0);
    work.0 + now as f64 * work.1 > (own * 1.3).max(17.6) * 1.2
}
static ROOM: Mutex<Option<Room>> = Mutex::new(None);
fn in_room<R>(f: impl FnOnce(&mut Room) -> R) -> R {
    f(ROOM.lock().unwrap().get_or_insert_default())
}
/// So many pictures a second are shown at most: by the limit, and by the display, which shows no more however many there are.
fn most_shown() -> f64 {
    // (With the game's own option for 30 frames a second there is no room: from one to the next is too long a way.)
    let l = if crate::display::locked() { 30.0 } else { crate::display::limit() };
    let display = crate::settings::screen_rate() as f64 / 1e3;
    if display > 20.0 { l.min(display) } else { l }
}
/// The card was at a frame for so many milliseconds, while nothing is made of the frames (`rests`).
pub fn worked(ms: f64) {
    if rests() {
        in_room(|r| r.worked(Some(ms), None));
    }
}
/// How many a number of the player's own choice may bring. What holds the frames, a limit or the display with V-Sync, holds all pictures together, and the game is to keep thirty frames a second of its own: with
/// four times as many at 60 it had fifteen, and moved and answered like that.
fn allowed() -> u32 {
    let display = if super::screen::paces() { crate::settings::screen_rate() as f64 / 1e3 } else { f64::MAX };
    let l = crate::display::limit().min(display);
    if l < 1e4 { ((l / 29.5) as u32).saturating_sub(1).min(MOST) } else { MOST }
}
/// A frame is over while there is room for none: is there now?
fn looks_for_room() {
    if rests() {
        let fits = in_room(|r| r.frame(most_shown()));
        if (if MODE.load(Relaxed) == AUTO { fits } else { allowed() }) > 0 {
            RESTS.store(false, Relaxed);
            crate::begins::anew();
        }
    }
}
/// How many times as long the game's own thread is at a frame that has pictures behind it: what they are made of is noted meanwhile, and the threads that make them take their share of the processor. For one, and
/// for each more. (Measured 2026-12-28, `bc4` and `bc5`: 3.38 ms alone, 4.06, 4.43 and 4.88 with one, two and three.)
const LONGER: (f64, f64) = (1.1, 0.115);
fn longer(n: u32) -> f64 {
    if n == 0 { 1.0 } else { LONGER.0 + LONGER.1 * n as f64 }
}
/// What there is around the card's work on them, in milliseconds.
const AROUND: f64 = 0.6;
/// How many pictures to put in between. The game takes `own` milliseconds for a frame by itself, the card `work` for it and for each one between, and no more than `limit` a second are shown. One more is right
/// where far more pictures are shown with it, and where they hold the game's own frames up little (an eighth longer at most), or these still come sixty times a second. What there is `now` stays where it
/// wouldn't come: the number is not to change all the time.
///
/// **They aren't free.** A frame's lists can't be written before the card has drawn the pictures made of the frame before the last, which lie in the same memory (`let_be`): so those lists, the first picture's
/// commands and the card's work on all of them come one after the other, and together the first two take about as long as the game's frame by itself. In one street at 2560x1440 (`bc5`) that is 4.0 ms alone and 7.6
/// with one between, 264 pictures a second instead of 250; at 1280x720, where the card has room, 353 instead of 290. (Until that evening the game's thread waited for each of them itself, and the rule took them
/// for free: 203 instead of 250, and a display of 165 got 62 frames and 62 between where the game alone made 125.)
fn room(now: u32, own: f64, work: (f64, f64), limit: f64) -> u32 {
    // The game's own frame with so many between.
    let with = |n: u32| {
        let k = n as f64;
        let turns = if n == 0 { 0.0 } else { own + k * work.1 + AROUND };
        (own * longer(n)).max(turns).max(work.0 + k * work.1).max((k + 1.0) * 1e3 / limit)
    };
    let alone = own.max(work.0);
    let shown = |n: u32| (n + 1) as f64 / with(n);
    let right = |n: u32| {
        let (more, longer, least) = if n > now { (if n == 1 { 1.4 } else { 1.25 }, 1.12, 16.9) } else { (if n == 1 { 1.2 } else { 1.12 }, 1.3, 17.6) };
        with(n) <= (alone * longer).max(least) && shown(n) >= shown(n - 1) * more
    };
    (1..=MOST).take_while(|n| right(*n)).last().unwrap_or(0)
}
/// Pictures shown from one of the game's frames to the next, that one among them: a limit is theirs together.
static SHARE: AtomicU32 = AtomicU32::new(1);
pub fn share() -> u32 {
    // (With none the frames have it for themselves, whatever there was before. Until the evening of 2026-12-28 the last share stayed: switched off after 4x the game went on at a quarter of its limit.)
    if on() { SHARE.load(Relaxed) } else { 1 }
}
/// How many frames in a row none was made behind.
static WITHOUT: AtomicU32 = AtomicU32::new(0);
/// A frame has pictures behind it, or has none (a film, a screen without a view of the world). With none for a while the frames get the limit for themselves. (Until 2026-12-26 a film kept
/// the share of the scene before it: a frame of the game's for every fourth of the display's steps, 41 a second, in which its 30 pictures came anything but evenly.)
fn has_some(some: bool) {
    if some {
        WITHOUT.store(0, Relaxed);
    } else if WITHOUT.fetch_add(1, Relaxed) >= 2 {
        SHARE.store(1, Relaxed);
    }
}
/// Pictures shown from one of the game's frames to the next, that one among them.
pub fn pictures() -> u32 {
    match MODE.load(Relaxed) {
        0 => 1,
        _ => share(),
    }
}
/// When the card reached the beginning and the end of some work.
pub type Took = Option<[u32; 2]>;
/// Has the card note that, around these commands.
pub fn timed(l: &mut Vec<Submission>) -> Took {
    let g = core().g;
    let ask = || g.query(gnm::gpu::Query::Time);
    let (a, b) = (ask()?, ask()?);
    let (Ok(mut first), Ok(mut last)) = (g.commands(), g.commands()) else { return None };
    first.note_time(a);
    last.note_time(b);
    // (What puts data onto the card stays in front: `Submission::as_uploads`. Where the card copies that by itself there is none, and the first recording may leave a pass open for the second to go on with:
    // nothing may come between those two.)
    l.insert(l.iter().take_while(|s| s.uploads()).count(), first.finish());
    l.push(last.finish());
    Some([a, b])
}
/// How many milliseconds it took. Only once the card is done with it.
pub fn took(t: Took) -> Option<f64> {
    let [a, b] = when(t)?;
    let ms = b.wrapping_sub(a) as f64 * core().g.caps.timestamps_ns / 1e6;
    crate::meter::worked(ms);
    Some(ms)
}
/// The same as two times of the card's. (Each is answered once.)
pub fn when(t: Took) -> Option<[u64; 2]> {
    let [a, b] = t?.map(|q| core().g.answer(gnm::gpu::Query::Time, q));
    Some([a?, b?])
}

// --- The view's edges ----------------------------------------------------------------------------------------------------------------------

/// Where the main view has the planes around what it sees: six, each a way inwards and how far along that it lies from the world's middle. The first four are
/// its sides.
const PLANES: usize = 0x4f0;
/// The game leaves out what this frame doesn't see before the next camera is known. So it is taken to go on as it went, somewhat faster, and the
/// frame is told to see that much more to every side, in degrees: nothing is missing then along the edge a turning camera uncovers. (The rule is the
/// Demon's Souls port's, `wider`; something two metres away goes by at the side as fast as the way says.)
fn wider(far: f64, turned: f64) -> f64 {
    0.3 + 1.25 * turned.min(40.0) + (far / 200.0).atan().to_degrees()
}
/// Opens the main view's sides by so many degrees.
fn open(degrees: f64) {
    // SAFETY: the engine's main view, which nobody reads before it is set.
    unsafe {
        let v = rd::<usize>(host::at(MAIN_VIEW));
        if v == 0 {
            return;
        }
        let p = std::slice::from_raw_parts_mut((v + PLANES) as *mut [f32; 4], 4);
        let matrix = std::slice::from_raw_parts((v + 0x470) as *const f32, 16);
        let place = std::slice::from_raw_parts((v + 0x420) as *const f32, 3);
        camera::open(p, [matrix[3], matrix[7], matrix[11]], [place[0], place[1], place[2]], degrees);
    }
}

// --- From frame to frame -------------------------------------------------------------------------------------------------------------------

/// A frame that was handed over, and what is known of the next.
struct Handed {
    drawn: Drawn,
    /// The game's own time from the frame before to it, in seconds, and the clock's that nothing slows; what the card took.
    step: f32,
    plain: f32,
    took: Took,
    /// Which of the two pictures for the display it was drawn to, and that one itself; its number by the game's own count and among those the window was given, its submission.
    shown: u32,
    picture: Arc<Image>,
    number: u64,
    among: u64,
    submission: u64,
}
/// The same before it is handed over.
struct Built {
    drawn: Drawn,
    step: f32,
    plain: f32,
    took: Took,
    shown: u32,
    picture: Arc<Image>,
}
/// The next frame, before anything of it is drawn: its camera, the game's time since the last in seconds, where the hero stands.
#[derive(Clone)]
struct Next {
    camera: Camera,
    step: f32,
    plain: f32,
    hero: Option<camera::V3>,
    /// It is another place.
    cut: bool,
}
#[derive(Default)]
struct State {
    /// Built, not handed over yet.
    built: Option<Built>,
    frame: Option<Handed>,
    /// What is known of the next frame early, and which frame it is the next of.
    next: Option<(u64, Next)>,
    /// The camera of the frame before.
    last: Option<Camera>,
    /// The last frame that was handed to the card, the last one no pictures are made of any more, the last one the thread is through with (`run`): by the game's own count. And since how many lists are kept.
    number: u64,
    closed: u64,
    through: u64,
    kept: u32,
    /// Nobody looks at what was before this frame any more (`let_be`).
    past: u64,
    /// When the last frame was handed over, the time from one to the next.
    at: Option<Instant>,
    each: Duration,
}
static STATE: Mutex<State> = Mutex::new(State { built: None, frame: None, next: None, last: None, number: 0, closed: 0, through: 0, kept: 0, past: 0, at: None, each: Duration::ZERO });
static WAKE: Condvar = Condvar::new();
/// The next frame behind this one is about to be handed over (`close`): all that is known of it is known by now.
static CLOSING: AtomicU64 = AtomicU64::new(0);
/// Held while a frame's memory is read for its pictures.
static MAKING: Mutex<()> = Mutex::new(());
/// How many frames the game has handed over: what it says now is of the one behind that.
pub fn number() -> u64 {
    super::frame::handed_over()
}
/// Something done while none of them is being made, on the engine's main thread, which alone hands frames over. (`f` may wait for the sender (`frame::done_so_far`), and the sender asks for this lock at the
/// beginning of each frame (`close`): so all of it is sent before the lock is taken. Until 2026-12-28 each waited for the other when the main thread was first, and the game stood still for good: found by the last
/// tour, at a start with finer shadows.)
pub fn alone<R>(f: impl FnOnce() -> R) -> R {
    super::frame::all_sent();
    let _m = MAKING.lock().unwrap();
    f()
}
/// The newest frame that goes to the window: nothing older is shown after it.
static NEWEST: Mutex<u64> = Mutex::new(0);

/// Frames a camera was known for; pictures made, shown, too late for their moment, without a window's image; cuts; faults; microseconds to
/// make them, and the time from a frame's hand-over until its next camera was known.
/// (Then: microseconds for finding out what follows, for the blocks alone.)
static COUNTS: [AtomicU64; 20] = [const { AtomicU64::new(0) }; 20];
const KNOWN: usize = 0;
const MADE: usize = 1;
const SHOWN: usize = 2;
const LATE: usize = 3;
const NO_IMAGE: usize = 4;
const CUT: usize = 5;
const FAULT: usize = 6;
const MAKING_US: usize = 7;
const KNOWN_US: usize = 8;
const FOUND_US: usize = 9;
const BLOCKS_US: usize = 10;
/// How often the game had to wait until they were on their way, and how long.
const HELD: usize = 11;
const HELD_US: usize = 12;
/// Figures that stood between two known poses, those that went on as they went; the same of things that moved.
const FIGURES: usize = 13;
const FIGURES_ON: usize = 14;
const THINGS: usize = 15;
const THINGS_ON: usize = 16;
/// Letters' lists of signs that went along.
const SIGNS: usize = 17;
/// Things no step says of that they move, which the next frame shows to; frames without pictures, because the next one said nothing of its figures.
const UNSAID: usize = 18;
const UNKNOWN: usize = 19;
fn count(i: usize, n: u64) {
    COUNTS[i].fetch_add(n, Relaxed);
}

/// The game's clock: its step now, in seconds.
const STEP: u32 = 0xe16298;
/// The same of the clock slow motion doesn't slow: the engine blurs what moves by that one (0x1a9600).
const PLAIN: u32 = 0xe162a8;
fn clock() -> f32 {
    // SAFETY: the engine's clock.
    unsafe { rd(host::at(STEP)) }
}
fn plain_clock() -> f32 {
    // SAFETY: as above.
    unsafe { rd(host::at(PLAIN)) }
}
host::for_game! {
    /// The engine sets the main view up for a frame's drawing: from here on its camera is known.
    fn view_set(renderer: usize) {
        own::view_set()(renderer);
        // SAFETY: the engine's pointer to its main view, on its main thread.
        let marked = unsafe {
            let v = rd::<usize>(host::at(MAIN_VIEW));
            resolve::view_set(v, size());
            v != 0 && rd::<i32>(v + MARK) != 0
        };
        let c = view().and_then(|v| Camera::of(&v));
        let step = {
            let mut came = CAME.lock().unwrap();
            match &c {
                Some(c) => came.on(c, marked),
                None => *came = Came { last: None, step: None, own: None, hand: crate::mouse::turned(), marked: false },
            }
            came.step
        };
        super::shutter::seen(c.as_ref(), step.is_none(), plain_clock(), size());
        if *CHECKS && step.is_none() {
            say!("a cut to {:?}{}", c.as_ref().map(|c| c.place), if marked { ", marked by the engine" } else { "" });
        }
        let Some(c) = c.filter(|_| on()) else { return };
        let mut s = STATE.lock().unwrap();
        if let Some(t) = s.at {
            count(KNOWN, 1);
            count(KNOWN_US, t.elapsed().as_micros() as u64);
        }
        s.next = Some((number(), Next { camera: c, step: clock(), plain: plain_clock(), hero: hero(), cut: step.is_none() }));
        drop(s);
        WAKE.notify_all();
        // (Behind a cut nobody knows where it goes on to: a little to every side, for the pictures behind this first frame. After the owner's SOTC port, 0aa8246.)
        open(step.map_or(2.0, |(far, turned)| wider(far, turned)));
    }
}
host::ours! {
    view_set(also): 0x472810, fn(usize), view_set;
}

/// A frame (`number`) is about to be handed to the card: no more pictures of the last. (They come before this frame on the card, or not at all; and what is read
/// for them is written anew from the next one on.) Those that are under way are waited for: with one missing now and then nothing comes evenly. `apart`: by the sender, while the game goes on.
pub fn close(number: u64, apart: bool) {
    /// Longer than they ever take.
    const LONG: Duration = Duration::from_millis(60);
    let none = {
        let mut s = STATE.lock().unwrap();
        let coming = |s: &mut State| s.through < s.number && s.next.as_ref().is_some_and(|x| x.0 == s.number);
        CLOSING.store(s.number, Release);
        if on() && coming(&mut s) {
            let _s = sys::spans::span("waits for their maker", s.number);
            let t = Instant::now();
            s = WAKE.wait_timeout_while(s, LONG, coming).unwrap().0;
            if !apart {
                count(HELD, 1);
                count(HELD_US, t.elapsed().as_micros() as u64);
                crate::display::held(t);
            }
        }
        s.closed = s.number;
        s.frame.take()
    };
    WAKE.notify_all();
    // (From here on it makes nothing of it any more, nor looks at its memory.)
    drop(MAKING.lock().unwrap());
    if let Some(f) = none {
        f.drawn.done();
    }
    STATE.lock().unwrap().past = number;
    WAKE.notify_all();
}
/// The game is about to write over what frame `n` was drawn from: until nobody looks there any more for the pictures behind it, and the card has drawn them. (The frame after it has been handed over,
/// so its end comes by here (`close`) whatever becomes of it.)
pub fn let_be(n: u64) {
    if n > 0 && APART_LAST.load(Acquire) >= n {
        let s = STATE.lock().unwrap();
        if s.past <= n {
            let _s = sys::spans::span("waits for their maker", n);
            let t = Instant::now();
            drop(WAKE.wait_while(s, |s| s.past <= n).unwrap());
            count(HELD, 1);
            count(HELD_US, t.elapsed().as_micros() as u64);
            crate::display::held(t);
        }
    }
    drawn();
}
/// Whether the sender can make a frame's commands with pictures between on, too: no test takes one apart.
pub fn goes_apart() -> bool {
    MARKED.lock().unwrap().is_none() && AGAIN.lock().unwrap().is_none()
}
/// A frame's lists, all of them, made into commands, and kept for the pictures behind it. `picture`: the one of the display's two it is drawn to; `uploads`: as in `build`.
pub fn kept(lists: Vec<Tape>, now: Now, (shown, picture): (u32, Option<Arc<Image>>), mut uploads: Option<gnm::Uploads>, mut plain: impl FnMut(Vec<Tape>, Option<gnm::Uploads>) -> Vec<Submission>) -> Vec<Submission> {
    let last = std::mem::replace(&mut STATE.lock().unwrap().last, now.camera.clone());
    let known = last.is_some() && know_back(&lists, now.size) && now.whole;
    let before = match last {
        Some(l) if known => l,
        // Nothing is kept of this one; the port's own steps it gets all the same. (Until 2026-12-29 it went without them: the first two frames of a new size, and the first two whenever pictures between came on, had no
        // upscaler, no scaling and no sharpening. The scene of the frame before stayed, with the HUD drawn over it once more. `local/run/sd6`, `ks1`.)
        last => return Parts { steps: now.steps, size: now.size, camera: now.camera, cut: now.cut }.behind(last, lists, |l| plain(l, uploads.take())),
    };
    let (step, plain) = (now.step, now.plain);
    let (mut l, drawn) = build(lists, &before, now, uploads);
    let took = timed(&mut l);
    let built = match (drawn, picture) {
        (Some(drawn), Some(picture)) => Some(Built { drawn, step, plain, took, shown, picture }),
        (d, _) => {
            d.into_iter().for_each(|d| d.done());
            None
        }
    };
    let old = std::mem::replace(&mut STATE.lock().unwrap().built, built);
    let_go(old);
    l
}
/// A frame nothing will be made of. (Its commands could be run once more, so all that is dropped on the card waits for them. Until 2026-12-26 the frame in which pictures between were switched
/// off stayed here for good; the owner's Bloodborne port lost 7 GB in a minute by the same, its db0dec4.)
fn let_go(built: Option<Built>) {
    if let Some(b) = built {
        b.drawn.done();
    }
}
/// The commands of the next frame are about to be handed in: from here on it is the newest.
pub fn newest() {
    if on() {
        *NEWEST.lock().unwrap() = super::screen::frame() + 1;
    }
}
/// The last picture between, as it was handed to the card.
static LAST: AtomicU64 = AtomicU64::new(0);
/// What the game's processor writes for a frame lies in one of two halves; it takes that of the frame before the last again once the card has marked that
/// frame as done. (What the menus are drawn from is read there by the card, in place.) The pictures between that were made of it come after that mark, and
/// the game doesn't know of them: it goes on to its next lists when they are done too (`begins`), or to its next frame, where it may not come by there.
fn drawn() {
    // (`ISS_DRAWN=0`, for tests: without that, to see what it costs. What is read in place may be the next frame's then.)
    static NOT: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| std::env::var("ISS_DRAWN").is_ok_and(|v| v == "0"));
    if *NOT {
        return;
    }
    let last = LAST.load(Acquire);
    let g = core().g;
    if last > 0 && g.finished() < last {
        let _s = sys::spans::span("waits for the pictures between", last);
        let t = Instant::now();
        g.wait(last);
        crate::display::held(t);
    }
}
/// Nothing is noted for pictures between any more.
fn nothing_kept() {
    if core().keeping.load(Relaxed) && MARKED.lock().unwrap().is_none() && AGAIN.lock().unwrap().is_none() {
        core().keeping.store(false, Relaxed);
    }
}
/// The game has drawn all of its frame, and clears its list of what is seen next.
pub fn all_drawn() {
    if on() {
        poses::seen(number());
    }
}
/// They were handed in as this submission: frame `number`. `apart`: by the sender.
pub fn handed_over(submission: u64, number: u64, apart: bool) {
    let none = |number: u64| {
        let mut s = STATE.lock().unwrap();
        (s.number, s.through) = (number, number);
        let built = s.built.take();
        drop(s);
        let_go(built);
    };
    if core().g.left_out(submission) {
        // (Nothing was drawn: there is nothing to go on from.)
        return none(number);
    }
    looks_for_room();
    if !on() {
        // (Switched off, or resting, maybe since this frame was built: nothing is kept any more.)
        none(number);
        if !apart {
            nothing_kept();
        }
        return;
    }
    static THREAD: std::sync::Once = std::sync::Once::new();
    THREAD.call_once(|| {
        let _ = std::thread::Builder::new().name("between".into()).spawn(|| {
            sys::cores::mine(sys::cores::Side::Beside);
            run()
        });
    });
    let now = Instant::now();
    let mut s = STATE.lock().unwrap();
    if let Some(l) = s.at.replace(now) {
        let gap = now - l;
        // (Something was loaded, or it stood still: counted anew.)
        s.each = if gap > Duration::from_millis(100) || s.each.is_zero() { gap.min(Duration::from_millis(50)) } else { (s.each * 7 + gap) / 8 };
    }
    s.number = number;
    let among = super::screen::frame();
    *NEWEST.lock().unwrap() = among;
    s.frame = s.built.take().map(|Built { drawn, step, plain, took, shown, picture }| Handed { drawn, step, plain, took, shown, picture, number, among, submission });
    if s.frame.is_none() {
        // (There is nothing to wait for before the next one: `close`.)
        s.through = number;
        has_some(false);
    }
    drop(s);
    WAKE.notify_all();
}

/// The thread that makes them.
fn run() {
    // (What was handed in, the game's frames and pictures between: what the card took for each is known once it is through.)
    let mut timed: VecDeque<(u64, Took, bool)> = VecDeque::new();
    loop {
        let (mut f, each) = {
            let mut s = STATE.lock().unwrap();
            loop {
                if let Some(f) = s.frame.take() {
                    break (f, s.each);
                }
                s = WAKE.wait(s).unwrap();
            }
        };
        let n = f.number;
        timed.push_back((f.submission, f.took.take(), false));
        while let Some((_, t, between)) = timed.pop_front_if(|x| core().g.is_done(x.0)) {
            let ms = took(t);
            in_room(|r| if between { r.worked(None, ms.or(Some(0.0))) } else { r.worked(ms, None) });
        }
        let fits = in_room(|r| r.frame(most_shown()));
        let many = match MODE.load(Relaxed) {
            AUTO => fits,
            m => m.min(allowed()),
        };
        let without = if many == 0 { LEFT_OUT.fetch_add(1, Relaxed) + 1 } else { LEFT_OUT.swap(0, Relaxed) };
        if many == 0 && without >= LONG_WITHOUT && !RESTS.swap(true, Relaxed) {
            crate::begins::anew();
        }
        // (A limit is for all pictures shown together. Until 2026-12-28 it counted only the game's own where the number was chosen: with 165 and one between 330 were made for a display of 165.)
        if WITHOUT.load(Relaxed) < 3 {
            SHARE.store(1 + many, Relaxed);
        }
        if many > 0 {
            // (Whoever hands the next frame over waits for this: until then this one's memory is as it was.)
            let making = MAKING.lock().unwrap();
            if STATE.lock().unwrap().closed < n {
                let _s = sys::spans::span("looks at a frame", n);
                let t = Instant::now();
                f.drawn.prepare();
                count(FOUND_US, t.elapsed().as_micros() as u64);
            }
            drop(making);
            let looks = sys::spans::span("waits for the next one", n);
            let next = {
                let s = STATE.lock().unwrap();
                let s = WAKE.wait_while(s, |s| s.closed < n && s.next.as_ref().is_none_or(|x| x.0 != n)).unwrap();
                s.next.clone().filter(|x| x.0 == n)
            };
            if next.as_ref().is_some_and(|x| !x.1.cut) {
                poses::wait(n, &|| CLOSING.load(Acquire) >= n);
            }
            drop(looks);
            let _s = sys::spans::span("makes pictures between", n);
            let making = MAKING.lock().unwrap();
            let open = STATE.lock().unwrap().closed < n;
            let t = Instant::now();
            has_some(next.is_some());
            if let Some((_, next)) = next.filter(|_| open) {
                make(&mut f, &next, many, each, &mut timed).unwrap_or_else(|e| {
                    if COUNTS[FAULT].fetch_add(1, Relaxed) < 8 {
                        say!("no pictures between two frames: {e}");
                    }
                });
            }
            count(MAKING_US, t.elapsed().as_micros() as u64);
            f.drawn.done();
            drop(making);
        } else {
            let making = MAKING.lock().unwrap();
            f.drawn.done();
            drop(making);
        }
        STATE.lock().unwrap().through = n;
        WAKE.notify_all();
    }
}

/// The pictures between a frame and the next one, handed to the card and on to the window. (`each`: the time from frame to frame.)
fn make(f: &mut Handed, next: &Next, n: u32, each: Duration, timed: &mut VecDeque<(u64, Took, bool)>) -> Result<(), String> {
    let d = &mut f.drawn;
    // How the next step goes to the last: things go on by that.
    let pace = if f.step > 0.0 { (next.step / f.step).clamp(0.0, 3.0) as f64 } else { 0.0 };
    // (Further than that in one frame, he was put somewhere else.)
    let went = d.hero.zip(next.hero).map(|(a, b)| std::array::from_fn::<f64, 3, _>(|k| b[k] - a[k])).filter(|w| w.iter().all(|x| x.abs() < APART.0));
    // (Another size since: nothing leads from the one to the other. Until 2026-12-27 such a picture was taken from the new target, into which nobody had drawn yet: noise for a moment, whenever the
    // resolution was changed in play. Found by the tours with players' settings.)
    let anew = f.number < super::size::since() || super::frame::picture(f.shown).is_none_or(|p| !Arc::ptr_eq(&p, &f.picture));
    if next.cut || anew {
        count(CUT, 1);
        return Ok(());
    }
    // (What each shows: so far on from the frame's moment to the next one's.)
    let moments = crate::even::time_of(f.number).zip(crate::even::time_of(f.number + 1)).filter(|(a, b)| b > a);
    // (By the plain clock: where slow motion sets in or ends, the game's steps say nothing of how fast the camera goes. By those the pictures between were smeared
    // while a choice waits and time almost stands still.)
    let faster = if f.plain > 0.0 { (next.plain / f.plain).clamp(0.1, 10.0) as f64 } else { 1.0 };
    // (Nothing is guessed: where the next frame says nothing of its figures and things, there is no picture between these two.)
    if !poses::there(f.number) && !(d.bones.is_empty() && d.went.is_empty()) {
        count(UNKNOWN, 1);
        static TOLD: AtomicU64 = AtomicU64::new(0);
        if *CHECKS && TOLD.fetch_add(1, Relaxed) < 60 {
            let st = { let s = STATE.lock().unwrap(); (s.number, s.closed, s.through, s.next.as_ref().map(|x| x.0)) };
            say!("UNKNOWN: frame {}, closing {}, state {st:?}, poses {}", f.number, CLOSING.load(Acquire), poses::state());
        }
        return Ok(());
    }
    // (Of what was before a cut nothing goes on. It stands for this one step.)
    let goes = if d.fresh { 0.0 } else { pace };
    d.towards(f.number, &next.camera, goes);
    let (first, mut before) = (d.camera.clone(), d.camera.clone());
    for k in 1..=n {
        let part = k as f64 / (n + 1) as f64;
        // (The picture's shift goes the other way each time, as from frame to frame.)
        let shift = if smooths(&d.kept) { resolve::shift(d.size) } else { before.shift.map(|x| -x) };
        let from = first.between(&next.camera, part, shift);
        let parts = [part, (k - 1) as f64 / (n + 1) as f64];
        let p = Picture { from, before: before.clone(), pace: ((n + 1) as f64 / faster).min(30.0), parts, goes, hero: went.map(|w| parts.map(|x| w.map(|v| v * x))), ms: (each.as_secs_f32() * 1e3 / (n + 1) as f32).clamp(1.0, 100.0) };
        let mut l = vec![];
        if k == 1 {
            l.push(aside(false)?);
        }
        l.extend(d.again(&p)?);
        let check = Check::of(d, &mut l);
        let picture = &f.picture;
        let i = image(k as usize - 1, picture)?;
        let mut c = core().g.commands()?;
        c.buffers(Access::All, Access::All);
        c.barriers();
        copy(&mut c, picture, &i);
        c.buffers(Access::CopyTo, Access::All);
        l.push(c.finish());
        let film = super::frame::film_picture(&i, &mut l);
        let shot = super::frame::between_shot(&mut l);
        if k == n {
            l.push(aside(true)?);
        }
        let took = self::timed(&mut l);
        let sent = core().submit_apart(l);
        timed.push_back((sent, took, true));
        if let Some(s) = shot {
            std::thread::spawn(move || s(sent));
        }
        LAST.store(sent, Release);
        if core().g.left_out(sent) {
            // (It has drawn nothing, nor put back what a frame looks back at.)
            if k > 1 && k < n + 1 {
                core().submit_apart(vec![aside(true)?]);
            }
            return Ok(());
        }
        if let Some(c) = check {
            std::thread::spawn(move || c.look(sent));
        }
        if let Some(b) = film {
            super::frame::filmed(b, sent, true, Default::default());
        }
        super::watching::take(&i, Some(part));
        count(MADE, 1);
        if let Some(l) = LINE.lock().unwrap().as_mut() {
            (l.0, l.1) = (p.from.clone(), part);
        }
        show(&i, f.among, k, moments.map_or_else(Instant::now, |(a, b)| a + (b - a).mul_f64(part)));
        before = p.from;
    }
    Ok(())
}
/// An image for the k-th of them, like the picture for the display.
fn image(k: usize, like_: &Image) -> Result<Arc<Image>, String> {
    static IMAGES: Mutex<Vec<Arc<Image>>> = Mutex::new(Vec::new());
    let mut l = IMAGES.lock().unwrap();
    if l.first().is_some_and(|i| i.desc != like_.desc) {
        l.clear();
    }
    while l.len() <= k {
        l.push(like(like_).ok_or("no room for a picture")?);
    }
    Ok(l[k].clone())
}

/// Gives the window a picture, if no newer frame is there yet. (`k`: the how manieth between the two frames, from 1 on; `moment`: the one it shows.)
fn show(i: &Image, frame: u64, k: u32, moment: Instant) {
    if *NEWEST.lock().unwrap() != frame {
        return count(LATE, 1);
    }
    count(if super::screen::show(i, moment, (frame, k)) { SHOWN } else { NO_IMAGE }, 1);
}

/// What there was of them since this was last asked, for the log.
pub fn report() -> Option<String> {
    let c: Vec<u64> = COUNTS.iter().map(|c| c.swap(0, Relaxed)).collect();
    if c[KNOWN] == 0 {
        return None;
    }
    let ms = |us: u64, n: u64| us as f64 / 1e3 / n.max(1) as f64;
    let by_itself = in_room(|r| format!("; by itself the game takes {:.2} ms for a frame, the card {:.2} and {:.2} for each picture between", r.own, r.work.0, r.work.1));
    Some(format!(
        "  between {} frames: {} pictures made ({:.2} ms for each frame's, {:.2} of them for the blocks, and {:.2} before that to find out what follows), {} shown, {} too late, {} without an image of the window's, {} cuts, {} faults; the next camera known after {:.2} ms; the game waited for them {} times, {:.2} ms each; {} figures and {} things went to where the next frame has them, {} and {} on as they went, {} things moved that no step says so of; {} frames without, for the next one said nothing; {} signs' letters along; what is seen kept {:?} times by the bones' jobs, the game's thread, late, by nobody{by_itself}",
        c[KNOWN], c[MADE], ms(c[MAKING_US], c[KNOWN]), ms(c[BLOCKS_US], c[KNOWN]), ms(c[FOUND_US], c[KNOWN]), c[SHOWN], c[LATE], c[NO_IMAGE], c[CUT], c[FAULT], ms(c[KNOWN_US], c[KNOWN]), c[HELD], ms(c[HELD_US], c[HELD]), c[FIGURES], c[THINGS], c[FIGURES_ON], c[THINGS_ON], c[UNSAID], c[UNKNOWN], c[SIGNS],
        poses::KEPT_BY.each_ref().map(|n| n.swap(0, Relaxed))
    ))
}

// --- Tests ------------------------------------------------------------------------------------------------------------------------------

/// What a picture between was drawn from, as it should be and as the card has it behind the picture's last step.
struct Check {
    parts: Vec<(u64, u64)>,
    should: Vec<u8>,
    is: Buffer,
    marks: Vec<Mark>,
    ours: Vec<(Kind, u64, usize)>,
}
/// For each kind and length of block (and row) that was made anew: how often, how much a row changed at most, and an example, twice a second.
fn told(blocks: &[(Kind, u64, Vec<f32>)]) {
    type Rows = HashMap<(u32, usize, usize), (u32, f32, String)>;
    static ALL: Mutex<Option<(Instant, u32, Rows)>> = Mutex::new(None);
    let mut a = ALL.lock().unwrap();
    let (since, n, all) = a.get_or_insert_with(|| (Instant::now(), 0, HashMap::new()));
    *n += 1;
    for (k, at, v) in blocks.iter().filter(|b| b.0 == Kind::Own && b.2.len() <= 0x100) {
        // SAFETY: this frame's half of the rings, while no other is made.
        let was = unsafe { read(*at, v.len()) };
        for q in 0..v.len() / 4 {
            let (x, y) = (&was[4 * q..4 * q + 4], &v[4 * q..4 * q + 4]);
            let d = x.iter().zip(y).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
            if d > 0.0 {
                let e = all.entry((*k as u32, v.len() * 4, q)).or_default();
                e.0 += 1;
                if d > e.1 {
                    (e.1, e.2) = (d, format!("{x:.5?} -> {y:.5?}"));
                }
            }
        }
    }
    if since.elapsed() < Duration::from_millis(1000) {
        return;
    }
    let mut l: Vec<_> = std::mem::take(all).into_iter().collect();
    l.sort_by_key(|x| x.0);
    say!("rows made anew in {n} pictures:");
    l.into_iter().for_each(|((_, bytes, q), (n, d, e))| say!("  of {bytes:#x} at {:#x}: {n} times, by {d:.5} at most: {e}", q * 16));
    (*since, *n) = (Instant::now(), 0);
}
impl Check {
    fn of(d: &Drawn, l: &mut Vec<Submission>) -> Option<Check> {
        let (parts, marks, blocks) = d.checked.as_ref()?;
        let n: u64 = parts.iter().map(|p| p.1).sum();
        let is = core().g.readback_buffer(n.max(16)).ok()?;
        let mut should = Vec::with_capacity(n as usize);
        let mut c = core().g.commands().ok()?;
        c.buffers(Access::All, Access::CopyFrom);
        c.barriers();
        for &(at, n) in parts {
            if let Some((b, from)) = core().space.find(at) {
                c.copy_buffer(b, from, &is, should.len() as u64, n);
            }
            // SAFETY: this frame's half of the rings, while no other is made (`MAKING`).
            should.extend_from_slice(unsafe { std::slice::from_raw_parts(at as *const u8, n as usize) });
        }
        c.buffers(Access::CopyTo, Access::All);
        l.push(c.finish());
        let mut before = 0;
        for &(at, n) in parts {
            for (_, to, v) in blocks.iter().filter(|b| b.1 >= at && b.1 + b.2.len() as u64 * 4 <= at + n) {
                let o = before + (to - at) as usize;
                v.iter().enumerate().for_each(|(i, x)| should[o + i * 4..o + i * 4 + 4].copy_from_slice(&x.to_le_bytes()));
            }
            before += n as usize;
        }
        Some(Check { parts: parts.clone(), should, is, marks: marks.clone(), ours: blocks.iter().map(|b| (b.0, b.1, b.2.len() * 4)).collect() })
    }
    fn look(self, sent: u64) {
        core().g.wait(sent);
        // SAFETY: the buffer's own memory, as long as asked for; the card is done with it.
        let is = unsafe { std::slice::from_raw_parts(self.is.ptr(), self.should.len()) };
        let (mut o, mut unlike) = (0, vec![]);
        for &(at, n) in &self.parts {
            for k in (0..n as usize & !15).step_by(16) {
                if self.should[o + k..o + k + 16] != is[o + k..o + k + 16] {
                    unlike.push((at + k as u64, o + k));
                }
            }
            o += n as usize;
        }
        // (What only a look at all of a ring covers no program was given by itself: there the card notes something of its own, one number in each frame.)
        unlike.retain(|(at, _)| self.marks.iter().any(|m| m.bytes < 1 << 20 && *at >= m.at && *at < m.at + m.bytes as u64));
        // (Nor what it counts itself, where the game left a nought: how many of some things are seen.)
        let words = |b: &[u8], o: usize| -> [u32; 4] { std::array::from_fn(|i| u32::from_le_bytes(b[o + 4 * i..o + 4 * i + 4].try_into().unwrap())) };
        unlike.retain(|(_, o)| words(&self.should, *o).iter().zip(words(is, *o)).any(|(a, b)| *a != b && (*a != 0 || b > 1 << 16)));
        static SAID: AtomicU32 = AtomicU32::new(0);
        if unlike.is_empty() || SAID.fetch_add(1, Relaxed) > 60 {
            return;
        }
        say!("a picture between (submission {sent}): {} rows of 16 bytes aren't what they should be", unlike.len());
        let floats = |b: &[u8]| b.as_chunks::<4>().0.iter().map(|x| format!("{:?}", f32::from_le_bytes(*x))).collect::<Vec<_>>().join(" ");
        for (at, o) in unlike.into_iter().take(12) {
            let m = self.marks.iter().find(|m| at >= m.at && at < m.at + m.bytes as u64);
            let b = self.ours.iter().find(|b| at >= b.1 && at < b.1 + b.2 as u64);
            say!("  {at:x} in {:x?}, made anew {:?}: should be {}, is {}", m.map(|m| (m.what, m.at, m.bytes)), b.map(|b| (b.0, b.1, b.2)), floats(&self.should[o..o + 16]), floats(&is[o..o + 16]));
        }
    }
}

/// Asks for all constants and buffers in the frame's own memory that two frames, one after the other, give their programs, with the main
/// view as it stands at their ends: `<own folder>/<name>-0.txt`, `-1.txt` (what, how long, where, where in the `.bin` beside it).
pub fn marks(name: &str) {
    *MARKED.lock().unwrap() = Some((name.into(), 4));
}
static MARKED: Mutex<Option<(String, u32)>> = Mutex::new(None);

fn write_marks(name: &str, l: impl Iterator<Item = (u32, u64, Vec<u8>)>) {
    let (mut text, mut bytes) = (String::new(), Vec::new());
    if let Some(v) = view() {
        text += &format!("view {:x} 0 0\n", v.len());
        bytes.extend_from_slice(&v);
    }
    for l in super::casts::known() {
        let b: Vec<u8> = l.numbers().iter().flat_map(|x| x.to_le_bytes()).collect();
        text += &format!("light {:x} 0 {:x}\n", b.len(), bytes.len());
        bytes.extend_from_slice(&b);
    }
    for (what, at, b) in l {
        text += &format!("{what:x} {:x} {at:x} {:x}\n", b.len(), bytes.len());
        bytes.extend_from_slice(&b);
    }
    let own = &places::get().own;
    let _ = std::fs::write(own.join(format!("{name}.txt")), text);
    let _ = std::fs::write(own.join(format!("{name}.bin")), bytes);
}
fn marked(l: &[Tape]) -> impl Iterator<Item = (u32, u64, Vec<u8>)> {
    let mut there = std::collections::HashSet::new();
    l.iter().flat_map(|t| t.marks.iter().copied()).filter(move |x| placement::in_rings(x.at + x.bytes as u64) && there.insert((x.what, x.at, x.bytes))).map(|x| {
        // SAFETY: the processor's side of the rings, still as it was for this frame.
        (x.what, x.at, unsafe { std::slice::from_raw_parts(x.at as *const u8, x.bytes.min(64 << 10) as usize) }.to_vec())
    })
}
fn write_asked_marks(l: &[Tape]) {
    let mut m = MARKED.lock().unwrap();
    let Some((name, left)) = m.as_mut() else { return };
    *left -= 1;
    core().keeping.store(*left > 0, Relaxed);
    if *left > 1 {
        return;
    }
    write_marks(&format!("{name}-{}", 1 - *left), marked(l));
    if *left == 0 {
        say!("what two frames give their programs in {name}");
        *m = None;
    }
}

/// Asks for one frame drawn again from where the camera is in the next: `<own folder>/<name>-ours.png` beside the game's own next frame
/// (`-game.png`) and the frame itself (`-first.png`), and what the programs were given in each (`-ours.txt`, `-game.txt`, `-first.txt`).
/// Where only the camera moves (the photo mode) the first two have to be the same. With `looks` also small pictures of what every pass
/// leaves in both (`frame::look`), in the folders `<name>-ours-looks` and `<name>-game-looks`.
pub fn again(name: &str, looks: bool) {
    *AGAIN.lock().unwrap() = Some(Again { name: name.into(), looks, left: 4, drawn: None, last: None });
}
struct Again {
    name: String,
    looks: bool,
    left: u32,
    drawn: Option<(Drawn, u32, Vec<gnm::trail::Look>)>,
    last: Option<Camera>,
}
static AGAIN: Mutex<Option<Again>> = Mutex::new(None);

/// A test looks at frames drawn again.
pub fn looks_back() -> bool {
    AGAIN.lock().unwrap().is_some()
}
/// A frame nothing is made of goes by, by the sender: what was noted of it goes.
pub fn passed_by() {
    // (Here as well as in `handed_over`: a frame whose end is left to the sender doesn't come by there. Until the evening of 2026-12-28 `AUTO` never woke again without an upscaler.)
    looks_for_room();
    if !on() {
        nothing_kept();
    }
    forgets();
}
/// What was noted of a frame that isn't kept.
fn forgets() {
    let number = super::frame::handed_over();
    super::casts::lights();
    poses::of_this(number.saturating_sub(1));
    marks::of_this(number, false);
}
/// A frame's lists, all of them, made into commands. `shown`: which of the two pictures for the display it was drawn to.
pub fn frame(lists: Vec<Tape>, shown: Option<u32>, plain: impl Fn(Vec<Tape>) -> Vec<Submission>) -> Vec<Submission> {
    let l = made(lists, shown, plain);
    forgets();
    l
}
fn made(lists: Vec<Tape>, shown: Option<u32>, plain: impl Fn(Vec<Tape>) -> Vec<Submission>) -> Vec<Submission> {
    let Some(shown) = shown else { return plain(lists) };
    close(super::frame::handed_over(), false);
    write_asked_marks(&lists);
    let mut a = AGAIN.lock().unwrap();
    let Some(t) = a.as_mut() else {
        drop(a);
        if on() {
            // (The one it is drawn to, whatever the engine has in its place by the time a picture between is made.)
            return kept(lists, Now::of(false), (shown, super::frame::picture(shown)), None, |l, _| plain(l));
        }
        return match parts() {
            Some(p) => p.commands(lists, plain),
            None => plain(lists),
        };
    };
    core().again.get_or_init(|| shaped);
    core().anew.get_or_init(|| skins);
    core().keeping.store(true, Relaxed);
    t.left -= 1;
    if t.looks {
        gnm::trail::LOOKING.store(t.left > 0, Relaxed);
    }
    let now = view().and_then(|v| Camera::of(&v));
    know_back(&lists, size());
    match t.left {
        1 => {
            let Some(before) = &t.last else {
                say!("the frame can't be drawn again: there is no camera");
                *a = None;
                core().keeping.store(false, Relaxed);
                return plain(lists);
            };
            write_marks(&format!("{}-first", t.name), marked(&lists));
            // (Those its own commands take: handed in again, they take them again, into the same place.)
            gnm::trail::take_looks();
            let (l, drawn) = build(lists, before, Now::of(false), None);
            let looks = gnm::trail::take_looks();
            super::frame::shoot(&format!("{}-first", t.name));
            super::frame::shoot_targets(&format!("{}-first", t.name), &[]);
            t.drawn = drawn.map(|mut d| {
                d.prepare();
                (d, shown, looks)
            });
            l
        }
        0 => {
            core().keeping.store(false, Relaxed);
            write_marks(&format!("{}-game", t.name), marked(&lists));
            if let (Some((mut d, first, ours_looks)), Some(now)) = (t.drawn.take(), now) {
                let theirs = marked(&lists).filter(|m| kind(m.0, m.2.len() as u32) == Some(Kind::Own)).find_map(|m| camera::blur(&m.2.as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b)).collect::<Vec<_>>()));
                let pace = d.blur().zip(theirs).map_or(1.0, |(a, b)| (b / a) as f64);
                let p = Picture { from: now, before: d.camera.clone(), pace, parts: [0.0; 2], goes: 0.0, hero: None, ms: 16.7 };
                let ours: Vec<_> = d.blocks(&p).into_iter().map(|(k, at, v)| (k as u32, at, v.iter().flat_map(|x| x.to_le_bytes()).collect())).collect();
                write_marks(&format!("{}-ours", t.name), ours.into_iter());
                match draw_again(&mut d, first, &p, &t.name) {
                    Ok(n) if t.looks => save_looks(&format!("{}-ours-looks", t.name), ours_looks, n),
                    Ok(_) => {}
                    Err(e) => say!("the frame can't be drawn again: {e}"),
                }
                d.done();
            }
            super::frame::shoot(&format!("{}-game", t.name));
            super::frame::shoot_targets(&format!("{}-game", t.name), &[]);
            say!("a frame drawn again: {}", t.name);
            let (name, asked) = (t.name.clone(), t.looks);
            *a = None;
            gnm::trail::take_looks();
            let l = plain(lists);
            if !asked {
                return l;
            }
            let (looks, n) = (gnm::trail::take_looks(), core().submit(l, &[], None));
            save_looks(&format!("{name}-game-looks"), looks, n);
            vec![]
        }
        _ => {
            t.last = now;
            plain(lists)
        }
    }
}
fn save_looks(name: &str, l: Vec<gnm::trail::Look>, submission: u64) {
    super::frame::save_targets(name, l.into_iter().map(|x| (x.what, x.buffer, x.size.0, x.size.1, x.depth)).collect(), submission);
}
/// The test's frame drawn again, in front of the next: what that one looks back at is put back behind it.
fn draw_again(d: &mut Drawn, shown: u32, p: &Picture, name: &str) -> Result<u64, String> {
    let old = d.camera.clone();
    say!("{} things that moved in {} maps of shadows, {} places in {} blocks draw them there", d.went.len(), d.lights.len(), d.casting.values().map(Vec::len).sum::<usize>(), d.casting.len());
    say!("a frame of {} blocks, {} lamps, {} pieces, {} copies of pictures drawn over; the camera moves by {:.3?}, its motion blurred {:.3} times as strongly", d.blocks.len(), d.lamps.n, d.kept.iter().flat_map(|k| &k.0).map(|k| k.again.len()).sum::<usize>(), d.apart, Follow::new(&old, &p.from, None, d.size).moved(), p.pace);
    let mut l = vec![aside(false)?];
    l.extend(d.again(p)?);
    let taken = super::frame::take_shown(shown, &mut l);
    let targets = super::frame::take_targets(&mut l, &[]);
    l.push(aside(true)?);
    let n = core().submit(l, &[], None);
    let (b, w, h) = taken?;
    super::frame::save(b, w, h, n, vec![format!("{name}-ours")]);
    super::frame::save_targets(&format!("{name}-ours"), targets, n);
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::{is_cut, room, shaped_like, wider};

    #[test]
    fn only_what_there_is_room_for() {
        let none = f64::MAX;
        // A processor that is slow for this game, or a fight: 11 ms of the game's, some 4 of the card's, a little less for a picture.
        assert_eq!(room(0, 11.0, (4.0, 3.0), none), 1);
        // The card is what holds the game up: none.
        assert_eq!(room(1, 11.0, (13.0, 8.0), none), 0);
        // A quick card: more, as long as the game's own frames come sixty times a second.
        assert_eq!([6.0, 8.0, 12.0, 16.0].map(|own| room(0, own, (1.0, 1.0), none)), [2, 2, 2, 0]);
        // Under a limit, or the display's rate: one the game fills by itself, or nearly, has none.
        assert_eq!([60.0, 120.0, 144.0, 165.0].map(|l| room(0, 11.0, (4.0, 3.0), l)), [0, 0, 1, 1]);
        assert_eq!(room(0, 8.0, (4.0, 3.0), 120.0), 0);
        // What there is stays where it wouldn't come.
        assert_eq!([0, 1].map(|now| room(now, 10.0, (6.0, 5.5), none)), [0, 1]);
        // This PC in a street, at 2560x1440 and at 1280x720 (`bc4`, `bc5`): one brings little there.
        assert_eq!([(3.35, (3.2, 3.5)), (3.4, (1.9, 2.3))].map(|(own, work)| room(0, own, work, none)), [0, 0]);
    }
    #[test]
    fn a_wider_view_while_it_turns() {
        assert!((wider(0.0, 0.0) - 0.3).abs() < 1e-9 && wider(5.0, 3.0) > 5.0);
        assert_eq!(wider(0.0, 90.0), wider(0.0, 40.0));
    }
    #[test]
    fn a_fast_camera_isnt_cut() {
        assert!(!is_cut((200.0, 15.0), None) && is_cut((310.0, 0.0), None) && is_cut((0.0, 21.0), None));
        assert!(!is_cut((600.0, 45.0), Some((290.0, 19.0))) && is_cut((4000.0, 5.0), Some((300.0, 3.0))) && is_cut((50.0, 90.0), Some((50.0, 10.0))));
    }
    #[test]
    fn what_has_the_pictures_shape() {
        let is = |w, h| shaped_like((1920, 1080), w, h);
        assert!(is(1920, 1080) && is(960, 540) && is(120, 67) && is(60, 33) && is(30, 16) && is(48, 27));
        assert!(!is(1024, 1024) && !is(768, 768) && !is(2048, 2048) && !is(3840, 2160) && !is(512, 256));
    }
}
