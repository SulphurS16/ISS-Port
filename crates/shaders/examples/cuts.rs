//! For cards whose pixel programs can't read a triangle's corners: where pixel programs cut a number that was interpolated to a whole one, and what lies between: cuts <pack>
//! Counted by the way from `v_interp_p2_f32` to the cut: the instructions that worked on it in between, with one program's name for each. (`emit::whole_numbers` makes good what the card's own
//! interpolation is off by; every way listed here that hands over a number of something has to be known there.)
use shaders::Stage;
use std::collections::BTreeMap;
#[path = "pack.rs"]
mod pack;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let mut ways: BTreeMap<String, (u32, String)> = BTreeMap::new();
    for (name, h, p) in pack::programs(&a[0], None) {
        if p.stage != Stage::Pixel {
            continue;
        }
        let code = gcn::decode_program(&p.code).unwrap_or_default();
        use gcn::Enc::*;
        // What stands in each register, by how it came there from an input; gone when anything else is written over it.
        let mut from: BTreeMap<u32, String> = BTreeMap::new();
        for i in &code {
            let n = match i.enc { Vop1 => 1, Vop2 | Vopc => 2, Vop3 => 3, _ => 0 };
            let read: Vec<String> = (0..n).filter_map(|k| from.get(&(i.src(k) as u32).checked_sub(gcn::OP_VGPR0 as u32)?).cloned()).collect();
            let what = i.name();
            let cuts = ["v_cvt_u32", "v_cvt_i32", "v_cvt_flr", "v_cvt_rpi", "v_floor", "v_trunc", "v_fract", "v_ceil", "v_rndne", "v_cvt_pk", "v_cmp_eq", "v_cmp_neq", "v_cmp_lg", "v_cvt_ubyte"].iter().any(|c| what.starts_with(c));
            if cuts {
                for r in &read {
                    let e = ways.entry(format!("{r} -> {what}")).or_default();
                    *e = (e.0 + 1, format!("{name} {h:016x}"));
                }
            }
            match i.enc {
                Vintrp => {
                    let q = p.pixel_inputs[i.interp_attr() as usize];
                    if !q.flat && i.op == 1 { from.insert(i.vdst() as u32, "interpolated".into()); } else { from.remove(&(i.vdst() as u32)); }
                }
                Vop1 | Vop2 | Vop3 => {
                    let to = i.vdst() as u32;
                    match read.first().filter(|r| r.matches("->").count() < 4 && !cuts) {
                        Some(r) => drop(from.insert(to, format!("{r} -> {what}"))),
                        None => drop(from.remove(&to)),
                    }
                }
                Mimg => (0..i.mimg_dmask().count_ones().max(1)).for_each(|k| drop(from.remove(&(i.mem_vdata() as u32 + k)))),
                Mubuf | Mtbuf => (0..(i.op & 3) as u32 + 1).for_each(|k| drop(from.remove(&(i.mem_vdata() as u32 + k)))),
                _ => {}
            }
        }
    }
    let mut l: Vec<_> = ways.into_iter().collect();
    l.sort_by_key(|x| std::cmp::Reverse(x.1.0));
    for (k, (n, name)) in l {
        println!("{n:6} {k}   ({name})");
    }
}
