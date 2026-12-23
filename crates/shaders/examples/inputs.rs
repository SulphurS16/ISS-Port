//! How the pixel programs of a pack (`tools/re/orbs.py`) read what the card hands them in registers besides the interpolated values: inputs <folder>
//! For each of those inputs (SPI_PS_INPUT_ADDR's bits 7 to 15: the place on the screen, the side of the surface, ...): the first instruction that reads
//! its register, counted, with one program's name for each. For the side also the program's own setting of how it comes (SPI_BARYC_CNTL, bit 24: all
//! bits or none; else as a sign). After the example of the same name in the owner's Bloodborne port.
use std::collections::BTreeMap;
#[path = "pack.rs"]
mod pack;
const NAMES: [&str; 16] = ["persp sample", "persp center", "persp centroid", "pull model", "linear sample", "linear center", "linear centroid", "line stipple", "x", "y", "z", "w", "side", "ancillary", "coverage", "fixed place"];
const COUNT: [u32; 16] = [2, 2, 2, 3, 2, 2, 2, 1, 1, 1, 1, 1, 1, 1, 1, 1];
fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let mut by: BTreeMap<(usize, String), (u32, String)> = BTreeMap::new();
    let mut pixel = 0;
    for (_, h, p) in pack::programs(&a[0], None) {
        if p.stage != shaders::Stage::Pixel {
            continue;
        }
        pixel += 1;
        let r = |i: usize| p.registers.get(i).copied().unwrap_or(0);
        let code = gcn::decode_program(&p.code).unwrap_or_default();
        for bit in (7..16).filter(|k| r(7) & 1 << k != 0) {
            let at: u32 = (0..bit).filter(|k| r(7) & 1 << k != 0).map(|k| COUNT[k]).sum();
            let it = (gcn::OP_VGPR0 as u32 + at) as u16;
            let mut said = "never read".to_string();
            for i in &code {
                use gcn::Enc::*;
                let vector = matches!(i.enc, Vop1 | Vop2 | Vopc | Vop3);
                let n = match i.enc { Vop1 => 1, Vop2 | Vopc => 2, Vop3 => 3, _ => 0 };
                if vector && (0..n).any(|k| i.src(k) == it) {
                    said = format!("{:?} op {:#x} with {:?}", i.enc, i.op, (0..n).map(|k| if i.src(k) == it { "IT".into() } else if i.src(k) >= gcn::OP_VGPR0 { "v".into() } else { format!("{:#x}", i.src(k)) }).collect::<Vec<String>>());
                    break;
                }
                if (vector && i.enc != Vopc || i.enc == Vintrp) && i.vdst() as u32 == at {
                    said = "written over first".into();
                    break;
                }
                if matches!(i.enc, Mimg | Mubuf | Mtbuf | Ds) && i.mem_vaddr() as u32 == at {
                    said = format!("{:?} op {:#x} as an address", i.enc, i.op);
                    break;
                }
            }
            if bit == 12 {
                said += if r(9) >> 24 & 1 != 0 { "; set to all bits" } else { "; set to a sign" };
            }
            let e = by.entry((bit, said)).or_default();
            *e = (e.0 + 1, format!("{h:016x}"));
        }
    }
    println!("{pixel} pixel programs");
    for ((bit, k), (n, name)) in by {
        println!("{:16} {n:6} {k}   ({name})", NAMES[bit]);
    }
}
