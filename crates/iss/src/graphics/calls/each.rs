//! What the engine does for every single draw, in one go.
//!
//! A draw's descriptions (constants, buffers, textures) go through a layer of Sony's library: each is put into a table that is kept for its stage, and in front of the draw what the program has a use for
//! of that table is copied to where the card reads it, and the registers are told where it lies. The registers were hooks of ours, one after the other, each finding out whose they are: with eight
//! thousand draws a frame that was half the work of the jobs that write them down. Here the same is done from the same tables by functions that go straight to the recording. The library's own can still
//! be used in front of them and behind.
//!
//! The maps of shadows have a way of their own (0x43d590, a run of things of one kind of material, sorted): the things that share a mesh and a material are one draw, given where each of them stands, as the
//! light sees it. (`each on|off` in a script, to compare: the engine's own ways.)

use super::*;

/// The library's layer that binds by slots, of a context (`context::BINDING`).
mod layer {
    /// Where tables go: the next, the end of the piece.
    pub const NEXT: usize = 0x20;
    pub const END: usize = 0x30;
    /// The library's own table of things every program may ask for.
    pub const INSIDE: usize = 0x78;
    /// What is bound, by stage, as the program wants it.
    pub const BOUND: usize = 0x90;
    pub const EACH: usize = 0x1800;
    /// The programs' headers.
    pub const PIXELS: usize = 0xc0a8;
    pub const VERTICES: usize = 0xc0b0;
    /// By stage: two words some programs are told.
    pub const COUNTERS: usize = 0xc0e0;
    pub const SHARED: usize = 0xc100;
    /// What fetches the vertices.
    pub const FETCHES: usize = 0xc130;
    /// By stage: where the program wants what.
    pub const PLAN: usize = 0xc180;
    /// By stage: another program; something else is bound; only the program's place changed.
    pub const ANOTHER: usize = 0xc1c8;
    pub const CHANGED: usize = 0xc1d0;
    pub const MOVED: usize = 0xc1d8;
    /// Which stages there are; which had their program set.
    pub const STAGES: usize = 0xc1e0;
    pub const SET: usize = 0xc1e4;
    /// How large a corner is that one stage hands to the next.
    pub const HANDED: usize = 0xc6e8;
}
/// Of a program's plan: where its slots of each kind stand, two bytes each (all ones: it has no use for that one; the highest bit: in the registers themselves).
mod plan {
    pub const RESOURCES: usize = 0x22;
    pub const WRITTEN: usize = 0xa2;
    pub const SAMPLERS: usize = 0xc2;
    pub const CONSTANTS: usize = 0xe2;
    pub const VERTICES: usize = 0x10a;
}
const PIXELS: usize = 1;
const VERTICES: usize = 2;

pub static ON: AtomicBool = AtomicBool::new(true);

/// The recording that belongs to a binding layer.
#[inline(always)]
fn of_layer(b: usize) -> Option<&'static mut Recording> {
    of((b - context::BINDING + context::COMMANDS) as Commands)
}

/// Descriptions of `W` words each for slots of a stage.
///
/// # Safety
/// The engine's binding layer, on the thread that writes its list; `from` holds as many.
#[inline(always)]
unsafe fn bind<const W: usize>(r: Option<&mut Recording>, b: usize, stage: usize, kind: usize, first: u32, n: u32, from: *const [u32; W]) {
    // SAFETY: by the caller's word; the plan has a place for every slot there can be.
    unsafe {
        let p: usize = rd(b + layer::PLAN + stage * 8);
        let mut r = r;
        for i in 0..n as usize {
            let w: u16 = rd(p + kind + (first as usize + i) * 2);
            if w == 0xffff {
                continue;
            }
            let (at, d) = ((w & 0x3fff) as usize, from.add(i).read_unaligned());
            if w & 0x8000 == 0 {
                wr(b + layer::BOUND + stage * layer::EACH + at * 4, d);
            } else if let Some(r) = r.as_deref_mut().filter(|_| stage <= VERTICES) {
                r.c.user(stage, at, &d);
            }
        }
        wr(b + layer::CHANGED + stage, 1u8);
    }
}

impl Recording {
    /// The table of a stage goes to where the card reads it, as its program wants it, and the registers say where.
    ///
    /// # Safety
    /// As `bind`.
    #[inline(always)]
    unsafe fn table(&mut self, b: usize, stage: usize) {
        // SAFETY: by the caller's word; a plan names no more words than a stage's table has.
        unsafe {
            let p: usize = rd(b + layer::PLAN + stage * 8);
            let n = rd::<u16>(p) as usize;
            let next: usize = rd(b + layer::NEXT);
            let at = if rd::<usize>(b + layer::END).wrapping_sub(next) / 4 < n {
                theirs::room_for_table()(b, n as u32)
            } else {
                wr(b + layer::NEXT, next + n * 4);
                next
            };
            // (Four words at a time, and the last few: a description is four or eight.)
            let (from, to) = ((b + layer::BOUND + stage * layer::EACH) as *const [u32; 4], at as *mut [u32; 4]);
            (0..n / 4).for_each(|i| to.add(i).write_unaligned(from.add(i).read_unaligned()));
            (n & !3..n).for_each(|i| wr(at + i * 4, rd::<u32>(from as usize + i * 4)));
            let mut told = |register: usize, v: u64| {
                let r = rd::<u8>(p + register) as usize;
                if r < 15 {
                    self.c.user(stage, r, &[v as u32, (v >> 32) as u32]);
                }
            };
            told(7, at as u64);
            for (register, from) in [(8, 0x16), (9, 0x1a), (10, 0x1c), (11, 0x1e)] {
                told(register, at as u64 + rd::<u16>(p + from) as u64 * 4);
            }
            told(12, rd(b + layer::INSIDE));
            if stage == VERTICES {
                told(4, rd(b + layer::FETCHES));
                told(5, at as u64 + rd::<u16>(p + 0x18) as u64 * 4);
                told(6, at as u64 + rd::<u16>(p + 0x20) as u64 * 4);
            }
            let mut word = |register: usize, v: u32| {
                let r = rd::<u8>(p + register) as usize;
                if r < 16 {
                    self.c.user(stage, r, &[v]);
                }
            };
            word(13, rd(b + layer::COUNTERS + stage * 4));
            word(14, rd(b + layer::SHARED + stage * 4));
            if stage == VERTICES {
                let h: u32 = rd(b + layer::HANDED);
                word(15, (h >> 16) * (h & 0xffff));
            }
        }
    }
    /// What the library does in front of a draw that has only vertices and pixels: what was set since the last one is told.
    ///
    /// # Safety
    /// As `bind`.
    #[inline(always)]
    unsafe fn before_draw(&mut self, b: usize) {
        // SAFETY: by the caller's word.
        unsafe {
            let another: [u8; 2] = rd(b + layer::ANOTHER + PIXELS);
            if another != [0; 2] {
                if another[1] != 0 {
                    wr(b + layer::SET, rd::<u16>(b + layer::SET) | 4);
                    self.vertex_program(rd::<usize>(b + layer::VERTICES) + 8);
                }
                if another[0] != 0 {
                    wr(b + layer::SET, rd::<u16>(b + layer::SET) | 2);
                    let p: usize = rd(b + layer::PIXELS);
                    self.pixel_program(if p == 0 { 0 } else { p + 8 });
                }
                wr(b + layer::ANOTHER + PIXELS, 0u16);
            }
            let changed: [u8; 2] = rd(b + layer::CHANGED + PIXELS);
            if changed[1] != 0 {
                self.table(b, VERTICES);
            }
            if changed[0] != 0 {
                self.table(b, PIXELS);
            }
            wr(b + layer::CHANGED + PIXELS, 0u16);
            wr(b + layer::MOVED + PIXELS, 0u16);
        }
    }
}

theirs! {
    room_for_table: 0x123d0, fn(usize, u32) -> usize;
    /// Makes a buffer's description: where, how large each is, how many.
    buffer: 0x61e260, fn(*mut [u32; 4], u64, u32, u32);
    /// Constants that were set by name since the last draw.
    constants_set: 0x120280, fn(usize);
    /// A material's constants, textures and samplers, for the kind of material and pass that draws it.
    material: 0x448640, fn(usize, usize, usize);
    /// What a thing's own numbers and the view's make of some of its material's: for each thing, for all of a draw.
    of_thing: 0x451700, fn(usize, usize, usize, usize, usize, usize);
    of_draw: 0x451290, fn(usize, usize, usize, usize, usize, usize);
}

/// Of a kind of material in a pass: a list of what is made anew for each draw and each thing, how it draws, where things are given.
mod kind {
    pub const TURNED: usize = 0x1f;
    pub const FLAGS: usize = 0x21;
    pub const NAMES: usize = 0x28;
    pub const MADE: usize = 0x90;
    pub const THINGS: usize = 0x121;
}
/// Of a piece of a mesh: whether it is there, where its indices and its buffers are, how many of each.
mod mesh {
    pub const THERE: usize = 0x18;
    pub const INDICES: usize = 0x58;
    pub const BUFFERS: usize = 0x60;
    pub const COUNT: usize = 0x68;
    pub const MANY: usize = 0x6c;
}
/// Of a view of the world: its list of things, each 0x80 bytes, and in which order they are drawn: a number of eight bytes, whose lowest two say which thing, the others what it has in common.
mod seen {
    pub const THINGS: usize = 0x9b7 * 8;
    pub const ORDER: usize = 0x9b8 * 8;
    pub const NUMBERS: usize = 0x89e * 8;
    pub const EACH: usize = 0x80;
}
/// What a thing is given in a map of shadows: where it stands as the light sees it (four times four), and two numbers of its own.
const GIVEN: usize = 0x48;
/// How detailed the engine draws, and what that means for these: how many things of a thousand it leaves out at random.
const DETAIL: u32 = 0xf39978;
const LEFT_OUT: u32 = 0xda08d0;
/// Which stage a kind of material means by its first.
const STAGE: u32 = 0x987c80;

/// For things some way ahead: it lies in ever other places, and each was a wait for memory.
#[inline(always)]
fn soon(at: usize) {
    #[cfg(target_arch = "x86_64")]
    // SAFETY: a hint: nothing is read, whatever lies there.
    unsafe {
        std::arch::x86_64::_mm_prefetch(at as *const i8, std::arch::x86_64::_MM_HINT_T0);
    }
    #[cfg(not(target_arch = "x86_64"))]
    let _ = at;
}

for_game! {
    pub fn constants(b: usize, stage: u32, first: u32, n: u32, d: *const [u32; 4]) {
        noted(b, 1 << 31 | stage << 24, first, n, d);
        // SAFETY, for this and those below: the engine's own calls.
        unsafe { bind(of_layer(b), b, stage as usize, plan::CONSTANTS, first, n, d) }
    }
    pub fn buffers(b: usize, stage: u32, first: u32, n: u32, d: *const [u32; 4]) {
        noted(b, stage << 24, first, n, d);
        unsafe { bind(of_layer(b), b, stage as usize, plan::RESOURCES, first, n, d) }
    }
    pub fn vertex_buffers(b: usize, stage: u32, first: u32, n: u32, d: *const [u32; 4]) {
        noted(b, 1 << 30 | stage << 24, first, n, d);
        unsafe { bind(of_layer(b), b, stage as usize, plan::VERTICES, first, n, d) }
    }
    pub fn textures(b: usize, stage: u32, first: u32, n: u32, d: *mut [u32; 8]) {
        unsafe {
            (0..n as usize).for_each(|i| pictures::texture(d.add(i), false));
            bind(of_layer(b), b, stage as usize, plan::RESOURCES, first, n, d)
        }
    }
    pub fn written_textures(b: usize, stage: u32, first: u32, n: u32, d: *mut [u32; 8]) {
        unsafe {
            (0..n as usize).for_each(|i| pictures::texture(d.add(i), true));
            bind(of_layer(b), b, stage as usize, plan::WRITTEN, first, n, d)
        }
    }
    pub fn samplers(b: usize, stage: u32, first: u32, n: u32, d: *mut [u32; 4]) {
        unsafe {
            (0..n as usize).for_each(|i| pictures::sampler(d.add(i)));
            let mut r = of_layer(b);
            bind(r.as_deref_mut(), b, stage as usize, plan::SAMPLERS, first, n, d);
            if stage <= 2 && let Some(r) = r {
                r.light(stage as usize, first, (0..n as usize).map(|i| (*d.add(i))[0]));
            }
        }
    }

    /// In front of every draw.
    pub fn before_draw(b: usize) {
        // SAFETY: the engine's binding layer, on the thread that writes its list.
        unsafe {
            // (Shapes the card makes or cuts finer itself: the library's way. The game has none.)
            match of_layer(b).filter(|_| ON.load(Relaxed) && rd::<u32>(b + layer::STAGES) & 0x21 == 0) {
                Some(r) => r.before_draw(b),
                None => own::before_draw()(b),
            }
        }
    }

    /// A run of things in a map of shadows: `given` holds the context, the view, and which things of its list.
    pub fn casters(of: usize, given: *const usize) {
        // SAFETY: the engine's objects, on the thread that writes the context's list.
        unsafe {
            let (rc, view, run) = (*given, *given.add(1), *given.add(3));
            let detail: i32 = rd(host::at(LEFT_OUT) + rd::<i32>(host::at(DETAIL)) as usize * 0x14);
            if !ON.load(Relaxed) || rd::<u8>(of + kind::TURNED) == 0 || detail != 0 {
                return own::casters()(of, given);
            }
            let (from, to) = (run as u32 as i32, (run >> 32) as i32);
            if from >= to {
                return;
            }
            let light: usize = rd(view);
            let m: [[f32; 4]; 4] = rd(light + if rd::<u8>(of + kind::FLAGS) & 2 != 0 { 0x430 } else { 0x200 });
            let (things, order): (usize, *const u64) = (rd(view + seen::THINGS), rd(view + seen::ORDER));
            let thing = |i: usize| things + (order.add(i).read() as u16) as usize * seen::EACH;
            let to = to as usize;
            let (mut i, mut last) = (from as usize, 0);
            while i < to {
                let what = order.add(i).read();
                let mut end = i + 1;
                while end < to && order.add(end).read() ^ what < 0x10000 {
                    end += 1;
                }
                // (What the next ones will ask for: the thing, behind it what it consists of, behind that the mesh.)
                for k in [end + 5, end + 6] {
                    if k < to {
                        let t = thing(k);
                        soon(t);
                        soon(t + 0x40);
                    }
                }
                if end + 3 < to {
                    soon(rd::<usize>(thing(end + 3) + 0x18));
                }
                if end + 1 < to {
                    let p = rd::<usize>(rd::<usize>(thing(end + 1) + 0x18));
                    soon(p);
                    soon(p + 0x40);
                }
                let parts: usize = rd(thing(i) + 0x18);
                let [piece, material]: [usize; 2] = rd(parts);
                if rd::<u16>(piece + mesh::THERE) == 0 {
                    i = end;
                    continue;
                }
                let n = end - i;
                let at = super::super::placement::room_for_processor((n * GIVEN) as u64, 16);
                if at == 0 {
                    i = end;
                    continue;
                }
                let more = rd::<i32>(of + kind::MADE + 4) > 0;
                for k in 0..n {
                    let t = thing(i + k);
                    let w: [[f32; 4]; 4] = rd(t + 0x40);
                    // (In the engine's order, to the last bit: the same thing stands in several maps.)
                    let by = |v: [f32; 4]| -> [f32; 4] { std::array::from_fn(|c| m[1][c] * v[1] + m[0][c] * v[0] + m[2][c] * v[2]) };
                    let to = at as usize + k * GIVEN;
                    let stands = by(w[3]);
                    wr(to, [by(w[0]), by(w[1]), by(w[2]), std::array::from_fn(|c| stands[c] + m[3][c])]);
                    wr(to + 0x40, 0u64);
                    if more {
                        theirs::of_thing()(of + kind::MADE, to, of + kind::NAMES, view + seen::NUMBERS, rd(material + 0x28), rd(t + 0x18));
                    }
                }
                if material != last {
                    theirs::material()(of, rc, material);
                    last = material;
                }
                if rd::<i32>(of + kind::MADE) > 0 {
                    theirs::of_draw()(of + kind::MADE, rc + 0xda18, of + kind::NAMES, view + seen::NUMBERS, rd(material + 0x28), piece);
                }
                cast(of, rc, at, n as u32, piece);
                i = end;
            }
        }
    }
}

/// One draw of those: a piece of a mesh for `n` things (0x43d480).
///
/// # Safety
/// The engine's objects, on the thread that writes the context's list.
#[inline]
unsafe fn cast(of: usize, rc: usize, at: u64, n: u32, piece: usize) {
    /// What a buffer's description says of its kind, always the same.
    static LAST_WORD: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    // SAFETY: by the caller's word.
    unsafe {
        // (Nothing was set by name, or it has been told.)
        if rd::<i32>(rc + 0xde18) != 0 && (rd::<usize>(rc + 0xde20) == 0 || rd::<u8>(rc + 0xde1c) != 0) {
            theirs::constants_set()(rc);
        }
        let b = rc + context::BINDING;
        let last = *LAST_WORD.get_or_init(|| {
            let mut d = [0; 4];
            theirs::buffer()(&mut d, 0, GIVEN as u32, 1);
            d[3]
        });
        let given = [at as u32, (GIVEN as u32) << 16 | (at >> 32) as u32 & 0xfff, n, last];
        let (slot, stage): (u8, u32) = (rd(of + kind::THINGS), rd(host::at(STAGE)));
        let (count, buffers): (u8, *const [u32; 4]) = (rd(piece + mesh::MANY), rd(piece + mesh::BUFFERS));
        noted(b, stage << 24, slot as u32, 1, &given);
        noted(b, 1 << 30 | (VERTICES as u32) << 24, 0, count as u32, buffers);
        let Some(r) = of_layer(b) else { return };
        bind(Some(r), b, stage as usize, plan::RESOURCES, slot as u32, 1, &given);
        bind(Some(r), b, VERTICES, plan::VERTICES, 0, count as u32, buffers);
        r.c.instances(n);
        r.c.primitive(4);
        r.c.index_size(false);
        r.before_draw(b);
        r.draw_indexed(rd(piece + mesh::COUNT), rd(piece + mesh::INDICES));
    }
}
