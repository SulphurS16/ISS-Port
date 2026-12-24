//! What the port itself writes into the game's picture, with the game's own letters.
//!
//! The engine keeps its fonts (seven kinds, by the number they carry at +0x20) ready to write with at once: a writer for each at 0xe88310, 0x10570 bytes, with
//! the font at +0, the one with the buttons' signs at +8. A font has a table of letters at +0x38 (0x20 bytes each, in the order of their numbers): where one
//! lies on the font's picture, how large it is, where it stands on the line and how far on the next one stands. What is written is four corners for a letter
//! (0x1c bytes each), drawn with one program of the engine's for everything: a corner's last word says which of the picture's four channels has the letter
//! (`+0x10` of the letter); none of them: a sign with colours of its own; all four: no picture at all, just the corner's colour. So boxes, letters and signs are
//! written alike, and everything goes where the engine writes its own subtitles: after its menus (0x1cec70), on the same picture, in the same list, so that
//! pictures between frames have it too.
//!
//! Places are the menus': 1080 to the screen's height, from its middle, up is up.
//! (After the owner's First Light port, `crates/ifl/src/paper.rs`: the same engine one game later.)

use host::{for_game, ours, theirs};
use pages::{Draw, Letters, Rect, Style};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

mod at {
    pub const WRITERS: u32 = 0xe88310;
    pub const WRITER: usize = 0x10570;
    /// The letters' material, with the slots of its two pictures; a white picture (+0x18).
    pub const MATERIAL: u32 = 0x7d4bf50;
    pub const PICTURES: [usize; 2] = [0x118, 0x119];
    pub const WHITE: u32 = 0x7d4c350;
    /// Memory for what the processor writes and the card reads.
    pub const MEMORY: u32 = 0xe0ca70;
    /// Of a font.
    pub const SCALE: usize = 0x30;
    pub const LINE: usize = 0x34;
    pub const EDGE: usize = 0x36;
    pub const LETTERS: usize = 0x38;
    pub const COUNT: usize = 0x40;
    pub const PICTURE: usize = 0x48;
    pub const ONE_BY_SIZE: usize = 0x50;
}
fn get<T: Copy>(at: usize) -> T {
    // SAFETY: a field of an object of the engine's, or a word of its data.
    unsafe { (at as *const T).read_unaligned() }
}

// (`begin` and `end`: the state for writing over the picture, and back again; `screen`: from the menus' places to the screen.)
theirs! {
    take_memory: 0x59d10, fn(usize, usize, usize, usize, u32) -> usize;
    begin: 0x1ced00, fn(usize);
    end: 0x1cef90, fn(usize);
    programs: 0x447fa0, fn(usize, usize);
    state: 0x448080, fn(usize, usize, usize);
    picture: 0x446620, fn(usize, u32, u32, usize);
    screen: 0x560460, fn(*mut [[f32; 4]; 4], u32) -> usize;
    write: 0x1d0100, fn(usize, *const Batch, *const usize, *const [[f32; 4]; 4], usize);
}

/// A corner of a letter, as the engine's program reads it.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
struct Corner {
    at: [f32; 3],
    on: [f32; 2],
    colour: u32,
    channels: u32,
}
const _: () = assert!(size_of::<Corner>() == 0x1c);
/// Corners written with one font, as the engine keeps them (0x1cf3c0 fills one).
#[repr(C, align(16))]
struct Batch {
    matrix: [[f32; 4]; 4],
    edge: [f32; 4],
    edge_wide: f32,
    edge_on: u32,
    _a: [u32; 2],
    seen: [f32; 4],
    /// (No part of it fades: 1, 0.0001, -0.0001, 1, 0.)
    fade: [f32; 5],
    strength: f32,
    size: [f32; 2],
    first: u16,
    count: u16,
    _b: u32,
    wipe: usize,
    wipe_on: [f32; 4],
}
const _: () = assert!(size_of::<Batch>() == 0xb0 && std::mem::offset_of!(Batch, first) == 0x90 && std::mem::offset_of!(Batch, strength) == 0x84);

/// How many letters and boxes a frame has room for; frames take three places in turn.
const MOST: usize = 4096;
const TURNS: usize = 3;
/// The letters' part of a line, and how far down in it they stand (the engine's own numbers for Latin letters, 0xa80fd0); signs take all of it.
const LETTER: f32 = 0.8;
const DOWN: f32 = 0.15;
/// Signs: a font of their own.
const SIGNS: std::ops::Range<u32> = 0xf080..0xf900;

/// A font of the engine's.
#[derive(Clone, Copy, PartialEq)]
struct Font(usize);
#[repr(C)]
#[derive(Clone, Copy)]
struct Letter {
    code: u16,
    from: [u16; 2],
    size: [u16; 2],
    beside: i16,
    below: i16,
    next: u16,
    channels: u32,
    _a: u32,
    /// Closer to or farther from some letters behind it: where the pairs stand (the other's number, how much), and how many.
    pairs: usize,
}
const _: () = assert!(size_of::<Letter>() == 0x20);
impl Font {
    /// The font of a kind, or the one of its signs. (The first kind stands in for one that isn't there, as in the engine.)
    fn of(kind: u32, signs: bool) -> Option<Font> {
        let one = |k: u32| get::<usize>(host::at(at::WRITERS) + k as usize * at::WRITER + signs as usize * 8);
        [kind.min(6), 0].into_iter().map(one).find(|f| *f != 0).map(Font)
    }
    fn letter(self, code: u32) -> Option<Letter> {
        let (l, n): (usize, i32) = (get(self.0 + at::LETTERS), get(self.0 + at::COUNT));
        // SAFETY: the font's own table.
        let l = unsafe { std::slice::from_raw_parts(l as *const Letter, n.max(0) as usize) };
        let find = |c: u32| l.binary_search_by_key(&c, |x| x.code as u32).ok().map(|i| l[i]);
        find(if code == 0xa0 { 0x20 } else { code }).or_else(|| find('?' as u32))
    }
    /// How far on the letter behind stands, for a size of 1.
    fn on(self, l: &Letter, next: u32) -> f32 {
        let mut n = l.next as f32;
        if l.pairs != 0 {
            let (p, count): (usize, i32) = (get(l.pairs), get(l.pairs + 8));
            // SAFETY: the letter's own pairs.
            let p = unsafe { std::slice::from_raw_parts(p as *const [i16; 2], count.max(0) as usize) };
            n += p.iter().find(|x| x[0] as u16 as u32 == next).map_or(0.0, |x| x[1] as f32);
        }
        n * get::<f32>(self.0 + at::SCALE)
    }
}
/// The engine's letters, for whoever lays something out.
pub struct Theirs;
impl Letters for Theirs {
    fn width(&self, style: Style, text: &str) -> f32 {
        run(style, text).map(|x| x.2).sum()
    }
    fn line(&self, style: Style) -> f32 {
        Font::of(style.font, false).map_or(style.size, |f| get::<f32>(f.0 + at::SCALE) * get::<u16>(f.0 + at::LINE) as f32 * style.size)
    }
}
/// A text's letters: the font, the letter, and how far on the next one stands.
fn run(style: Style, text: &str) -> impl Iterator<Item = (Font, Letter, f32)> + '_ {
    let mut l = text.chars().peekable();
    std::iter::from_fn(move || {
        loop {
            let c = l.next()? as u32;
            let signs = SIGNS.contains(&c);
            let Some((f, x)) = Font::of(style.font, signs).and_then(|f| f.letter(c).map(|x| (f, x))) else { continue };
            let next = l.peek().map_or(0, |c| *c as u32);
            let on = f.on(&x, if SIGNS.contains(&next) == signs { next } else { 0 });
            return Some((f, x, on * style.size * if signs { 1.0 } else { LETTER }));
        }
    })
}

/// Four corners cut to a rectangle: none if nothing is left of them. (Only what stands upright is cut; anything else is drawn where its middle can be seen.)
fn cut(mut c: [Corner; 4], clip: &Rect) -> Option<[Corner; 4]> {
    // (Left top, left bottom, right bottom, right top.)
    let upright = c[0].at[0] == c[1].at[0] && c[2].at[0] == c[3].at[0] && c[0].at[1] == c[3].at[1] && c[1].at[1] == c[2].at[1];
    if !upright {
        let middle = [0, 1].map(|k| c.iter().map(|x| x.at[k]).sum::<f32>() * 0.25);
        return clip.has(middle).then_some(c);
    }
    let (l, b, r, t) = (c[1].at[0], c[1].at[1], c[3].at[0], c[3].at[1]);
    let i = Rect::new(l, b, r, t).and(clip);
    if i.is_empty() || r <= l || t <= b {
        return None;
    }
    let (on, to) = (c[1].on, c[3].on);
    for x in &mut c {
        let p = [x.at[0].clamp(i.left, i.right), x.at[1].clamp(i.bottom, i.top)];
        x.at = [p[0], p[1], 0.0];
        x.on = [on[0] + (to[0] - on[0]) * (p[0] - l) / (r - l), on[1] + (to[1] - on[1]) * (p[1] - b) / (t - b)];
    }
    Some(c)
}
fn packed(c: [f32; 4]) -> u32 {
    u32::from_le_bytes(c.map(|v| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8))
}
/// What `list` draws, by which font each piece needs (none: any).
fn corners(list: &[Draw]) -> Vec<(Option<u32>, [Corner; 4])> {
    let mut out = Vec::new();
    for d in list {
        match d {
            Draw::Box { at: r, colour, clip } => {
                let one = |x, y| Corner { at: [x, y, 0.0], on: [0.0; 2], colour: packed(*colour), channels: !0 };
                out.extend(cut([one(r.left, r.top), one(r.left, r.bottom), one(r.right, r.bottom), one(r.right, r.top)], clip).map(|c| (None, c)));
            }
            Draw::Shape { corners, colour, clip } => {
                let l = corners.map(|[x, y]| Corner { at: [x, y, 0.0], on: [0.0; 2], colour: packed(*colour), channels: !0 });
                out.extend(cut(l, clip).map(|c| (None, c)));
            }
            Draw::Text { x, y, style, colour, text, clip } => {
                let line = Theirs.line(*style);
                let (mut x, top, colour) = (*x, y + line * 0.5, packed(*colour));
                for (f, l, on) in run(*style, text) {
                    let signs = SIGNS.contains(&(l.code as u32));
                    let size = style.size * if signs { 1.0 } else { LETTER } * get::<f32>(f.0 + at::SCALE);
                    let edge = get::<u16>(f.0 + at::EDGE);
                    let half = (edge / 2) as f32;
                    let down = if signs { 0.0 } else { (get::<u16>(f.0 + at::LINE) as f32 * DOWN).trunc() };
                    let [w, h] = l.size.map(|n| (n + edge) as f32);
                    let (left, up) = (x + (l.beside as f32 - half) * size, top - (down - half + l.below as f32) * size);
                    let by: [f32; 2] = get(f.0 + at::ONE_BY_SIZE);
                    let (u, v) = (l.from[0] as f32 - half, l.from[1] as f32 - half);
                    let one = |x, y, u: f32, v: f32| Corner { at: [x, y, 0.0], on: [u * by[0], 1.0 - v * by[1]], colour, channels: l.channels };
                    let c = [one(left, up, u, v), one(left, up - h * size, u, v + h), one(left + w * size, up - h * size, u + w, v + h), one(left + w * size, up, u + w, v)];
                    out.extend(cut(c, clip).map(|c| (Some(style.font), c)));
                    x += on;
                }
            }
        }
    }
    out
}

/// Whoever has something to write in this frame.
type Writer = fn() -> Vec<Draw>;
static WRITERS: [Writer; 2] = [crate::pages::draw, trial];
/// A trial for tests: a few lines in each of the fonts (`letters on`).
pub static TRIAL: AtomicU32 = AtomicU32::new(0);
fn trial() -> Vec<Draw> {
    if TRIAL.load(Relaxed) == 0 {
        return Vec::new();
    }
    // (How wide words of the game's own pages are at a size of 1: from that and a picture come the sizes it writes them with.)
    static SAID: std::sync::Once = std::sync::Once::new();
    SAID.call_once(|| {
        for (font, text) in [(0, "Aim Sensitivity"), (0, "TV Speakers"), (1, "SOUND & VOLUME"), (1, "OPTIONS"), (0, "Back")] {
            let style = Style { font, size: 1.0 };
            crate::say!("{text} in font {font}: {:.4} wide, a line {:.4}", Theirs.width(style, text), Theirs.line(style));
        }
    });
    let all = Rect::new(-960.0, -540.0, 960.0, 540.0);
    let mut l = vec![Draw::Box { at: Rect::new(-900.0, -480.0, 900.0, 480.0), colour: [0.05, 0.05, 0.05, 0.9], clip: all }];
    let mut y = 440.0;
    for font in 0..7 {
        for size in [24.0, 32.0, 48.0] {
            let style = Style { font, size };
            let text = format!("{font}/{size}: Frame rate limit 165 - ÀÉÊÇÑÕÜ ß ¿¡ \u{f080}\u{f081}\u{f082}\u{f083}\u{f084}\u{f085}\u{f086}\u{f087}\u{f088}");
            y -= Theirs.line(style) * 0.5;
            l.push(Draw::Text { x: -880.0, y, style, colour: [1.0; 4], text, clip: all });
            y -= Theirs.line(style) * 0.5 + 2.0;
        }
    }
    // Every sign there is, by its number.
    if let Some(f) = Font::of(0, true) {
        let (list, n): (usize, i32) = (get(f.0 + at::LETTERS), get(f.0 + at::COUNT));
        for i in 0..n.max(0) as usize {
            // SAFETY: the font's own table.
            let code = unsafe { (*(list as *const Letter).add(i)).code } as u32;
            let (x, y) = (180.0 + (i / 26) as f32 * 180.0, 440.0 - (i % 26) as f32 * 34.0);
            let style = Style { font: 0, size: 30.0 };
            l.push(Draw::Text { x, y, style, colour: [1.0; 4], text: format!("{code:x} {}", char::from_u32(code).unwrap_or(' ')), clip: all });
        }
    }
    l.push(Draw::Shape { corners: [[800.0, -400.0], [860.0, -430.0], [860.0, -430.0], [800.0, -460.0]], colour: [1.0, 0.7, 0.1, 1.0], clip: all });
    l
}

struct Room {
    /// The memory for the corners, and whose turn it is.
    at: usize,
    turn: usize,
}
static ROOM: Mutex<Room> = Mutex::new(Room { at: 0, turn: 0 });

/// Writes everything of this frame, into the engine's own list.
fn write(context: usize) {
    let list: Vec<Draw> = WRITERS.iter().flat_map(|w| w()).collect();
    let material: usize = get(host::at(at::MATERIAL));
    if list.is_empty() || material == 0 || Font::of(0, false).is_none() {
        return;
    }
    let mut l = corners(&list);
    if l.len() > MOST {
        crate::say!("too much to write in one frame: {} of {MOST}", l.len());
        l.truncate(MOST);
    }
    let mut room = ROOM.lock().unwrap();
    if room.at == 0 {
        room.at = theirs::take_memory()(host::at(at::MEMORY), TURNS * MOST * 4 * size_of::<Corner>(), 0, 0x10, 0x5e);
    }
    if room.at == 0 {
        return;
    }
    room.turn = (room.turn + 1) % TURNS;
    let base = room.at + room.turn * MOST * 4 * size_of::<Corner>();
    for (i, (_, c)) in l.iter().enumerate() {
        // SAFETY: room for as many, taken above; what the card still reads of earlier frames lies in the other turns.
        unsafe { ((base + i * size_of::<[Corner; 4]>()) as *mut [Corner; 4]).write_unaligned(*c) };
    }
    // One after another by font, in the order they came (a box goes with whatever comes before it).
    let mut parts: Vec<(u32, usize, usize)> = Vec::new();
    for (i, (font, _)) in l.iter().enumerate() {
        match (parts.last_mut(), font) {
            (Some(p), None) => p.2 = i + 1,
            (Some(p), Some(f)) if p.0 == *f => p.2 = i + 1,
            (_, f) => parts.push((f.unwrap_or(0), i, i + 1)),
        }
    }
    let mut screen = [[0.0f32; 4]; 4];
    // (0x22: the menus and the HUD on the screen.)
    theirs::screen()(&mut screen, 0x22);
    theirs::begin()(context);
    theirs::programs()(material, context);
    theirs::state()(material, context, 0);
    for (font, from, to) in parts {
        for (k, slot) in at::PICTURES.into_iter().enumerate() {
            let slot: i8 = get(material + slot);
            if let Some(f) = Font::of(font, k == 1).filter(|_| slot != -1) {
                theirs::picture()(context, 3, slot as u32, get(f.0 + at::PICTURE));
            }
        }
        let batch = Batch {
            matrix: std::array::from_fn(|i| std::array::from_fn(|k| (i == k) as u32 as f32)),
            edge: [0.0; 4],
            edge_wide: 0.0,
            edge_on: 0,
            _a: [0; 2],
            seen: [-1.0, -1.0, 1.0, 1.0],
            fade: [1.0, 0.0001, -0.0001, 1.0, 0.0],
            strength: 1.0,
            size: [1.0, -1.0],
            first: (from * 4) as u16,
            count: ((to - from) * 4) as u16,
            _b: 0,
            wipe: get::<usize>(host::at(at::WHITE)) + 0x18,
            wipe_on: [1.0, 1.0, 0.0, 0.0],
        };
        theirs::write()(material, &batch, &base, &screen, context);
    }
    theirs::end()(context);
}
for_game! {
    /// The engine writes its letters of this frame, over everything else.
    fn letters(writers: usize, context: usize) {
        own::letters()(writers, context);
        write(context);
    }
}
ours! {
    letters(also): 0x1cec70, fn(usize, usize), letters;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn letter(left: f32, bottom: f32, right: f32, top: f32) -> [Corner; 4] {
        let one = |x, y, u, v| Corner { at: [x, y, 0.0], on: [u, v], colour: 1, channels: 2 };
        [one(left, top, 0.0, 1.0), one(left, bottom, 0.0, 0.0), one(right, bottom, 1.0, 0.0), one(right, top, 1.0, 1.0)]
    }
    #[test]
    fn letters_are_cut_at_the_edge() {
        let r = Rect::new(0.0, 0.0, 100.0, 100.0);
        // Whole ones stay as they are.
        assert_eq!(cut(letter(10.0, 10.0, 30.0, 30.0), &r), Some(letter(10.0, 10.0, 30.0, 30.0)));
        // Half of one: half its picture.
        let c = cut(letter(-10.0, 10.0, 10.0, 30.0), &r).unwrap();
        assert_eq!((c[0].at[0], c[0].on, c[2].at[0], c[2].on), (0.0, [0.5, 1.0], 10.0, [1.0, 0.0]));
        assert_eq!(cut(letter(-30.0, 10.0, -10.0, 30.0), &r), None);
    }
    #[test]
    fn colours_as_the_engine_has_them() {
        assert_eq!(packed([1.0, 0.5, 0.0, 1.0]), 0xff00_80ff);
    }
}
