//! How large the translations of a folder's programs are, by stage, and the largest:  sizes <folder> [<how many to list>]
use shaders::{Moves, Options, Variant};
#[path = "pack.rs"]
mod pack;
fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let all: Vec<_> = pack::programs(&a[0], None).into_iter().filter(|p| !p.2.for_pro()).collect();
    let next = std::sync::atomic::AtomicUsize::new(0);
    let out = std::sync::Mutex::new(vec![]);
    let o = Options { moves: Some(Moves { before: 1, now: 1, into: 2 }), ..Default::default() };
    std::thread::scope(|s| {
        for _ in 0..8 {
            s.spawn(|| {
                while let Some((_, _, p)) = all.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) {
                    if let Ok(x) = p.translate(&o, &Variant::default()) {
                        out.lock().unwrap().push((x.spirv.len(), format!("{:?}", p.stage), shaders::program::hash(&p.code), p.code.len()));
                    }
                }
            });
        }
    });
    let mut l = out.into_inner().unwrap();
    l.sort_unstable();
    l.dedup_by_key(|x| x.2);
    for stage in ["Vertex", "Pixel", "Compute"] {
        let v: Vec<usize> = l.iter().filter(|x| x.1 == stage).map(|x| x.0).collect();
        let over = |n: usize| v.iter().filter(|x| **x > n).count();
        println!("{stage}: {} programs, {} million words, middle {}, over 20,000: {}, over 50,000: {}, the largest {}", v.len(), v.iter().sum::<usize>() / 1_000_000, v[v.len() / 2], over(20_000), over(50_000), v[v.len() - 1]);
    }
    for x in l.iter().rev().take(a.get(1).and_then(|n| n.parse().ok()).unwrap_or(8)) {
        println!("  {:016x} {} {} words of {} of the game's", x.2, x.1, x.0, x.3);
    }
}
