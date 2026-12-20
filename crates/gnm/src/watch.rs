//! What a chosen program is given the next time it runs: its user registers and the memory they lead to.

use crate::Core;
use parking_lot::Mutex;
use std::sync::atomic::{AtomicU32, Ordering::*};

static LEFT: AtomicU32 = AtomicU32::new(0);
static WANTED: Mutex<(String, u32, Option<u32>)> = Mutex::new((String::new(), 0, None));

/// Watches the next runs of programs whose name has `name` in it; `words`: how much of each table to show; `only`: the run to
/// show, counted from the first.
pub fn ask(name: &str, runs: u32, words: u32) {
    *WANTED.lock() = (name.to_string(), words, None);
    LEFT.store(runs, Release);
}

/// A program run with probes for one frame, and where they stand.
pub struct Probe {
    pub name: String,
    pub at: Vec<(u32, Option<u16>)>,
    pipeline: std::sync::OnceLock<Option<gpu::Pipeline>>,
}
static PROBE: Mutex<Option<&'static Probe>> = Mutex::new(None);
pub static PROBING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Runs compute programs whose name has `name` in it with probes from now on (empty: stops). `at`: places, each with a register
/// to keep.
pub fn probe(core: &Core, name: &str, at: Vec<(u32, Option<u16>)>) {
    // SAFETY: the probes' buffer, mapped.
    unsafe { std::ptr::write_bytes(core.space.probes.ptr(), 0, core.space.probes.size as usize) };
    let on = !name.is_empty();
    *PROBE.lock() = on.then(|| &*Box::leak(Box::new(Probe { name: name.to_string(), at, pipeline: Default::default() })));
    PROBING.store(on, Release);
}
/// The pipeline with probes of a program that is probed now.
pub fn probed(core: &Core, p: &crate::programs::Program) -> Option<&'static gpu::Pipeline> {
    let x = (*PROBE.lock())?;
    if !p.name.contains(&x.name) {
        return None;
    }
    x.pipeline.get_or_init(|| core.programs.with_probes(p, &x.at).map_err(|e| gpu::say(2, &format!("probes: {e}"))).ok()).as_ref()
}
/// What the probes counted and kept since.
pub fn probes(core: &Core) -> Vec<String> {
    let Some(x) = *PROBE.lock() else { return vec![] };
    // SAFETY: the probes' buffer, mapped; the card writes whole words.
    let w = |i: usize| unsafe { (core.space.probes.ptr() as *const u32).add(i).read_volatile() };
    x.at.iter()
        .enumerate()
        .map(|(i, (pc, r))| {
            let v = w(2 * i + 1);
            format!("{pc:#06x}: {} lanes{}", w(2 * i), r.map_or(String::new(), |r| format!(", {}{} = {v:#x} = {}", if r >= 256 { "v" } else { "s" }, r % 256, f32::from_bits(v))))
        })
        .collect()
}

#[inline]
pub fn on() -> bool {
    LEFT.load(Relaxed) > 0
}

fn line(a: u64, at: u32, w: &[u32]) -> String {
    let f = |v: u32| {
        let x = f32::from_bits(v);
        if v == 0 { "0".into() } else if x.is_finite() && (1e-6..1e9).contains(&x.abs()) { format!("{x}({v:x})") } else { format!("{v:#x}") }
    };
    format!("  {a:#x}+{at:#05x}: {}", w.iter().map(|v| f(*v)).collect::<Vec<_>>().join("  "))
}

/// Says what a program is given, if it is watched.
pub fn say(core: &Core, what: &str, name: &str, user: &[u32]) {
    let words = {
        let (wanted, words, _) = &*WANTED.lock();
        if !name.contains(wanted.as_str()) {
            return;
        }
        *words
    };
    LEFT.fetch_sub(1, AcqRel);
    gpu::say(0, &format!("watch: {what} {name}: registers {user:x?}"));
    tables(core, user, words).iter().for_each(|l| gpu::say(0, &format!("watch: {l}")));
}
/// Descriptions of pictures among words (eight each, on a boundary of eight): where, how large, in which format.
fn images(core: &Core, at: &str, w: &[u32], out: &mut Vec<String>) {
    for (i, d) in w.chunks(8).enumerate().filter(|(_, d)| d.len() == 8 && d[3] >> 28 >= 8) {
        let b = (d[0] as u64 | (d[1] as u64 & 0xFF) << 32) << 8;
        if b < 1 << 32 || core.space.read(b).is_none() {
            continue;
        }
        let (width, height) = ((d[2] & 0x3FFF) + 1, (d[2] >> 14 & 0x3FFF) + 1);
        let (levels, tiling, kind) = ((d[3] >> 12 & 15, d[3] >> 16 & 15), d[3] >> 20 & 31, d[3] >> 28);
        out.push(format!(
            "a picture in {at}+{:#x}: {b:#x}, {width}x{height}, format {}/{}, levels {}..{}, tiling {tiling}, kind {kind}, depth {}, pitch {} (words {:x?})",
            i * 32, d[1] >> 20 & 63, d[1] >> 26 & 15, levels.0, levels.1, (d[4] & 0x1FFF) + 1, (d[4] >> 13 & 0x3FFF) + 1, d
        ));
    }
}

/// The memory registers lead to, as the processor sees it now: what the pointers in them name, then what those in that name. `words`:
/// how much of each.
pub fn tables(core: &Core, user: &[u32], words: u32) -> Vec<String> {
    let (mut out, mut seen, mut sizes) = (vec![], vec![], vec![]);
    images(core, "the registers", user, &mut out);
    let mut next: Vec<(u64, u32)> = user.chunks(2).filter(|c| c.len() == 2).map(|c| (c[0] as u64 | (c[1] as u64) << 32, 0)).collect();
    // (Descriptions of buffers in the registers themselves, four words each.)
    for (i, d) in user.chunks(4).enumerate().filter(|(_, d)| d.len() == 4 && d[1] >> 16 & 0x3FFF != 0 && d[3] >> 30 == 0) {
        let b = d[0] as u64 | (d[1] as u64 & 0xFFF) << 32;
        if b >= 1 << 32 && core.space.read(b).is_some() {
            out.push(format!("a buffer in the registers+{}: {b:#x}, {} of {} bytes each", i * 4, d[2], d[1] >> 16 & 0x3FFF));
            sizes.push((b, (d[2] * (d[1] >> 16 & 0x3FFF) / 4).min(1024)));
            next.push((b, 0));
        }
    }
    while let Some((a, depth)) = next.pop() {
        if a & 3 != 0 || a < 1 << 32 || seen.contains(&a) || core.space.read(a).is_none() {
            continue;
        }
        seen.push(a);
        let n = sizes.iter().find(|s| s.0 == a).map_or(if depth == 0 { 256 } else { words }, |s| s.1);
        let w: Vec<u32> = (0..n as u64).map_while(|i| core.space.read(a + i * 4)).collect();
        out.push(format!("at {a:#x} ({depth} steps away)"));
        for (i, c) in w.chunks(8).enumerate() {
            if c.iter().any(|v| *v != 0) {
                out.push(line(a, i as u32 * 32, c));
            }
        }
        if depth == 0 {
            images(core, &format!("{a:#x}"), &w, &mut out);
            next.extend(w.chunks_exact(2).map(|c| (c[0] as u64 | (c[1] as u64) << 32, depth + 1)));
            // (Descriptions of buffers with a stride name their address with more behind it.)
            for (i, d) in w.chunks(4).enumerate().filter(|(_, d)| d.len() == 4 && d[1] >> 16 & 0x3FFF != 0) {
                // (44 bits of address; four more say how it is cached.)
                let b = d[0] as u64 | (d[1] as u64 & 0xFFF) << 32;
                if b >= 1 << 32 && core.space.read(b).is_some() {
                    out.push(format!("a buffer at {a:#x}+{:#x}: {b:#x}, {} of {} bytes each, format {}/{} (word {:#x})", i * 16, d[2], d[1] >> 16 & 0x3FFF, d[3] >> 15 & 15, d[3] >> 12 & 7, d[3]));
                    next.push((b, depth + 1));
                }
            }
        }
    }
    out
}
