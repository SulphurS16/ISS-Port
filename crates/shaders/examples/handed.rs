//! Which compute programs hand something from lane to lane through a buffer:  handed <folder>
use shaders::{Options, Stage, Variant};
#[path = "pack.rs"]
mod pack;
fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let (mut n, mut behind, mut own) = (0, 0, 0);
    let mut seen = std::collections::HashSet::new();
    for (name, _, p) in pack::programs(&a[0], None).into_iter().filter(|x| x.2.stage == Stage::Compute) {
        let hash = shaders::program::hash(&p.code);
        if !seen.insert(hash) {
            continue;
        }
        let (at, b, barrier) = p.handed().unwrap_or_default();
        n += (at > 0) as usize;
        behind += (b > 0) as usize;
        own += barrier as usize;
        if at > 0 || b > 0 || barrier && a.len() > 1 {
            let s = p.translate(&Options::default(), &Variant::default());
            let how = s.map_or_else(|e| e, |s| format!("wave {}, structured {}", s.wave, s.structured));
            println!("{hash:016x} {name}: {at} instructions in loops, {b} buffers read behind a write, own barrier beside a written buffer {barrier}; groups of {:?}; {how}", p.threads());
        }
    }
    println!("{n} of {} hand things over in loops; {behind} read behind a write; {own} have barriers of their own beside buffers they write", seen.len());
}
