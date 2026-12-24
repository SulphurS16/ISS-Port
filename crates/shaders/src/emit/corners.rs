//! A vertex program as a compute program (`Variant::corners`): it is run for every corner of a draw's triangles and leaves only where they come to lie, for
//! whoever sorts them for rays. Everything the program does on the way (bones, wind, things in many copies) is done as for the draw itself.
//!
//! What it leaves are the first, second and fourth number of its position. A picture's space holds the third one twice over (it goes by the fourth), and
//! those three are the view's own axes, each only stretched: triangles stay triangles there, and straight lines straight. (On a map seen straight along one
//! axis, a sun's, the fourth is always one: there it is the third that is left.)
//!
//! (After the owner's First Light port, `crates/shaders/src/emit/corners.rs`, 143a4ae; there resources are bound, here they are found by address.)

use super::{R, T, e, memory, ok};
use rspirv::spirv::{self, BuiltIn, Word};

/// Its push constants, behind the program's sixteen user registers: the address of the indices (0: the corners as they come), bits (1: indices of 32 bits; 2: the
/// third number and not the fourth), corners of one instance, corners in all, the number of the first one of this run, and the address where the first corner
/// of all goes, twelve bytes each.
pub const WORDS: u32 = 8;
/// Where those begin among the push constants.
pub const FROM: u32 = 16;
/// Corners one group does.
pub const LANES: u32 = 64;

/// Lets the program begin at its corner's number and instance.
pub fn begin(tr: &mut T) -> R<()> {
    let (u, u64_) = (tr.t.u32, tr.t.u64);
    let word = |tr: &mut T, k: u32| memory::user_register(tr, FROM + k);
    let two = |tr: &mut T, k: u32| -> R<Word> {
        let (lo, hi) = (word(tr, k)?, word(tr, k + 1)?);
        let v = e(tr.b.composite_construct(tr.t.v2u, None, [lo, hi]))?;
        e(tr.b.bitcast(tr.t.u64, None, v))
    };
    // Which corner: past the last one the last one once more.
    let gid = tr.input(tr.t.v3u, Some(BuiltIn::GlobalInvocationId), None);
    let g = e(tr.b.load(tr.t.v3u, None, gid, None, []))?;
    let x = e(tr.b.composite_extract(u, None, g, [0]))?;
    let first = word(tr, 5)?;
    let i = e(tr.b.i_add(u, None, x, first))?;
    let (all, one) = (word(tr, 4)?, tr.u(1));
    let last = e(tr.b.i_sub(u, None, all, one))?;
    let i = tr.glsl2(u, spirv::GlslStd450Op::UMin, i, last)?;
    let each = word(tr, 3)?;
    let (k, instance) = (e(tr.b.u_mod(u, None, i, each))?, e(tr.b.u_div(u, None, i, each))?);
    // Its vertex, by the indices where there are any.
    let (indices, bits) = (two(tr, 0)?, word(tr, 2)?);
    let zero = tr.b.constant_bit64(u64_, 0);
    let there = e(tr.b.i_not_equal(tr.t.bool_, None, indices, zero))?;
    let (some, merge) = (tr.b.id(), tr.b.id());
    let from = tr.b.selected_block().ok_or("no block")?;
    let from = tr.b.module_ref().functions.last().and_then(|f| f.blocks[from].label_id()).ok_or("no label")?;
    ok(tr.b.selection_merge(merge, spirv::SelectionControl::NONE))?;
    ok(tr.b.branch_conditional(there, some, merge, []))?;
    e(tr.b.begin_block(Some(some)))?;
    let (kone, two_, three) = (tr.u(1), tr.u(2), tr.u(3));
    let wide = e(tr.b.bitwise_and(u, None, bits, kone))?;
    // (Bytes an index has: 2, or 4.)
    let shift = e(tr.b.i_add(u, None, kone, wide))?;
    let by = e(tr.b.shift_left_logical(u, None, k, shift))?;
    let by = e(tr.b.u_convert(u64_, None, by))?;
    let at = e(tr.b.i_add(u64_, None, indices, by))?;
    let low = e(tr.b.u_convert(u, None, at))?;
    let odd = e(tr.b.bitwise_and(u, None, low, two_))?;
    let mask = tr.b.constant_bit64(u64_, !3);
    let round = e(tr.b.bitwise_and(u64_, None, at, mask))?;
    let w = memory::words(tr, round, 1)?[0];
    let up = e(tr.b.shift_left_logical(u, None, odd, three))?;
    let half = e(tr.b.shift_right_logical(u, None, w, up))?;
    let k16 = tr.u(0xFFFF);
    let half = e(tr.b.bitwise_and(u, None, half, k16))?;
    let kz = tr.u(0);
    let is_wide = e(tr.b.i_not_equal(tr.t.bool_, None, wide, kz))?;
    let index = e(tr.b.select(u, None, is_wide, w, half))?;
    let some = tr.b.selected_block().and_then(|b| tr.b.module_ref().functions.last()?.blocks[b].label_id()).ok_or("no label")?;
    ok(tr.b.branch(merge))?;
    e(tr.b.begin_block(Some(merge)))?;
    let vertex = e(tr.b.phi(u, None, [(k, from), (index, some)]))?;
    // (v0 the vertex, v1 to v3 the instance, both from zero; where the draw's instances begin stands in the register the program names for it, as it was set.)
    tr.set_vreg_raw(0, vertex)?;
    for r in 1..4 {
        tr.set_vreg_raw(r, instance)?;
    }
    let third = e(tr.b.bitwise_and(u, None, bits, two_))?;
    let third = e(tr.b.i_not_equal(tr.t.bool_, None, third, kz))?;
    // Where it goes.
    let out = two(tr, 6)?;
    let k12 = tr.u(12);
    let by = e(tr.b.i_mul(u, None, i, k12))?;
    let by = e(tr.b.u_convert(u64_, None, by))?;
    tr.corner = Some((e(tr.b.i_add(u64_, None, out, by))?, third));
    Ok(())
}

/// The program's position: three of its numbers are written.
pub fn leave(tr: &mut T, position: &[Word]) -> R<()> {
    let (at, third) = tr.corner.ok_or("a corner without a place")?;
    let (z, w) = (tr.to_u(position[2])?, tr.to_u(position[3])?);
    let last = e(tr.b.select(tr.t.u32, None, third, z, w))?;
    for (k, v) in [position[0], position[1], last].into_iter().enumerate() {
        let v = tr.to_u(v)?;
        memory::put(tr, at, k as u32, v)?;
    }
    Ok(())
}
