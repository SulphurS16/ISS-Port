//! The shader programs in a package of a PS4 game's, as Sony's tools leave them: each program's code ends in an `OrbShdr` block
//! (stage, length, slots), its first instruction loads the distance to that block, and somewhere stands the header the engine binds
//! it by (Gnmx: its size and slots, the stage's registers), whose slots repeat the table before the block. Found the way
//! `tools/re/orbs.py` finds them; what an engine binds later is the same header and code.

use crate::Stage;
use std::collections::{HashMap, HashSet};

/// Where in a header the slots begin, by stage.
fn slots_at(stage: Stage) -> usize {
    match stage {
        Stage::Pixel => 0x3c,
        _ => 0x28,
    }
}

/// Every place where `what` begins.
fn find_all<'a>(m: &'a [u8], what: &'a [u8]) -> impl Iterator<Item = usize> + 'a {
    let first = what[0];
    m.iter().enumerate().filter(move |(i, b)| **b == first && m[*i..].starts_with(what)).map(|(i, _)| i)
}
fn u32_at(m: &[u8], i: usize) -> Option<u32> {
    m.get(i..i + 4).map(|b| u32::from_le_bytes(b.try_into().unwrap()))
}

/// Every different program in a package: stage, header, code (with the constants behind it).
pub fn programs(m: &[u8]) -> Vec<(Stage, Vec<u8>, Vec<u8>)> {
    struct Block {
        stage: Stage,
        start: usize,
        at: usize,
        slots: usize,
        table: (usize, usize),
    }
    // First the programs' code, and the header word each would have.
    let mut blocks = Vec::new();
    let mut seen = HashSet::new();
    for p in find_all(m, b"OrbShdr") {
        let Some(w) = u32_at(m, p + 8) else { continue };
        let stage = match (w >> 2) & 15 {
            0 => Stage::Pixel,
            1 => Stage::Vertex,
            4 => Stage::Compute,
            _ => continue,
        };
        let (length, chunk, slots) = ((w >> 8) as usize, m.get(p + 12).copied().unwrap_or(0) as usize * 4, m.get(p + 13).copied().unwrap_or(0) as usize);
        // (Its first instruction loads the distance to this block.)
        let lo = p.saturating_sub(length + 0x1000);
        let start = (lo..p.saturating_sub(3)).rev().filter(|&q| m[q..q + 4] == *b"\xff\x03\xeb\xbe").find(|&q| u32_at(m, q + 4).is_some_and(|d| q + (d as usize + 1) * 8 == p));
        let Some(start) = start else { continue };
        if p < chunk + slots * 4 || !seen.insert(&m[start..(p + 28).min(m.len())]) {
            continue;
        }
        blocks.push(Block { stage, start, at: p, slots, table: (p - chunk - slots * 4, p - chunk) });
    }
    // Then, in one pass, where those words stand in the package.
    let want = |b: &Block, more: u32| (b.slots as u32) << 24 | more | (b.at + 28 - b.start) as u32;
    let words: HashSet<u32> = blocks.iter().flat_map(|b| [want(b, 0), want(b, 1 << 23)]).collect();
    let mut places: HashMap<u32, Vec<usize>> = HashMap::new();
    for (k, w) in m.chunks_exact(4).enumerate() {
        let w = u32::from_le_bytes(w.try_into().unwrap());
        if words.contains(&w) && u32_at(m, k * 4 + 12) == Some(0) {
            places.entry(w).or_default().push(k * 4);
        }
    }
    // Each header: the one whose slots repeat the table and whose idea of the package's start the others share.
    let mut bases: HashMap<usize, u32> = HashMap::new();
    let mut out = Vec::new();
    for b in &blocks {
        let first = slots_at(b.stage);
        let table = &m[b.table.0..b.table.1];
        let mut chosen = None;
        let mut weak = None;
        for more in [0, 1 << 23] {
            for &i in places.get(&want(b, more)).map(Vec::as_slice).unwrap_or_default() {
                if m.get(i + first..i + first + table.len()) != Some(table) {
                    continue;
                }
                let Some(base) = u32_at(m, i + 8).and_then(|d| b.start.checked_sub(d as usize)) else { continue };
                if let Some(n) = bases.get_mut(&base) {
                    *n += 1;
                    chosen = Some(i);
                    break;
                }
                weak = weak.or(Some((i, base)));
            }
            if chosen.is_some() {
                break;
            }
        }
        let h = match (chosen, weak) {
            (Some(i), _) => i,
            (None, Some((i, base))) => {
                *bases.entry(base).or_default() += 1;
                i
            }
            _ => continue,
        };
        let mut k = h + first + b.slots * 4;
        match b.stage {
            Stage::Vertex => k += m.get(h + 0x24).copied().unwrap_or(0) as usize * 4 + m.get(h + 0x25).copied().unwrap_or(0) as usize * 2,
            Stage::Pixel => k += m.get(h + 0x38).copied().unwrap_or(0) as usize * 2,
            Stage::Compute => {}
        }
        // (Constants behind the code, 16 bytes each, belong to it.)
        let more = m.get(h + 4..h + 6).map_or(0, |x| u16::from_le_bytes([x[0], x[1]]) as usize * 16);
        let (Some(head), Some(code)) = (m.get(h..k), m.get(b.start..b.at + 28 + more)) else { continue };
        out.push((b.stage, head.to_vec(), code.to_vec()));
    }
    out
}

/// The same out of a package's file, read only where it has to be: its head, its list of parts, the parts with the engine's structures (where the headers lie), and the pieces of code the headers name.
/// Several times as quick as reading all of it, and it takes a few megabytes where the whole can take hundreds.
///
/// (A package's head: where its list of parts lies and how long that is, where the data begins and how long it is. The list: how many parts at its third word, from the eleventh on ten words for
/// each: how many things, what kind, how long, where. From the owner's First Light port, `crates/ifl/src/prepare.rs`, 1136dab.)
pub fn find(path: &std::path::Path) -> Vec<(Stage, Vec<u8>, Vec<u8>)> {
    /// So far apart pieces of code are read in one go, and so much at most.
    const GAP: u64 = 256 << 10;
    const PIECE: u64 = 32 << 20;
    const FOOTER: usize = 28;
    use std::io::{Read, Seek, SeekFrom};
    let Ok(mut file) = std::fs::File::open(path) else { return vec![] };
    let mut read = |at: u64, n: u64| -> Option<Vec<u8>> {
        let mut b = Vec::new();
        file.seek(SeekFrom::Start(at)).ok()?;
        (&mut file).take(n).read_to_end(&mut b).ok()?;
        Some(b)
    };
    let word = |b: &[u8], at: usize| u32_at(b, at).unwrap_or(0) as u64;
    let Some(head) = read(0, 0x30).filter(|h| h.starts_with(b"KCAP")) else { return vec![] };
    let [table, bytes, data, long] = [0x18, 0x1c, 0x28, 0x2c].map(|at| word(&head, at));
    if !(40..=64 << 20).contains(&bytes) {
        return vec![];
    }
    let Some(d) = read(table, bytes) else { return vec![] };
    let parts = (0..(word(&d, 8) as usize).min(d.len() / 40)).map(|i| 40 + i * 40).filter(|at| word(&d, at + 8) >> 8 == 0xff).map(|at| (word(&d, at + 16), word(&d, at + 12)));
    // What may be a header: a size, code at a place within the data, nothing in the word above that.
    let mut l: Vec<(u64, u64, Vec<u8>)> = vec![];
    for (from, n) in parts.filter(|p| p.0 + p.1 <= long).collect::<Vec<_>>() {
        let Some(b) = read(data + from, n) else { continue };
        for at in (0..b.len().saturating_sub(16)).step_by(4) {
            let (size, code) = (word(&b, at) & 0x7F_FFFF, word(&b, at + 8));
            if size > FOOTER as u64 && word(&b, at + 12) == 0 && b[at + 3] < 64 && code != 0 && code + size <= long {
                l.push((code, size, b[at..b.len().min(at + 0x400)].to_vec()));
            }
        }
    }
    l.sort_by_key(|x| x.0);
    // Its code, neighbours together; what doesn't end as code does isn't any.
    let whole = |h: &[u8], b: &[u8], size: usize| {
        let p = size - FOOTER;
        let stage = match (b[p + 8] >> 2) & 15 {
            0 => Stage::Pixel,
            1 => Stage::Vertex,
            4 => Stage::Compute,
            _ => return None,
        };
        let (chunk, slots, first) = (b[p + 12] as usize * 4, b[p + 13] as usize, slots_at(stage));
        let same = p >= chunk + slots * 4 && h.get(first..first + slots * 4) == Some(&b[p - chunk - slots * 4..p - chunk]);
        if !b[p..].starts_with(b"OrbShdr") || !b.starts_with(b"\xff\x03\xeb\xbe") || (word(b, 4) as usize + 1) * 8 != p || h[3] as usize != slots || !same {
            return None;
        }
        let mut k = first + slots * 4;
        match stage {
            Stage::Vertex => k += *h.get(0x24)? as usize * 4 + *h.get(0x25)? as usize * 2,
            Stage::Pixel => k += *h.get(0x38)? as usize * 2,
            Stage::Compute => {}
        }
        // (Constants behind the code, 16 bytes each, belong to it.)
        let more = u16::from_le_bytes([h[4], h[5]]) as usize * 16;
        Some((stage, h.get(..k)?.to_vec(), b.get(..size + more)?.to_vec()))
    };
    let (mut out, mut seen) = (vec![], HashSet::new());
    let mut rest = &l[..];
    while let Some(first) = rest.first() {
        let (from, mut to, mut n) = (first.0, first.0, 0);
        while let Some(x) = rest.get(n).filter(|x| n == 0 || x.0 <= to + GAP && x.0 - from < PIECE) {
            (to, n) = (to.max(x.0 + x.1 + u16::from_le_bytes([x.2[4], x.2[5]]) as u64 * 16), n + 1);
        }
        let b = read(data + from, to.min(long) - from).unwrap_or_default();
        for (code, size, h) in &rest[..n] {
            let at = (code - from) as usize;
            if b.len() >= at + *size as usize
                && let Some(p) = whole(h, &b[at..], *size as usize)
                && seen.insert(*code)
            {
                out.push(p);
            }
        }
        rest = &rest[n..];
    }
    out
}
