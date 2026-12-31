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

use crate::signs::Cap;
use host::{for_game, ours, theirs};
use pages::{Draw, Letters, Rect, Style};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

pub(crate) mod at {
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
pub(crate) fn get<T: Copy>(at: usize) -> T {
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
pub(crate) const LETTER: f32 = 0.8;
pub(crate) const DOWN: f32 = 0.15;
/// Signs: a font of their own.
const SIGNS: std::ops::Range<u32> = 0xf080..0xf900;

/// A font of the engine's.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Font(pub usize);
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct Letter {
    pub code: u16,
    pub from: [u16; 2],
    pub size: [u16; 2],
    pub beside: i16,
    pub below: i16,
    pub next: u16,
    pub channels: u32,
    pub _a: u32,
    /// Closer to or farther from some letters behind it: where the pairs stand (the other's number, how much), and how many.
    pub pairs: usize,
}
const _: () = assert!(size_of::<Letter>() == 0x20);
/// Memory the processor writes and the card reads, of the engine's; it stays ours.
pub(crate) fn take(bytes: usize, align: usize) -> usize {
    theirs::take_memory()(host::at(at::MEMORY), bytes, 0, align, 0x5e)
}
impl Font {
    /// The font of a kind, or the one of its signs. (The first kind stands in for one that isn't there, as in the engine.)
    fn of(kind: u32, signs: bool) -> Option<Font> {
        let one = |k: u32| get::<usize>(host::at(at::WRITERS) + k as usize * at::WRITER + signs as usize * 8);
        [kind.min(6), 0].into_iter().map(one).find(|f| *f != 0).map(Font)
    }
    /// A letter that is in it.
    pub fn find(self, code: u32) -> Option<Letter> {
        let (l, n): (usize, i32) = (get(self.0 + at::LETTERS), get(self.0 + at::COUNT));
        if l == 0 {
            return None;
        }
        // SAFETY: the font's own table.
        let l = unsafe { std::slice::from_raw_parts(l as *const Letter, n.max(0) as usize) };
        l.binary_search_by_key(&code, |x| x.code as u32).ok().map(|i| l[i])
    }
    /// What can stand for a letter. (Not every language's font has every sign.)
    fn others(code: u32) -> &'static [char] {
        match char::from_u32(code) {
            Some('\u{a0}') => &[' '],
            Some('\u{b0}') => &['\u{ba}', '\u{2da}', ' '],
            Some('\u{201c}' | '\u{201d}' | '\u{201e}' | '\u{ab}' | '\u{bb}') => &['"'],
            Some('\u{2018}' | '\u{2019}') => &['\''],
            Some('\u{2013}' | '\u{2014}') => &['-'],
            _ => &[],
        }
    }
    /// Whether a letter can be written with it, or something that stands for it. (Signs of buttons have a font of their own.)
    pub fn has(self, code: u32) -> bool {
        SIGNS.contains(&code) || code >= PLAYING || self.find(code).is_some() || Font::others(code).iter().any(|c| self.find(*c as u32).is_some())
    }
    /// (The next best one, before the engine's own way out.)
    fn letter(self, code: u32) -> Option<Letter> {
        self.find(code).or_else(|| Font::others(code).iter().chain(&['?']).find_map(|c| self.find(*c as u32)))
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
impl Font {
    /// A letter's four corners, on a line whose top is at `top`, `size` high.
    fn corners(self, l: &Letter, sign: bool, x: f32, top: f32, size: f32, colour: u32) -> [Corner; 4] {
        let size = size * if sign { 1.0 } else { LETTER } * get::<f32>(self.0 + at::SCALE);
        let edge = get::<u16>(self.0 + at::EDGE);
        let half = (edge / 2) as f32;
        let down = if sign { 0.0 } else { (get::<u16>(self.0 + at::LINE) as f32 * DOWN).trunc() };
        let [w, h] = l.size.map(|n| (n + edge) as f32);
        // (One of ours lies point for point on the screen's.)
        let whole = |v: f32| crate::letters::ours(self.0).map_or(v, |(_, by)| (v * by).round() / by);
        let (x, top) = (whole(x), whole(top));
        let (left, up) = (x + (l.beside as f32 - half) * size, top - (down - half + l.below as f32) * size);
        let (u, v) = (l.from[0] as f32 - half, l.from[1] as f32 - half);
        self.part([left, up, left + w * size, up - h * size], [u, v, u + w, v + h], colour, l.channels)
    }
    /// A part of the font's picture (left, top, right, bottom, in its points) laid over a place (the same way round).
    fn part(self, to: [f32; 4], from: [f32; 4], colour: u32, channels: u32) -> [Corner; 4] {
        let by: [f32; 2] = get(self.0 + at::ONE_BY_SIZE);
        let one = |x: usize, y: usize| Corner { at: [to[x], to[y], 0.0], on: [from[x] * by[0], 1.0 - from[y] * by[1]], colour, channels };
        [one(0, 1), one(0, 3), one(2, 3), one(2, 1)]
    }
    fn wide(self, text: &str, size: f32) -> f32 {
        text.chars().filter_map(|c| self.letter(c as u32)).map(|l| self.on(&l, 0)).sum::<f32>() * size * LETTER
    }
    /// The number a part of what is written has for it: a kind of the engine's, or one of ours.
    fn number(self, kind: u32) -> u32 {
        crate::letters::ours(self.0).map_or(kind, |(i, _)| OURS + i as u32)
    }
}
/// Our own fonts' numbers begin here, behind the engine's seven.
const OURS: u32 = 100;
/// The blank key among the signs, and the four round ones: laid over each other they are a round button with little left on it, and that is filled up.
const BLANK: u32 = 0xf098;
const ROUND: [u32; 4] = [0xf080, 0xf081, 0xf082, 0xf083];
/// From the middle to the sides of what is filled up, by how wide the round sign is: its corners still lie on the button.
const FILLED: f32 = 0.22;
/// What is written on a cap, by the line's height; the cap's height; what lies left and right of the text on it; what lies between it and the next letter.
const ON_CAP: f32 = 0.7;
const CAP: f32 = 0.8;
const BESIDE: f32 = 0.17;
const APART: f32 = 0.06;
/// The font for what is written on a cap in a line `size` high: ours where the game's lacks a letter.
fn on_cap(main: Font, c: &Cap, size: f32) -> Font {
    let Cap::Key(t) = c else { return main };
    match crate::letters::hand(main, Style { font: 0, size: size * ON_CAP }, &t.chars().collect::<Vec<_>>()) {
        crate::letters::Hand::Ours(f) => f,
        _ => main,
    }
}
/// How far on the next letter stands behind a cap in a line `size` high.
fn cap_wide(main: Font, c: &Cap, size: f32) -> f32 {
    match c {
        Cap::Key(t) => (main.wide(t, size * ON_CAP) + size * BESIDE * 2.0).max(size * CAP) + size * APART * 2.0,
        Cap::Round(_) => size,
    }
}
/// A cap's corners: from `x` on, on a line whose top is at `top`, `size` high.
fn cap_corners(main: Font, signs: Font, c: &Cap, x: f32, top: f32, size: f32, colour: u32) -> Vec<[Corner; 4]> {
    let mut out = Vec::new();
    let [r, g, b, a] = colour.to_le_bytes();
    // (Dark on a light cap, light on a dark one, as strong as the text is.)
    let on = if r as u32 + g as u32 + b as u32 > 300 { [8, 8, 8, a] } else { [225, 225, 225, a] };
    let on = u32::from_le_bytes(on);
    let (text, middle) = match c {
        Cap::Key(t) => {
            let (left, right) = (x + size * APART, x + cap_wide(main, c, size) - size * APART);
            let (up, low) = (top - size * (1.0 - CAP) * 0.5, top - size * (1.0 + CAP) * 0.5);
            if let Some(l) = signs.letter(BLANK) {
                // (Its corners stay round however wide it is: three parts, the middle one drawn out.)
                let [u, v] = l.from.map(|n| n as f32);
                let [w, h] = l.size.map(|n| n as f32);
                let (end, corner) = (w * 0.35, (up - low) / h * w * 0.35);
                for (to, from) in [((left, left + corner), (u, u + end)), ((left + corner, right - corner), (u + end, u + w - end)), ((right - corner, right), (u + w - end, u + w))] {
                    out.push(signs.part([to.0, up, to.1, low], [from.0, v, from.1, v + h], colour, l.channels));
                }
            }
            (t.as_str(), (left + right) * 0.5)
        }
        Cap::Round(t) => {
            let l: Vec<Letter> = ROUND.iter().filter_map(|c| signs.letter(*c)).collect();
            out.extend(l.iter().map(|l| signs.corners(l, true, x, top, size, colour)));
            if let (Some(l), Some(c)) = (l.first(), out.first().copied()) {
                let middle = [0, 1].map(|k| (c[0].at[k] + c[2].at[k]) * 0.5);
                let half = l.size[0] as f32 * size * get::<f32>(signs.0 + at::SCALE) * FILLED;
                let one = |x: f32, y: f32| Corner { at: [middle[0] + x * half, middle[1] + y * half, 0.0], on: [0.0; 2], colour, channels: !0 };
                out.push([one(-1.0, 1.0), one(-1.0, -1.0), one(1.0, -1.0), one(1.0, 1.0)]);
            }
            (*t, x + size * 0.5)
        }
    };
    let high = size * ON_CAP;
    let mut at = middle - main.wide(text, high) * 0.5;
    for l in text.chars().filter_map(|c| main.letter(c as u32)) {
        out.push(main.corners(&l, false, at, top - (size - high) * 0.5, high, on));
        at += main.on(&l, 0) * high * LETTER;
    }
    out
}

// For the engine's own texts (`signs`). Its writer: the fonts at +0 and +8, the two halves of its corners' memory at +0x18, letters written into the
// half at +0x10568, which half at +0x1056c. A text: the writer, how large its signs are at +0x54.
const HALVES: usize = 0x18;
const WRITTEN: usize = 0x10568;
const HALF: usize = 0x1056c;
const SIGNS_SIZE: usize = 0x54;
/// How many corners the engine's own batch has (0x1cf4e0 counts them there).
const IN_BATCH: usize = 0x92;
pub fn written(writer: usize) -> i32 {
    get(writer + WRITTEN)
}
/// Where the corners of its letter `i` lie, in the half it writes now.
pub fn letters_at(writer: usize, i: i32) -> usize {
    get::<usize>(writer + HALVES + get::<i32>(writer + HALF) as usize * 8) + i as usize * size_of::<[Corner; 4]>()
}
/// A cap in the engine's own texts, which have their fonts' pictures and no other: with its English name where the font lacks a letter of the player's language.
fn written_with(main: Font, c: Cap) -> Cap {
    match c {
        Cap::Key(t) if !t.chars().all(|c| main.has(c as u32)) => Cap::Key(config::texts::in_english(&t).into()),
        c => c,
    }
}
/// How far on the next letter stands behind the sign `letter` (which one of its font) of a text (`number`) with these fonts, if a cap stands for it.
pub fn cap_on(fonts: usize, letter: u16, size: f32, number: u64) -> Option<f32> {
    let (main, signs): (usize, usize) = (get(fonts), get(fonts + 8));
    if main == 0 || signs == 0 {
        return None;
    }
    let code: u16 = get(get::<usize>(signs + at::LETTERS) + letter as usize * size_of::<Letter>());
    Some(cap_wide(Font(main), &written_with(Font(main), crate::signs::cap(code as u32, number)?), size))
}
/// Puts caps where the engine has just written signs: from its letter `from` on.
pub fn caps(writer: usize, batch: usize, text: usize, from: i32) {
    let to = written(writer);
    let (main, signs): (usize, usize) = (get(writer), get(writer + 8));
    if from >= to || main == 0 || signs == 0 {
        return;
    }
    let (main, signs) = (Font(main), Font(signs));
    let half: i32 = get(writer + HALF);
    let base: usize = get(writer + HALVES + half as usize * 8);
    let place = |i: i32| (base + i as usize * size_of::<[Corner; 4]>()) as *mut [Corner; 4];
    let (size, number): (f32, u64) = (get(text + SIGNS_SIZE), crate::signs::number_of(text));
    // SAFETY: the font's own table.
    let table = unsafe { std::slice::from_raw_parts(get::<usize>(signs.0 + at::LETTERS) as *const Letter, get::<i32>(signs.0 + at::COUNT).max(0) as usize) };
    let mut more = Vec::new();
    for i in from..to {
        // SAFETY: what the engine has written there just now (all of it in one of its own calls).
        let c = unsafe { place(i).read_unaligned() };
        // (Which sign it is: by where it lies on their picture, and that no letter of the text's own font has its channels.)
        let Some(l) = table.iter().find(|l| l.channels == c[0].channels && signs.corners(l, true, 0.0, 0.0, 1.0, 0)[0].on == c[0].on && signs.corners(l, true, 0.0, 0.0, 1.0, 0)[2].on == c[2].on) else { continue };
        let Some(cap) = crate::signs::cap(l.code as u32, number).map(|c| written_with(main, c)) else { continue };
        // From the sign's corner back to its line.
        let own = signs.corners(l, true, 0.0, 0.0, size, 0);
        let (x, top) = (c[0].at[0] - own[0].at[0], c[0].at[1] - own[0].at[1]);
        let mut l = cap_corners(main, signs, &cap, x, top, size, c[0].colour).into_iter();
        // SAFETY: as above.
        unsafe { place(i).write_unaligned(l.next().unwrap_or([Corner { colour: 0, ..c[0] }; 4])) };
        more.extend(l);
    }
    let room = (MOST as i32 - to).max(0) as usize;
    more.truncate(room);
    for (k, c) in more.iter().enumerate() {
        // SAFETY: the engine's writer has room for `MOST` letters in each half.
        unsafe { place(to + k as i32).write_unaligned(*c) };
    }
    // SAFETY: the engine's own counts, for its letters and ours.
    unsafe {
        ((writer + WRITTEN) as *mut i32).write_unaligned(to + more.len() as i32);
        let n: u16 = get(batch + IN_BATCH);
        ((batch + IN_BATCH) as *mut u16).write_unaligned(n + more.len() as u16 * 4);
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
/// A sign from here on (this added to the engine's code) stands for the key that counts while playing, whatever is open just now.
pub const PLAYING: u32 = 0x10_0000;
/// A text's letters: the font, the letter, how far on the next one stands, and the cap that stands in a sign's place.
fn run(style: Style, text: &str) -> impl Iterator<Item = (Font, Letter, f32, Option<Cap>)> + '_ {
    // (The font of titles has capitals alone: which ones is the language's.)
    const TITLES: u32 = 1;
    let mut l: Vec<char> = if style.font == TITLES { config::texts::upper(text).chars().collect() } else { text.chars().collect() };
    // (What the game's font lacks a letter for is written with one of ours altogether.)
    let own = match Font::of(style.font, false).map(|m| crate::letters::hand(m, style, &l)) {
        Some(crate::letters::Hand::Ours(f)) => Some(f),
        Some(crate::letters::Hand::Coming) => {
            l.clear();
            None
        }
        _ => None,
    };
    let mut l = l.into_iter().peekable();
    let code = |c: char| if c as u32 >= PLAYING { c as u32 - PLAYING } else { c as u32 };
    // (A sign another one stands for is as wide as that one: `signs`.)
    std::iter::from_fn(move || {
        loop {
            let given = l.next()?;
            let c = code(given);
            let signs = SIGNS.contains(&c);
            let Some((f, x)) = own.filter(|_| !signs).or_else(|| Font::of(style.font, signs)).and_then(|f| f.letter(c).map(|x| (f, x))) else { continue };
            let menu = given as u32 == c && crate::menus::keys();
            if signs && let (Some(cap), Some(m)) = (crate::signs::cap_in(x.code as u32, menu), Font::of(style.font, false)) {
                return Some((f, x, cap_wide(on_cap(m, &cap, style.size), &cap, style.size), Some(cap)));
            }
            let next = l.peek().map_or(0, |c| code(*c));
            let on = f.on(&x, if SIGNS.contains(&next) == signs { next } else { 0 });
            return Some((f, x, on * style.size * if signs { 1.0 } else { LETTER }, None));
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
                for (f, l, on, cap) in run(*style, text) {
                    let signs = SIGNS.contains(&(l.code as u32));
                    match (cap, Font::of(style.font, false)) {
                        (Some(cap), Some(m)) => {
                            let m = on_cap(m, &cap, style.size);
                            out.extend(cap_corners(m, f, &cap, x, top, style.size, colour).into_iter().filter_map(|c| cut(c, clip)).map(|c| (Some(m.number(style.font)), c)))
                        }
                        // (A sign goes with whatever letters stand before it: its picture is the same for all.)
                        _ => {
                            let of = if signs { out.last().and_then(|x: &(Option<u32>, _)| x.0) } else { None }.unwrap_or(f.number(style.font));
                            out.extend(cut(f.corners(&l, signs, x, top, style.size, colour), clip).map(|c| (Some(of), c)))
                        }
                    }
                    x += on;
                }
            }
        }
    }
    out
}

/// Whoever has something to write in this frame.
type Writer = fn() -> Vec<Draw>;
static WRITERS: [Writer; 6] = [crate::inhand::draw, crate::pages::draw, crate::trophies::draw, crate::notice::draw, crate::meter::draw, trial];
/// A trial for tests: a few lines in each of the fonts (`letters on`).
pub static TRIAL: AtomicU32 = AtomicU32::new(0);
fn trial() -> Vec<Draw> {
    if TRIAL.load(Relaxed) == 0 {
        return Vec::new();
    }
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
    crate::signs::look();
    // (A prompt's sign first: it goes with the prompt.)
    let mut list = crate::menus::prompt();
    let prompt = corners(&list).len();
    let mut in_world = Vec::new();
    for (place, d) in crate::menus::deeds() {
        in_world.push((place, corners(std::slice::from_ref(&d)).len()));
        list.push(d);
    }
    list.extend(WRITERS.iter().flat_map(|w| w()));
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
    crate::graphics::marks::letters(base, prompt, crate::menus::prompt_of(), None);
    let mut from = prompt;
    for (place, n) in in_world {
        crate::graphics::marks::letters_in_world(base + from * size_of::<[Corner; 4]>(), n, place);
        from += n;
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
            let own = font.checked_sub(OURS).filter(|_| k == 0).and_then(|i| crate::letters::numbered(i as usize));
            if let Some(f) = own.or_else(|| Font::of(font, k == 1)).filter(|_| slot != -1) {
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
