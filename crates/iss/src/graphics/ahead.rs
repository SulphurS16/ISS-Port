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
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::mpsc::{Sender, channel};

static TO: Mutex<Option<Sender<PathBuf>>> = Mutex::new(None);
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
        // (Vertex programs that fetch their inputs are joined with the fetching program the draw names: not before.)
        if !p.vertex_inputs.is_empty() {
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

