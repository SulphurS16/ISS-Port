//! Of compute programs (hashes of their code on the standard input, or all): how many lanes a group has, whether they use group memory, and how the port runs them:
//!   groups <folder> [--all] < hashes
use shaders::{Options, Stage, Variant};
use std::collections::{BTreeMap, HashSet};
#[path = "pack.rs"]
mod pack;
fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let all = a.iter().any(|x| x == "--all");
    let want: HashSet<u64> = if all { HashSet::new() } else { std::io::stdin().lines().map_while(Result::ok).filter_map(|l| u64::from_str_radix(l.trim(), 16).ok()).collect() };
    let mut seen = HashSet::new();
    let mut sums: BTreeMap<(u32, bool, bool), (u32, String)> = BTreeMap::new();
    for (_, _, p) in pack::programs(&a[0], None).into_iter().filter(|x| x.2.stage == Stage::Compute && !x.2.for_pro()) {
        let h = shaders::program::hash(&p.code);
        if !(all || want.contains(&h)) || !seen.insert(h) {
            continue;
        }
        let t = p.threads();
        let lanes = t[0] * t[1] * t[2];
        // (LDS_SIZE of COMPUTE_PGM_RSRC2.)
        let shares = p.registers[3] >> 15 & 0x1FF != 0;
        let wave = p.translate(&Options::default(), &Variant::default()).is_ok_and(|s| s.wave);
        let e = sums.entry((lanes, shares, wave)).or_insert((0, format!("{h:016x}")));
        e.0 += 1;
        if e.0 > 1 && e.0 < 7 {
            e.1 += &format!(" {h:016x}");
        }
    }
    for ((lanes, shares, wave), (n, which)) in sums {
        println!("{lanes:5} lanes{}{}: {n:5}  {which}", if shares { ", group memory" } else { "              " }, if wave { ", as a wave" } else { "            " });
    }
}
