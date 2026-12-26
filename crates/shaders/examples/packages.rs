//! Whether `package::find` finds in the game's packages what `package::programs` does, and how long it takes for all of them:  packages <art/cache folder>... [--compare <list of packages>]
//! With `--list <out file>`: the packages that together hold all programs, for `data/packages-with-programs.txt`.
use shaders::{Program, package};
use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering::*};
fn main() {
    let mut a: Vec<String> = std::env::args().skip(1).collect();
    let out = a.iter().position(|x| x == "--list").map(|i| a.drain(i..).nth(1).unwrap());
    let list = a.iter().position(|x| x == "--compare").map(|i| std::fs::read_to_string(a.drain(i..).nth(1).unwrap()).unwrap());
    // (The first folder's stand in for the others'.)
    let mut files = std::collections::BTreeMap::new();
    for d in &a {
        for e in std::fs::read_dir(d).unwrap().flatten() {
            let n = e.file_name().to_string_lossy().to_lowercase();
            if n.ends_with(".xpps") && !n.ends_with(".hires.xpps") && list.as_ref().is_none_or(|l| l.lines().any(|x| x == n)) {
                files.entry(n).or_insert(e.path());
            }
        }
    }
    let files: Vec<_> = files.into_iter().collect();
    let keys = |l: Vec<(shaders::Stage, Vec<u8>, Vec<u8>)>| -> HashSet<u64> { l.into_iter().filter_map(|(s, h, c)| Program::new(s, &h, &c).ok().filter(|p| !p.for_pro()).map(|p| p.key())).collect() };
    let t = std::time::Instant::now();
    let sets = Mutex::new(vec![]);
    let (next, all, other) = (AtomicUsize::new(0), Mutex::new(HashMap::<u64, usize>::new()), Mutex::new(HashSet::new()));
    std::thread::scope(|s| {
        for _ in 0..4 {
            s.spawn(|| {
                while let Some((n, f)) = files.get(next.fetch_add(1, Relaxed)) {
                    let one = keys(package::find(f));
                    if list.is_some() {
                        let two = keys(package::programs(&std::fs::read(f).unwrap()));
                        if one != two {
                            println!("{n}: {} found, {} by the whole; {} missing, {} more", one.len(), two.len(), two.difference(&one).count(), one.difference(&two).count());
                        }
                        other.lock().unwrap().extend(two);
                    }
                    sets.lock().unwrap().push((n.clone(), one.clone(), std::fs::metadata(f).map_or(0, |m| m.len())));
                    one.into_iter().for_each(|k| *all.lock().unwrap().entry(k).or_default() += 1);
                }
            });
        }
    });
    let (all, other) = (all.into_inner().unwrap(), other.into_inner().unwrap());
    println!("{} packages, {} different programs in {:.1} s{}", files.len(), all.len(), t.elapsed().as_secs_f64(), if list.is_some() { format!("; {} by reading them whole", other.len()) } else { String::new() });
    let mut n: Vec<usize> = all.values().copied().collect();
    n.sort_unstable();
    println!("in one package alone {}, in more than ten {}, in more than a hundred {}", n.iter().filter(|x| **x == 1).count(), n.iter().filter(|x| **x > 10).count(), n.iter().filter(|x| **x > 100).count());
    let Some(out) = out else { return };
    // (The one with the most new ones for its size next, until none has any.)
    let (mut l, mut have, mut names) = (sets.into_inner().unwrap(), HashSet::new(), vec![]);
    while have.len() < all.len() {
        let best = (0..l.len()).max_by_key(|&i| (l[i].1.iter().filter(|k| !have.contains(*k)).count() as u64 * (1 << 20) / (l[i].2 / 1024 + 2000), std::cmp::Reverse(l[i].0.clone()))).unwrap();
        let (name, keys, _) = l.swap_remove(best);
        have.extend(keys);
        names.push(name);
    }
    names.sort();
    std::fs::write(out, names.join("\n") + "\n").unwrap();
    println!("{} packages hold them all", names.len());
}
