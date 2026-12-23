//! A frame drawn once more from another camera: the steps kept from the first time (`gnm::Kept`) are handed in again; in front of them
//! what the programs are given is made anew for that camera (`camera`).
//!
//! What a frame has in the renderer's rings is that frame's alone until the one after the next begins, on the processor's side and on the
//! card's: made anew there, nothing has to be put back. Lamps lie in tables the card works on itself: a small program of ours moves them.
//! Pictures that are drawn once a frame, read, and drawn over in the same frame (the sun's shadow map, over which the rain's is drawn) are
//! kept as they were when they were read.

use super::calls::rd;
use super::camera::{self, Camera, Follow, Kind, VIEW, kind};
use super::{core, placement};
use crate::{places, say};
use gnm::Kept;
use gnm::gpu::{Access, Buffer, Image, Region, Submission};
use gnm::tape::{Mark, Tape};
use gnm::textures::Texture;
use std::collections::HashMap;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::{Arc, Mutex};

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
fn size() -> (u32, u32) {
    // SAFETY: two numbers of the engine's.
    unsafe { rd(host::at(SIZE)) }
}
/// Whether something has the picture's shape: it is the picture, or a smaller one of it.
fn shaped(w: u32, h: u32) -> bool {
    let (a, b) = size();
    w <= a && (w as i64 * b as i64 - h as i64 * a as i64).unsigned_abs() * 2 <= 3 * a.max(b) as u64
}

/// A frame that can be drawn again.
pub struct Drawn {
    kept: Kept,
    pub camera: Camera,
    /// The picture's before it.
    pub before: Camera,
    size: (u32, u32),
    /// What its programs are given that follows the camera: what it is, where, how many numbers.
    blocks: Vec<(Kind, u64, usize)>,
    lamps: Lamps,
    /// The camera the lamps are for now.
    lit: Camera,
    apart: Vec<Apart>,
}
/// The frame's lamps: the two tables, and how many there are.
#[derive(Clone, Copy, Default)]
struct Lamps {
    tables: [u64; 2],
    n: u32,
}
/// A picture drawn once, read, and drawn over later in the frame: as it was when it was read, and room for what it is now.
struct Apart {
    picture: Arc<Texture>,
    was: Arc<Image>,
    is: Arc<Image>,
}

/// The engine's object of lamps.
const LAMPS: u32 = 0xe17f90;
fn lamps() -> Lamps {
    // SAFETY: the engine's object: the frame's tables, how many there are, at most how many.
    unsafe {
        let o = host::at(LAMPS);
        let (n, most) = (rd::<i32>(o + 0x154), rd::<i32>(o + 0x158));
        Lamps { tables: [rd(o + 0x330), rd(o + 0x338)], n: n.clamp(0, most.max(0)) as u32 }
    }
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
    let new = g.image(&i.desc).inspect_err(|e| say!("no room to keep a picture: {e}")).ok()?;
    let mut c = g.commands().ok()?;
    c.image(&new, Access::Nothing, Access::CopyTo);
    c.barriers();
    core().submit(vec![c.finish()], &[], None);
    Some(Arc::new(new))
}

/// Pictures drawn once a frame that a later pass of the same frame draws over, though what depends on the camera has read them in between:
/// a copy goes in front of that pass's list.
fn keep_apart(lists: &mut Vec<Tape>) -> Vec<Apart> {
    let mut apart: Vec<Apart> = vec![];
    let mut once: Vec<(Arc<Texture>, bool)> = vec![];
    let mut out = Vec::with_capacity(lists.len());
    for t in lists.drain(..) {
        let mut over = vec![];
        for (again, to) in t.drawn() {
            if again {
                once.iter_mut().for_each(|x| x.1 = true);
                continue;
            }
            for x in to {
                match once.iter().find(|y| Arc::ptr_eq(&y.0, x)) {
                    Some((_, true)) if !over.iter().any(|y| Arc::ptr_eq(y, x)) => over.push(x.clone()),
                    Some(_) => {}
                    None => once.push((x.clone(), false)),
                }
            }
        }
        for x in over {
            if apart.iter().any(|a| Arc::ptr_eq(&a.picture, &x)) {
                continue;
            }
            if let (Some(was), Some(is)) = (like(&x.image), like(&x.image)) {
                let (from, to) = (x.image.clone(), was.clone());
                out.push(core().list(move |c| {
                    c.buffers(Access::All, Access::CopyFrom);
                    c.buffers(Access::All, Access::CopyTo);
                    c.barriers();
                    copy(c, &from, &to);
                    c.buffers(Access::CopyTo, Access::All);
                }));
                apart.push(Apart { picture: x, was, is });
            }
        }
        out.push(t);
    }
    *lists = out;
    apart
}

/// Makes a frame's lists into commands, and keeps them to be drawn again.
fn build(mut lists: Vec<Tape>, before: &Camera) -> (Vec<Submission>, Option<Drawn>) {
    let c = core();
    let camera = view().and_then(|v| Camera::of(&v));
    let apart = keep_apart(&mut lists);
    let marks: Vec<Mark> = lists.iter().flat_map(|t| t.marks.iter().copied()).collect();
    // SAFETY: the processor's side of the frame's half of the rings.
    let read = |at: u64, n: usize| unsafe { std::slice::from_raw_parts(at as *const f32, n) };
    let mut f = gnm::tape::Frame::default();
    f.kept = true;
    lists.into_iter().for_each(|t| f.add(c, t));
    let (l, kept) = c.build_kept(c.uploads(), f, None);
    let (Some(kept), Some(camera)) = (kept, camera) else { return (l, None) };
    // (Bound again and again: each place once.)
    let mut blocks: HashMap<u64, (Kind, usize)> = HashMap::new();
    for m in &marks {
        if let Some(k) = kind(m.what, m.bytes)
            && placement::in_rings(m.at + m.bytes as u64)
        {
            let n = m.bytes as usize / 4;
            blocks.entry(m.at).and_modify(|b| b.1 = b.1.max(n)).or_insert((k, n));
        }
    }
    // Corners less the camera's place: those drawn with its matrix, bound right before them.
    for (i, m) in marks.iter().enumerate().filter(|(_, m)| m.what == camera::CORNERS && placement::in_rings(m.at + m.bytes as u64)) {
        let with = marks[..i].iter().rev().take(4).find(|c| c.what & !0xffff == camera::CONSTANTS | 2 << 24 | 12 << 16 && c.bytes == 0x40);
        if with.is_some_and(|c| camera.draws_with(read(c.at, 16))) {
            blocks.insert(m.at, (Kind::Corners, m.bytes as usize / 4));
        }
    }
    let mut blocks: Vec<(Kind, u64, usize)> = blocks.into_iter().map(|(at, (k, n))| (k, at, n)).collect();
    blocks.sort_unstable_by_key(|b| b.1);
    (l, Some(Drawn { kept, lit: camera.clone(), camera, before: before.clone(), size: size(), blocks, lamps: lamps(), apart }))
}

impl Drawn {
    /// Its blocks made anew for a camera: each with its place. `before`: the camera of the picture before that one.
    fn blocks(&self, to: &Camera, before: &Camera, pace: f64) -> Vec<(Kind, u64, Vec<f32>)> {
        let mut f = Follow::new(&self.camera, to, Some((&self.before, before)), self.size);
        f.pace = pace;
        // SAFETY: the processor's side of the frame's half of the rings.
        let read = |at: u64, n: usize| unsafe { std::slice::from_raw_parts(at as *const f32, n) };
        let things: Vec<_> = self.blocks.iter().filter(|b| b.0 == Kind::Thing).filter_map(|b| camera::stands(read(b.1, b.2))).collect();
        let anew = |&(k, at, n): &(Kind, u64, usize)| {
            let mut v = read(at, n).to_vec();
            let did = f.block(k, &mut v) | (k == Kind::Own && n == 0x30 && f.halo(&mut v, &things));
            did.then_some((k, at, v))
        };
        self.blocks.iter().filter_map(anew).collect()
    }
    /// How strongly its motion is blurred: for a sixtieth of a second, of the time since the frame before.
    fn blur(&self) -> Option<f32> {
        // SAFETY: as above.
        let read = |at: u64, n: usize| unsafe { std::slice::from_raw_parts(at as *const f32, n) };
        self.blocks.iter().filter(|b| b.0 == Kind::Own).find_map(|b| camera::blur(read(b.1, b.2)))
    }
    /// The commands that draw it once more, from this camera. `before`: that of the picture before this one. `pace`: the time from the
    /// picture before to the frame's own, over that to this one.
    pub fn again(&mut self, to: &Camera, before: &Camera, pace: f64) -> Result<Vec<Submission>, String> {
        let core = core();
        let g = core.g;
        let blocks = self.blocks(to, before, pace);
        let from_lamps = Follow::new(&self.lit, to, None, self.size);
        let size = blocks.iter().map(|b| b.2.len() as u64 * 4).sum::<u64>() + 256;
        let staging = g.staging_buffer(size)?;
        let mut c = g.commands()?;
        c.buffers(Access::All, Access::All);
        c.barriers();
        // What was drawn over, as it was.
        for a in &self.apart {
            copy(&mut c, &a.picture.image, &a.is);
        }
        c.buffers(Access::CopyTo, Access::All);
        c.barriers();
        for a in &self.apart {
            copy(&mut c, &a.was, &a.picture.image);
        }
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
        self.lit = to.clone();
        let mut out = vec![c.finish()];
        for (k, (s, gap)) in self.kept.again.iter().enumerate() {
            if *gap && k > 0 {
                // (What was left out may have ended in the wait this goes on from.)
                let mut c = g.commands()?;
                c.buffers(Access::All, Access::All);
                out.push(c.finish());
            }
            out.push(s.clone());
        }
        let mut c = g.commands()?;
        c.buffers(Access::All, Access::All);
        c.barriers();
        for a in &self.apart {
            copy(&mut c, &a.is, &a.picture.image);
        }
        c.buffers(Access::CopyTo, Access::All);
        out.push(c.finish());
        Ok(out)
    }
    /// Its lists aren't needed any more.
    pub fn done(self) {
        core().give_back(self.kept.lists);
    }
}

// --- Tests ------------------------------------------------------------------------------------------------------------------------------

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
/// What looks back at the frame before: the smoothing over two frames (picture, motion), the ambient occlusion.
const LOOKED_BACK_AT: [u64; 3] = [0x30_9365_0000, 0x30_93e4_8000, 0x30_94d2_0000];

/// A frame's lists, all of them, made into commands. `shown`: which of the two pictures for the display it was drawn to.
pub fn frame(lists: Vec<Tape>, shown: Option<u32>, plain: impl Fn(Vec<Tape>) -> Vec<Submission>) -> Vec<Submission> {
    let Some(shown) = shown else { return plain(lists) };
    write_asked_marks(&lists);
    let mut a = AGAIN.lock().unwrap();
    let Some(t) = a.as_mut() else { return plain(lists) };
    core().again.get_or_init(|| shaped);
    core().keeping.store(true, Relaxed);
    t.left -= 1;
    if t.looks {
        gnm::trail::LOOKING.store(t.left > 0, Relaxed);
    }
    let now = view().and_then(|v| Camera::of(&v));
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
            let (l, drawn) = build(lists, before);
            let looks = gnm::trail::take_looks();
            super::frame::shoot(&format!("{}-first", t.name));
            super::frame::shoot_targets(&format!("{}-first", t.name), &[]);
            t.drawn = drawn.map(|d| (d, shown, looks));
            l
        }
        0 => {
            core().keeping.store(false, Relaxed);
            write_marks(&format!("{}-game", t.name), marked(&lists));
            if let (Some((mut d, first, ours_looks)), Some(now)) = (t.drawn.take(), now) {
                let theirs = marked(&lists).filter(|m| kind(m.0, m.2.len() as u32) == Some(Kind::Own)).find_map(|m| camera::blur(&m.2.as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b)).collect::<Vec<_>>()));
                let pace = d.blur().zip(theirs).map_or(1.0, |(a, b)| (b / a) as f64);
                let ours: Vec<_> = d.blocks(&now, &d.camera, pace).into_iter().map(|(k, at, v)| (k as u32, at, v.iter().flat_map(|x| x.to_le_bytes()).collect())).collect();
                write_marks(&format!("{}-ours", t.name), ours.into_iter());
                match draw_again(&mut d, first, &now, pace, &t.name) {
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
fn draw_again(d: &mut Drawn, shown: u32, now: &Camera, pace: f64, name: &str) -> Result<u64, String> {
    let g = core().g;
    let old = d.camera.clone();
    say!("a frame of {} blocks, {} lamps, {} pieces, {} pictures kept apart; the camera moves by {:.3?}, its motion blurred {pace:.3} times as strongly", d.blocks.len(), d.lamps.n, d.kept.again.len(), d.apart.len(), Follow::new(&old, now, None, d.size).moved());
    let back: Vec<(Arc<Texture>, Arc<Image>)> = super::pictures::targets().into_iter().filter(|t| LOOKED_BACK_AT.contains(&t.0)).filter_map(|t| Some((t.1.clone(), like(&t.1.image)?))).collect();
    let mut l = vec![];
    let mut c = g.commands()?;
    c.buffers(Access::All, Access::All);
    c.barriers();
    back.iter().for_each(|(t, i)| copy(&mut c, &t.image, i));
    c.buffers(Access::CopyTo, Access::All);
    l.push(c.finish());
    l.extend(d.again(now, &old, pace)?);
    let taken = super::frame::take_shown(shown, &mut l);
    let targets = super::frame::take_targets(&mut l, &[]);
    let mut c = g.commands()?;
    c.buffers(Access::All, Access::All);
    c.barriers();
    back.iter().for_each(|(t, i)| copy(&mut c, i, &t.image));
    c.buffers(Access::CopyTo, Access::All);
    l.push(c.finish());
    let n = core().submit(l, &[], None);
    let (b, w, h) = taken?;
    super::frame::save(b, w, h, n, vec![format!("{name}-ours")]);
    super::frame::save_targets(&format!("{name}-ours"), targets, n);
    Ok(n)
}
