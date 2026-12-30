//! Shader programs read from a package as soon as the game opens it, so that helpers translate them and make their pipelines before
//! a draw first uses one: otherwise the frame that first uses a program waits for it (compute programs, four fifths of all, are made
//! whole when that frame needs them).
//!
//! A program in a package: its code, which ends in an `OrbShdr` block (stage, length, slots) and whose first instruction loads the
//! distance to that block; and somewhere the header the engine binds it by (Sony's, Gnmx: its size and slots, the stage's registers),
//! whose slots repeat the table before the block. The same way as `tools/re/orbs.py`, which collects them for the offline check. What
//! the engine binds later is the same header and code, so the program found here is the one it gets (`Programs::add_later`).

use super::core;
use crate::say;
use gnm::shaders::Stage;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::mpsc::{Sender, channel};

static TO: Mutex<Option<Sender<PathBuf>>> = Mutex::new(None);
/// How the vertex programs that fetch their inputs were used in earlier runs: by the program's key, for each fetching program it was
/// joined with, where each input came from; and the file that keeps them.
static FETCHES: Mutex<Option<(HashMap<u64, Vec<Vec<(u8, u8)>>>, Option<std::fs::File>)>> = Mutex::new(None);

/// A vertex program's key that is the same in every run: its code, registers but where it lies, and inputs.
pub fn key(p: &gnm::shaders::Program) -> u64 {
    let f = |h: u64, w: u32| (h ^ w as u64).wrapping_mul(0x100_0000_01b3);
    let mut h = p.code.iter().fold(0xcbf2_9ce4_8422_2325, |h, w| f(h, *w));
    h = p.registers.iter().skip(2).fold(h, |h, w| f(h, *w));
    p.vertex_inputs.iter().fold(h, |h, v| f(h, v.vgpr as u32))
}
/// Reads what earlier runs learned of fetching, and keeps what this one learns there.
pub fn remember(file: PathBuf) {
    let mut m: HashMap<u64, Vec<Vec<(u8, u8)>>> = HashMap::new();
    // (What many runs on this port's first PC saw, and this player's.)
    for l in super::lists()[3].lines().chain(std::fs::read_to_string(&file).unwrap_or_default().lines()) {
        let mut w = l.split_whitespace();
        let Some(k) = w.next().and_then(|k| u64::from_str_radix(k, 16).ok()) else { continue };
        let from: Option<Vec<(u8, u8)>> = w.map(|x| x.split_once(',').and_then(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?)))).collect();
        if let Some(from) = from {
            let e = m.entry(k).or_default();
            if !e.contains(&from) {
                e.push(from);
            }
        }
    }
    let f = std::fs::OpenOptions::new().append(true).create(true).open(&file).ok();
    *FETCHES.lock().unwrap() = Some((m, f));
}
/// A vertex program was joined with a fetching program for the first time in this run: kept for the next runs.
pub fn fetched(key: u64, from: &[(u8, u8)]) {
    use std::io::Write;
    let mut g = FETCHES.lock().unwrap();
    let Some((m, f)) = g.as_mut() else { return };
    let e = m.entry(key).or_default();
    if e.iter().any(|x| x == from) {
        return;
    }
    e.push(from.to_vec());
    if let Some(f) = f {
        let _ = writeln!(f, "{key:016x} {}", from.iter().map(|(a, b)| format!("{a},{b}")).collect::<Vec<_>>().join(" "));
    }
}
/// How a vertex program's inputs may be fetched: as earlier runs saw it joined, or else as the usual meshes are laid out. An input's place in the
/// table of buffers is its number's place among those the mesh has (0 the position, 1 the normal...), or its place among the program's own. (The rule has all of the 257 ways play has met by
/// 2026-12-28, `fed_by_rule`; with four kinds of mesh alone it lacked 21.)
/// `all`: both, to be prepared. (Until 2026-12-28 the usual ones only where none was known: a mesh of the ordinary kind had to wait where a program had been met with a rare one. After the owner's SOTC
/// port, 5020d3d.)
pub fn ways(p: &gnm::shaders::Program, all: bool) -> Vec<Vec<(u8, u8)>> {
    let known = FETCHES.lock().unwrap().as_ref().and_then(|(m, _)| m.get(&key(p)).cloned()).unwrap_or_default();
    if !known.is_empty() && !all {
        return known;
    }
    let mut l = known;
    for w in by_rule(p) {
        if !l.contains(&w) {
            l.push(w);
        }
    }
    if l.is_empty() {
        l.push(vec![]);
    }
    l
}
/// The same by rule alone.
fn by_rule(p: &gnm::shaders::Program) -> Vec<Vec<(u8, u8)>> {
    const MESHES: [&[u8]; 8] = [
        &[0, 1, 4, 5, 6, 7, 8], &[0, 1, 2, 3, 4, 5, 6, 7], &[0, 1, 4, 6, 7, 8], &[0, 3, 4, 5, 6, 8], &[0, 1, 4, 5, 6, 7, 10, 11], &[0, 1, 2, 3, 4, 6], &[0, 2, 1, 3], &[0, 1, 4, 2],
    ];
    // (Or one after the other as the program asks for them; and four that lie two by two in the same buffers.)
    let mut l: Vec<Vec<(u8, u8)>> = vec![(0..p.vertex_inputs.len() as u8).map(|i| (i, 0)).collect()];
    if p.vertex_inputs.iter().map(|v| v.semantic).eq([0, 1, 3, 4]) {
        l.push(vec![(0, 0), (1, 0), (2, 3), (3, 3)]);
    }
    for m in MESHES {
        let way: Option<Vec<(u8, u8)>> = p.vertex_inputs.iter().map(|v| Some((m.iter().position(|n| *n == v.semantic)? as u8, 0))).collect();
        l.extend(way.filter(|w| !l.contains(w)));
    }
    l
}
/// What the hero's big attacks use and hardly anything else does, by the power each is done with.
const ATTACKS: &str = include_str!("../../../../data/programs-of-attacks.txt");
fn of_attack(power: u32) -> impl Iterator<Item = u64> {
    let mut mine = false;
    ATTACKS.lines().filter_map(move |l| match l.strip_prefix("attack ") {
        Some(p) => {
            mine = p.trim().parse() == Ok(power);
            None
        }
        None => u64::from_str_radix(l, 16).ok().filter(|_| mine),
    })
}
/// The hero's object of powers (a pointer), and in it how far his streak is; the power in force. (`docs/ENGINE.md`, "The good and evil streak".)
const POWERS: u32 = 0x1d0cfe0;
const STREAK: usize = 0x1ef30 + 0x28;
const POWER: u32 = 0xefaddc;
/// Once a frame, on the game's main thread. A full streak leads to a big attack, which uses 300 to 500 programs nobody has used before within two seconds; so they are taken out of the store as the streak
/// begins, some blows earlier. (The owner's run of 2026-12-30, 12:03: 232 of them were waited for, 148 ms in all, in the seconds the game was at its slowest anyway.)
pub fn attacks() {
    static ASKED: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    use std::sync::atomic::Ordering::Relaxed;
    // SAFETY: the engine's own pointer, nothing until the first level, and two of its numbers.
    let (streak, power) = unsafe {
        let p: usize = super::calls::rd(host::at(POWERS));
        if p == 0 {
            return;
        }
        (super::calls::rd::<i32>(p + STREAK), super::calls::rd::<u32>(host::at(POWER)))
    };
    if streak < 1 || power > 7 || ASKED.load(Relaxed) & 1 << power != 0 || std::env::var("ISS_ATTACKS").is_ok_and(|v| v == "0") {
        return;
    }
    ASKED.fetch_or(1 << power, Relaxed);
    let n = core().programs.soon(of_attack(power));
    say!("a streak begins: {n} programs of its attack made ready");
}
static SEEN: Mutex<Option<HashSet<PathBuf>>> = Mutex::new(None);

/// The game opened a package: its programs are read on a thread of their own, once a run.
pub fn package(path: PathBuf) {
    if std::env::var("ISS_AHEAD").is_ok_and(|v| v == "0") {
        return;
    }
    if !SEEN.lock().unwrap().get_or_insert_with(HashSet::new).insert(path.clone()) {
        return;
    }
    let mut to = TO.lock().unwrap();
    if to.is_none() {
        let (tx, rx) = channel::<PathBuf>();
        let go = move || {
            sys::cores::mine(sys::cores::Side::Away);
            for p in rx {
                read(&p);
            }
        };
        if std::thread::Builder::new().name("ahead".into()).spawn(go).is_err() {
            return;
        }
        *to = Some(tx);
    }
    let _ = to.as_ref().unwrap().send(path);
}

fn read(path: &std::path::Path) {
    let Ok(m) = std::fs::read(path) else { return };
    let t = std::time::Instant::now();
    let found = gnm::shaders::package::programs(&m);
    let mut given = 0;
    for (stage, head, code) in &found {
        let Ok(p) = gnm::shaders::Program::new(*stage, head, code) else { continue };
        // (Those for the PS4 Pro's chip lie beside the others; this game is told it runs on a PS4.)
        if p.for_pro() {
            continue;
        }
        // (Vertex programs that fetch their inputs are joined with the fetching program the draw names.)
        if !p.vertex_inputs.is_empty() {
            for from in ways(&p, false) {
                if let Ok(j) = p.with_fetch(&from) {
                    core().programs.add_later("vs", j);
                    given += 1;
                }
            }
            continue;
        }
        let Ok(p) = p.with_fetch(&[]) else { continue };
        core().programs.add_later(match stage { Stage::Vertex => "vs", Stage::Pixel => "ps", Stage::Compute => "cs" }, p);
        given += 1;
    }
    if given > 0 {
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        say!("{given} programs of {name} given to make ahead ({} found, {:.0} ms)", found.len(), t.elapsed().as_secs_f64() * 1e3);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gnm::shaders::{Program, package};

    /// How far the rule goes that says how meshes are fed (`by_rule`), against what play joined:
    /// `ISS_GAME=<the game's folder> ISS_FED=<fetches.txt of a run> cargo test -p iss --release -- --ignored fed_by_rule --nocapture`.
    #[test]
    fn each_attack_has_its_programs() {
        let used: HashSet<u64> = super::super::LISTS[1].lines().filter_map(|l| u64::from_str_radix(l.split(' ').next()?, 16).ok()).collect();
        for power in [0, 1, 3] {
            let l: Vec<u64> = of_attack(power).collect();
            assert!(l.len() > 300 && l.iter().all(|k| used.contains(k)), "{power}: {}", l.len());
        }
        assert!(of_attack(2).next().is_none() && of_attack(4).next().is_none());
    }

    #[test]
    #[ignore]
    fn fed_by_rule() {
        let mut met: HashMap<u64, Vec<Vec<(u8, u8)>>> = HashMap::new();
        for l in std::fs::read_to_string(std::env::var("ISS_FED").unwrap()).unwrap().lines() {
            let mut w = l.split_whitespace();
            let k = u64::from_str_radix(w.next().unwrap(), 16).unwrap();
            met.entry(k).or_default().push(w.map(|x| x.split_once(',').map(|(a, b)| (a.parse().unwrap(), b.parse().unwrap())).unwrap()).collect());
        }
        let mut done = HashSet::new();
        let (mut right, mut wrong, mut most) = (0, HashMap::<String, u32>::new(), HashMap::<usize, u32>::new());
        let folders = config::game::find(std::path::Path::new(&std::env::var("ISS_GAME").unwrap()));
        for e in folders.iter().flat_map(|f| std::fs::read_dir(f.join("art/cache")).into_iter().flatten().flatten()) {
            let name = e.file_name().to_string_lossy().to_lowercase();
            if !name.ends_with(".xpps") || name.ends_with(".hires.xpps") {
                continue;
            }
            for (stage, head, code) in package::find(&e.path()) {
                let Ok(p) = Program::new(stage, &head, &code) else { continue };
                if p.vertex_inputs.is_empty() || !done.insert(key(&p)) {
                    continue;
                }
                let rule = by_rule(&p);
                *most.entry(rule.len()).or_default() += 1;
                for w in met.get(&key(&p)).into_iter().flatten() {
                    if rule.contains(w) {
                        right += 1;
                    } else {
                        *wrong.entry(format!("inputs {:?} came by {w:?}", p.vertex_inputs.iter().map(|v| v.semantic).collect::<Vec<_>>())).or_default() += 1;
                    }
                }
            }
        }
        println!("{} programs that are fed, by rule in so many ways {most:?}; of the ways met {right} by rule, {} not", done.len(), wrong.values().sum::<u32>());
        let mut l: Vec<_> = wrong.into_iter().collect();
        l.sort_by_key(|x| std::cmp::Reverse(x.1));
        l.iter().for_each(|(w, n)| println!("  {n} x {w}"));
    }
}
