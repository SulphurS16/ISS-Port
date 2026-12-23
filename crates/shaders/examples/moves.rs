//! Which compute programs of a folder are taken for programs that move things, and which look like some but aren't:
//!   moves <folder> [<folder to write their SPIR-V to>]
use shaders::program::usage;
use shaders::{Moves, Options, Stage, Variant};
#[path = "pack.rs"]
mod pack;
fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let m = Moves { before: 1, now: 1, into: 2 };
    let o = Options { moves: Some(m), ..Default::default() };
    let (mut taken, mut like, mut failed) = (0, Vec::new(), 0);
    let mut seen = std::collections::HashSet::new();
    for (_, _, p) in pack::programs(&a[0], None).into_iter().filter(|x| x.2.stage == Stage::Compute) {
        let hash = shaders::program::hash(&p.code);
        let has = |kind: u8, slot: u8| p.usage.iter().any(|u| u.kind == kind && u.slot == slot && u.flags & 3 == 0);
        if !seen.insert(hash) || !(has(usage::RW_RESOURCE, m.now) && has(usage::RW_RESOURCE, m.into)) {
            continue;
        }
        match p.translate(&o, &Variant::default()) {
            Ok(s) if s.notes_ways => {
                taken += 1;
                if let Some(f) = a.get(1) {
                    let b: Vec<u8> = s.spirv.iter().flat_map(|w| w.to_le_bytes()).collect();
                    std::fs::write(std::path::Path::new(f).join(format!("{hash:016x}.spv")), b).unwrap();
                }
            }
            Ok(_) => like.push((hash, has(usage::RESOURCE, m.before))),
            Err(e) => {
                failed += 1;
                println!("{hash:016x}: {e}");
            }
        }
    }
    println!("{taken} move things; {} write both lists but aren't taken ({} of them read the first); {failed} can't be translated", like.len(), like.iter().filter(|x| x.1).count());
    like.iter().take(12).for_each(|x| println!("  {:016x} {}", x.0, x.1));
}
