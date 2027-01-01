//! Pixel programs that hand over nothing, or only a part, for a target they name: nothing <folder>
//! For each: the target, the parts, the program's own mask of what it writes (CB_SHADER_MASK), and the code's number.
#[path = "pack.rs"]
mod pack;
fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let mut seen = std::collections::BTreeSet::new();
    for (name, _, p) in pack::programs(&a[0], None) {
        let Ok(code) = gcn::decode_program(&p.code) else { continue };
        if p.stage != shaders::Stage::Pixel || p.for_pro() {
            continue;
        }
        let (forms, mask) = (p.registers.get(5).copied().unwrap_or(0), p.registers.get(11).copied().unwrap_or(0));
        let l: Vec<String> = code.iter().filter(|i| i.enc == gcn::Enc::Exp && i.exp_target() < 8 && i.exp_en() != 15).map(|i| format!("target {} parts {:x} form {:x} own mask {:x} from v{} v{}", i.exp_target(), i.exp_en(), forms >> (4 * i.exp_target()) & 15, mask >> (4 * i.exp_target()) & 15, i.exp_vsrc(0), i.exp_vsrc(1))).collect();
        let h = shaders::program::hash(&p.code);
        if !l.is_empty() && seen.insert(h) {
            println!("{h:016x} {name}: {}", l.join("; "));
        }
    }
}
