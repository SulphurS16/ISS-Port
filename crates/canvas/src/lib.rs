//! Pictures drawn by the processor: panels, lines, small pictures and texts, in points of a plain picture in memory. For what must work where no graphics card or driver
//! does: a launcher, a first message. Nothing here knows of windows or of who asks.
//!
//! (After the owner's Bloodborne port, `crates/letters`.)

pub mod paper;
mod png;
pub mod ttf;

pub use paper::{Colour, Paper, Side};
pub use png::png;

/// Whoever has letters to draw.
pub trait Letters {
    /// How far on the next letter stands, for a size of 1.
    fn step(&self, c: char, next: Option<char>) -> f32;
    /// A letter standing at 0, 0 (moved right by `shift` pixels): where its picture begins, its width, and the coverage row by row.
    fn letter(&self, c: char, size: f32, shift: f32) -> Option<Letter>;
    fn width(&self, text: &str, size: f32) -> f32 {
        let mut l = text.chars().peekable();
        let mut w = 0.0;
        while let Some(c) = l.next() {
            w += self.step(c, l.peek().copied());
        }
        w * size
    }
}

/// A letter's picture: where it begins, how wide it is, and how full each pixel is, row by row.
pub struct Letter {
    pub x: i32,
    pub y: i32,
    pub width: usize,
    pub cover: Vec<f32>,
}

/// The coverage of an outline (edges from point to point, to the right and down in pixels), each row of pixels looked at along so many lines.
pub fn cover(e: &[[f32; 4]], lines: usize) -> Letter {
    let bound = |i: usize, f: fn(f32, f32) -> f32, v: f32| e.iter().fold(v, |v, e| f(f(v, e[i]), e[i + 2]));
    let (x0, y0) = (bound(0, f32::min, f32::MAX).floor(), bound(1, f32::min, f32::MAX).floor());
    let (x1, y1) = (bound(0, f32::max, f32::MIN).ceil(), bound(1, f32::max, f32::MIN).ceil());
    if x1 <= x0 || y1 <= y0 {
        return Letter { x: 0, y: 0, width: 0, cover: Vec::new() };
    }
    let (w, h) = ((x1 - x0) as usize, (y1 - y0) as usize);
    let mut cover = vec![0f32; w * h];
    let mut crossings: Vec<(f32, i32)> = Vec::new();
    for l in 0..h * lines {
        let y = y0 + (l as f32 + 0.5) / lines as f32;
        crossings.clear();
        for &[ax, ay, bx, by] in e {
            let way = if ay <= y && by > y { 1 } else if by <= y && ay > y { -1 } else { continue };
            crossings.push((ax + (y - ay) / (by - ay) * (bx - ax) - x0, way));
        }
        crossings.sort_by(|a, b| a.0.total_cmp(&b.0));
        // Inside is where more edges have gone one way than the other.
        let (mut wound, mut since) = (0, 0.0);
        for &(x, way) in &crossings {
            if wound == 0 {
                since = x;
            }
            wound += way;
            if wound == 0 {
                span(&mut cover[l / lines * w..][..w], since, x, 1.0 / lines as f32);
            }
        }
    }
    Letter { x: x0 as i32, y: y0 as i32, width: w, cover }
}

/// Covers a row from `a` to `b`, `much` where a pixel is covered whole.
fn span(row: &mut [f32], a: f32, b: f32, much: f32) {
    let (a, b) = (a.clamp(0.0, row.len() as f32), b.clamp(0.0, row.len() as f32));
    let (i, j) = (a as usize, b as usize);
    if i == j {
        if let Some(p) = row.get_mut(i) {
            *p += (b - a) * much;
        }
        return;
    }
    row[i] += (i as f32 + 1.0 - a) * much;
    row[i + 1..j].iter_mut().for_each(|p| *p += much);
    if let Some(p) = row.get_mut(j) {
        *p += (b - j as f32) * much;
    }
}

