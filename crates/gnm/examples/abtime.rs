//! Compile times of the same programs translated in two ways (`<VAR>` set or not), each the best of some rounds, in turn, so that other work on the PC does little:
//!   abtime <folder> <VAR> <n>        every nth compute program
use gpu::Gpu;
use shaders::{Moves, Options, Stage, Variant};
use std::time::Instant;
#[path = "../../shaders/examples/pack.rs"]
mod pack;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let every: usize = a[2].parse().unwrap();
    let g: &'static Gpu = Gpu::new(&[], false, None).expect("a device");
    let c = &g.caps;
    let options = Options {
        barycentric: c.barycentric,
        blends: c.blends,
        subgroup_size: if (c.lanes.0..=c.lanes.1).contains(&32) { 32 } else { c.usual_lanes },
        max_reconverge: c.reconverge,
        denorm_flush32: c.flush_denormals,
        quads: c.quads,
        keep_nan: c.keeps_nan,
        group_memory: c.group_memory,
        guard: true,
        moves: Some(Moves { before: 1, now: 1, into: 2 }),
    };
    let mut seen = std::collections::HashSet::new();
    let (mut sum, mut words, mut n) = ([0f32; 2], [0usize; 2], 0);
    let mut worst = vec![];
    let mut mark = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as u32;
    for (_, _, p) in pack::programs(&a[0], None).into_iter().filter(|x| x.2.stage == Stage::Compute && !x.2.for_pro()) {
        let h = shaders::program::hash(&p.code);
        if !seen.insert(h) || seen.len() % every != 0 {
            continue;
        }
        let mut best = [f32::MAX; 2];
        for round in 0..3 {
            for w in 0..2 {
                // SAFETY: this thread alone reads it.
                unsafe { if w == 1 { std::env::set_var(&a[1], "1") } else { std::env::remove_var(&a[1]) } };
                let Ok(mut s) = p.translate(&options, &Variant::default()) else { continue };
                // (Another program to every cache each time.)
                s.spirv[2] = mark;
                mark += 1;
                let t = Instant::now();
                let m = g.module(&s.spirv).expect("a module");
                let _ = g.compute(&m, if s.wave64 { 64 } else { options.subgroup_size });
                best[w] = best[w].min(t.elapsed().as_secs_f32() * 1e3);
                if round == 0 {
                    words[w] += s.spirv.len();
                }
            }
        }
        n += 1;
        (0..2).for_each(|w| sum[w] += best[w]);
        worst.push((best[0], best[1], h));
    }
    worst.sort_by(|a, b| b.0.total_cmp(&a.0));
    println!("{n} programs: without {:.0} ms each ({} words), with {} {:.0} ms ({}); {}", sum[0] / n as f32, words[0] / n, a[1], sum[1] / n as f32, words[1] / n, worst.iter().take(6).map(|w| format!("{:016x} {:.0} {:.0}", w.2, w.0, w.1)).collect::<Vec<_>>().join(", "));
}
