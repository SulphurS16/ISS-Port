//! A sum of every translation of a pack, to hold two versions of the translator against each other: sums <pack> <out.txt>. A line a program: its code's number, `changed` where `Program::changed` says so, its name, and the
//! sums for a card with everything, with the programs that move things noted, for AMD's, for the barest, cut by a plane, and its corners alone. Two such files then go through `diff`.
use shaders::{Moves, Options, Stage, Variant};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
#[path = "pack.rs"]
mod pack;
fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let l: Vec<_> = pack::programs(&a[0], None).into_iter().filter(|x| !x.2.for_pro()).collect();
    let all = Options::default();
    let bare = Options { barycentric: false, max_reconverge: false, quads: false, denorm_flush32: false, keep_nan: false, group_memory: 32 << 10, ..all };
    let moves = Options { moves: Some(Moves { before: 1, now: 1, into: 2 }), ..all };
    let (next, out) = (AtomicUsize::new(0), std::sync::Mutex::new(Vec::new()));
    std::thread::scope(|s| {
        for _ in 0..std::env::var("THREADS").ok().and_then(|n| n.parse().ok()).unwrap_or(12) {
            let work = || {
                while let Some((name, _, p)) = l.get(next.fetch_add(1, Relaxed)) {
                    let sum = |o: &Options, v: &Variant| match p.translate(o, v) {
                        Ok(x) => format!("{:016x}", x.spirv.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, w| (h ^ *w as u64).wrapping_mul(0x100_0000_01b3))),
                        Err(_) => "-".into(),
                    };
                    let plain = Variant::default();
                    let mut r = vec![sum(&all, &plain), sum(&moves, &plain), sum(&Options { blends: true, ..all }, &plain), sum(&bare, &plain)];
                    if p.stage == Stage::Vertex {
                        r.extend([sum(&all, &Variant { cut: true, ..Default::default() }), sum(&all, &Variant { corners: true, ..Default::default() })]);
                    }
                    out.lock().unwrap().push(format!("{:016x} {} {name} {}", shaders::program::hash(&p.code), if p.changed() { "changed" } else { "-" }, r.join(" ")));
                }
            };
            std::thread::Builder::new().stack_size(16 << 20).spawn_scoped(s, work).unwrap();
        }
    });
    let mut l = out.into_inner().unwrap();
    l.sort();
    l.dedup();
    std::fs::write(&a[1], l.join("\n") + "\n").unwrap();
    println!("{} different programs", l.len());
}
