//! In which form pixel programs hand over their colours, by target: exports <folder> [<target> <form> to name the programs]
#[path = "pack.rs"]
mod pack;
use std::collections::BTreeMap;
const FORMS: [&str; 16] = ["none", "32_R", "32_GR", "32_AR", "fp16", "unorm16", "snorm16", "uint16", "sint16", "32_ABGR", "?", "?", "?", "?", "?", "?"];
fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let mut by: BTreeMap<(u32, String), Vec<String>> = BTreeMap::new();
    for (name, _, p) in pack::programs(&a[0], None) {
        if p.stage != shaders::Stage::Pixel || p.for_pro() {
            continue;
        }
        let forms = p.registers.get(5).copied().unwrap_or(0);
        let Ok(code) = gcn::decode_program(&p.code) else { continue };
        for i in code.iter().filter(|i| i.enc == gcn::Enc::Exp && i.exp_target() < 8) {
            let t = i.exp_target() as u32;
            by.entry((t, format!("{}{} parts {:x}", FORMS[(forms >> (4 * t) & 15) as usize], if i.exp_compr() { ", two in one" } else { "" }, i.exp_en()))).or_default().push(format!("{:016x} {name}", shaders::program::hash(&p.code)));
        }
    }
    for ((t, f), mut v) in by {
        v.sort();
        v.dedup_by(|x, y| x[..16] == y[..16]);
        let named = a.get(1).is_some_and(|x| *x == t.to_string()) && a.get(2).is_none_or(|x| f.starts_with(x.as_str()));
        println!("target {t}: {f}: {} programs   {}", v.len(), if named { v.join("\n") } else { v[0].clone() });
    }
}
