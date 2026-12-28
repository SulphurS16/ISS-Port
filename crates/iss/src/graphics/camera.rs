//! Where the game's picture is seen from, and what a frame's programs are given that follows from it, made anew for another camera
//! (`docs/ENGINE.md`, "Where the camera is in a frame's constants").
//!
//! Points are rows: a place times a matrix. The engine gives places less the camera's, and matrices from there into the picture; a depth is
//! 10 over the distance ahead. Most blocks are of a few kinds, known by the slot they are bound to (`kind`). A step's own constants are
//! looked through for what the old camera would have put there: that can't be anything else, to five digits.

use std::sync::Arc;

pub type V3 = [f64; 3];
type M3 = [V3; 3];
pub type M4 = [[f64; 4]; 4];

/// Bytes of the engine's main view that are read.
pub const VIEW: usize = 0x5bc;

#[derive(Clone, Debug, PartialEq)]
pub struct Camera {
    /// The game's camera itself: ahead, left, up, and where it stands.
    pub own: [V3; 4],
    /// What the picture is drawn from, which sways a little on top of that: to the right, up, ahead, and where it stands.
    pub right: V3,
    pub up: V3,
    pub ahead: V3,
    pub place: V3,
    /// One over the tangents of half the angles it sees.
    pub scale: [f64; 2],
    /// How far the picture is shifted for the smoothing over two frames, in halves of it.
    pub shift: [f64; 2],
    /// The two numbers a depth is made with.
    pub depth: [f64; 2],
}

fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn plus(a: V3, b: V3, k: f64) -> V3 {
    std::array::from_fn(|i| a[i] + k * b[i])
}
fn by(a: V3, k: f64) -> V3 {
    a.map(|x| x * k)
}
fn times(a: &M4, b: &M4) -> M4 {
    std::array::from_fn(|r| std::array::from_fn(|c| (0..4).map(|k| a[r][k] * b[k][c]).sum()))
}
/// A row times three rows.
fn across(v: V3, m: &M3) -> V3 {
    std::array::from_fn(|c| (0..3).map(|k| v[k] * m[k][c]).sum())
}
fn dots(a: &M3, b: &M3) -> M3 {
    std::array::from_fn(|r| across(a[r], b))
}
fn cross(a: V3, b: V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
fn one(a: V3) -> V3 {
    by(a, 1.0 / dot(a, a).sqrt().max(1e-12))
}
fn thirds(m: &M4) -> M3 {
    std::array::from_fn(|r| [m[r][0], m[r][1], m[r][2]])
}
/// What goes with rows turned about an axis (of length one) by an angle.
fn about(axis: V3, angle: f64) -> M3 {
    let (s, c) = angle.sin_cos();
    std::array::from_fn(|r| {
        let e: V3 = std::array::from_fn(|k| (k == r) as u32 as f64);
        plus(plus(by(e, c), cross(axis, e), s), axis, (1.0 - c) * axis[r])
    })
}
/// The axis and angle of a turn of rows.
fn turn_of(m: &M3) -> (V3, f64) {
    let cos = ((m[0][0] + m[1][1] + m[2][2] - 1.0) / 2.0).clamp(-1.0, 1.0);
    let axis = [m[1][2] - m[2][1], m[2][0] - m[0][2], m[0][1] - m[1][0]];
    // (By its sine where it is small: its cosine says little there.)
    let sin = dot(axis, axis).sqrt() / 2.0;
    (one(axis), if sin < 1e-12 { 0.0 } else { sin.atan2(cos) })
}
fn moved(d: V3) -> M4 {
    std::array::from_fn(|r| std::array::from_fn(|c| if r == 3 && c < 3 { d[c] } else { (r == c) as u32 as f64 }))
}
fn back(m: &M4) -> M4 {
    let mut a: [[f64; 8]; 4] = std::array::from_fn(|r| std::array::from_fn(|c| if c < 4 { m[r][c] } else { (c - 4 == r) as u32 as f64 }));
    for c in 0..4 {
        let p = (c..4).max_by(|x, y| a[*x][c].abs().total_cmp(&a[*y][c].abs())).unwrap_or(c);
        a.swap(c, p);
        let d = a[c][c];
        a[c].iter_mut().for_each(|x| *x /= d);
        let row = a[c];
        for (r, l) in a.iter_mut().enumerate().filter(|(r, _)| *r != c) {
            let _ = r;
            let k = l[c];
            l.iter_mut().zip(row).for_each(|(x, y)| *x -= k * y);
        }
    }
    std::array::from_fn(|r| std::array::from_fn(|c| a[r][c + 4]))
}
fn row(v: &[f32], at: usize) -> V3 {
    std::array::from_fn(|i| v[at + i] as f64)
}
fn matrix(v: &[f32], at: usize) -> M4 {
    std::array::from_fn(|r| std::array::from_fn(|c| v[at + 4 * r + c] as f64))
}
fn put(v: &mut [f32], at: usize, x: &[f64]) {
    x.iter().enumerate().for_each(|(i, x)| v[at + i] = *x as f32);
}
fn put_matrix(v: &mut [f32], at: usize, m: &M4) {
    m.iter().enumerate().for_each(|(r, l)| put(v, at + 4 * r, l));
}
fn near(a: &[f64], b: &[f64], e: f64) -> bool {
    a.iter().zip(b).all(|(a, b)| (a - b).abs() < e)
}
fn some(v: &[f32]) -> bool {
    v.iter().any(|x| *x != 0.0) && v.iter().all(|x| x.is_finite())
}

/// Turns planes around a view (each a way inwards, and how far along that it lies from the world's middle) outwards by so many degrees, about where the camera
/// stands. `ahead`: where it looks.
pub fn open(planes: &mut [[f32; 4]], ahead: [f32; 3], place: [f32; 3], degrees: f64) {
    let (s, c) = degrees.to_radians().sin_cos();
    let (a, at) = (ahead.map(|x| x as f64), place.map(|x| x as f64));
    for p in planes {
        let n = [p[0] as f64, p[1] as f64, p[2] as f64];
        // Along the plane, ahead: that way it opens.
        let along = one(plus(a, n, -dot(a, n)));
        let n = one(plus(by(n, c), along, s));
        *p = [n[0] as f32, n[1] as f32, n[2] as f32, dot(n, at) as f32];
    }
}
fn transposed(m: &M3) -> M3 {
    std::array::from_fn(|r| std::array::from_fn(|c| m[c][r]))
}

/// How a thing went from the frame before to this one: about where it stands (less the camera's place), and by how much.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Went {
    at: V3,
    way: V3,
    axis: V3,
    angle: f64,
}
/// Further than this in one frame (3 m), a thing was put somewhere else.
const FAR: f64 = 300.0;
/// Turned by more than this in one frame, nothing says about which axis.
const FAST: f64 = 0.8;
impl Went {
    /// By where it stands now and stood before: from the thing to places less the camera's of now. None: it was put somewhere else.
    fn of(now: &M4, before: &M4) -> Option<Went> {
        let (at, was) = ([now[3][0], now[3][1], now[3][2]], [before[3][0], before[3][1], before[3][2]]);
        let way = plus(at, was, -1.0);
        let size = |m: &M4| thirds(m).iter().map(|r| dot(*r, *r)).fold(0.0, f64::max);
        if !(dot(way, way) < FAR * FAR) || size(before) < 1e-12 {
            return None;
        }
        let mut b = *before;
        b[3] = [0.0, 0.0, 0.0, 1.0];
        let turn = dots(&thirds(&back(&b)), &thirds(now));
        let even = (0..3).all(|r| (0..3).all(|c| (dot(turn[r], turn[c]) - (r == c) as u32 as f64).abs() < 0.02));
        let (axis, angle) = turn_of(&turn);
        // (It grew, or turns too fast: its way alone.)
        Some(if even && angle <= FAST { Went { at, way, axis, angle } } else { Went { at, way, axis: [1.0, 0.0, 0.0], angle: 0.0 } })
    }
    /// By where it stands now and stands in the frame to come, both less the camera's place of now: the whole way between them.
    pub fn towards(now: &M4, next: &M4) -> Option<Went> {
        Some(Went { at: [now[3][0], now[3][1], now[3][2]], ..Went::of(next, now)? })
    }
    /// As it went, so many times as far.
    pub fn times(&self, k: f64) -> Went {
        Went { way: by(self.way, k), angle: self.angle * k, ..*self }
    }
    /// What takes places on it, less the camera's, a part `f` of that further.
    fn on(&self, f: f64) -> M4 {
        let t = about(self.axis, self.angle * f);
        let way = plus(plus(self.at, across(self.at, &t), -1.0), self.way, f);
        std::array::from_fn(|r| if r < 3 { [t[r][0], t[r][1], t[r][2], 0.0] } else { [way[0], way[1], way[2], 1.0] })
    }
}
/// A light with a map of the shadows it casts: the place its numbers count from, and its matrix into that map for places less that one.
#[derive(Clone, Copy, Debug)]
pub struct Light {
    pub place: V3,
    into: M4,
}
impl Light {
    /// So many of the numbers of the engine's view of it.
    pub const NUMBERS: usize = 0x470 / 4;
    /// By that view. None: nothing is set there.
    pub fn of(v: &[f32]) -> Option<Light> {
        let into = matrix(v.get(0x430 / 4..0x470 / 4).filter(|m| some(m))?, 0);
        Some(Light { place: row(v, 0x420 / 4), into })
    }
    /// Its place and its matrix, for a test's file.
    pub fn numbers(&self) -> Vec<f32> {
        self.place.iter().chain(self.into.iter().flatten()).map(|x| *x as f32).collect()
    }
}
/// Things that moved, as they are drawn into maps of shadows.
#[derive(Default)]
pub struct Casts {
    /// From places less the camera's into each map.
    into: Vec<M4>,
    /// By the first number of its last row: what a thing is drawn with in one of them; what takes it to its place less the camera's; which map; how it goes;
    /// what it is drawn with in the picture.
    all: Vec<(M4, M4, usize, Went, Drawn)>,
}
impl Casts {
    pub fn new(went: &Moving, lights: &[Light], from: &Camera) -> Casts {
        if lights.is_empty() || went.is_empty() {
            return Casts::default();
        }
        let away = back(&from.matrix(from.shift));
        let into: Vec<M4> = lights.iter().map(|l| times(&moved(plus(from.place, l.place, -1.0)), &l.into)).collect();
        let mut all = Vec::with_capacity(went.len() * into.len());
        for (key, w) in went {
            let now = times(&matrix(&key.map(f32::from_bits), 0), &away);
            all.extend(into.iter().enumerate().map(|(i, l)| (times(&now, l), now, i, *w, *key)));
        }
        all.sort_unstable_by(|a, b| a.0[3][0].total_cmp(&b.0[3][0]));
        Casts { into, all }
    }
    /// Which of them these sixteen numbers draw.
    pub fn find(&self, v: &[f32]) -> Option<usize> {
        if self.all.is_empty() || !some(v) {
            return None;
        }
        let m = matrix(v, 0);
        let size = |r: &[f64; 4]| r.iter().fold(0.0f64, |a, x| a.max(x.abs()));
        // (A few millimetres in a map of twenty metres.)
        let e = 2e-4 * size(&m[3]);
        let from = self.all.partition_point(|x| x.0[3][0] < m[3][0] - e);
        let l = self.all[from..].iter().take_while(|x| x.0[3][0] <= m[3][0] + e);
        l.enumerate().find(|(_, x)| near(&x.0[3], &m[3], e) && (0..3).all(|r| near(&x.0[r], &m[r], 2e-3 * size(&m[r]) + 1e-9))).map(|(i, _)| from + i)
    }
    /// What that one is drawn with a part `f` of its step further.
    pub fn on(&self, i: usize, f: f64) -> [f32; 16] {
        let (_, now, light, w, _) = &self.all[i];
        let m = times(&times(now, &w.on(f)), &self.into[*light]);
        std::array::from_fn(|k| m[k / 4][k % 4] as f32)
    }
    /// How they go is known better now.
    pub fn go(&mut self, went: &Moving) {
        self.all.iter_mut().for_each(|x| x.3 = went.get(&x.4).copied().unwrap_or(x.3));
    }
    /// How many there are, for the log.
    pub fn len(&self) -> usize {
        self.all.len()
    }
}
/// A lamp with a glare. The card counts how much is seen of a small shape in its place, and the glare, a round light laid over the picture, is as bright:
/// all that is given for it is a point of the picture. Where the lamp stands is found by the shape that was drawn there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lamp {
    /// Where it stands, less the camera's place (of one in the mirror image, where that image stands).
    pub stands: V3,
    pub mirrored: bool,
    /// How the thing went that it hangs on.
    pub with: Option<Went>,
}
/// Further from a thing's middle than this (6 m), a lamp doesn't hang on it.
const HANGS: f64 = 600.0;
impl Lamp {
    /// By the matrix that takes its shape into the picture. None: these numbers are something else.
    pub fn of(v: &[f32], from: &Camera) -> Option<Lamp> {
        let g = times(&matrix(v.get(..16).filter(|v| some(v))?, 0), &back(&from.matrix(from.shift)));
        let t = thirds(&g);
        let fits = (0..3).all(|r| g[r][3].abs() <= 1e-3 * dot(t[r], t[r]).sqrt()) && (g[3][3] - 1.0).abs() < 2e-3;
        fits.then(|| Lamp { stands: [g[3][0], g[3][1], g[3][2]], mirrored: dot(cross(t[0], t[1]), t[2]) < 0.0, with: None })
    }
    /// Where it is a part `f` of its thing's next step further.
    fn on(&self, f: f64) -> V3 {
        self.with.map_or(self.stands, |w| changed(self.stands, &w.on(f)))
    }
    /// Finds out how it got there: `before` are the places of the lamps in the frame before, less the camera's of now.
    pub fn follow<'a>(&mut self, before: &[V3], things: impl Iterator<Item = &'a Went>) {
        let apart = |a: V3, b: V3| dot(plus(a, b, -1.0), plus(a, b, -1.0)).sqrt();
        let near = |p: V3| before.iter().map(|b| apart(*b, p)).fold(f64::MAX, f64::min);
        if near(self.stands) < 0.3 {
            return;
        }
        // (What hangs on a thing was where that thing's step came from.)
        let with = things.filter(|w| apart(w.at, self.stands) < HANGS).map(|w| (w, near(changed(self.stands, &w.on(-1.0))))).filter(|x| x.1 < 3.0);
        self.with = with.min_by(|a, b| a.1.total_cmp(&b.1)).map(|x| *x.0);
    }
    /// The mirror image of one that went so: up and down the other way round.
    pub fn mirrors(&mut self, other: &Lamp) {
        self.with = other.with.map(|w| {
            let turn = |a: V3| [a[0], a[1], -a[2]];
            // (Of an axis and a way round it: the image turns the other way round the image of the axis.)
            Went { at: plus(self.stands, turn(plus(w.at, other.stands, -1.0)), 1.0), way: turn(w.way), axis: turn(w.axis), angle: -w.angle }
        });
    }
}
fn changed(p: V3, m: &M4) -> V3 {
    std::array::from_fn(|c| (0..3).map(|k| p[k] * m[k][c]).sum::<f64>() + m[3][c])
}
/// Where a place less a camera's is in its picture, in parts of it from the upper left. None: behind it.
fn on_picture(p: V3, into: &M4) -> Option<[f64; 2]> {
    let c: [f64; 4] = std::array::from_fn(|c| (0..3).map(|k| p[k] * into[k][c]).sum::<f64>() + into[3][c]);
    (c[3] > 1e-3).then(|| [0.5 + 0.5 * c[0] / c[3], 0.5 - 0.5 * c[1] / c[3]])
}
/// Which of these lamps the glare at this point of the picture is.
pub fn whose(at: &[f32], lamps: &[Lamp], from: &Camera) -> Option<Lamp> {
    let into = from.matrix(from.shift);
    let off = |l: &Lamp| on_picture(l.stands, &into).map_or(f64::MAX, |p| (p[0] - at[0] as f64).hypot(p[1] - at[1] as f64));
    lamps.iter().map(|l| (l, off(l))).filter(|x| x.1 < 1e-3).min_by(|a, b| a.1.total_cmp(&b.1)).map(|x| *x.0)
}
/// The matrix into the picture a thing is drawn with, to the last bit: every step that draws it has the same.
pub type Drawn = [u32; 16];
/// Bones a part `f` of their last step further (three rows of four each, in the world); one that was put somewhere else stays. `way`: how far the
/// first one goes, where that is known: the others go on as they went to it.
pub fn bones_on(now: &[f32], before: &[f32], f: f32, way: Option<V3>) -> Vec<f32> {
    let far = |a: &[f32], b: &[f32]| [3, 7, 11].iter().any(|i| !((a[*i] - b[*i]).abs() < FAR as f32));
    let more: V3 = way.map_or([0.0; 3], |w| std::array::from_fn(|k| w[k] - f as f64 * (now[4 * k + 3] - before[4 * k + 3]) as f64));
    let bone = |a: &[f32], b: &[f32]| -> [f32; 12] {
        let still = far(a, b);
        std::array::from_fn(|i| {
            let on = if still { a[i] } else { a[i] + f * (a[i] - b[i]) };
            if i % 4 == 3 { (on as f64 + more[i / 4]) as f32 } else { on }
        })
    };
    now.chunks_exact(12).zip(before.chunks_exact(12)).flat_map(|(a, b)| bone(a, b)).collect()
}

/// Bones a part `f` of the way from where they are to where the frame to come has them; one that is put somewhere else in it stays.
/// (Number by number: every point of a limb goes straight from one place to the other. That is off by a centimetre where an arm swings as fast as it can at 60
/// frames a second; carried on as it went, it was drawn long.)
pub fn bones_between(now: &[f32], next: &[f32], f: f32) -> Vec<f32> {
    let bone = |a: &[f32], b: &[f32]| -> [f32; 12] {
        let far = [3, 7, 11].iter().any(|i| !((a[*i] - b[*i]).abs() < FAR as f32));
        std::array::from_fn(|i| if far { a[i] } else { a[i] + f * (b[i] - a[i]) })
    };
    now.chunks_exact(12).zip(next.chunks_exact(12)).flat_map(|(a, b)| bone(a, b)).collect()
}
/// What takes a thing to its place less the camera's, by what it is drawn with in the picture.
pub struct Back(M4);
impl Back {
    pub fn of(from: &Camera) -> Back {
        Back(back(&from.matrix(from.shift)))
    }
    pub fn place(&self, drawn: &Drawn) -> M4 {
        times(&matrix(&drawn.map(f32::from_bits), 0), &self.0)
    }
}
/// Four rows from the engine's list, less one camera's place, as they are less another's.
pub fn less(rows: &[f32; 16], its: &Camera, other: &Camera) -> M4 {
    let mut m = matrix(rows, 0);
    (0..3).for_each(|r| m[r][3] = 0.0);
    m[3][3] = 1.0;
    times(&m, &moved(plus(its.place, other.place, -1.0)))
}

impl Camera {
    /// The engine's main view, as it stands in memory. None: nothing is set there yet.
    pub fn of(view: &[u8]) -> Option<Camera> {
        let v: Vec<f32> = view.as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b)).collect();
        let v = v.get(..VIEW / 4)?;
        // (Its bounds, left and bottom, say how far it is shifted. The matrix without that is a frame late when the shift comes or goes: it is
        // taken out of the one with it.)
        let shift = [-1.0 - v[0x5ac / 4] as f64, -1.0 - v[0x5b0 / 4] as f64];
        let m = matrix(v, 0x430 / 4);
        let ahead: V3 = std::array::from_fn(|r| m[r][3]);
        let column = |c: usize| -> V3 { std::array::from_fn(|r| m[r][c] - shift[c] * ahead[r]) };
        let scale = [0, 1].map(|c| dot(column(c), column(c)).sqrt());
        let own = std::array::from_fn(|r| row(v, 0x100 / 4 + 4 * r));
        let unit = |a: V3| (dot(a, a) - 1.0).abs() < 1e-2;
        if !(unit(ahead) && (0..3).all(|r| unit(own[r])) && scale.iter().all(|s| (0.05..100.0).contains(s)) && shift.iter().all(|s| s.abs() < 0.1)) {
            return None;
        }
        Some(Camera { own, right: by(column(0), 1.0 / scale[0]), up: by(column(1), 1.0 / scale[1]), ahead, place: row(v, 0x420 / 4), scale, shift, depth: [v[0x1e8 / 4] as f64, v[0x1f8 / 4] as f64] })
    }
    /// How far apart two cameras are, and by how many degrees they are turned.
    pub fn apart(&self, b: &Camera) -> (f64, f64) {
        let d = plus(b.place, self.place, -1.0);
        let turn = dots(&transposed(&self.ways()), &b.ways());
        (dot(d, d).sqrt(), turn_of(&turn).1.to_degrees())
    }
    /// The camera a part `f` of the way to another, with this shift.
    pub fn between(&self, b: &Camera, f: f64, shift: [f64; 2]) -> Camera {
        // Turned about the axis from one to the other, by a part of the angle.
        let ways = |a: M3, b: M3| {
            let (axis, angle) = turn_of(&dots(&transposed(&a), &b));
            dots(&a, &about(axis, angle * f))
        };
        let mix = |a: V3, b: V3| plus(by(a, 1.0 - f), b, f);
        let [right, up, ahead] = ways(self.ways(), b.ways());
        let own = ways([self.own[0], self.own[1], self.own[2]], [b.own[0], b.own[1], b.own[2]]);
        // (What it sees to the sides goes evenly, not one over it.)
        let scale = [0, 1].map(|i| 1.0 / ((1.0 - f) / self.scale[i] + f / b.scale[i]));
        Camera { own: [own[0], own[1], own[2], mix(self.own[3], b.own[3])], right, up, ahead, place: mix(self.place, b.place), scale, shift, depth: self.depth }
    }
    /// The same, swung round a place: so much further to the left about the axis up, and so much further up, in radians.
    pub fn swung(&self, round: V3, left: f64, up: f64) -> Camera {
        // (First up, about its own right; then about the axis that points up.)
        let t = dots(&about(self.right, up), &about([0.0, 0.0, 1.0], left));
        let turn = |v: V3| across(v, &t);
        let place = |p: V3| plus(round, turn(plus(p, round, -1.0)), 1.0);
        Camera { own: [turn(self.own[0]), turn(self.own[1]), turn(self.own[2]), place(self.own[3])], right: turn(self.right), up: turn(self.up), ahead: turn(self.ahead), place: place(self.place), ..self.clone() }
    }
    /// The place ahead that lies as far off as this one does, along the way it looks.
    pub fn ahead_at(&self, of: V3) -> V3 {
        let far = dot(plus(of, self.place, -1.0), self.ahead).clamp(0.0, 1000.0);
        plus(self.place, self.ahead, far)
    }
    /// From a place less the camera's into the picture.
    fn matrix(&self, shift: [f64; 2]) -> M4 {
        std::array::from_fn(|r| {
            if r == 3 {
                return [0.0, 0.0, self.depth[1], 0.0];
            }
            let a = self.ahead[r];
            [self.scale[0] * self.right[r] + shift[0] * a, self.scale[1] * self.up[r] + shift[1] * a, self.depth[0] * a, a]
        })
    }
    /// From the picture (across and up from its middle in halves of it, depth, 1) to a place less the camera's, by one over the distance.
    fn rays(&self, shift: [f64; 2]) -> M4 {
        let (x, y) = (by(self.right, 1.0 / self.scale[0]), by(self.up, 1.0 / self.scale[1]));
        let middle = plus(plus(self.ahead, x, -shift[0]), y, -shift[1]);
        [[x[0], x[1], x[2], 0.0], [y[0], y[1], y[2], 0.0], [0.0, 0.0, 0.0, 1.0 / self.depth[1]], [middle[0], middle[1], middle[2], 0.0]]
    }
    /// Where the game's camera itself stands, from where the picture is drawn from.
    fn eye(&self) -> V3 {
        plus(self.own[3], self.place, -1.0)
    }
    /// Whether these sixteen numbers are its matrix for places less its own.
    pub fn draws_with(&self, v: &[f32]) -> bool {
        v.len() >= 16 && matrix(v, 0).iter().zip(&self.matrix(self.shift)).all(|(a, b)| near(a, b, 1e-4))
    }
    /// Where a place (less the camera's) is on the screen: to the right and up from its middle, in halves of it. None: it lies behind.
    pub fn sees(&self, less: V3) -> Option<[f64; 2]> {
        let far = dot(less, self.ahead);
        (far > 1.0).then(|| [self.scale[0] * dot(less, self.right) / far, self.scale[1] * dot(less, self.up) / far])
    }
    /// The three ways the picture is drawn along.
    fn ways(&self) -> M3 {
        [self.right, self.up, self.ahead]
    }
    /// How far the picture is drawn from where it belongs, in points: to the right, down.
    pub fn off(&self, size: (u32, u32)) -> (f32, f32) {
        ((self.shift[0] * size.0 as f64 / 2.0) as f32, (-self.shift[1] * size.1 as f64 / 2.0) as f32)
    }
    /// The angle it sees from the picture's bottom to its top.
    pub fn angle(&self) -> f32 {
        2.0 * (1.0 / self.scale[1]).atan() as f32
    }
    /// From a point of its picture to where that was in another's, as a program takes it: three rows of four.
    pub fn since(&self, then: &Camera) -> [f32; 12] {
        let m = self.before(then);
        std::array::from_fn(|i| m[i / 4][i % 4] as f32)
    }
    /// From a point of its picture (in parts of it from the upper left, and depth) to where that was in the frame before's: three rows.
    fn before(&self, then: &Camera) -> [[f64; 4]; 3] {
        let to_parts: M4 = [[2.0, 0.0, 0.0, 0.0], [0.0, -2.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [-1.0, 1.0, 0.0, 1.0]];
        let m = times(&times(&to_parts, &self.rays([0.0; 2])), &times(&moved(plus(self.place, then.place, -1.0)), &then.matrix([0.0; 2])));
        std::array::from_fn(|r| {
            std::array::from_fn(|c| match r {
                0 => 0.5 * m[c][0] + 0.5 * m[c][3],
                1 => -0.5 * m[c][1] + 0.5 * m[c][3],
                _ => m[c][3],
            })
        })
    }
}

/// What a block is, by the slot it is bound to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Kind {
    /// The view's constants.
    View,
    /// A thing's constants.
    Thing,
    /// A list of things drawn at once.
    Things,
    /// The same of things drawn for their depth alone.
    Shapes,
    /// Boxes with reflections of their own.
    Boxes,
    /// Lamps like long rectangles.
    Panels,
    /// Lamps that glow in the haze, as points of the picture.
    Glows,
    /// Planes around the boxes, in terms of the picture.
    Planes,
    /// The light program's constants.
    Light,
    /// The sun's shadow map.
    Shadow,
    /// A step's own constants, and those of a few other slots.
    Own,
    /// Corners the game worked out less the camera's place itself (what hides much else, drawn first).
    Corners,
    /// The plane that cuts the mirror image off at the ground, in the picture's space.
    Cut,
}

/// A block bound as constants (else a buffer).
pub const CONSTANTS: u32 = 1 << 31;
/// A list of vertices.
pub const VERTICES: u32 = 1 << 30;
/// Of three numbers each, in the first slot of the vertices' stage.
pub const CORNERS: u32 = VERTICES | 2 << 24 | 12;
/// Four numbers of the port's own: the plane that cuts a pass's triangles (no slot of the game's: `calls::clip_plane`).
pub const CUT: u32 = CONSTANTS | 2 << 24 | 0xff << 16 | 16;
/// What a block noted while it was bound is (`calls::noted`): constants or a buffer, the stage (0 compute, 1 pixels, 2 vertices), the slot,
/// an entry's size. None: nothing in it follows the camera, or only steps read it that are done once.
pub fn kind(what: u32, bytes: u32) -> Option<Kind> {
    if what & VERTICES != 0 {
        return None;
    }
    if what == CUT {
        return Some(Kind::Cut);
    }
    let (stage, slot, entry) = (what >> 24 & 0x3f, what >> 16 & 0xff, what & 0x3fff);
    match (what & CONSTANTS != 0, stage, slot, entry, bytes) {
        (true, 0, 0, _, n) if n as usize == super::tiles::SIZE => Some(Kind::Light),
        (true, 0, ..) => None,
        (true, _, 0, _, 0xf0) => Some(Kind::View),
        (true, _, 1, _, 0x140) => Some(Kind::Thing),
        (true, _, 6, _, 0x330) => Some(Kind::Shadow),
        (true, ..) if bytes % 16 == 0 && bytes <= 0x400 => Some(Kind::Own),
        (true, ..) => None,
        (false, 1 | 2, _, 0xd4, _) => Some(Kind::Things),
        (false, 2, _, 0x48, _) => Some(Kind::Shapes),
        (false, 0, 12, 0xb0, _) | (false, 1, _, 0xb0, _) => Some(Kind::Boxes),
        (false, 0, 15, 0x70, _) | (false, 1, _, 0x70, _) => Some(Kind::Panels),
        (false, 1, 8, 0x18, _) => Some(Kind::Glows),
        (false, 0, 11, 0x60, _) => Some(Kind::Planes),
        _ => None,
    }
}

/// How strongly the motion is blurred, if a step's own constants (0x60 bytes) say nothing but that.
pub fn blur(v: &[f32]) -> Option<f32> {
    (v.len() == 0x18 && v[12] > 0.0 && v.iter().enumerate().all(|(i, x)| i == 12 || *x == 0.0)).then(|| v[12])
}
/// A thing's turn, and its place less the camera's, by its constants.
pub fn stands(v: &[f32]) -> Option<([V3; 3], V3)> {
    let v = v.get(..0x50).filter(|v| some(&v[..12]) && some(&v[12..15]))?;
    let turn = [0, 4, 8].map(|r| row(v, r));
    turn.iter().all(|r| dot(*r, *r) > 0.0).then(|| (turn, row(v, 12)))
}

/// How a thing went, by its constants in a step that draws how far everything moved.
pub fn went(v: &[f32], from: &Camera) -> Option<(Drawn, Went)> {
    let v = v.get(..0x50).filter(|v| some(&v[0x10..0x1c]) && some(&v[0x2c..0x3c]))?;
    // (What the engine has put in its place already, corner by corner, is drawn with the camera's bare matrix, as much else is. What stands beside that is
    // the whole figure's box: nothing to go by.)
    if from.draws_with(&v[0x2c..0x3c]) {
        return None;
    }
    let now = times(&matrix(v, 0x2c), &back(&from.matrix(from.shift)));
    let size = thirds(&now).iter().map(|r| dot(*r, *r)).fold(1.0, f64::max).sqrt();
    if !((0..3).all(|r| now[r][3].abs() < 1e-3 * size) && (now[3][3] - 1.0).abs() < 2e-3) {
        return None;
    }
    let mut before = matrix(v, 0x10);
    (0..4).for_each(|r| before[r][3] = (r == 3) as u32 as f64);
    Some((std::array::from_fn(|i| v[0x2c + i].to_bits()), Went::of(&now, &before)?))
}

/// What a matrix from a thing into the picture says: where the middle of its mesh stood, less the camera's place; how high its own three axes point (the other
/// way round if the camera was a mirrored one); how it went, if it did.
#[derive(Clone, Copy)]
struct Placed {
    stands: V3,
    heights: V3,
    went: Option<Went>,
}

/// Everything that takes a frame's blocks from one camera to another.
/// Things that moved, by what they are drawn with.
pub type Moving = gnm::quick::Map<Drawn, Went>;
/// A thing's turn and its place less the camera's.
pub type Placed3 = ([V3; 3], V3);
/// Where a place (less the camera's) lies in a thing's own space, from where that stands.
fn inside((turn, place): &Placed3, at: V3) -> V3 {
    let from = plus(at, *place, -1.0);
    // (The way back from its three axes, whatever their lengths.)
    let l = [cross(turn[1], turn[2]), cross(turn[2], turn[0]), cross(turn[0], turn[1])];
    let size = dot(turn[0], l[0]);
    l.map(|x| dot(from, x) / size)
}
/// Finds the thing a lamp's halo belongs to: all its block says is where the camera is in that thing's space. Once a frame. (For each picture and each halo all things were gone through until 2026-12-28:
/// several milliseconds a picture where many lamps burn, for which the game waited.)
pub struct Halos {
    /// How far off the camera is there across the thing's third axis, and along it; the thing.
    all: Vec<(f64, f64, Placed3)>,
    eye: V3,
}
impl Halos {
    pub fn new(from: &Camera, things: Vec<Placed3>) -> Halos {
        let eye = from.eye();
        let mut all: Vec<_> = things.into_iter().map(|t| (inside(&t, eye), t)).map(|(p, t)| (p[0].hypot(p[1]), p[2], t)).filter(|x| x.0.is_finite() && x.1.is_finite()).collect();
        all.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
        Halos { all, eye }
    }
    /// Whether these numbers may be a halo's.
    pub fn is_one(v: &[f32]) -> bool {
        if v.len() != 0x30 {
            return false;
        }
        let (first, turned) = (row(v, 0x24), v[0x2b] as f64);
        first[0] > 0.0 && first[1].abs() <= 1e-2 * first[0] && (v[0x18] as f64 - turned.cos()).abs() <= 1e-3 && (v[0x19] as f64 - turned.sin()).abs() <= 1e-3
    }
    pub fn whose(&self, v: &[f32]) -> Option<&Placed3> {
        if !Halos::is_one(v) {
            return None;
        }
        let ([r, _, z], turned) = (row(v, 0x24), v[0x2b] as f64);
        let from = self.all.partition_point(|x| x.0 <= r * (1.0 - 2e-3));
        self.all[from..].iter().take_while(|x| x.0 < r * (1.0 + 2e-3)).find(|x| {
            let p = inside(&x.2, self.eye);
            (x.1 - z).abs() < 2e-3 * r && (p[1].atan2(p[0]) - turned).sin().abs() < 5e-3
        }).map(|x| &x.2)
    }
}

pub struct Follow {
    from: Camera,
    to: Camera,
    /// How far the camera moved.
    d: V3,
    /// Into the pictures; what there is of a picture's place there; from the old picture's to the new one's.
    into: [M4; 2],
    out: M4,
    across: M4,
    /// From places less the old camera's into the new picture.
    onto: M4,
    /// For planes in terms of the picture, in halves of it and in its points.
    planes: M4,
    pub points: M4,
    /// From the view before into this one's terms, old and new, and the way back from the picture to that one's.
    then: Option<([M4; 2], [[[f64; 4]; 3]; 2])>,
    /// Where the cameras of the pictures before stood.
    places: Option<(V3, V3)>,
    /// The time from the picture before to the frame's, over that to the new one: how much stronger the new one's motion is blurred.
    pub pace: f64,
    /// How strongly the frame's is (`blur`).
    pub blurred: Option<f32>,
    /// Things that moved, by what they are drawn with, and how far on their next step they are in the new picture and in the one before it.
    pub went: Arc<Moving>,
    pub parts: [f64; 2],
}

impl Follow {
    /// `before`: the cameras of the pictures before the two. `size`: the picture's, in points.
    pub fn new(from: &Camera, to: &Camera, before: Option<(&Camera, &Camera)>, size: (u32, u32)) -> Follow {
        let d = plus(to.place, from.place, -1.0);
        let into = [from, to].map(|c| c.matrix(c.shift));
        let out = back(&into[0]);
        let planes = times(&times(&to.rays(to.shift), &moved(d)), &back(&from.rays(from.shift)));
        let (w, h) = (size.0.max(1) as f64, size.1.max(1) as f64);
        let halves: M4 = [[2.0 / w, 0.0, 0.0, 0.0], [0.0, -2.0 / h, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [-1.0, 1.0, 0.0, 1.0]];
        let then = before.map(|(a, b)| {
            let seen = |now: &Camera, then: &Camera| times(&moved(plus(now.place, then.place, -1.0)), &then.matrix(now.shift));
            ([seen(from, a), seen(to, b)], [from.before(a), to.before(b)])
        });
        let onto = times(&moved(by(d, -1.0)), &into[1]);
        Follow { d, into, out, across: times(&out, &onto), onto, planes, points: times(&times(&halves, &planes), &back(&halves)), then, places: before.map(|(a, b)| (a.place, b.place)), pace: 1.0, blurred: None, went: Default::default(), parts: [0.0; 2], from: from.clone(), to: to.clone() }
    }
    pub fn moved(&self) -> V3 {
        self.d
    }

    /// What a block has of the camera before, where that isn't the one it is taken for: by how much, at most (for a test).
    pub fn another(&self, k: Kind, v: &[f32]) -> Option<f64> {
        let (seen, before) = self.then.as_ref()?;
        let most = |l: &mut dyn Iterator<Item = (f64, f64)>| l.map(|(a, b)| (a - b).abs()).fold(0.0, f64::max);
        let d = match k {
            Kind::View if some(&v[16..32]) => most(&mut (0..12).map(|i| (v[16 + i] as f64, seen[0][i / 4][i % 4]))),
            Kind::Own if matches!(v.len(), 0x18 | 0x38) && blur(v).is_none() && some(&v[..12]) => most(&mut (0..12).filter(|i| i % 4 < 3).map(|i| (v[i] as f64, before[0][i / 4][i % 4]))),
            _ => return None,
        };
        (d > 1e-3).then_some(d)
    }
    /// Makes a block anew. False: nothing in it changed.
    pub fn block(&self, k: Kind, v: &mut [f32]) -> bool {
        let entries = |v: &mut [f32], n: usize, f: &dyn Fn(&mut [f32])| {
            v.chunks_exact_mut(n).for_each(f);
            v.len() >= n
        };
        match k {
            Kind::View => self.view(v),
            Kind::Thing => self.thing(v),
            Kind::Things => entries(v, 0xd4 / 4, &|v| {
                if let Some(p) = self.placed(v, 9) {
                    self.stood(v, 0x94 / 4, &p, [v[2], v[5], v[8]]);
                    if let Some(w) = p.went {
                        self.on(v, [0, 3, 6], Some(0x94 / 4), &w);
                    }
                }
            }),
            // (Most are for shadow maps, which stay.)
            Kind::Shapes => {
                let mut did = false;
                v.chunks_exact_mut(0x48 / 4).for_each(|v| did |= self.placed(v, 0).is_some());
                did
            }
            Kind::Boxes => entries(v, 0xb0 / 4, &|v| {
                // (Into the box, its middle, into its inside: turns of three rows of three, with their ways behind them.)
                self.onward(v, 0, 9);
                self.less(v, 29, 1.0);
                self.onward(v, 32, 41);
            }),
            Kind::Panels => entries(v, 0x70 / 4, &|v| self.onward(v, 0, 9)),
            // (Those whose lamp isn't known: `glare`. How far away they are isn't known then.)
            Kind::Glows => entries(v, 0x18 / 4, &|v| {
                if let Some(at) = self.seen([v[0] as f64, v[1] as f64]) {
                    put(v, 0, &at);
                }
            }),
            Kind::Planes => entries(v, 4, &|v| {
                // (Its last number stands on the other side.)
                let p = [v[0] as f64, v[1] as f64, v[2] as f64, -v[3] as f64];
                let q: [f64; 4] = std::array::from_fn(|r| (0..4).map(|k| self.points[r][k] * p[k]).sum());
                put(v, 0, &[q[0], q[1], q[2], -q[3]]);
            }),
            Kind::Light => self.light(v),
            // (One map's way in, the sun's round or a lamp's; and the four lamps' behind it.)
            Kind::Shadow => [0x80, 0x1b0, 0x1f0, 0x230, 0x270].into_iter().fold(false, |did, at| did | self.into_map(v, at / 4)),
            Kind::Own => self.own(v),
            Kind::Corners => entries(v, 3, &|v| self.less(v, 0, 1.0)),
            // (How far a point of the picture is from it stays, seen from the new one. The mirrored camera's way from picture to picture is the
            // camera's own: both turn over what lies between.)
            Kind::Cut => entries(v, 4, &|v| {
                let back = back(&self.across);
                let p: [f64; 4] = std::array::from_fn(|k| v[k] as f64);
                let q: [f64; 4] = std::array::from_fn(|r| (0..4).map(|k| back[r][k] * p[k]).sum());
                put(v, 0, &q);
            }),
        }
    }
    /// A place less the camera's, less what the camera moved (`up`: -1 where the camera is a mirrored one, below the ground).
    fn less(&self, v: &mut [f32], at: usize, up: f64) {
        let d = [self.d[0], self.d[1], self.d[2] * up];
        put(v, at, &plus(row(v, at), d, -1.0));
    }
    /// From places less the camera's into a map of shadows: four rows, the last one the way. A lamp's map is seen from where it stands, so the way has all four
    /// numbers. (The fourth was left out until 2026-12-26: right for the sun's, but whatever a lamp shines on fell into its own shadow as soon as the camera rose
    /// or sank by some centimetres in a picture between. The owner saw a floor go dark.)
    fn into_map(&self, v: &mut [f32], at: usize) -> bool {
        if !some(&v[at..at + 12]) {
            return false;
        }
        let m = matrix(v, at);
        let way: [f64; 4] = std::array::from_fn(|c| m[3][c] + (0..3).map(|r| self.d[r] * m[r][c]).sum::<f64>());
        put(v, at + 12, &way);
        true
    }
    /// The way of a turn that takes a place less the camera's: longer by what the camera moved.
    fn onward(&self, v: &mut [f32], turn: usize, way: usize) {
        let m: M3 = std::array::from_fn(|r| row(v, turn + 3 * r));
        put(v, way, &plus(row(v, way), across(self.d, &m), 1.0));
    }
    /// Whose matrix this is, if it moved.
    fn went(&self, v: &[f32], at: usize) -> Option<Went> {
        if self.went.is_empty() {
            return None;
        }
        self.went.get(&std::array::from_fn(|i| v[at + i].to_bits())).copied()
    }
    /// A thing's turn (three rows, from these numbers on) and place as far on its next step as the new picture is.
    fn on(&self, v: &mut [f32], turn: [usize; 3], place: Option<usize>, w: &Went) {
        let t = about(w.axis, w.angle * self.parts[0]);
        for r in turn {
            put(v, r, &across(row(v, r), &t));
        }
        if let Some(p) = place {
            put(v, p, &plus(row(v, p), w.way, self.parts[0]));
        }
    }
    /// A matrix from a thing into the picture. Some: it was the camera's (or a mirrored one's).
    fn placed(&self, v: &mut [f32], at: usize) -> Option<Placed> {
        if !some(&v[at..at + 16]) {
            return None;
        }
        let m = matrix(v, at);
        // Where the thing stands: only if it was the camera's is that a turn and a way.
        // (Each row by its own length: these may be any numbers at all, and behind a step's few own ones lies what the ring held before, the end of
        // another thing's matrix for one.)
        let g = times(&m, &self.out);
        let turn = |r: usize| [g[r][0], g[r][1], g[r][2]];
        if !((0..3).all(|r| g[r][3].abs() <= 1e-3 * dot(turn(r), turn(r)).sqrt()) && (g[3][3] - 1.0).abs() < 2e-3) {
            return None;
        }
        let went = self.went(v, at);
        put_matrix(v, at, &match went {
            Some(w) => times(&times(&g, &w.on(self.parts[0])), &self.onto),
            None => times(&m, &self.across),
        });
        Some(Placed { stands: [g[3][0], g[3][1], g[3][2]], heights: [g[0][2], g[1][2], g[2][2]], went })
    }
    /// A thing's place less the camera's, by where its matrix says it stood; `heights`: how high its own three axes point, by its turn beside that place. The
    /// answer: -1 for a mirrored camera's, below the ground: up and down are the other way round in its matrix.
    /// (By the axes, not by the places: a thing's corners are given from the middle of its mesh, which for a tree trunk is metres from where it stands. By
    /// how high both are, a trunk was taken for a mirrored one at some heights of the camera, and sank by twice what that had risen.)
    fn stood(&self, v: &mut [f32], at: usize, m: &Placed, heights: [f32; 3]) -> f64 {
        let (p, stands) = (row(v, at), m.stands);
        let h = heights.map(|x| x as f64);
        let same = dot(h, m.heights) / (dot(h, h) * dot(m.heights, m.heights)).sqrt();
        let up = match same {
            s if s > 0.9 => 1.0,
            s if s < -0.9 => -1.0,
            // (What stands there isn't this thing's turn.)
            _ if (stands[2] - p[2]).abs() <= (stands[2] + p[2]).abs() => 1.0,
            _ => -1.0,
        };
        // (Some are still less the place the camera had in the frame before.)
        let late = |b: &(V3, V3)| near(&plus([p[0], p[1], p[2] * up], stands, -1.0), &plus(self.from.place, b.0, -1.0), 0.05) && !near(&p[..2], &stands[..2], 0.05);
        match self.places.as_ref().filter(|b| late(b)) {
            Some(b) => {
                let d = plus(b.1, b.0, -1.0);
                put(v, at, &plus(p, [d[0], d[1], d[2] * up], -1.0));
            }
            None => self.less(v, at, up),
        }
        up
    }
    /// A lamp's glare: where it is on the picture, one over the square of its size there, its colour.
    pub fn glare(&self, v: &mut [f32], lamp: &Lamp) -> bool {
        let there = lamp.on(self.parts[0]);
        let less = plus(there, self.d, -1.0);
        let Some(at) = on_picture(less, &self.into[1]) else { return false };
        put(v, 0, &at);
        v[2] *= (dot(less, less) / dot(lamp.stands, lamp.stands).max(1.0)) as f32;
        true
    }
    /// Where a point of the picture (in parts of it), far away, is in the new one.
    fn seen(&self, at: [f64; 2]) -> Option<[f64; 2]> {
        let (a, b) = (&self.from, &self.to);
        let ray = plus(plus(a.ahead, a.right, (2.0 * at[0] - 1.0) / a.scale[0]), a.up, (1.0 - 2.0 * at[1]) / a.scale[1]);
        let z = dot(ray, b.ahead);
        (z.abs() > 1e-6).then(|| [0.5 + 0.5 * b.scale[0] * dot(ray, b.right) / z, 0.5 - 0.5 * b.scale[1] * dot(ray, b.up) / z])
    }

    fn view(&self, v: &mut [f32]) -> bool {
        let turned = self.into_picture(v, 0);
        let mut did = turned.is_some();
        if let Some((seen, _)) = &self.then
            && some(&v[16..32])
        {
            let m = matrix(v, 16);
            if (0..4).all(|r| near(&m[r], &seen[0][r], if r == 3 { 0.1 } else { 1e-3 })) {
                put_matrix(v, 16, &seen[1]);
                did = true;
            }
        }
        did |= self.eye(v, 32);
        let p = row(v, 48);
        if near(&p, &self.from.place, 0.02) {
            put(v, 48, &self.to.place);
            did = true;
        } else if turned == Some(-1.0) && near(&p[..2], &self.from.place[..2], 0.02) {
            put(v, 48, &[self.to.place[0], self.to.place[1], p[2] - self.d[2]]);
            did = true;
        }
        did
    }
    /// Where the game's camera itself stands: in the world, or from where the picture is drawn from.
    fn eye(&self, v: &mut [f32], at: usize) -> bool {
        let p = row(v, at);
        let new = if near(&p, &self.from.own[3], 0.02) {
            self.to.own[3]
        } else if near(&p, &self.from.eye(), 1e-3) && p != [0.0; 3] {
            self.to.eye()
        } else {
            return false;
        };
        put(v, at, &new);
        true
    }
    /// The camera's own matrix, for places less its own or as they are in the world, or a mirrored one's. Some: found (-1: mirrored).
    fn into_picture(&self, v: &mut [f32], at: usize) -> Option<f64> {
        if !some(&v[at..at + 16]) {
            return None;
        }
        let m = matrix(v, at);
        for up in [1.0, -1.0] {
            let flip = |m: &M4| -> M4 { std::array::from_fn(|r| if r == 2 { m[r].map(|x| x * up) } else { m[r] }) };
            let (old, mut new) = (flip(&self.into[0]), flip(&self.into[1]));
            if !(0..3).all(|r| near(&m[r], &old[r], 1e-4)) {
                continue;
            }
            if !near(&m[3], &old[3], 1e-2) {
                // Places as they are in the world: from its last row, where that camera stands.
                let mut l = m;
                l[3] = std::array::from_fn(|c| m[3][c] - old[3][c]);
                let mut turn = old;
                turn[3] = [0.0, 0.0, 1.0, 0.0];
                let p: [f64; 4] = {
                    let b = back(&turn);
                    std::array::from_fn(|c| (0..4).map(|k| l[3][k] * b[k][c]).sum())
                };
                let p = plus([p[0], p[1], p[2]], [self.d[0], self.d[1], self.d[2] * up], -1.0);
                new = times(&moved(p), &new);
            }
            put_matrix(v, at, &new);
            return Some(up);
        }
        None
    }

    fn thing(&self, v: &mut [f32]) -> bool {
        let now = matrix(v, 0x2c);
        let placed = self.placed(v, 0x2c);
        let up = match placed {
            Some(p) if some(&v[0xc..0xf]) => self.stood(v, 0xc, &p, [v[2], v[6], v[10]]),
            _ => {
                if some(&v[0xc..0xf]) {
                    self.less(v, 0xc, 1.0);
                }
                1.0
            }
        };
        if let Some(w) = placed.and_then(|p| p.went) {
            let rows = |v: &[f32], at: usize| [at, at + 4, at + 8].into_iter().all(|r| some(&v[r..r + 3]));
            if rows(v, 0) {
                self.on(v, [0, 4, 8], some(&v[0xc..0xf]).then_some(0xc), &w);
            }
            if rows(v, 0x20) {
                self.on(v, [0x20, 0x24, 0x28], None, &w);
            }
            // Where it was in the picture before: this frame's place, or as far on as that was.
            if rows(v, 0x10) {
                let was = times(&times(&times(&now, &self.out), &w.on(self.parts[1])), &moved(by(self.d, -1.0)));
                (0..4).for_each(|r| put(v, 0x10 + 4 * r, &was[r][..3]));
            }
        }
        // Its place before, and from it to the camera.
        let was = placed.is_none_or(|p| p.went.is_none());
        for (at, sign) in [(0x1c, 1.0), (0x48, -1.0)].into_iter().filter(|(at, _)| *at != 0x1c || was) {
            if some(&v[at..at + 3]) {
                let d = [self.d[0], self.d[1], self.d[2] * up];
                put(v, at, &plus(row(v, at), d, -sign));
            }
        }
        true
    }

    fn light(&self, v: &mut [f32]) -> bool {
        self.own(&mut v[..0x120 / 4]);
        self.eye(v, 0x70 / 4);
        // The sides of its columns and rows of tiles, planes through where the picture is seen from.
        let (a, b) = (&self.from, &self.to);
        for q in v[0x120 / 4..].as_chunks_mut::<4>().0 {
            let n = row(q, 0);
            if (dot(n, n) - 1.0).abs() > 1e-2 {
                continue;
            }
            let c = [dot(n, a.right) * b.scale[0] / a.scale[0], dot(n, a.up) * b.scale[1] / a.scale[1], dot(n, a.ahead)];
            let n = across(c, &b.ways());
            put(q, 0, &by(n, 1.0 / dot(n, n).sqrt()));
        }
        true
    }

    /// Three rows through the picture: for a step across it, for one down or up, and the one it begins with.
    fn rays(&self, v: &mut [f32], [x, y, first]: [usize; 3]) -> bool {
        if !(some(&v[x..x + 3]) && some(&v[y..y + 3]) && some(&v[first..first + 3])) {
            return false;
        }
        let (a, b) = (&self.from, &self.to);
        let l = [x, y, first].map(|at| row(v, at));
        // (As they are; mirrored; and the sky's, which is higher than the world.)
        for bent in [[1.0, 1.0, 1.0], [1.0, 1.0, -1.0], [1.0, 1.55, 1.0], [1.0, 1.55, -1.0]] {
            let c = l.map(|r| {
                let r = std::array::from_fn(|i| r[i] / bent[i]);
                a.ways().map(|w| dot(r, w))
            });
            let along = |c: V3, i: usize| (0..3).all(|k| k == i || c[k].abs() < 1e-3 * c[i].abs());
            if !(along(c[0], 0) && along(c[1], 1) && (c[2][2] - 1.0).abs() < 2e-3) {
                continue;
            }
            let (across, up) = (by(b.right, 1.0 / b.scale[0]), by(b.up, 1.0 / b.scale[1]));
            let begins = [0, 1].map(|i| c[2][i] * a.scale[i] + a.shift[i] - b.shift[i]);
            let rows = [by(across, c[0][0] * a.scale[0]), by(up, c[1][1] * a.scale[1]), plus(plus(b.ahead, across, begins[0]), up, begins[1])];
            for (at, r) in [x, y, first].into_iter().zip(rows) {
                put(v, at, &std::array::from_fn::<f64, 3, _>(|i| r[i] * bent[i]));
            }
            return true;
        }
        false
    }

    fn own(&self, v: &mut [f32]) -> bool {
        let n = v.len() / 4;
        let mut done = [false; 0x60];
        let mut did = false;
        // Matrices, and rays: four rows, the third for the depth, or three.
        for q in 0..n.min(0x5c) {
            if q + 4 <= n && (self.into_picture(v, 4 * q).is_some() || self.placed(v, 4 * q).is_some()) {
                done[q..q + 4].fill(true);
            } else if q + 4 <= n && near(&matrix(v, 4 * q)[2], &[0.0, 0.0, 0.0, 0.1], 1e-6) && self.rays(v, [4 * q, 4 * q + 4, 4 * q + 12]) {
                done[q..q + 4].fill(true);
            }
        }
        for q in 0..n.min(0x5c) {
            if q + 3 <= n && !done[q..q + 3].contains(&true) && self.rays(v, [4 * q, 4 * q + 4, 4 * q + 8]) {
                done[q..q + 3].fill(true);
            }
        }
        // Where the camera stands, and the ways it looks along.
        let (a, b) = (&self.from, &self.to);
        for q in (0..n.min(0x5c)).filter(|q| !done[*q]) {
            let p = row(v, 4 * q);
            if p == [0.0; 3] {
                continue;
            }
            for sign in [1.0, -1.0] {
                let new = if near(&p, &by(a.place, sign), 0.02) {
                    Some(b.place)
                } else {
                    let ways = a.own[..3].iter().chain(&a.ways()).zip(b.own[..3].iter().chain(&b.ways())).map(|(x, y)| (*x, *y)).collect::<Vec<_>>();
                    ways.iter().find(|(x, _)| near(&p, &by(*x, sign), 3e-5)).map(|x| x.1)
                };
                if let Some(x) = new {
                    put(v, 4 * q, &by(x, sign));
                    did = true;
                }
            }
        }
        did |= done.contains(&true);
        match v.len() * 4 {
            // (The blur's last step has its strength once more.)
            0x10 if self.blurred == Some(v[0]) && v[1..] == [0.0; 3] => {
                v[0] *= self.pace as f32;
                true
            }
            0x20 => did | self.sun(v),
            0x60 | 0xe0 => did | self.since(v),
            0x70 => did | self.mark(v),
            0x90 => did | self.flood(v),
            0xb0 => did | self.eye(v, 0x80 / 4) | self.coarse(v, 0x80 / 4),
            0x3a0 => did | self.haze(v),
            _ => did,
        }
    }
    /// Where the sun stands in the picture, for its shafts of light; or a height above the camera.
    fn sun(&self, v: &mut [f32]) -> bool {
        if v[0] != 0.0 || v[1] != 0.1 {
            return false;
        }
        if v[6] == 1e6 && some(&v[2..4]) {
            if let Some(at) = self.seen([v[2] as f64, v[3] as f64]) {
                put(v, 2, &at);
            }
            return true;
        }
        let height = v[2..6] == [0.0; 4] && v[6] == 1.0;
        if height {
            v[7] += self.d[2] as f32;
        }
        height
    }
    /// From the picture to where its points were in the frame before.
    fn since(&self, v: &mut [f32]) -> bool {
        let Some((_, before)) = &self.then else { return false };
        let is = |c: &dyn Fn(usize, usize) -> bool| (0..3).all(|r| (0..3).all(|k| c(r, k)));
        // How strongly it is blurred: by the time from picture to picture.
        if blur(v).is_some() {
            v[12] *= self.pace as f32;
            return true;
        }
        if !some(&v[..12]) || !is(&|r, k| (v[4 * r + k] as f64 - before[0][r][k]).abs() < 2e-3) {
            return false;
        }
        // (Some have the picture's shift in them, twice.)
        for r in 0..3 {
            for k in 0..4 {
                let more = v[4 * r + k] as f64 - before[0][r][k];
                let more = if k < 3 || r == 2 || self.from.shift[r] == 0.0 { 0.0 } else { more * self.to.shift[r] / self.from.shift[r] };
                v[4 * r + k] = (before[1][r][k] + more) as f32;
            }
        }
        true
    }
    /// The same three rows as in `rays`, worked out by the game from points of the world, which is as exact as those are.
    fn coarse(&self, v: &mut [f32], at: usize) -> bool {
        let new = |c: &Camera, up: f64| [by(c.right, 1.0 / c.scale[0]), by(c.up, 1.0 / c.scale[1]), c.ahead].map(|r| [r[0], r[1], r[2] * up]);
        for up in [1.0, -1.0] {
            if some(&v[at..at + 3]) && new(&self.from, up).iter().enumerate().all(|(r, x)| near(&row(v, at + 4 * r), x, 0.03)) {
                new(&self.to, up).iter().enumerate().for_each(|(r, x)| put(v, at + 4 * r, x));
                return true;
            }
        }
        false
    }
    /// A lamp's halo, drawn as a round thing that turns its side to the camera, seen from the new picture's. (`Halos` says which thing it is.)
    pub fn halo(&self, v: &mut [f32], thing: &Placed3) {
        let p = inside(thing, plus(self.to.eye(), self.d, 1.0));
        let (r, a) = (p[0].hypot(p[1]), p[1].atan2(p[0]));
        let size = (v[0xc] as f64).hypot(v[0xd] as f64);
        put(v, 0xc, &[size * a.cos(), -size * a.sin()]);
        put(v, 0x10, &[size * a.sin(), size * a.cos()]);
        put(v, 0x18, &[a.cos(), a.sin()]);
        put(v, 0x1c, &[-a.sin(), a.cos()]);
        put(v, 0x24, &[r, 0.0, p[2]]);
        v[0x2b] = a as f32;
    }
    /// A mark on a surface: from places into it, and back.
    fn mark(&self, v: &mut [f32]) -> bool {
        if !(some(&v[..12]) && some(&v[12..24])) {
            return false;
        }
        let (into, out) = ([0, 4, 8].map(|r| row(v, r)), [12, 16, 20].map(|r| row(v, r)));
        let whole = (0..3).all(|r| (0..3).all(|c| ((0..3).map(|k| into[r][k] * out[k][c]).sum::<f64>() - (r == c) as u32 as f64).abs() < 2e-2));
        if whole {
            for r in 0..3 {
                v[4 * r + 3] += dot(into[r], self.d) as f32;
                v[4 * (r + 3) + 3] -= self.d[r] as f32;
            }
        }
        whole
    }
    /// A floodlight: where it stands, and from the picture into its own.
    fn flood(&self, v: &mut [f32]) -> bool {
        if !(some(&v[4..7]) && some(&v[20..36])) {
            return false;
        }
        let m = matrix(v, 20);
        let into = times(&back(&self.from.rays(self.from.shift)), &m);
        let p = row(v, 4);
        // (Its own picture begins where it stands.)
        let at = [0, 1, 3].map(|c| {
            let parts = [p[0] * into[0][c], p[1] * into[1][c], p[2] * into[2][c], into[3][c]];
            (parts.iter().sum::<f64>(), parts.iter().map(|x| x.abs()).sum::<f64>())
        });
        let its = at.iter().all(|(sum, size)| sum.abs() < 1e-2 * size);
        if its {
            put_matrix(v, 20, &times(&self.planes, &m));
            self.less(v, 4, 1.0);
        }
        its
    }
    /// The haze's own space, which turns with the camera: its columns are ways in the world.
    fn haze(&self, v: &mut [f32]) -> bool {
        const AT: usize = 0x360 / 4;
        if !some(&v[AT..AT + 11]) {
            return false;
        }
        let (a, b) = (self.from.ways(), self.to.ways());
        let m: M3 = std::array::from_fn(|r| row(v, AT + 4 * r));
        for c in 0..3 {
            let way: V3 = std::array::from_fn(|r| m[r][c]);
            let new = across(a.map(|w| dot(way, w)), &b);
            (0..3).for_each(|r| v[AT + 4 * r + c] = new[r] as f32);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn camera(turned: f64, pitch: f64, place: V3, shift: [f64; 2]) -> Camera {
        let (s, c, u, l) = (turned.sin(), turned.cos(), pitch.sin(), pitch.cos());
        let (ahead, right, up) = ([c * l, s * l, u], [s, -c, 0.0], [-c * u, -s * u, l]);
        Camera { own: [ahead, by(right, -1.0), up, plus(place, up, -1.0)], right, up, ahead, place, scale: [1.429, 2.5405], shift, depth: [-1e-6, 10.00001] }
    }
    fn two() -> (Camera, Camera) {
        (camera(0.4, -0.05, [-88651.9, -59551.2, 2364.5], [2.6e-4, -4.6e-4]), camera(0.43, -0.04, [-88640.3, -59547.9, 2370.5], [-2.6e-4, 4.6e-4]))
    }
    fn through(p: V3, m: &M4) -> V3 {
        let q: [f64; 4] = std::array::from_fn(|c| p[0] * m[0][c] + p[1] * m[1][c] + p[2] * m[2][c] + m[3][c]);
        [q[0] / q[3], q[1] / q[3], q[2] / q[3]]
    }
    fn close(a: &[f64], b: &[f64], e: f64) {
        assert!(near(a, b, e), "{a:?} is not {b:?}");
    }

    #[test]
    fn a_picture_and_the_way_back() {
        let (a, _) = two();
        let p = [900.0, 420.0, -60.0];
        let q = through(p, &a.matrix(a.shift));
        // (The engine leaves the depth's small first number out on the way back.)
        close(&through([q[0], q[1], q[2]], &a.rays(a.shift)), &p, 0.1);
        assert!((q[2] - (10.00001 / dot(p, a.ahead) - 1e-6)).abs() < 1e-9);
    }
    #[test]
    fn a_steps_own_numbers_are_no_matrix() {
        // The haze's: seven rows, of the last only the first number is its own; the rest is what lay there, where another thing stood.
        let (a, b) = two();
        let f = Follow::new(&a, &b, None, (1920, 1080));
        let w = 6005.50342f32;
        let v = [
            [0.01, 0.8, 1000.0, 0.00045], [0.65, 1.0, 1200.0, 0.000454], [0.000462, -56.039185, 10240000.0, -0.000446], [-3587.64209, 0.0, 0.0, 0.0],
            [0.231, 1.0, -2.0, 1.0], [-0.573489, -0.819027, -0.017452, 0.0], [1.0, -3146.15649, a.depth[1] as f32 + a.depth[0] as f32 * w, w],
        ];
        let mut new = v.as_flattened().to_vec();
        assert!(!f.block(Kind::Own, &mut new));
        assert_eq!(new, v.as_flattened());
    }
    #[test]
    fn a_camera_swings_round_a_place() {
        let round = [100.0, 50.0, 180.0];
        // (Four metres from it, seven degrees down, as `camera` makes one.)
        let stands = |turned: f64, pitch: f64| {
            let c = camera(turned, pitch, [0.0; 3], [0.0; 2]);
            Camera { place: plus(round, c.ahead, -400.0), own: [c.own[0], c.own[1], c.own[2], plus(plus(round, c.ahead, -400.0), c.up, -1.0)], ..c }
        };
        let (a, b) = (stands(0.4, -0.12), stands(0.9, -0.3));
        let c = a.swung(round, 0.5, -0.18);
        for (x, y) in [(c.ahead, b.ahead), (c.right, b.right), (c.up, b.up), (c.own[1], b.own[1])] {
            close(&x, &y, 1e-9);
        }
        close(&c.place, &b.place, 1e-6);
        close(&c.own[3], &b.own[3], 1e-6);
        close(&a.ahead_at(plus(round, a.right, 40.0)), &round, 1e-6);
    }
    #[test]
    fn a_place_stays_where_it_is_in_a_lamps_map() {
        // A lamp four metres above the floor that looks down, its map seen from where it stands; the camera rises and turns.
        let (a, b) = two();
        let f = Follow::new(&a, &b, None, (1920, 1080));
        let lamp = plus(a.place, [120.0, -300.0, 395.6], 1.0);
        let into: M4 = [[-0.41955, 0.0, 0.0, 0.0], [0.0, 0.41955, 0.0, 0.0], [-0.5, -0.5, 0.020408, -1.0], [0.0, 0.0, 24.4898, 0.0]];
        let floor = plus(lamp, [150.0, 90.0, -430.0], 1.0);
        let less = |c: &Camera| times(&moved(plus(c.place, lamp, -1.0)), &into);
        let should = through(plus(floor, a.place, -1.0), &less(&a));
        let mut v = [0f32; 0x330 / 4];
        [0x80, 0x1b0, 0x270].iter().for_each(|at| put_matrix(&mut v, at / 4, &less(&a)));
        assert!(f.block(Kind::Shadow, &mut v));
        for at in [0x80, 0x1b0, 0x270] {
            close(&through(plus(floor, b.place, -1.0), &matrix(&v, at / 4)), &should, 1e-5);
        }
        assert!(v[0x1f0 / 4..0x270 / 4].iter().all(|x| *x == 0.0));
    }
    #[test]
    fn the_view_is_read_from_memory() {
        let (a, _) = two();
        let mut v = [0f32; VIEW / 4];
        (0..4).for_each(|r| put(&mut v, 0x40 + 4 * r, &a.own[r]));
        put(&mut v, 0x420 / 4, &a.place);
        put_matrix(&mut v, 0x430 / 4, &a.matrix(a.shift));
        put(&mut v, 0x5ac / 4, &[-1.0 - a.shift[0], -1.0 - a.shift[1], 1.0 - a.shift[0], 1.0 - a.shift[1]]);
        (v[0x1e8 / 4], v[0x1f8 / 4]) = (-1e-6, 10.00001);
        let b: Vec<u8> = v.iter().flat_map(|x| x.to_le_bytes()).collect();
        let c = Camera::of(&b).unwrap();
        close(&c.right, &a.right, 1e-6);
        close(&c.up, &a.up, 1e-6);
        close(&c.shift, &a.shift, 1e-6);
        close(&c.scale, &a.scale, 1e-5);
        assert_eq!(Camera::of(&[0; VIEW]), None);
    }
    #[test]
    fn a_thing_is_where_it_stands() {
        let (a, b) = two();
        let f = Follow::new(&a, &b, None, (1920, 1080));
        let stands = [-87500.0, -59200.0, 2300.0];
        for up in [1.0, -1.0] {
            // (A mirrored camera stands as far below the ground at 2000 as the other stands above it.)
            let place = |c: &Camera| if up > 0.0 { c.place } else { [c.place[0], c.place[1], 4000.0 - c.place[2]] };
            let make = |c: &Camera| -> Vec<f32> {
                let mut m = c.matrix(c.shift);
                m[2] = m[2].map(|x| x * up);
                let rel = plus(stands, place(c), -1.0);
                let turn: M4 = [[0.0, 2.0, 0.0, 0.0], [-2.0, 0.0, 0.0, 0.0], [0.0, 0.0, 2.0, 0.0], [rel[0], rel[1], rel[2], 1.0]];
                let mut v = vec![0f32; 0xd4 / 4];
                put_matrix(&mut v, 9, &times(&turn, &m));
                put(&mut v, 0x94 / 4, &rel);
                v
            };
            let (mut v, w) = (make(&a), make(&b));
            assert!(f.block(Kind::Things, &mut v));
            for (x, y) in v.iter().zip(&w) {
                assert!((x - y).abs() < 0.02, "{v:?} is not {w:?}");
            }
        }
    }
    #[test]
    fn a_glare_stays_on_its_lamp() {
        let (a, b) = two();
        // A car that turns a little on its way, 12 m ahead, a lamp on it, and a street lamp.
        let car = |turned: f64, x: f64| -> M4 {
            let (s, c) = turned.sin_cos();
            let p = plus(plus(a.place, a.ahead, 1200.0), [x, 0.3 * x, 0.0], 1.0);
            [[c, s, 0.0, 0.0], [-s, c, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [p[0], p[1], p[2], 1.0]]
        };
        let less = |m: &M4| times(m, &moved(by(a.place, -1.0)));
        let (was, now, next) = (car(0.10, 0.0), car(0.12, 40.0), car(0.14, 80.0));
        let went = Went::of(&less(&now), &less(&was)).unwrap();
        let on_car = [200.0, 70.0, 40.0];
        let street = plus(a.place, a.ahead, 900.0);
        let shape = |p: V3, up: f64| -> Vec<f32> {
            let m: M4 = [[8.0, 0.0, 0.0, 0.0], [0.0, 8.0, 0.0, 0.0], [0.0, 0.0, 8.0 * up, 0.0], [p[0] - a.place[0], p[1] - a.place[1], p[2] - a.place[2], 1.0]];
            times(&m, &a.matrix(a.shift)).as_flattened().iter().map(|x| *x as f32).collect()
        };
        let before = [plus(changed(on_car, &was), a.place, -1.0), plus(street, a.place, -1.0)];
        let mut f = Follow::new(&a, &b, None, (1920, 1080));
        f.parts = [0.5, 0.0];
        let half = |p: V3, q: V3| plus(by(p, 0.5), q, 0.5);
        for (stands, there) in [(changed(on_car, &now), half(changed(on_car, &now), changed(on_car, &next))), (street, street)] {
            let mut l = Lamp::of(&shape(stands, 1.0), &a).unwrap();
            assert!(!l.mirrored && near(&l.stands, &plus(stands, a.place, -1.0), 0.05));
            l.follow(&before, [went].iter());
            assert_eq!(l.with.is_some(), stands != street);
            let p = on_picture(plus(stands, a.place, -1.0), &a.matrix(a.shift)).unwrap();
            let mut v = [p[0] as f32, p[1] as f32, 400.0, 1.0, 0.5, 0.2];
            assert_eq!(whose(&v, &[l], &a), Some(l));
            assert!(f.glare(&mut v, &l));
            let q = on_picture(plus(there, b.place, -1.0), &b.matrix(b.shift)).unwrap();
            assert!((v[0] as f64 - q[0]).hypot(v[1] as f64 - q[1]) < 2e-4, "{v:?} isn't at {q:?}");
        }
        // (Its mirror image: the same way, up and down turned over.)
        let mut m = Lamp::of(&shape(changed(on_car, &now), -1.0), &a).unwrap();
        assert!(m.mirrored);
        let mut l = Lamp { mirrored: false, ..m };
        l.follow(&before, [went].iter());
        m.mirrors(&l);
        let (x, y) = (plus(l.on(1.0), l.stands, -1.0), plus(m.on(1.0), m.stands, -1.0));
        close(&y, &[x[0], x[1], -x[2]], 0.02);
        // Numbers that are no such matrix.
        assert_eq!(Lamp::of(&[0.7; 16], &a), None);
    }
    #[test]
    fn a_cutting_plane_stays_where_it_is() {
        let (a, b) = two();
        let f = Follow::new(&a, &b, None, (1920, 1080));
        // The ground at 2000, seen from the camera's mirror image below it; what is above it stays.
        let made = |c: &Camera| -> M4 {
            let mut m = c.matrix(c.shift);
            m[2] = m[2].map(|x| -x);
            let place = [c.place[0], c.place[1], 4000.0 - c.place[2]];
            times(&moved(by(place, -1.0)), &m)
        };
        let plane = |m: &M4| -> Vec<f32> {
            let back = back(m);
            let q: [f64; 4] = std::array::from_fn(|r| (0..4).map(|k| back[r][k] * [0.0, 0.0, 1.0, -2000.0][k]).sum());
            q.map(|x| x as f32).to_vec()
        };
        let (mut v, w) = (plane(&made(&a)), plane(&made(&b)));
        assert!(f.block(Kind::Cut, &mut v));
        for p in [[-87500.0, -59200.0, 2300.0], [-88000.0, -59400.0, 1950.0], [-80000.0, -52000.0, 2001.0]] {
            let q: [f64; 4] = std::array::from_fn(|c| (0..3).map(|k| p[k] * made(&b)[k][c]).sum::<f64>() + made(&b)[3][c]);
            let far = |v: &[f32]| (0..4).map(|k| v[k] as f64 * q[k]).sum::<f64>();
            assert!((far(&v) - (p[2] - 2000.0)).abs() < 0.5 && (far(&w) - (p[2] - 2000.0)).abs() < 0.5, "{} and {} from {}", far(&v), far(&w), p[2] - 2000.0);
        }
    }
    #[test]
    fn what_isnt_the_cameras_stays() {
        let (a, b) = two();
        let f = Follow::new(&a, &b, None, (1920, 1080));
        // A shadow map's: straight, not from a point.
        let m: M4 = [[-1e-4, 0.0, 0.0, 0.0], [0.0, -1e-4, 0.0, 0.0], [0.0, 0.0, 5e-5, 0.0], [-8.3, -6.3, 0.14, 1.0]];
        let mut v = vec![0f32; 0xf0 / 4];
        put_matrix(&mut v, 0, &m);
        let w = v.clone();
        assert!(!f.block(Kind::View, &mut v));
        assert_eq!(v, w);
        assert!(!f.block(Kind::Shapes, &mut v[..0x48 / 4]));
        assert_eq!(v, w);
        let mut v = vec![0.7f32; 0x50 / 4];
        let w = v.clone();
        assert!(!f.block(Kind::Own, &mut v));
        assert_eq!(v, w);
    }
    #[test]
    fn matrices_rays_and_places_in_a_steps_own() {
        let (a, b) = two();
        let f = Follow::new(&a, &b, None, (1920, 1080));
        let make = |c: &Camera| {
            let mut v = vec![0f32; 0xf0 / 4];
            put_matrix(&mut v, 0, &c.matrix(c.shift));
            put_matrix(&mut v, 16, &c.rays(c.shift));
            put(&mut v, 32, &by(c.place, -1.0));
            put(&mut v, 36, &c.own[0]);
            let world = times(&moved(by(c.place, -1.0)), &c.matrix(c.shift));
            put_matrix(&mut v, 40, &world);
            v
        };
        let (mut v, w) = (make(&a), make(&b));
        assert!(f.block(Kind::Own, &mut v));
        for (i, (x, y)) in v.iter().zip(&w).enumerate() {
            assert!((x - y).abs() < 2e-6 * y.abs().max(1.0) + if i >= 52 { 0.02 } else { 0.0 }, "{i}: {x} is not {y}");
        }
    }
    #[test]
    fn planes_follow_the_picture() {
        let (a, b) = two();
        let f = Follow::new(&a, &b, None, (1920, 1080));
        // A plane in the world, in terms of each picture.
        let (n, at) = ([0.6, 0.64, 0.48], [-87900.0, -59300.0, 2350.0]);
        let make = |c: &Camera| -> Vec<f32> {
            let e = -dot(n, plus(at, c.place, -1.0));
            let u: M4 = [[2.0 / 1920.0, 0.0, 0.0, 0.0], [0.0, -2.0 / 1080.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [-1.0, 1.0, 0.0, 1.0]];
            let r = times(&u, &c.rays(c.shift));
            let p: [f64; 4] = std::array::from_fn(|r_| r[r_][0] * n[0] + r[r_][1] * n[1] + r[r_][2] * n[2] + r[r_][3] * e);
            vec![p[0] as f32, p[1] as f32, p[2] as f32, -p[3] as f32]
        };
        let (mut v, w) = (make(&a), make(&b));
        f.block(Kind::Planes, &mut v);
        for (x, y) in v.iter().zip(&w) {
            assert!((x - y).abs() < 1e-5 * y.abs().max(1.0), "{v:?} is not {w:?}");
        }
    }
    #[test]
    fn a_point_was_somewhere_before() {
        let (a, b) = two();
        let m = b.before(&a);
        let p = [-87900.0, -59300.0, 2350.0];
        let parts = |c: &Camera| {
            let q = through(plus(p, c.place, -1.0), &c.matrix([0.0; 2]));
            [0.5 + 0.5 * q[0], 0.5 - 0.5 * q[1], q[2]]
        };
        let (now, then) = (parts(&b), parts(&a));
        let q: V3 = std::array::from_fn(|r| m[r][0] * now[0] + m[r][1] * now[1] + m[r][2] * now[2] + m[r][3]);
        close(&[q[0] / q[2], q[1] / q[2]], &then[..2], 1e-6);
    }
    #[test]
    fn a_things_matrix_in_a_steps_own() {
        let (a, b) = two();
        let f = Follow::new(&a, &b, None, (1920, 1080));
        let make = |c: &Camera| {
            let r = plus([-87500.0, -59200.0, 2300.0], c.place, -1.0);
            let mut v = vec![0f32; 0x40 / 4];
            put_matrix(&mut v, 0, &times(&[[0.0, 8.0, 0.0, 0.0], [-8.0, 0.0, 0.0, 0.0], [0.0, 0.0, 8.0, 0.0], [r[0], r[1], r[2], 1.0]], &c.matrix(c.shift)));
            v
        };
        let (mut v, w) = (make(&a), make(&b));
        assert!(f.block(Kind::Own, &mut v));
        for (x, y) in v.iter().zip(&w) {
            assert!((x - y).abs() < 0.01, "{v:?} is not {w:?}");
        }
    }
    #[test]
    fn a_camera_on_its_way() {
        let (a, b) = two();
        let half = a.between(&b, 0.5, [0.0; 2]);
        let quarter = a.between(&half, 0.5, [0.0; 2]);
        close(&a.between(&b, 0.0, a.shift).ahead, &a.ahead, 1e-9);
        close(&a.between(&b, 1.0, b.shift).right, &b.right, 1e-9);
        close(&a.between(&b, 1.0, b.shift).own[3], &b.own[3], 1e-9);
        let (far, turned) = a.apart(&b);
        for c in [&half, &quarter] {
            assert!((dot(c.right, c.up)).abs() < 1e-9 && (dot(c.ahead, c.ahead) - 1.0).abs() < 1e-9);
        }
        assert!((a.apart(&half).0 - far / 2.0).abs() < 1e-6 && (a.apart(&half).1 - turned / 2.0).abs() < 1e-6);
        assert!((a.apart(&quarter).1 - turned / 4.0).abs() < 1e-6);
    }
    #[test]
    fn a_moving_thing_goes_on() {
        let (a, b) = two();
        // It turns by 0.2 a frame about its own upright axis and moves by (30, -4, 1).
        let stands = |f: f64| -> M4 {
            let t = about([0.0, 0.0, 1.0], 0.3 + 0.2 * f);
            let p = [-88000.0 + 30.0 * f, -59300.0 - 4.0 * f, 2300.0 + f];
            std::array::from_fn(|r| if r < 3 { [5.0 * t[r][0], 5.0 * t[r][1], 5.0 * t[r][2], 0.0] } else { [p[0], p[1], p[2], 1.0] })
        };
        let make = |c: &Camera, now: f64, before: f64| -> Vec<f32> {
            let less = |m: M4| times(&m, &moved(by(c.place, -1.0)));
            let (n, w) = (less(stands(now)), less(stands(before)));
            let mut v = vec![0f32; 0x50];
            (0..4).for_each(|r| put(&mut v, 4 * r, &n[r][..3]));
            (0..4).for_each(|r| put(&mut v, 0x10 + 4 * r, &w[r][..3]));
            put_matrix(&mut v, 0x2c, &times(&n, &c.matrix(c.shift)));
            v
        };
        let mut v = make(&a, 0.0, -1.0);
        let (key, w) = went(&v, &a).unwrap();
        assert!((w.angle - 0.2).abs() < 1e-3 && (w.way[0] - 30.0).abs() < 0.02, "{w:?}");
        let middle = a.between(&b, 0.5, b.shift);
        let mut f = Follow::new(&a, &middle, None, (1920, 1080));
        (f.went, f.parts) = (Arc::new([(key, w)].into_iter().collect()), [0.5, 0.25]);
        assert!(f.block(Kind::Thing, &mut v));
        for (i, (x, y)) in v.iter().zip(&make(&middle, 0.5, 0.25)).enumerate() {
            assert!((x - y).abs() < 0.03, "{i}: {x} is not {y}");
        }
        // One that was put somewhere else.
        assert_eq!(went(&make(&a, 0.0, -20.0), &a), None);
    }
    #[test]
    fn between_two_known_places() {
        // It turns by 0.6 about its upright axis and moves by (30, -4, 1); beyond this frame it does something else than before it.
        let stands = |f: f64| -> M4 {
            let t = about([0.0, 0.0, 1.0], 0.3 + 0.6 * f);
            std::array::from_fn(|r| if r < 3 { [5.0 * t[r][0], 5.0 * t[r][1], 5.0 * t[r][2], 0.0] } else { [400.0 + 30.0 * f, -4.0 * f, -90.0 + f, 1.0] })
        };
        let w = Went::towards(&stands(0.0), &stands(1.0)).unwrap();
        for f in [0.0, 0.5, 1.0] {
            let m = times(&stands(0.0), &w.on(f));
            assert!((0..4).all(|r| near(&m[r], &stands(f)[r], 1e-9)), "{f}: {m:?}");
        }
        assert_eq!(Went::towards(&stands(0.0), &stands(20.0)), None);
        // An arm that swings by 90 degrees in one frame: carried on it is drawn half as long again, between the two never longer than it is.
        let hand = |turn: f64| -> Vec<f32> { vec![turn.cos() as f32, -turn.sin() as f32, 0.0, 60.0 * turn.cos() as f32, turn.sin() as f32, turn.cos() as f32, 0.0, 60.0 * turn.sin() as f32, 0.0, 0.0, 1.0, 140.0] };
        let long = |b: &[f32]| (b[3] as f64).hypot(b[7] as f64);
        let q = std::f64::consts::FRAC_PI_2;
        assert!(long(&bones_on(&hand(q), &hand(0.0), 0.5, None)) > 94.0);
        let m = bones_between(&hand(q), &hand(2.0 * q), 0.5);
        assert!(long(&m) < 60.0 && (m[3] + 30.0).abs() < 1e-3 && (m[11] - 140.0).abs() < 1e-3, "{m:?}");
        let mut away = hand(0.0);
        away[7] += 400.0;
        assert_eq!(bones_between(&hand(q), &away, 0.5), hand(q));
    }
    #[test]
    fn a_moving_things_shadow_goes_along() {
        let (a, _) = two();
        // The sun from a side, 20 m of the street in its map; its numbers count from a place of its own.
        let ways = about(one([0.3, 0.8, 0.1]), 0.9);
        let light = Light {
            place: plus(a.place, [350.0, -120.0, 40.0], 1.0),
            into: std::array::from_fn(|r| if r < 3 { [ways[r][0] / 1000.0, ways[r][1] / 1000.0, ways[r][2] / 9000.0, 0.0] } else { [0.02, -0.4, 0.5, 1.0] }),
        };
        let other = Light { place: a.place, into: std::array::from_fn(|r| if r < 3 { [ways[r][0], ways[r][1], 0.0, ways[r][2]] } else { [0.0, 0.0, 10.0, 0.0] }) };
        let stands = |x: f64, f: f64| -> M4 {
            let t = about([0.0, 0.0, 1.0], 0.3 + 0.2 * f);
            let p = plus(a.place, [x + 30.0 * f, 200.0 - 4.0 * f, -90.0 + f], 1.0);
            std::array::from_fn(|r| if r < 3 { [t[r][0], t[r][1], t[r][2], 0.0] } else { [p[0], p[1], p[2], 1.0] })
        };
        let less = |m: M4, p: V3| times(&m, &moved(by(p, -1.0)));
        let mut all = Moving::default();
        for x in [-400.0, 0.0, 400.0] {
            let mut v = vec![0f32; 0x50];
            (0..4).for_each(|r| put(&mut v, 0x10 + 4 * r, &less(stands(x, -1.0), a.place)[r][..3]));
            put_matrix(&mut v, 0x2c, &times(&less(stands(x, 0.0), a.place), &a.matrix(a.shift)));
            all.extend(went(&v, &a));
        }
        let c = Casts::new(&all, &[light, other], &a);
        assert_eq!(c.len(), 6);
        for (l, x) in [(&light, -400.0), (&light, 400.0), (&other, 0.0)] {
            let drawn = |f: f64| -> Vec<f32> {
                let mut v = vec![0f32; 16];
                put_matrix(&mut v, 0, &times(&less(stands(x, f), l.place), &l.into));
                v
            };
            let i = c.find(&drawn(0.0)).unwrap();
            let size = drawn(0.5)[12..].iter().fold(0f32, |a, b| a.max(b.abs()));
            for (k, (p, q)) in c.on(i, 0.5).iter().zip(&drawn(0.5)).enumerate() {
                assert!((p - q).abs() < 3e-5 * size.max(1.0), "{x}, {k}: {p} is not {q}");
            }
        }
        // Something else, a little beside one of them.
        let mut v = vec![0f32; 16];
        put_matrix(&mut v, 0, &times(&less(stands(2.0, 0.0), light.place), &light.into));
        assert_eq!(c.find(&v), None);
    }
    #[test]
    fn a_long_things_middle_is_far_from_where_it_stands() {
        let (a, b) = two();
        let to = a.between(&b, 0.5, b.shift);
        assert!((to.place[2] - a.place[2]).abs() > 0.1);
        // A trunk that stands 150 below the camera, the middle of its mesh 300 above that: as far above the camera as it stands below.
        let make = |c: &Camera, up: f64| -> Vec<f32> {
            let stands = [a.place[0] + 400.0, a.place[1] - 90.0, a.place[2] - 150.0];
            // (A mirrored camera is as far below the ground, 200 below the camera, as that one is above it.)
            let ground = a.place[2] - 200.0;
            let eye = if up > 0.0 { c.place } else { [c.place[0], c.place[1], 2.0 * ground - c.place[2]] };
            let t = about([0.0, 0.0, 1.0], 0.7);
            let less = plus(stands, eye, -1.0);
            let n: M4 = std::array::from_fn(|r| if r < 3 { [2.0 * t[r][0], 2.0 * t[r][1], 2.0 * t[r][2], 0.0] } else { [less[0], less[1], less[2], 1.0] });
            let mesh = times(&moved([0.0, 0.0, 150.0]), &n);
            let flipped: M4 = std::array::from_fn(|r| [mesh[r][0], mesh[r][1], mesh[r][2] * up, mesh[r][3]]);
            let mut v = vec![0f32; 0x50];
            (0..4).for_each(|r| put(&mut v, 4 * r, &n[r][..3]));
            put_matrix(&mut v, 0x2c, &times(&flipped, &c.matrix(c.shift)));
            v
        };
        let f = Follow::new(&a, &to, None, (1920, 1080));
        for up in [1.0, -1.0] {
            let mut v = make(&a, up);
            assert!(f.block(Kind::Thing, &mut v));
            for (i, (x, y)) in v.iter().zip(&make(&to, up)).enumerate() {
                assert!((x - y).abs() < 0.03, "{up}, {i}: {x} is not {y}");
            }
        }
    }
    #[test]
    fn a_view_opens() {
        // Looking along x from (100, 0, 0), 35 degrees to the left and right.
        let (s, c) = 35f64.to_radians().sin_cos();
        let mut p = [[s as f32, c as f32, 0.0, 100.0 * s as f32], [s as f32, -c as f32, 0.0, 100.0 * s as f32]];
        let sees = |p: &[[f32; 4]; 2], degrees: f64| {
            let (y, x) = degrees.to_radians().sin_cos();
            p.iter().all(|p| p[0] as f64 * (100.0 + 50.0 * x) + p[1] as f64 * 50.0 * y > p[3] as f64)
        };
        assert!(sees(&p, 34.9) && !sees(&p, 35.1) && !sees(&p, -35.1));
        open(&mut p, [1.0, 0.0, 0.0], [100.0, 0.0, 0.0], 2.0);
        assert!(sees(&p, 36.9) && sees(&p, -36.9) && !sees(&p, 37.1) && !sees(&p, -37.1));
    }
    #[test]
    fn bones_go_on() {
        let (b, a): (Vec<f32>, Vec<f32>) = ((0..24).map(|i| i as f32).collect(), (0..24).map(|i| if i == 15 { 900.0 } else { i as f32 + 2.0 }).collect());
        let v = bones_on(&a, &b, 0.5, None);
        assert!((v[3] - 6.0).abs() < 1e-6 && v[12..] == a[12..]);
        // The first is known to go by (5, 0, 0): the second keeps to it.
        let a: Vec<f32> = (0..24).map(|i| i as f32 + if i == 15 { 3.0 } else { 2.0 }).collect();
        let v = bones_on(&a, &b, 0.5, Some([5.0, 0.0, 0.0]));
        assert_eq!([v[3], v[7], v[11]], [a[3] + 5.0, a[7], a[11]]);
        assert_eq!([v[15], v[19], v[23]], [a[15] + 5.5, a[19], a[23]]);
    }
    #[test]
    fn a_halo_turns_its_side_to_the_camera() {
        let (a, b) = two();
        let f = Follow::new(&a, &b, None, (1920, 1080));
        let stands = [-88500.0, -59400.0, 2500.0];
        let turn = [[0.0, 2.0, 0.0], [-2.0, 0.0, 0.0], [0.0, 0.0, 2.0]];
        let make = |c: &Camera| {
            // The camera in the thing's space, whose first axis is the world's second.
            let e = plus(c.own[3], stands, -1.0);
            let (x, y, z) = (e[1] / 2.0, -e[0] / 2.0, e[2] / 2.0);
            let (r, t) = (x.hypot(y), y.atan2(x));
            let mut v = vec![0f32; 0xc0 / 4];
            put(&mut v, 0xc, &[0.01 * t.cos(), -0.01 * t.sin()]);
            put(&mut v, 0x10, &[0.01 * t.sin(), 0.01 * t.cos()]);
            put(&mut v, 0x18, &[t.cos(), t.sin()]);
            put(&mut v, 0x1c, &[-t.sin(), t.cos()]);
            put(&mut v, 0x24, &[r, 0.0, z]);
            v[0x2b] = t as f32;
            v
        };
        let (mut v, w) = (make(&a), make(&b));
        assert!(Halos::new(&a, vec![(turn, [5.0, 6.0, 7.0])]).whose(&v).is_none());
        let h = Halos::new(&a, vec![(turn, [5.0, 6.0, 7.0]), (turn, plus(stands, a.place, -1.0))]);
        let whose = h.whose(&v).unwrap();
        f.halo(&mut v, whose);
        for (x, y) in v.iter().zip(&w) {
            assert!((x - y).abs() < 2e-3 * y.abs().max(1.0), "{v:?} is not {w:?}");
        }
    }
    #[test]
    fn a_blur_lasts_as_long() {
        let (a, b) = two();
        let mut f = Follow::new(&a, &b, Some((&a, &a)), (1920, 1080));
        f.pace = 0.25;
        let mut v = vec![0f32; 0x60 / 4];
        v[12] = 0.5;
        assert!(f.block(Kind::Own, &mut v));
        assert_eq!(v[12], 0.125);
        let mut v = vec![0.5, 0.0, 0.0, 0.0];
        assert!(!f.block(Kind::Own, &mut v));
        f.blurred = Some(0.5);
        assert!(f.block(Kind::Own, &mut v));
        assert_eq!(v[0], 0.125);
    }
    #[test]
    fn kinds_by_their_slots() {
        assert_eq!(kind(CONSTANTS | 2 << 24 | 0x10, 0xf0), Some(Kind::View));
        assert_eq!(kind(CONSTANTS | 1 << 24 | 1 << 16 | 0x10, 0x140), Some(Kind::Thing));
        assert_eq!(kind(2 << 24 | 17 << 16 | 0xd4, 0xd4 * 3), Some(Kind::Things));
        assert_eq!(kind(CONSTANTS | 0x10, super::super::tiles::SIZE as u32), Some(Kind::Light));
        assert_eq!(kind(CONSTANTS | 0x10, 0x50), None);
        assert_eq!(kind(2 << 24 | 26 << 16 | 0x48, 0x48), Some(Kind::Shapes));
        assert_eq!(kind(CORNERS, 0x48), None);
    }
}
