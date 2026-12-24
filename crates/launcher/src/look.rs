//! How the launcher looks: in the manner of the game's menus, dark panels with white words, a grey bar on what is chosen and an orange line, over smoke and embers
//! above a city; drawn by the processor, with nothing of the game's in it. (Its build after the owner's First Light port, `crates/launcher/src/look.rs`.)

use canvas::{Area, Canvas, Colour, Font};
use pages::{Book, Draw, Letters, Look, Page, Rect, Style};

/// The window is so many units high; how wide goes by its shape.
pub const HIGH: f32 = 720.0;
pub const LEAST_WIDE: f32 = 1120.0;
const EDGE: f32 = 56.0;
/// Between the two panels.
const GAP: f32 = 8.0;

const WHITE: Colour = [1.0, 1.0, 1.0, 1.0];
const GREY: Colour = [1.0, 1.0, 1.0, 0.62];
const ORANGE: Colour = [1.0, 0.698, 0.047, 1.0];
const PANEL: Colour = [0.03, 0.028, 0.032, 0.80];
const WARNS: Colour = [1.0, 0.47, 0.36, 1.0];

/// Titles are written in capitals, a little apart.
const CAPITALS: u32 = 1;
const APART: f32 = 0.05;
const fn style(font: u32, size: f32) -> Style {
    Style { font, size }
}
const TITLE: Style = style(CAPITALS, 27.0);
const NOTE: Style = style(0, 17.0);
const SMALL: Style = style(0, 14.0);

pub struct Words(pub Font);
impl Words {
    fn letters(s: Style, text: &str) -> std::borrow::Cow<'_, str> {
        if s.font == CAPITALS { config::texts::upper(text).into() } else { text.into() }
    }
}
impl Letters for Words {
    fn width(&self, s: Style, text: &str) -> f32 {
        // (Widths go with the size: measured large, so that they don't depend on the window's.)
        let t = Self::letters(s, text);
        let more = if s.font == CAPITALS { t.chars().count() as f32 * APART * s.size } else { 0.0 };
        self.0.width(100.0, &t) * s.size / 100.0 + more
    }
    fn line(&self, s: Style) -> f32 {
        s.size * 1.42
    }
}

/// What a page shows beside its rows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Around {
    /// Under the title: what this is about, or what has just happened.
    pub note: String,
    pub wrong: bool,
    /// Which step of how many of the first start, in words.
    pub step: String,
    /// How far something is that takes its time.
    pub done: Option<f32>,
    /// What the buttons in use do: their names and what for.
    pub buttons: Vec<(String, String)>,
    pub version: String,
}

/// Where things are on a window of this shape.
pub struct Place {
    pub scale: f32,
    pub wide: f32,
    pub look: Look,
    /// The two panels.
    panels: [Rect; 2],
    note: Vec<String>,
}
impl Place {
    pub fn new(px: (usize, usize), around: &Around, words: &Words) -> Place {
        let scale = (px.1 as f32 / HIGH).min(px.0 as f32 / LEAST_WIDE).max(0.1);
        // (On a window higher than its shape the rest is below.)
        let (wide, low) = (px.0 as f32 / scale, HIGH - px.1 as f32 / scale);
        let middle = EDGE + (wide - 2.0 * EDGE) * 0.53;
        let note = if around.note.is_empty() { Vec::new() } else { pages::draw::wrapped(words, NOTE, &around.note, (wide - 2.0 * EDGE).min(940.0)) };
        let top = 610.0 - if note.is_empty() { 0.0 } else { note.len() as f32 * words.line(NOTE) + 18.0 };
        let bottom = low + 78.0;
        let panels = [Rect::new(EDGE, bottom, middle, top), Rect::new(middle + GAP, bottom, wide - EDGE, top)];
        let look = Look {
            list: Rect::new(EDGE, bottom + 10.0, middle, top - 10.0),
            help: Rect::new(middle + GAP + 26.0, bottom + 14.0, wide - EDGE - 26.0, top - 18.0),
            heading: style(CAPITALS, 16.0),
            row: style(0, 19.0),
            help_title: style(CAPITALS, 19.0),
            help_text: style(0, 16.0),
            step: 33.0,
            apart: 48.0,
            first: 24.0,
            heading_in: 18.0,
            label_in: 40.0,
            value_in: 40.0,
            chosen_in: [28.0, 18.0],
            chosen_high: 31.0,
            bar: [170.0, 9.0],
            scroll: [0.0, 6.0, 40.0],
            text: [1.0, 1.0, 1.0, 0.66],
            headings: WHITE,
            dim: [1.0, 1.0, 1.0, 0.26],
            chosen: [1.0, 1.0, 1.0, 0.66],
            on_chosen: [0.0, 0.0, 0.0, 1.0],
            accent: ORANGE,
            track: [1.0, 1.0, 1.0, 0.16],
        };
        Place { scale, wide, look, panels, note }
    }
    /// A point of the window's picture in units.
    pub fn point(&self, x: f32, y: f32) -> [f32; 2] {
        [x / self.scale, HIGH - y / self.scale]
    }
}

/// A number between 0 and 1 for a place, always the same.
fn hash(x: i32, y: i32) -> f32 {
    let mut n = (x as u32).wrapping_mul(0x9E37_79B1) ^ (y as u32).wrapping_mul(0x85EB_CA77);
    n = (n ^ (n >> 15)).wrapping_mul(0x2C1B_3C6D);
    n = (n ^ (n >> 12)).wrapping_mul(0x297A_2D39);
    ((n ^ (n >> 15)) & 0xFFFF) as f32 / 65535.0
}
fn noise(x: f32, y: f32) -> f32 {
    let (i, j) = (x.floor(), y.floor());
    let soft = |t: f32| t * t * (3.0 - 2.0 * t);
    let (u, v) = (soft(x - i), soft(y - j));
    let (i, j) = (i as i32, j as i32);
    let a = hash(i, j) + (hash(i + 1, j) - hash(i, j)) * u;
    let b = hash(i, j + 1) + (hash(i + 1, j + 1) - hash(i, j + 1)) * u;
    a + (b - a) * v
}
fn clouds(x: f32, y: f32) -> f32 {
    (0..4).map(|k| { let s = (1 << k) as f32; noise(x * s + 17.0 * k as f32, y * s) / s }).sum::<f32>() / 1.875
}
fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}

const EMBER: [f32; 3] = [1.0, 0.42, 0.10];
const SPARK: [f32; 3] = [1.0, 0.74, 0.32];
/// A column of smoke that rises from below, sways and widens: how thick it is at a place, and how much of the fire at its foot shines on it. (`up`: how far up the
/// picture, 0 to 1; across in units.)
fn smoke(u: f32, up: f32, foot: f32, sway: f32, phase: f32, thin: f32, wide: f32) -> (f32, f32) {
    let middle = foot + sway * (up * 4.1 + phase).sin() * (0.25 + up) + sway * 0.7 * up * up;
    let half = thin + (wide - thin) * up.powf(0.8);
    let d = (u - middle) / half;
    if d.abs() > 1.6 {
        return (0.0, 0.0);
    }
    // (Its swirls: clouds, looked at through other clouds.)
    let bent = clouds(u * 0.011 + phase * 7.0, up * 5.0 + phase) - 0.5;
    let swirl = clouds(d * 1.7 + bent * 2.6 + phase * 3.0, up * 6.4 - bent * 1.8 + phase);
    let body = (1.0 - (d / 1.6).powi(2)).max(0.0);
    let thick = ((swirl - 0.30) * 2.3).clamp(0.0, 1.0) * body * (0.35 + 0.65 * (1.0 - up * 0.55));
    (thick, (1.0 - up * 1.9).max(0.0).powi(2))
}

/// What lies behind everything: a city far below under a grey evening, smoke rising from it, embers in the smoke.
fn ground(w: usize, h: usize, scale: f32) -> Canvas {
    let mut c = Canvas::new(w, h);
    let (wide, high) = (w as f32 / scale, h as f32 / scale);
    // The city's lights, soft discs (closer to the horizon they are smaller and stand closer together), then the embers: small, sharp, higher up.
    let lights: Vec<([f32; 2], f32, [f32; 3], f32)> = (0..130)
        .map(|k| {
            let (a, b, d, e) = (hash(k, 1), hash(k, 2), hash(k, 3), hash(k, 4));
            let down = b * b;
            let colour = match (e * 10.0) as u32 { 0..=4 => [1.0, 0.62, 0.30], 5 | 6 => [1.0, 0.86, 0.66], 7 => [0.42, 0.66, 0.95], 8 => EMBER, _ => [0.86, 0.90, 1.0] };
            ([a * wide, high * (0.62 + 0.38 * down)], 1.3 + 7.0 * down * (0.4 + d), mix([0.0; 3], colour, 0.16 + 0.40 * d), 5.0)
        })
        .chain((0..70).map(|k| {
            let (a, b, d, e) = (hash(k, 11), hash(k, 12), hash(k, 13), hash(k, 14));
            let up = b * b * 0.92;
            let x = wide * (0.10 + 0.85 * a) + 46.0 * (up * 6.0 + e * 6.3).sin();
            ([x, high * (0.97 - up)], 0.7 + 1.5 * d * (1.0 - up * 0.6), mix(EMBER, SPARK, e), 6.5)
        }))
        .collect();
    let point = |x: usize, y: usize| -> [f32; 3] {
        let (u, v) = (x as f32 / scale, y as f32 / scale);
        let down = v / high;
        // The sky: grey clouds, a little light left over the city.
        let lit = (1.0 - ((down - 0.66) / 0.42).powi(2)).max(0.0) * (0.45 + 0.9 * clouds(u * 0.0032, v * 0.0085));
        let mut p = mix([0.020, 0.024, 0.032], [0.150, 0.142, 0.140], lit * 0.80);
        for (foot, sway, phase, thin, broad) in [(wide * 0.17, 60.0, 0.4, 26.0, 200.0), (wide * 0.53, -74.0, 2.1, 16.0, 170.0), (wide * 0.86, 52.0, 3.9, 30.0, 230.0)] {
            let (thick, fire) = smoke(u, 1.0 - down, foot, sway, phase, thin, broad);
            let colour = mix([0.165, 0.168, 0.178], [0.62, 0.24, 0.07], fire);
            p = mix(p, colour, thick * 0.86);
        }
        for (at, r, colour, reach) in &lights {
            let d2 = (u - at[0]).powi(2) + (v - at[1]).powi(2);
            let reach = r * reach;
            if d2 < reach * reach {
                let d = d2.sqrt();
                let much = (1.0 - (d / r)).clamp(0.0, 0.35) / 0.35 * 0.60 + (1.0 - d / reach).powi(3) * 0.22;
                (0..3).for_each(|i| p[i] += colour[i] * much);
            }
        }
        // (Darker towards the corners; a grain finer than eight bits, against stripes.)
        let edge = 1.0 - 0.42 * ((u / wide - 0.5).powi(2) + (down - 0.5).powi(2)) * 1.6;
        let grain = (hash(x as i32, y as i32) - 0.5) / 200.0;
        p.map(|v| (v * edge + grain).clamp(0.0, 1.0))
    };
    let rows = std::thread::available_parallelism().map_or(4, |n| n.get()).clamp(1, 8);
    let each = h.div_ceil(rows).max(1);
    std::thread::scope(|s| {
        for (k, part) in c.px.chunks_mut(each * w.max(1)).enumerate() {
            let point = &point;
            s.spawn(move || {
                for (i, p) in part.iter_mut().enumerate() {
                    let q = point(i % w, k * each + i / w).map(|v| (v * 255.0 + 0.5) as u32);
                    *p = 0xFF00_0000 | q[0] << 16 | q[1] << 8 | q[2];
                }
            });
        }
    });
    c
}

/// Draws pages.
pub struct Painter {
    pub words: Words,
    behind: Option<(usize, usize, Canvas)>,
}
impl Painter {
    pub fn new() -> Painter {
        let font = Font::new(include_bytes!("../../../assets/fonts/InterVariable.ttf")).expect("the launcher's own font");
        Painter { words: Words(font), behind: None }
    }
    pub fn paint(&mut self, px: (usize, usize), page: &Page, book: &Book, around: &Around) -> Canvas {
        let p = Place::new(px, around, &self.words);
        if self.behind.as_ref().is_none_or(|b| (b.0, b.1) != px) {
            self.behind = Some((px.0, px.1, ground(px.0, px.1, p.scale)));
        }
        let mut c = self.behind.as_ref().unwrap().2.clone();
        let all = c.whole();
        let s = p.scale;
        let font = &self.words.0;
        let text = |c: &mut Canvas, x: f32, y: f32, st: Style, t: &str, colour: Colour, clip: Area| {
            let t = Words::letters(st, t);
            if st.font != CAPITALS {
                font.write(c, x * s, (HIGH - y) * s, st.size * s, &t, colour, clip);
                return;
            }
            let mut x = x * s;
            for l in t.chars() {
                x = font.write(c, x, (HIGH - y) * s, st.size * s, l.encode_utf8(&mut [0; 4]), colour, clip) + APART * st.size * s;
            }
        };
        let area = |r: &Rect| Area::new(r.left * s, (HIGH - r.top) * s, r.right * s, (HIGH - r.bottom) * s);
        // The title, a step's number, what there is to say.
        text(&mut c, EDGE, 662.0, TITLE, &page.title, WHITE, all);
        c.rect(area(&Rect::new(EDGE, 634.0, p.wide - EDGE, 636.0)), ORANGE, all);
        if !around.step.is_empty() {
            let w = self.words.width(NOTE, &around.step);
            text(&mut c, p.wide - EDGE - w, 660.0, NOTE, &around.step, GREY, all);
        }
        for (i, t) in p.note.iter().enumerate() {
            text(&mut c, EDGE, 610.0 - i as f32 * self.words.line(NOTE), NOTE, t, if around.wrong { WARNS } else { [1.0, 1.0, 1.0, 0.86] }, all);
        }
        // The rows and the help beside them.
        p.panels.iter().for_each(|r| c.rect(area(r), PANEL, all));
        for d in book.draw(page, &p.look, &self.words, 1.0) {
            match d {
                Draw::Box { at, colour, clip } => c.rect(area(&at), colour, area(&clip)),
                Draw::Shape { corners, colour, clip } => c.shape(&corners.map(|q| [q[0] * s, (HIGH - q[1]) * s]), colour, area(&clip)),
                Draw::Text { x, y, style, colour, text: t, clip } => text(&mut c, x, y, style, &t, colour, area(&clip)),
            }
        }
        // How far it is.
        let low = HIGH - px.1 as f32 / s;
        if let Some(done) = around.done {
            let at = |to: f32| area(&Rect::new(EDGE, low + 66.0, EDGE + (p.wide - 2.0 * EDGE) * to, low + 71.0));
            c.rect(at(1.0), [1.0, 1.0, 1.0, 0.16], all);
            c.rect(at(done.clamp(0.0, 1.0)), ORANGE, all);
        }
        // The buttons, from the right; the version.
        let mut x = p.wide - EDGE;
        for (button, what) in around.buttons.iter().rev() {
            let (wb, wt) = (self.words.width(SMALL, button) + 14.0, self.words.width(SMALL, what));
            x -= wt;
            text(&mut c, x, low + 40.0, SMALL, what, [1.0, 1.0, 1.0, 0.9], all);
            x -= wb + 8.0;
            c.rect(area(&Rect::new(x, low + 29.0, x + wb, low + 51.0)), [1.0, 1.0, 1.0, 0.86], all);
            text(&mut c, x + 7.0, low + 40.0, SMALL, button, [0.05, 0.05, 0.06, 1.0], all);
            x -= 26.0;
        }
        text(&mut c, EDGE, low + 40.0, SMALL, &around.version, GREY, all);
        c
    }
}

/// The programs' picture: a flame's glow from which smoke rises in a bow, sparks beside it, on a dark round. (0xAARRGGBB a point, `n` wide and high.)
pub fn icon(n: usize) -> Vec<u32> {
    let f = n as f32;
    let mut out = Vec::with_capacity(n * n);
    // Where the smoke goes: up from the glow, to the right, then back to the left; it widens.
    let way: Vec<[f32; 2]> = (0..=60).map(|k| { let t = k as f32 / 60.0; [0.47 + 0.155 * (t * 4.7 + 0.15).sin() * (0.35 + 0.65 * t), 0.80 - 0.62 * t] }).collect();
    let foot = way[0];
    let sparks: [[f32; 3]; 7] = [[0.33, 0.62, 0.016], [0.66, 0.70, 0.013], [0.29, 0.44, 0.011], [0.71, 0.50, 0.015], [0.38, 0.29, 0.009], [0.62, 0.86, 0.010], [0.30, 0.78, 0.012]];
    for y in 0..n {
        for x in 0..n {
            let (u, v) = ((x as f32 + 0.5) / f, (y as f32 + 0.5) / f);
            // A round, soft at its edge, with a thin rim of light.
            let r = ((u - 0.5).powi(2) + (v - 0.5).powi(2)).sqrt();
            let a = ((0.485 - r) * f + 0.5).clamp(0.0, 1.0);
            let mut p = mix([0.050, 0.055, 0.068], [0.120, 0.122, 0.132], (1.0 - r * 1.6).max(0.0) * 0.8 + 0.12 * clouds(u * 3.0, v * 3.0));
            let rim = (1.0 - ((r - 0.455) / 0.016).powi(2)).max(0.0);
            (0..3).for_each(|i| p[i] += mix(EMBER, SPARK, 1.0 - v)[i] * rim * 0.80);
            // The smoke: the nearest place on its way.
            let (mut near, mut t) = (f32::MAX, 0.0f32);
            for (k, w) in way.windows(2).enumerate() {
                let (d, e) = ([w[1][0] - w[0][0], w[1][1] - w[0][1]], [u - w[0][0], v - w[0][1]]);
                let s = ((d[0] * e[0] + d[1] * e[1]) / (d[0] * d[0] + d[1] * d[1])).clamp(0.0, 1.0);
                let away = ((e[0] - d[0] * s).powi(2) + (e[1] - d[1] * s).powi(2)).sqrt();
                if away < near {
                    (near, t) = (away, (k as f32 + s) / 60.0);
                }
            }
            let wide = (0.030 + 0.115 * t) * (0.80 + 0.45 * clouds(u * 7.0 + 3.0, v * 7.0)) * (1.0 - 0.35 * (t - 0.75).max(0.0) * 4.0).max(0.2);
            let body = (1.0 - (near / wide).powi(2)).clamp(0.0, 1.0).powf(0.7);
            // (Lit from the glow below, light grey above, darker on its right.)
            let fire = (1.0 - t * 2.3).max(0.0).powi(2);
            let light = 0.86 + 0.22 * ((way[(t * 60.0) as usize][0] - u) / wide.max(0.01)).clamp(-1.0, 1.0);
            let colour = mix([0.80, 0.81, 0.84].map(|c| c * light), [1.0, 0.56, 0.18], fire);
            p = mix(p, colour, body * (0.94 - 0.30 * t));
            // The glow, and the sparks.
            let d = ((u - foot[0]).powi(2) + ((v - foot[1]) * 1.15).powi(2)).sqrt();
            let heart = (1.0 - d / 0.085).max(0.0).powf(0.6);
            let halo = (0.10 / (d + 0.10)).powi(3) * 0.95;
            (0..3).for_each(|i| p[i] += EMBER[i] * halo + mix(SPARK, [1.0; 3], 0.5)[i] * heart);
            for [sx, sy, sr] in sparks {
                let d = ((u - sx).powi(2) + (v - sy).powi(2)).sqrt();
                let much = (1.0 - (d / sr).powi(2)).max(0.0) + (sr / (d + sr)).powi(3) * 0.35;
                (0..3).for_each(|i| p[i] += mix(EMBER, SPARK, 0.6)[i] * much);
            }
            let q = p.map(|c| (c.clamp(0.0, 1.0) * 255.0 + 0.5) as u32);
            out.push(((a * 255.0 + 0.5) as u32) << 24 | q[0] << 16 | q[1] << 8 | q[2]);
        }
    }
    out
}
