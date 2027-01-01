//! How long the driver takes to make the pipelines of compute programs:
//!   computetime <folder> <hash>...        each program named (the folder as `tools/re/orbs.py` leaves it), translated as the port does, its pipeline timed
//!   computetime <folder> every <n>        every nth compute program, and the sums
//! With `GPU_COLD=1`, or the driver's cache in an empty folder (`__GL_SHADER_DISK_CACHE_PATH`), as on a first start. (After the owner's Shadow of the
//! Colossus port, the tool of that name.)
use gpu::Gpu;
use shaders::{Moves, Options, Stage, Variant};
use std::time::Instant;
#[path = "../../shaders/examples/pack.rs"]
mod pack;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let every = if a.get(1).is_some_and(|x| x == "every") { a.get(2).and_then(|n| n.parse::<usize>().ok()).unwrap_or(10).max(1) } else { 0 };
    let want: Vec<u64> = if every > 0 { vec![] } else { a[1..].iter().filter_map(|h| u64::from_str_radix(h, 16).ok()).collect() };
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
        guard: std::env::var("NO_GUARD").is_err(),
        moves: std::env::var("NO_MOVES").is_err().then_some(Moves { before: 1, now: 1, into: 2 }),
    };
    // `threads <t> every <n>`: so many at once, and how long it takes in all.
    if a.get(1).is_some_and(|x| x == "threads") {
        let (t, n) = (a[2].parse::<usize>().unwrap_or(1), a.get(4).and_then(|n| n.parse::<usize>().ok()).unwrap_or(40));
        let l: Vec<_> = pack::programs(&a[0], None).into_iter().filter(|x| x.2.stage == Stage::Compute && !x.2.for_pro()).step_by(n).collect();
        let next = std::sync::atomic::AtomicUsize::new(0);
        let begin = Instant::now();
        std::thread::scope(|s| {
            for _ in 0..t {
                std::thread::Builder::new().stack_size(16 << 20).spawn_scoped(s, || {
                    while let Some((_, _, p)) = l.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) {
                        let Ok(x) = p.translate(&options, &Variant::default()) else { continue };
                        let m = g.module(&x.spirv).expect("a module");
                        let _ = g.compute(&m, if x.wave64 { 64 } else { options.subgroup_size });
                    }
                }).unwrap();
            }
        });
        return println!("{} programs by {t} threads: {:.1} s", l.len(), begin.elapsed().as_secs_f32());
    }
    let mut seen = std::collections::HashSet::new();
    let (mut n, mut words, mut translated, mut made, mut worst) = (0usize, 0usize, 0f32, 0f32, vec![]);
    for (_, _, p) in pack::programs(&a[0], None).into_iter().filter(|x| x.2.stage == Stage::Compute && !x.2.for_pro()) {
        let h = shaders::program::hash(&p.code);
        if !seen.insert(h) || if every > 0 { seen.len() % every != 0 } else { !want.contains(&h) } {
            continue;
        }
        let t = Instant::now();
        let s = match p.translate(&options, &Variant::default()) {
            Ok(s) => s,
            Err(e) => {
                println!("{h:016x}: {e}");
                continue;
            }
        };
        let tt = t.elapsed().as_secs_f32() * 1e3;
        let t = Instant::now();
        let m = g.module(&s.spirv).expect("a module");
        let r = g.compute(&m, if s.wave64 { 64 } else { options.subgroup_size });
        let ms = t.elapsed().as_secs_f32() * 1e3;
        (n, words, translated, made) = (n + 1, words + s.spirv.len(), translated + tt, made + ms);
        worst.push((ms, h));
        if every == 0 {
            println!("{h:016x} {} words of the game's, {} of SPIR-V: translated in {tt:.0} ms, pipeline {} in {ms:.0} ms", p.code.len(), s.spirv.len(), if r.is_ok() { "made" } else { "FAILED" });
        }
    }
    worst.sort_by(|a, b| b.0.total_cmp(&a.0));
    println!("{n} programs, {words} words: translated in {translated:.0} ms, pipelines made in {made:.0} ms ({:.1} each, the middle one {:.1}); the slowest: {}", made / n.max(1) as f32, worst.get(n / 2).map_or(0.0, |w| w.0), worst.iter().take(6).map(|w| format!("{:016x} {:.0}", w.1, w.0)).collect::<Vec<_>>().join(", "));
}
