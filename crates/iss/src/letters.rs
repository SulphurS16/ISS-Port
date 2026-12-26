//! Letters the game's own fonts lack.
//!
//! A copy of the game has the letters of its own languages, and of Japanese, Korean and Chinese maybe no more than its own texts need. The port's words, the name of a folder or of a save can
//! want others. A text with such a letter is written with a font of the player's system altogether (`sys::fonts_of_the_east`): every letter our texts in that language need is drawn once, as
//! large as it stands on the screen, onto a picture of our own, and a font as the engine has them is made around it. So `paper` writes with it as with the game's, signs of buttons
//! between the letters included. A picture is made beside the game; until it is there its texts aren't, for a frame or a few.

use crate::paper::{DOWN, Font, LETTER, Letter, at, get, take};
use canvas::Letters as _;
use canvas::ttf::Face;
use pages::Style;
use std::collections::BTreeSet;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering::Relaxed};

/// So many are kept: a page has four or five sizes of letters, and the menus' size can change under them.
const KEPT: usize = 12;
/// A picture's width (one the console's plain layout has without a rest), and the most its height may be.
const WIDE: usize = 1024;
const HIGHEST: usize = 8192;
/// How high a capital stands in the system's fonts, in parts of their size: with this a line of theirs is as high as one of the game's.
const CAPITAL: f32 = 0.76;

/// What a font of ours was made for.
#[derive(Clone, Copy, PartialEq, Debug)]
struct For {
    language: &'static str,
    bold: bool,
    /// Its size and how far below a line's top its letters stand, in pixels of the screen.
    size: u32,
    down: i32,
    /// A size of 1 is so many pixels (its bits).
    by: u32,
}
/// The engine's font, as far as `paper` reads one.
#[repr(C, align(16))]
struct Made([u8; 0x60]);
#[repr(C, align(32))]
struct Description([u32; 8]);
struct Own {
    of: For,
    font: Box<Made>,
    /// (The font has their place.)
    letters: Vec<Letter>,
    picture: Box<Description>,
    memory: (usize, usize),
    asked: u64,
}
/// Letters drawn beside the game: their table, the picture row by row and how high it is.
struct Drawn {
    of: For,
    letters: Vec<Letter>,
    pixels: Vec<u8>,
    high: usize,
}
#[derive(Default)]
struct All {
    own: Vec<Own>,
    /// What is being drawn, and what came of it.
    coming: Option<For>,
    drawn: Option<Drawn>,
    /// Letters asked for that none of our texts has.
    more: BTreeSet<char>,
    /// No font of the system's has any.
    none: bool,
}
static ALL: Mutex<Option<All>> = Mutex::new(None);
/// Where our fonts are, for whoever has one in hand, and how many pixels of the screen a unit of the menus is (its bits).
static ARE: [(AtomicUsize, AtomicU32); KEPT] = [const { (AtomicUsize::new(0), AtomicU32::new(0)) }; KEPT];

/// Which of ours a font is, and how many pixels a unit of the menus is on its screen.
pub fn ours(font: usize) -> Option<(usize, f32)> {
    let i = ARE.iter().position(|a| a.0.load(Relaxed) == font)?;
    Some((i, f32::from_bits(ARE[i].1.load(Relaxed))))
}
/// The one with this number.
pub fn numbered(i: usize) -> Option<Font> {
    ARE.get(i).map(|a| a.0.load(Relaxed)).filter(|f| *f != 0).map(Font)
}

pub enum Hand {
    /// The game's font has all of them.
    Games,
    /// Ours will have them.
    Coming,
    Ours(Font),
}
/// With which font a text of this style is written.
pub fn hand(main: Font, style: Style, text: &[char]) -> Hand {
    if text.iter().all(|c| main.has(*c as u32)) {
        return Hand::Games;
    }
    let Some(h) = main.find('H' as u32) else { return Hand::Games };
    let pixels = crate::graphics::size::wished().0.1 as f32 / 1080.0;
    let by = get::<f32>(main.0 + at::SCALE) * LETTER * style.size * pixels;
    let down = (get::<u16>(main.0 + at::LINE) as f32 * DOWN).trunc();
    let language = Some(config::texts::now()).filter(|l| config::texts::of_the_east(l)).unwrap_or("japanese");
    let of = For {
        language,
        bold: style.font != 0,
        size: ((h.size[1] as f32 * by / CAPITAL).round() as u32).clamp(8, 200),
        down: ((down + h.below as f32 + h.size[1] as f32) * by).round() as i32,
        by: (style.size * pixels).to_bits(),
    };
    let mut l = ALL.lock().unwrap();
    let l = l.get_or_insert_default();
    if l.none {
        return Hand::Games;
    }
    let now = crate::display::SHOWN.load(Relaxed);
    if let Some(d) = l.drawn.take() {
        l.coming = None;
        l.take_in(d, now, pixels);
    }
    if let Some(o) = l.own.iter_mut().find(|o| o.of == of) {
        o.asked = now;
        let font = Font(&*o.font as *const Made as usize);
        // (A letter nobody knew of, in a name: drawn with all others the next time. Until then a question mark, as the game has it.)
        let new: Vec<char> = text.iter().copied().filter(|c| !font.has(*c as u32) && !l.more.contains(c)).collect();
        if !new.is_empty() {
            l.more.extend(new);
            l.own.iter_mut().filter(|o| o.of == of).for_each(|o| o.of.size = 0);
        }
        return Hand::Ours(font);
    }
    if l.coming.is_none() {
        l.coming = Some(of);
        let mut wanted = config::texts::letters();
        wanted.extend(l.more.iter().copied().chain(text.iter().copied()));
        let go = move || {
            sys::cores::mine(sys::cores::Side::Beside);
            let d = face(of.language, of.bold).map(|f| draw(&f, of, &wanted));
            if let Some(l) = ALL.lock().unwrap().as_mut() {
                l.none = d.is_none();
                l.drawn = d;
            }
        };
        if let Err(e) = std::thread::Builder::new().name("letters".into()).spawn(go) {
            crate::say!("letters of the system's can't be drawn: {e}");
            l.none = true;
        }
    }
    Hand::Coming
}
/// The first of the system's fonts for a language that can be read.
fn face(language: &str, bold: bool) -> Option<Face> {
    // (Each is read once and stays.)
    static READ: Mutex<Vec<(std::path::PathBuf, &'static [u8])>> = Mutex::new(Vec::new());
    let mut read = READ.lock().unwrap();
    for (file, which) in sys::fonts_of_the_east(language, bold) {
        let bytes = match read.iter().find(|r| r.0 == file) {
            Some(r) => r.1,
            None => {
                let Ok(b) = std::fs::read(&file) else { continue };
                read.push((file.clone(), Box::leak(b.into_boxed_slice())));
                read.last().unwrap().1
            }
        };
        if let Ok(f) = Face::new(bytes, which, if bold { 700.0 } else { 400.0 }) {
            crate::say!("letters for {language} the game's fonts lack: from {}", file.file_name().unwrap_or_default().to_string_lossy());
            return Some(f);
        }
    }
    crate::say!("no font of the system's has letters for {language}");
    None
}
/// Whether our texts in a language (by its number) can be shown at all if the game's fonts have none of its letters.
pub fn can(language: usize) -> bool {
    static CAN: [std::sync::OnceLock<bool>; config::texts::LANGUAGES.len()] = [const { std::sync::OnceLock::new() }; config::texts::LANGUAGES.len()];
    let name = config::texts::LANGUAGES[language].0;
    *CAN[language].get_or_init(|| !config::texts::of_the_east(name) || sys::fonts_of_the_east(name, false).iter().any(|f| f.0.is_file()))
}

/// All letters on one picture, a pixel apart, and the table that says where, by their numbers.
fn draw(f: &Face, of: For, wanted: &BTreeSet<char>) -> Drawn {
    let size = of.size as f32;
    let (mut x, mut y, mut tall) = (1, 1, 0);
    let mut pixels = vec![0u8; WIDE];
    let mut letters = Vec::new();
    // (The engine's numbers have two bytes.)
    for c in wanted.iter().copied().filter(|c| (*c as u32) < 0x1_0000 && f.has(*c)) {
        let next = (f.step(c, None) * size).round().max(0.0) as u16;
        let mut one = Letter { code: c as u16, from: [0; 2], size: [0; 2], beside: 0, below: 0, next, channels: 0xff, _a: 0, pairs: 0 };
        if let Some(l) = f.letter(c, size, 0.0).filter(|l| l.width > 0) {
            let (wide, high) = (l.width, l.cover.len() / l.width);
            if x + wide + 1 > WIDE {
                (x, y, tall) = (1, y + tall + 1, 0);
            }
            if wide + 2 > WIDE || y + high + 1 > HIGHEST {
                continue;
            }
            tall = tall.max(high);
            pixels.resize(pixels.len().max((y + high + 1) * WIDE), 0);
            for (r, row) in l.cover.chunks_exact(wide).enumerate() {
                let to = (y + r) * WIDE + x;
                pixels[to..to + wide].iter_mut().zip(row).for_each(|(p, c)| *p = (c.clamp(0.0, 1.0) * 255.0 + 0.5) as u8);
            }
            (one.from, one.size) = ([x as u16, y as u16], [wide as u16, high as u16]);
            (one.beside, one.below) = (l.x as i16, (of.down + l.y) as i16);
            x += wide + 1;
        }
        letters.push(one);
    }
    let high = (pixels.len() / WIDE).next_multiple_of(64);
    pixels.resize(high * WIDE, 0);
    // (The engine's pictures of letters stand on their heads: a letter's place counts from the last row up.)
    let pixels = pixels.chunks_exact(WIDE).rev().flatten().copied().collect();
    Drawn { of, letters, pixels, high }
}
/// A font as the engine has them, around a table and a picture.
fn made(letters: &[Letter], picture: usize, high: usize, by: f32) -> Box<Made> {
    let mut m = Box::new(Made([0; 0x60]));
    let mut put = |at: usize, b: &[u8]| m.0[at..at + b.len()].copy_from_slice(b);
    // (A size of 1 times this and the letters' part of a line is a pixel of the picture on one of the screen. No edge around a letter, nothing down in the line: that is in the table.)
    put(at::SCALE, &(1.0 / (by * LETTER)).to_le_bytes());
    put(at::LETTERS, &(letters.as_ptr() as usize).to_le_bytes());
    put(at::COUNT, &(letters.len() as i32).to_le_bytes());
    put(at::PICTURE, &picture.to_le_bytes());
    put(at::ONE_BY_SIZE, &(1.0 / WIDE as f32).to_le_bytes());
    put(at::ONE_BY_SIZE + 4, &(1.0 / high as f32).to_le_bytes());
    m
}
/// The console's description of such a picture: a byte a point, which every channel gives, row after row.
fn described(address: usize, high: usize) -> [u32; 8] {
    let a = address as u64;
    [
        (a >> 8) as u32,
        (a >> 40) as u32 & 0xff | 1 << 20,
        (WIDE as u32 - 1) | (high as u32 - 1) << 14,
        0x924 | 8 << 20 | 9 << 28,
        (WIDE as u32 - 1) << 13,
        0,
        0,
        0,
    ]
}
impl All {
    /// On the game's thread: the picture into memory the card reads, the font around it.
    fn take_in(&mut self, d: Drawn, now: u64, pixels: f32) {
        // (One that nobody has asked for in a while gives its place, the oldest first; those of the last frames may still be read.)
        let i = if self.own.len() < KEPT {
            self.own.push(Own { of: d.of, font: made(&[], 0, 1, 1.0), letters: Vec::new(), picture: Box::new(Description([0; 8])), memory: (0, 0), asked: 0 });
            self.own.len() - 1
        } else {
            let Some(i) = (0..KEPT).min_by_key(|i| self.own[*i].asked).filter(|i| self.own[*i].asked + 12 < now) else { return };
            i
        };
        let o = &mut self.own[i];
        if o.memory.1 < d.pixels.len() {
            o.memory = (take(d.pixels.len(), 0x100), d.pixels.len());
        }
        if o.memory.0 == 0 {
            self.own.remove(i);
            return;
        }
        // SAFETY: room for as much, taken from the engine for this alone.
        unsafe { std::ptr::copy_nonoverlapping(d.pixels.as_ptr(), o.memory.0 as *mut u8, d.pixels.len()) };
        o.picture.0 = described(o.memory.0, d.high);
        // SAFETY: a description as the engine's, ours.
        unsafe { crate::graphics::pictures::placed(&mut o.picture.0) };
        o.letters = d.letters;
        o.font = made(&o.letters, &*o.picture as *const Description as usize, d.high, f32::from_bits(d.of.by));
        (o.of, o.asked) = (d.of, now);
        ARE[i].1.store(pixels.to_bits(), Relaxed);
        ARE[i].0.store(&*o.font as *const Made as usize, Relaxed);
        crate::say!("{} letters of {} pixels drawn for {} on a picture of {WIDE}x{}", o.letters.len(), d.of.size, d.of.language, d.high);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn letters_lie_apart_and_stand_on_their_line() {
        const INTER: &[u8] = include_bytes!("../../../assets/fonts/InterVariable.ttf");
        let f = Face::new(INTER, 0, 400.0).unwrap();
        let wanted: BTreeSet<char> = (' '..='~').chain('\u{a0}'..='\u{17f}').collect();
        let of = For { language: "japanese", bold: false, size: 40, down: 33, by: 30.0f32.to_bits() };
        let d = draw(&f, of, &wanted);
        assert!(d.letters.len() > 300 && d.letters.is_sorted_by_key(|l| l.code) && d.high % 64 == 0 && d.pixels.len() == d.high * WIDE);
        // No two share a point, and none lies at another's edge.
        let mut whose = vec![0u16; d.pixels.len()];
        for l in d.letters.iter().filter(|l| l.size[0] > 0) {
            for y in l.from[1] - 1..=l.from[1] + l.size[1] {
                for x in l.from[0] - 1..=l.from[0] + l.size[0] {
                    let inside = (l.from[1]..l.from[1] + l.size[1]).contains(&y) && (l.from[0]..l.from[0] + l.size[0]).contains(&x);
                    let w = &mut whose[y as usize * WIDE + x as usize];
                    assert!(*w == 0 || !inside, "{} lies on {}", l.code, w);
                    if inside {
                        *w = l.code;
                    }
                }
            }
        }
        // An L is full at its foot, which lies nearer to the picture's first row.
        let l = d.letters.iter().find(|l| l.code == 'L' as u16).unwrap();
        let row = |r: u16| {
            let to = (d.high - 1 - (l.from[1] + r) as usize) * WIDE + l.from[0] as usize;
            d.pixels[to..to + l.size[0] as usize].iter().map(|p| *p as u32).sum::<u32>()
        };
        assert!(row(l.size[1] - 2) > 3 * row(2));
        // An H stands on the line, a p goes below it.
        let one = |c: char| d.letters.iter().find(|l| l.code == c as u16).unwrap();
        let (h, p) = (one('H'), one('p'));
        assert!((h.below + h.size[1] as i16 - 33).abs() <= 1 && p.below + p.size[1] as i16 > 38);
        // A point of the picture is one of the screen: a style's size times the font's scale.
        let m = made(&d.letters, 0, d.high, 30.0);
        let scale = f32::from_le_bytes(m.0[at::SCALE..at::SCALE + 4].try_into().unwrap());
        assert!((scale * LETTER * 30.0 - 1.0).abs() < 1e-6);
    }
    #[test]
    fn described_as_the_console_has_it() {
        let t = gnm::sharp::Texture::read(&described(0x12_3456_7800, 576));
        assert_eq!((t.address, t.width, t.height, t.pitch, t.data, t.number, t.tiling, t.order), (0x12_3456_7800, 1024, 576, 1024, 1, 0, 8, [4; 4]));
        assert_eq!((t.first_mip, t.last_mip, t.depth), (0, 0, 1));
    }
}
