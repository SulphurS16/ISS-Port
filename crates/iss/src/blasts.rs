//! What a blast finds around it. For each solid thing near, the engine takes the faces that look at the blast (0x45fbb0, called by the physics for each thing it finds). Where none does, the blast
//! began inside the thing: the nearest face says which way out, and it is looked at once more from there. Where no face can be told nearer than another, because nothing that can be compared says
//! how far any of them is, the engine still asks for the nearest one, with the number it began with: face -1. A thing with a size of its own (0x7766b0) then reads its child's lists before
//! their beginning and takes what lies there for how far on the corners' numbers are, up to 64 KB. On the console memory goes on there, and nothing is made of those corners; here it may be memory
//! nobody has, and the game ended (the owner's First Light port, 2026-12-26, six minutes into playing). There is no such face, and none is given: the second look begins where the first one did.
//!
//! (After the owner's First Light port, `crates/ifl/src/blasts.rs`.)

use crate::graphics::calls::rd;
use crate::say;
use host::{for_game, ours, theirs};
use std::cell::Cell;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

type Four = [f32; 4];
/// A shape with a size: what it is a size of, the size, how far it is moved.
mod sized {
    pub const OF: usize = 0x28;
    pub const SIZE: usize = 0x30;
    pub const MOVED: usize = 0x40;
}
/// The blast's list: where it is, as the thing sees it, how it is turned.
mod blast {
    pub const AT: usize = 0x30;
    pub const TURNED: usize = 0x40;
}
thread_local! {
    /// The blast whose faces are being looked for.
    static NOW: Cell<usize> = const { Cell::new(0) };
}
/// Solid things blasts found since the start, those of them with a size of their own, and how often one had no face that could be told from the others.
static FOUND: AtomicU32 = AtomicU32::new(0);
static SIZED: AtomicU32 = AtomicU32::new(0);
static NONE: AtomicU32 = AtomicU32::new(0);
/// (`ISS_BLASTS=nowhere`, a test: every blast is nowhere, so no face can be told from the others; `own`: the same, and the game's own is asked for face -1.)
static TEST: std::sync::LazyLock<u8> = std::sync::LazyLock::new(|| match std::env::var("ISS_BLASTS").as_deref() {
    Ok("nowhere") => 1,
    Ok("own") => 2,
    _ => 0,
});

for_game! {
    fn found(list: usize, hit: usize) {
        FOUND.fetch_add(1, Relaxed);
        NOW.set(list);
        if *TEST != 0 {
            // SAFETY: the blast's list, on the caller's stack.
            unsafe { ((list + blast::AT) as *mut Four).write_unaligned([f32::NAN; 4]) };
        }
        own::found()(list, hit);
        NOW.set(0);
    }
    /// The nth face of a solid thing with a size of its own: where it looks, its corners, how many these are.
    fn face(shape: usize, n: i32, plane: *mut Four, corners: *mut Four) -> i32 {
        SIZED.fetch_add((n == 0 && NOW.get() != 0) as u32, Relaxed);
        if n >= 0 || *TEST == 2 {
            return own::face()(shape, n, plane, corners);
        }
        // SAFETY: the engine's own shape, and the blast's list while it is gone through; the caller's room for a face.
        unsafe {
            if NONE.fetch_add(1, Relaxed) < 8 {
                say!("a blast found no face of a solid thing: its size {:?}, moved by {:?}", rd::<Four>(shape + sized::SIZE), rd::<Four>(shape + sized::MOVED));
                if NOW.get() != 0 {
                    say!("  the blast at {:?}, turned {:?}", rd::<Four>(NOW.get() + blast::AT), rd::<[Four; 4]>(NOW.get() + blast::TURNED));
                }
            }
            *plane = [0.0; 4];
        }
        0
    }
}
theirs! {
    // A shape with a size made of another: into so many bytes, of which, how large, and how its skin goes along.
    with_size: 0x776240, fn(*mut u8, usize, *const Four, i32);
}
ours! {
    found(also): 0x45fbb0, fn(usize, usize), found;
    face(also): 0x7766b0, fn(usize, i32, *mut Four, *mut Four) -> i32, face;
}

/// For tests (`solids`): every solid thing in the world is looked at between two frames, whether each of its faces says where it looks.
pub fn solids() {
    // SAFETY: there the game's main thread is between two frames' scripts, and the physics between two of its steps.
    crate::probe::soon(|| unsafe { look() });
}
/// # Safety
/// The physics' world, between two of its steps.
unsafe fn look() {
    /// The world, once there is one; its bodies, 0x90 bytes each, the highest one's number; a body's shape, and what it is.
    const WORLD: u32 = 0x7f76e70;
    const BODIES: (usize, usize, usize) = (0x20, 0x90, 0x70);
    const SHAPE: usize = 0x50;
    const WHAT: usize = 0x58;
    /// Of a shape, by its class: its kind, how many faces. Kinds: 1 a body of flat faces, 7 and 8 many parts, each with a place and a size, 0x80 bytes: its size, what it is, free.
    const KIND: usize = 0x20;
    const FACES: usize = 0x60;
    const PARTS: (usize, usize) = (0x60, 0x68);
    const PART: usize = 0x80;
    #[repr(align(16))]
    struct Room([u8; 256]);
    // SAFETY: as laid out above, for all of it.
    unsafe {
        let world = rd::<usize>(host::at(WORLD));
        if world == 0 {
            return say!("solids: there is no world");
        }
        let (bodies, last) = (rd::<usize>(world + BODIES.0), rd::<u32>(world + BODIES.2) as usize);
        // (A place nobody uses keeps what was there: a thing that is gone hasn't a class any more.)
        let is_one = |s: usize| {
            let mut b = [0; 8];
            s >= 0x1_0000 && sys::memory::peek(s, &mut b) && (host::base()..host::base() + 0x100_0000).contains(&usize::from_le_bytes(b))
        };
        let says = |s: usize, at: usize| std::mem::transmute::<usize, host::game_fn!(fn(usize) -> i32)>(rd::<usize>(rd::<usize>(s) + at))(s);
        let kind = |s: usize| if is_one(s) { says(s, KIND) } else { -1 };
        let mut kinds = std::collections::BTreeMap::<i32, u32>::new();
        let (mut looked, mut faces, mut wrong, mut lost, mut nowhere, mut least) = (0, 0, 0, 0, 0, f32::MAX);
        // (Whose own answer for face -1 would be read where there is no memory: 0x781a30, the first corner's number and how many are before it.)
        let mut beyond = 0;
        let mut see = |s: usize, size: Four, skin: i32, who: String| {
            let mut room = Room([0; 256]);
            theirs::with_size()(room.0.as_mut_ptr(), s, &size, skin);
            let r = room.0.as_ptr() as usize;
            least = size[..3].iter().fold(least, |a, v| a.min(v.abs()));
            let half = |at: usize| rd::<u16>(at) as usize;
            beyond += !sys::memory::peek(s + 0x34 + half(s + 0x36) + half(s + half(s + 0x32) + 0x32 - 4), &mut [0; 16]) as u32;
            let n = says(r, FACES);
            let mut good = 0;
            for f in 0..n {
                let (mut plane, mut corners) = (Room([0; 256]), [[0.0f32; 4]; 16 * 17]);
                let at = (corners.as_mut_ptr() as usize).next_multiple_of(16) as *mut Four;
                own::face()(r, f, plane.0.as_mut_ptr().cast(), at);
                good += rd::<Four>(plane.0.as_ptr() as usize).iter().all(|v| v.is_finite()) as i32;
            }
            (looked, faces, wrong) = (looked + 1, faces + n, wrong + n - good);
            if good < n.max(1) {
                lost += (good == 0) as u32;
                if lost < 12 {
                    let of = rd::<usize>(r + sized::OF);
                    say!("solids: {who}: {good} of the {n} faces of {of:x} say where they look, its size {size:?} (made {:?}, moved by {:?}), skin {skin}", rd::<Four>(r + sized::SIZE), rd::<Four>(r + sized::MOVED));
                }
            }
        };
        for i in 1..=last.min(0xffff) {
            let b = bodies + i * BODIES.1;
            let s = rd::<usize>(b + SHAPE);
            if !is_one(s) || rd::<u32>(b + WHAT) == 0 {
                continue;
            }
            if !rd::<[f32; 16]>(b).iter().all(|v| v.is_finite()) {
                nowhere += 1;
                say!("solids: body {i} is nowhere: {:?}", rd::<[f32; 16]>(b));
            }
            let k = kind(s);
            *kinds.entry(k).or_default() += 1;
            if matches!(k, 7 | 8) {
                let (l, m) = (rd::<usize>(s + PARTS.0), rd::<i32>(s + PARTS.1));
                for (j, e) in (0..m.clamp(0, 0x8000) as usize).map(|j| (j, l + j * PART)) {
                    if rd::<u8>(e + 0x5e) != 0 {
                        continue;
                    }
                    let (c, size) = (rd::<usize>(e + SHAPE), rd::<Four>(e + 0x40));
                    let ck = kind(c);
                    *kinds.entry(100 + ck).or_default() += 1;
                    // (As 0x742fe0 has it: which parts get a size, and how their skin goes along.)
                    if ck >= 0 && rd::<u8>(c + 0x13) == 0 && rd::<u8>(c + 0x10) & 1 != 0 && size[..3] != [1.0; 3] {
                        see(c, size, (rd::<u32>(e + 0xc) >> 5 & 1 ^ 1) as i32, format!("body {i}, part {j}"));
                    }
                }
            } else if k == 1 {
                see(s, [1.0; 4], 0, format!("body {i}"));
            }
        }
        say!("solids: {last} bodies, by kind (parts of others from 100 on) {kinds:?}; {looked} with faces looked at, {faces} faces, {wrong} of them say nothing, {lost} things none at all; the least size {least}; {beyond} would end the game if asked for face -1; {nowhere} bodies nowhere");
        say!("blasts so far: {} solid things found around them, {} looks at one with a size of its own, {} without a face that could be told from the others", FOUND.load(Relaxed), SIZED.load(Relaxed), NONE.load(Relaxed));
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn there_is_no_face_before_the_first() {
        let (shape, mut plane) = ([[1.0f32; 4]; 8], [9.0; 4]);
        let n = super::face(shape.as_ptr() as usize, -1, &mut plane, std::ptr::null_mut());
        assert_eq!((n, plane), (0, [0.0; 4]));
    }
}
