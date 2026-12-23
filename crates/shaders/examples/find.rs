//! Programs of a pack by what they are made of: find <folder> <vs|ps|cs> <most words> <text>... : those whose listing holds every text.
#[path = "pack.rs"]
mod pack;
fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let most: usize = a[2].parse().expect("how many words at most");
    for (name, h, p) in pack::programs(&a[0], None) {
        if !name.starts_with(&a[1]) || p.code.len() > most || p.for_pro() {
            continue;
        }
        let Ok(code) = gcn::decode_program(&p.code) else { continue };
        let l = gcn::listing(&code);
        if a[3..].iter().all(|t| l.contains(t.as_str())) {
            println!("{h:016x} {name}: {} words, {} user registers, threads {:?}, slots {}", p.code.len(), p.user_registers(), p.threads(), p.usage.iter().map(|u| format!("{:x}:{:x}", u.kind, u.slot)).collect::<Vec<_>>().join(" "));
        }
    }
}
