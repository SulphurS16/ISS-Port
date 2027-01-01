//! Programs that choose a texture or a sampler lane by lane, by the strictest reckoning, held against what the translation takes them for: chosen <folder>.
//! (Cards that run many lanes together take the first one's for all where a program doesn't say that they differ.)
#[path = "pack.rs"]
mod pack;
use gcn::{Enc, Inst};

/// Scalar registers that may differ between lanes: whatever a lane's own value reaches, by any way at all.
fn strict(code: &[Inst]) -> Vec<bool> {
    let mut v = vec![false; 256];
    loop {
        let before = v.clone();
        let mut scc = false;
        for i in code {
            let bad = |r: u32| r < 128 && v[r as usize];
            let (to, n) = match i.enc {
                Enc::Vop1 | Enc::Vop2 | Enc::Vop3 if matches!(i.vop3_equiv(), Some(0x101 | 0x182)) => (Some(i.vdst() as usize & 127), 1),
                Enc::Sop1 if scc_read(i) && scc || (Enc::Sop1 == i.enc && (bad(i.ssrc0() as u32) || bad(i.ssrc0() as u32 + 1))) => (Some(i.sdst() as usize & 127), 2),
                Enc::Sop2 if scc_read(i) && scc || (Enc::Sop2 == i.enc && [i.ssrc0() as u32, i.ssrc1() as u32].iter().any(|r| bad(*r) || gcn::sop_is_64(i.enc, i.op) && bad(r + 1))) => (Some(i.sdst() as usize & 127), if gcn::sop_is_64(i.enc, i.op) { 2 } else { 1 }),
                Enc::Smrd if i.op < 13 && (bad(i.smrd_sbase() as u32) || bad(i.smrd_sbase() as u32 + 1) || i.smrd_const_offset().is_none() && bad(i.smrd_offset())) => (Some(i.sdst() as usize & 127), 1 << (i.op & 7).min(4)),
                _ => (None, 0),
            };
            if let Some(to) = to {
                (0..n).for_each(|k| v[(to + k) & 127] = true);
            }
            let bad = |r: u32| r < 128 && v[r as usize];
            match i.enc {
                Enc::Sopc => scc = bad(i.ssrc0() as u32) || bad(i.ssrc1() as u32),
                Enc::Sop1 | Enc::Sop2 => scc |= to.is_some(),
                _ => {}
            }
        }
        if v == before {
            return v;
        }
    }
}
fn scc_read(i: &Inst) -> bool {
    i.name().contains("cselect") || i.name().contains("cmov") || i.name().contains("addc") || i.name().contains("subb")
}

/// (As `crates/shaders/src/emit/mod.rs` has it.)
/// Scalar registers written by `v_readlane` and `v_readfirstlane`, and those copied from them.
fn lane_written(code: &[Inst]) -> Vec<bool> {
    let mut v = vec![false; 128];
    for _ in 0..2 {
        for i in code {
            match i.enc {
                Enc::Vop1 | Enc::Vop2 | Enc::Vop3 if matches!(i.vop3_equiv(), Some(0x101 | 0x182)) => v[(i.vdst() & 127) as usize] = true,
                Enc::Sop1 | Enc::Sop2 if [i.ssrc0(), i.ssrc1()].iter().take(if i.enc == Enc::Sop1 { 1 } else { 2 }).any(|&r| r < 104 && v[r as usize]) => {
                    v[(i.sdst() & 127) as usize] = true;
                    if gcn::sop_is_64(i.enc, i.op) {
                        v[(i.sdst() as usize + 1) & 127] = true;
                    }
                }
                // A table entry found through such a register.
                Enc::Smrd if i.op < 13 && (v[i.smrd_sbase() as usize] || (i.smrd_const_offset().is_none() && v[(i.smrd_offset() & 127) as usize])) => {
                    for k in 0..1usize << (i.op & 7).min(4) {
                        v[(i.sdst() as usize + k) & 127] = true;
                    }
                }
                _ => {}
            }
        }
    }
    v
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let (mut all, mut by_lane, mut missed) = (0, 0, 0);
    for (name, h, p) in pack::programs(&a[0], None) {
        let Ok(code) = gcn::decode_program(&p.code) else { continue };
        all += 1;
        let (s, t) = (strict(&code), lane_written(&code));
        let (mut one, mut miss) = (0, Vec::new());
        for i in code.iter().filter(|i| i.enc == Enc::Mimg) {
            let sampled = i.op >= 32;
            let any = |v: &[bool]| (0..8).any(|k| v[(i.mem_srsrc() as usize + k) & 127]) || sampled && (0..4).any(|k| v[(i.mimg_ssamp() as usize + k) & 127]);
            one += any(&s) as u32;
            if any(&s) && !any(&t) {
                miss.push(format!("{:#x} {}", i.pc, i.name()));
            }
        }
        by_lane += (one > 0) as u32;
        if !miss.is_empty() {
            missed += 1;
            println!("{:016x} {h:016x} {name}: {} of {one}: {}", shaders::program::hash(&p.code), miss.len(), miss.iter().take(4).cloned().collect::<Vec<_>>().join(", "));
        }
    }
    println!("{all} programs, {by_lane} choose a texture or sampler by lane, {missed} without saying so");
}
