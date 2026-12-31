//! A depth for flat particles, so that the card itself throws away what is hidden.
//!
//! The game draws all of a frame's flat particles (smoke, steam, dust, sparks) without a test of depth: each point asks the picture of depths what is there and fades out where that is close,
//! up to a little behind it (`programs/flat.frag`). So whatever smoke lies behind a wall is worked out point by point and then thrown away. In a room full of it that was more than half of all
//! points: 21 of 38 layers on each point of the screen (2026-12-31, the cannery with the chain). The card tests depths before it works anything out, whole blocks of points at a time.
//!
//! Here the vertex program hands the card another depth than the particle's own: that of a place nearer by the way over which it fades out, and a little more. What the test throws away then is
//! exactly what would have come to nothing in the end. Only that depth is another. What is handed on to the pixel program, where on the screen the particle lies and how it fades stays as it is.
//!
//! The change is made in the translated program (`own::ByHand`): in front of its end. Its two last registers, which the game leaves free, bring the two numbers that lead from a depth to a distance.

use rspirv::binary::Assemble;
use rspirv::dr::{Builder, Loader, Operand};
use rspirv::spirv::{BuiltIn, Decoration, Op, StorageClass};

/// Where the program finds the two numbers (`Context::flats`). Both nought: its depth stays its own.
pub const REGISTER: usize = 14;
/// How much further than it fades out it still counts as seen, for depths are worked out a little differently on each side.
const MORE: f32 = 1.05;
/// By the console's numbers of what it hands on: 15 has one through the way it fades over (its fourth), 16 its depth (its third).
const FADES: u32 = 15;
const DEPTH: u32 = 16;

/// The program changed; None: it isn't built as this one is.
pub fn nearer(words: &[u32]) -> Option<Vec<u32>> {
    let mut l = Loader::new();
    rspirv::binary::parse_words(words, &mut l).ok()?;
    let mut b = Builder::new_from_module(l.module());
    let of = |b: &Builder, class: StorageClass| -> Vec<u32> {
        let m = b.module_ref();
        m.types_global_values.iter().filter(|i| i.class.opcode == Op::Variable && i.operands.first() == Some(&Operand::StorageClass(class))).filter_map(|i| i.result_id).collect()
    };
    let (outputs, pushed) = (of(&b, StorageClass::Output), of(&b, StorageClass::PushConstant));
    let decorated = |b: &Builder, what: Decoration, value: Operand| {
        let l = b.module_ref().annotations.iter().filter(|i| i.class.opcode == Op::Decorate && i.operands.get(1) == Some(&Operand::Decoration(what)) && i.operands.get(2) == Some(&value));
        l.filter_map(|i| if let Some(Operand::IdRef(id)) = i.operands.first() { Some(*id) } else { None }).find(|id| outputs.contains(id))
    };
    let place = decorated(&b, Decoration::BuiltIn, Operand::BuiltIn(BuiltIn::Position))?;
    let fades = decorated(&b, Decoration::Location, Operand::LiteralBit32(FADES))?;
    let depth = decorated(&b, Decoration::Location, Operand::LiteralBit32(DEPTH))?;
    let [registers] = pushed[..] else { return None };
    // Its one end.
    let Some(Operand::IdRef(main)) = b.module_ref().entry_points.first()?.operands.get(1).cloned() else { return None };
    let function = b.module_ref().functions.iter().position(|f| f.def_id() == Some(main))?;
    let ends: Vec<usize> = (b.module_ref().functions[function].blocks.iter().enumerate()).filter(|(_, x)| x.instructions.last().is_some_and(|i| i.class.opcode == Op::Return)).map(|x| x.0).collect();
    let [end] = ends[..] else { return None };
    let (f, u, truth) = (b.type_float(32, None), b.type_int(32, 0), b.type_bool());
    let v = b.type_vector(f, 4);
    let (to_f, to_v, to_u) = (b.type_pointer(None, StorageClass::Output, f), b.type_pointer(None, StorageClass::Output, v), b.type_pointer(None, StorageClass::PushConstant, u));
    let _ = to_v;
    let [k0, k2, k3, first, second] = [0, 2, 3, REGISTER as u32, REGISTER as u32 + 1].map(|n| b.constant_bit32(u, n));
    let [none, one, more] = [0.0f32, 1.0, MORE].map(|n| b.constant_bit32(f, n.to_bits()));
    b.select_function(Some(function)).ok()?;
    b.select_block(Some(end)).ok()?;
    b.pop_instruction().ok()?;
    let read = |b: &mut Builder, from: u32, i: u32| {
        let p = b.access_chain(to_f, None, from, [i]).ok()?;
        b.load(f, None, p, None, []).ok()
    };
    let register = |b: &mut Builder, i: u32| {
        let p = b.access_chain(to_u, None, registers, [k0, i]).ok()?;
        let w = b.load(u, None, p, None, []).ok()?;
        b.bitcast(f, None, w).ok()
    };
    // (A distance is one through first + second * depth.)
    let (first, second) = (register(&mut b, first)?, register(&mut b, second)?);
    let (depth, fades, w) = (read(&mut b, depth, k2)?, read(&mut b, fades, k3)?, read(&mut b, place, k3)?);
    let through = b.f_mul(f, None, second, depth).ok()?;
    let through = b.f_add(f, None, first, through).ok()?;
    let far = b.f_div(f, None, one, through).ok()?;
    let way = b.f_div(f, None, more, fades).ok()?;
    let near = b.f_sub(f, None, far, way).ok()?;
    let back = b.f_div(f, None, one, near).ok()?;
    let back = b.f_sub(f, None, back, first).ok()?;
    let back = b.f_div(f, None, back, second).ok()?;
    // (Nearer than the eye, or by an endless way: as near as can be. Depths go from 1, near, to 0.)
    let ahead = b.f_ord_greater_than(truth, None, near, none).ok()?;
    let less = b.f_ord_less_than(truth, None, back, one).ok()?;
    let fine = b.logical_and(truth, None, ahead, less).ok()?;
    let above = b.f_ord_greater_than(truth, None, back, none).ok()?;
    let back = b.select(f, None, above, back, none).ok()?;
    let new = b.select(f, None, fine, back, one).ok()?;
    let new = b.f_mul(f, None, new, w).ok()?;
    let on = b.f_unord_not_equal(truth, None, second, none).ok()?;
    let old = read(&mut b, place, k2)?;
    let new = b.select(f, None, on, new, old).ok()?;
    let p = b.access_chain(to_f, None, place, [k2]).ok()?;
    b.store(p, new, None, []).ok()?;
    b.ret().ok()?;
    Some(b.module().assemble())
}

#[cfg(test)]
#[path = "../../shaders/examples/pack.rs"]
mod pack;
#[cfg(test)]
mod tests {
    /// What the program works out, by hand: a place as far behind another as a particle fades out over is just not hidden by it, whatever the lens.
    #[test]
    fn what_is_thrown_away_had_faded_out() {
        for (near, end) in [(10.0f64, 0.0f64), (4.0, 0.0001), (25.0, 0.001)] {
            // (Depth is end + near / distance, so a distance is 1 / (depth / near - end / near).)
            let (first, second) = (-end / near, 1.0 / near);
            for at in [50.0f64, 300.0, 5_000.0, 60_000.0] {
                for way in [1.0f64, 20.0, 400.0] {
                    let depth = end + near / at;
                    let far = 1.0 / (first + second * depth);
                    let nearer = far - 1.05 * way;
                    let given = if nearer > 0.0 { (1.0 / nearer - first) / second } else { 1.0 };
                    let given = if (0.0..1.0).contains(&given) || nearer > 0.0 && given < 1.0 { given.max(0.0) } else { 1.0 };
                    // Things in front of it by less than the way, and by more than that and the margin.
                    for (ahead, stays) in [(0.0, true), (0.5, true), (0.999, true), (1.2, false), (3.0, false)] {
                        let there = at - ahead * way;
                        if there > near * 1.01 {
                            let of_thing = end + near / there;
                            assert!((given >= of_thing) == stays || (given - of_thing).abs() < 1e-9 || given == 1.0 && stays, "{near} {end}: {at} fading over {way}, {ahead} of it ahead");
                        }
                    }
                }
            }
        }
    }
    /// The game's program, translated for every kind of card, can be changed: with each choice of what a card can do, and in the forms it is used in. (With the programs `tools/re/orbs.py` keeps:
    /// `ISS_SHADERS=<their folder>`; `ISS_SPV=<a folder>`: what comes out goes there, for the validator.)
    #[test]
    #[ignore]
    fn it_can_be_changed_for_every_card() {
        use shaders::{Options, Variant};
        let folder = std::env::var("ISS_SHADERS").unwrap();
        let l = super::pack::programs(&folder, Some(&format!("{:016x}", crate::own::FLAT[0])));
        assert_eq!(l.len(), 1);
        let mut made = 0;
        for bits in 0..1u32 << 7 {
            let on = |i: u32| bits >> i & 1 != 0;
            for subgroup_size in [8, 16, 32, 64] {
                let o = Options { barycentric: on(0), subgroup_size, max_reconverge: on(1), quads: on(2), denorm_flush32: on(3), keep_nan: on(4), guard: on(5), ..Default::default() };
                let v = Variant { degamma: on(6), ..Default::default() };
                let w = l[0].2.translate(&o, &v).unwrap().spirv;
                let n = super::nearer(&w).unwrap_or_else(|| panic!("{o:?} {v:?}"));
                assert!(n.len() > w.len());
                made += 1;
                if let Ok(to) = std::env::var("ISS_SPV")
                    && subgroup_size == 32
                {
                    std::fs::write(format!("{to}/near-{bits:03}.spv"), n.iter().flat_map(|w| w.to_le_bytes()).collect::<Vec<u8>>()).unwrap();
                }
            }
        }
        println!("{made} programs changed");
    }
}
