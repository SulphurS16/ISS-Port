//! Where the console's own rounding matters: roots <folder> [<text file>]. The console rounds a product before it adds (`v_mad_f32`, `v_mac_f32`); a card's compiler that does both in one gives another last bit, and what
//! can't be below nought there can be here. Counted over all of the game's programs: numbers left of a product once its whole part is taken away (how the game makes random numbers), and roots and logarithms of
//! what a product was taken from or added to, by who has those random numbers and who hasn't.
#[path = "pack.rs"]
mod pack;
use std::collections::{BTreeMap, HashMap};
fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let (mut seen, mut kinds, mut roots, mut out) = (std::collections::HashSet::new(), BTreeMap::<String, usize>::new(), BTreeMap::<String, usize>::new(), String::new());
    for (name, _, p) in pack::programs(&a[0], None) {
        if p.for_pro() || !seen.insert(p.key()) {
            continue;
        }
        let Ok(code) = gcn::decode_program(&p.code) else { continue };
        let text = gcn::listing(&code);
        let l: Vec<Vec<&str>> = text.lines().map(|l| l.split([' ', ',']).filter(|w| !w.is_empty()).collect()).collect();
        // What each register was written by last, in the order of the text.
        let mut by: HashMap<&str, usize> = HashMap::new();
        let mut constants: HashMap<&str, &str> = HashMap::new();
        let (mut random, mut here) = (Vec::new(), Vec::new());
        for (i, w) in l.iter().enumerate() {
            if w.len() < 3 {
                continue;
            }
            let (op, to) = (w[1], w[2]);
            let bare = |x: &str| x.trim_matches(['-', '|']).to_string();
            let last = |x: &str, by: &HashMap<&str, usize>| by.get(x).map(|k| l[*k][1].to_string()).unwrap_or_default();
            if matches!(op, "v_mad_f32" | "v_fma_f32") && w.len() >= 6 && w[5].starts_with('-') && last(&bare(w[5]), &by) == "v_floor_f32" {
                let k = [w[3], w[4]].iter().map(|x| constants.get(x).copied().unwrap_or(if x.starts_with("0x") { x } else { "?" })).find(|x| *x != "?").unwrap_or("?").to_string();
                random.push(k);
            }
            if matches!(op, "v_sqrt_f32" | "v_rsq_f32" | "v_log_f32") && w.len() > 3 {
                let from = bare(w[3]);
                if let Some(k) = by.get(from.as_str()) {
                    let m = &l[*k];
                    let minus = m.iter().skip(3).any(|x| x.starts_with('-'));
                    if matches!(m[1], "v_mad_f32" | "v_mac_f32" | "v_madak_f32" | "v_madmk_f32") && minus {
                        here.push(format!("{op} of {} {}", m[1], m[3..].iter().map(|x| if x.trim_matches(['-', '|']).starts_with('v') { if x.starts_with('-') { "-v" } else { "v" } } else { x }).collect::<Vec<_>>().join(" ")));
                    } else if m[1] == "v_mad_f32" || m[1] == "v_sub_f32" || m[1] == "v_subrev_f32" {
                        here.push(format!("{op} of {}", m[1]));
                    }
                }
            }
            if matches!(op, "s_mov_b32" | "v_mov_b32") && w.len() > 3 && w[3].starts_with("0x") {
                constants.insert(to, w[3]);
            } else {
                constants.remove(to);
            }
            by.insert(to, i);
        }
        let stage = name.split(' ').next().unwrap_or("").to_string();
        let mut k = random.clone();
        k.sort();
        k.dedup();
        for x in &k {
            *kinds.entry(format!("{stage} {x}")).or_default() += 1;
        }
        here.sort();
        here.dedup();
        for x in here {
            *roots.entry(format!("{stage} {} | {x}", if random.is_empty() { "without" } else { "with   " })).or_default() += 1;
            if a.len() > 1 {
                out += &format!("{:016x} {name} {} | {x}\n", shaders::program::hash(&p.code), if random.is_empty() { "without" } else { "with" });
            }
        }
    }
    println!("what is left of a product without its whole part, by what it was multiplied with: programs");
    kinds.iter().for_each(|(k, n)| println!("  {k}: {n}"));
    println!("roots and logarithms of a product added to or taken away, by whether the program has such numbers: programs");
    roots.iter().for_each(|(k, n)| println!("  {k}: {n}"));
    if let Some(f) = a.get(1) {
        std::fs::write(f, out).unwrap();
    }
}
