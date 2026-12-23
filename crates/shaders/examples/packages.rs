//! Which of a game's packages hold programs none before them had, for `data/packages-with-programs.txt`:  packages <art/cache folder> <out file>
use shaders::{Program, package};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering::*};
fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let mut files: Vec<_> = std::fs::read_dir(&a[0]).unwrap().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "xpps")).collect();
    files.sort();
    let (next, out) = (AtomicUsize::new(0), Mutex::new(vec![]));
    std::thread::scope(|s| {
        for _ in 0..8 {
            s.spawn(|| {
                while let Some(f) = files.get(next.fetch_add(1, Relaxed)) {
                    let keys: Vec<u64> = std::fs::read(f).map(|m| package::programs(&m)).unwrap_or_default().into_iter().filter_map(|(s, h, c)| Program::new(s, &h, &c).ok().filter(|p| !p.for_pro()).and_then(|p| Some(p.with_fetch(&[]).ok()?.key()))).collect();
                    if !keys.is_empty() {
                        out.lock().unwrap().push((f.file_name().unwrap().to_string_lossy().into_owned(), keys, f.metadata().map_or(0, |m| m.len())));
                    }
                }
            });
        }
    });
    let mut l = out.into_inner().unwrap();
    // (The one with the most new ones for its size next, until none has any.)
    let all: std::collections::HashSet<u64> = l.iter().flat_map(|x| x.1.iter().copied()).collect();
    let (mut have, mut names, mut bytes) = (std::collections::HashSet::new(), vec![], 0);
    let holding = l.len();
    while have.len() < all.len() {
        let best = (0..l.len()).max_by_key(|&i| l[i].1.iter().filter(|k| !have.contains(*k)).count() as u64 * (1 << 20) / (l[i].2 / 1024 + 2000)).unwrap();
        let (name, keys, size) = l.swap_remove(best);
        have.extend(keys);
        names.push(name);
        bytes += size;
    }
    names.sort();
    std::fs::write(&a[1], names.join("\n") + "\n").unwrap();
    println!("{} packages, {holding} with programs, {} different ones; {} packages of {} MB hold them all", files.len(), all.len(), names.len(), bytes >> 20);
}
