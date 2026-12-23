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
    for l in include_str!("../../../../data/fetches.txt").lines().chain(std::fs::read_to_string(&file).unwrap_or_default().lines()) {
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
/// table of buffers is its number's place among those the mesh has (0 the position, 1 the normal...): three kinds of mesh explain 215 of the 237
/// ways met in play, the fourth 7 more.
pub fn ways(p: &gnm::shaders::Program) -> Vec<Vec<(u8, u8)>> {
    const MESHES: [&[u8]; 4] = [&[0, 1, 4, 5, 6, 7, 8], &[0, 1, 2, 3, 4, 5, 6, 7], &[0, 1, 4, 6, 7, 8], &[0, 3, 4, 5, 6, 8]];
    let known = FETCHES.lock().unwrap().as_ref().and_then(|(m, _)| m.get(&key(p)).cloned()).unwrap_or_default();
    if !known.is_empty() {
        return known;
    }
    let mut l: Vec<Vec<(u8, u8)>> = vec![];
    for m in MESHES {
        let way: Option<Vec<(u8, u8)>> = p.vertex_inputs.iter().map(|v| Some((m.iter().position(|n| *n == v.semantic)? as u8, 0))).collect();
        l.extend(way.filter(|w| !l.contains(w)));
    }
    if l.is_empty() {
        l.push(vec![]);
    }
    l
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
            for from in ways(&p) {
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

