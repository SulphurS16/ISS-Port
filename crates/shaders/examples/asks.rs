//! What a pack's programs, translated, ask of a card beyond the plainest: asks [--blends] <folder> [<capability or instruction> to name the programs that have it]
//! (`--blends`: as for AMD's cards, which blend between a triangle's corners themselves.)
//! (For faults that show on one maker's cards only.)
use shaders::{Options, Variant};
use std::collections::BTreeMap;
#[path = "pack.rs"]
mod pack;

fn main() {
    let (own, a): (Vec<String>, Vec<String>) = std::env::args().skip(1).partition(|x| x == "--blends");
    let blends = !own.is_empty();
    let l = pack::programs(&a[0], None);
    let next = std::sync::atomic::AtomicUsize::new(0);
    let found = std::sync::Mutex::new(BTreeMap::<String, Vec<String>>::new());
    std::thread::scope(|s| {
        for _ in 0..16 {
            s.spawn(|| {
                while let Some((name, _, p)) = l.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) {
                    let Ok(x) = p.translate(&Options { subgroup_size: 64, blends, ..Default::default() }, &Variant::default()) else { continue };
                    let w = &x.spirv;
                    let mut has = std::collections::BTreeSet::new();
                    let mut at = 5;
                    while at < w.len() {
                        let (op, n) = (w[at] & 0xFFFF, (w[at] >> 16) as usize);
                        match op {
                            17 => drop(has.insert(format!("capability {}", w[at + 1]))),
                            71 if w[at + 2] == 11 => drop(has.insert(format!("built-in {}", w[at + 3]))),
                            71 if matches!(w[at + 2], 14 | 13 | 16 | 17 | 5285 | 5300 | 18) => drop(has.insert(format!("decoration {}", w[at + 2]))),
                            87..=98 | 105 | 207..=215 | 252 | 224 | 333..=366 | 4416 | 5380 => drop(has.insert(format!("instruction {op}"))),
                            _ => {}
                        }
                        at += n.max(1);
                    }
                    for h in has {
                        found.lock().unwrap().entry(format!("{} {h}", &name[..2])).or_default().push(format!("{:016x} {name}", shaders::program::hash(&p.code)));
                    }
                }
            });
        }
    });
    for (k, mut v) in found.into_inner().unwrap() {
        v.sort();
        v.dedup_by(|x, y| x[..16] == y[..16]);
        if a.get(1).is_none_or(|w| k.ends_with(w.as_str())) {
            println!("{:6} {k}   {}", v.len(), v.iter().take(if a.len() > 1 { 400 } else { 1 }).cloned().collect::<Vec<_>>().join(if a.len() > 1 { "\n" } else { ", " }));
        }
    }
}
