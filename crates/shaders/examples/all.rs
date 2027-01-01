//! Translates every different program of a pack and says what went wrong, by kind:
//!   all <pack> [--write <folder>] [--only <text in the name>] [--slow] [--threads <n>] [--cut] [--corners] [--bare] [--blends] [--lanes <n>]
//! `--write` leaves each module as <hash>.spv (`tools/shaders.sh` then validates them) and an index; `--exact` tells each message
//! with its numbers instead of by kind, `--list <text>` names every program with a message that holds the text. `--cut`: the vertex programs alone, as they are where a
//! plane cuts what they draw (`Variant::cut`); `--corners`: as compute programs that leave their corners (`Variant::corners`). `--arrays <file>`: each program and the bytes of arrays every
//! lane of it has for itself (the driver may set memory of the card aside for them), written ones and tables, a line each. `--bare`: as for the barest card the port takes, which has none of what
//! `Options` asks for; `--lanes <n>`: as for a card whose lanes run so many together (AMD's before the RX 5000: 64);
//! `--blends`: as for AMD's, which blend between a triangle's corners themselves.
use shaders::{Options, Stage, Variant};
use std::collections::{BTreeMap, HashMap};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
#[path = "pack.rs"]
mod pack;

/// Whether a module asks the other three pixels of its block of 2x2.
fn asks(w: &[u32]) -> bool {
    const SWAP: u32 = 366;
    let mut i = 5;
    while i < w.len() {
        if w[i] & 0xffff == SWAP {
            return true;
        }
        i += (w[i] >> 16).max(1) as usize;
    }
    false
}

/// Whether a module reads a picture it may write to: without a format named for it only cards do that that can for any format (Intel's before the Arc can't).
fn reads_written(w: &[u32]) -> bool {
    const READ: u32 = 98;
    let mut i = 5;
    while i < w.len() {
        if w[i] & 0xffff == READ {
            return true;
        }
        i += (w[i] >> 16).max(1) as usize;
    }
    false
}

/// Bytes of arrays each lane has for itself: those that are written, and tables. (From the owner's Shadow of the Colossus port.)
fn arrays(w: &[u32]) -> [u32; 2] {
    let (mut size, mut value, mut points) = (HashMap::<u32, u32>::new(), HashMap::new(), HashMap::new());
    let (mut out, mut i) = ([0; 2], 5);
    while i < w.len() {
        let (op, n) = (w[i] & 0xffff, (w[i] >> 16).max(1) as usize);
        let o = &w[i..(i + n).min(w.len())];
        match op {
            21 | 22 => drop(size.insert(o[1], o[2] / 8)),
            23 => drop(size.insert(o[1], size.get(&o[2]).unwrap_or(&4) * o[3])),
            43 => drop(value.insert(o[2], o[3])),
            28 => drop(size.insert(o[1], 1 << 31 | (size.get(&o[2]).unwrap_or(&4) & !(1 << 31)) * value.get(&o[3]).unwrap_or(&1))),
            32 => drop(points.insert(o[1], o[3])),
            59 if matches!(o[3], 6 | 7) => {
                let b = points.get(&o[1]).and_then(|t| size.get(t)).copied().unwrap_or(0);
                if b >> 31 != 0 {
                    out[(o.len() > 4) as usize] += b & !(1 << 31);
                }
            }
            _ => {}
        }
        i += n;
    }
    out
}

fn kind(s: &str) -> String {
    static EXACT: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| std::env::args().any(|a| a == "--exact"));
    if *EXACT {
        return s.split_once(": ").map_or(s, |x| if x.0.starts_with("0x") { x.1 } else { s }).into();
    }
    // Numbers differ from place to place: one kind of message.
    let mut o = String::new();
    let mut digits = false;
    for c in s.split_once(": ").map_or(s, |x| if x.0.starts_with("0x") { x.1 } else { s }).chars() {
        if c.is_ascii_digit() {
            if !digits { o.push('#'); }
            digits = true;
        } else {
            digits = false;
            o.push(c);
        }
    }
    o
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let opt = |n: &str| a.iter().position(|x| x == n).and_then(|i| a.get(i + 1)).cloned();
    let (write, only, list) = (opt("--write"), opt("--only"), opt("--list"));
    let t0 = std::time::Instant::now();
    let mut programs = pack::programs(&a[0], only.as_deref());
    let all = programs.len();
    programs.retain(|p| !p.2.for_pro());
    let cut = a.iter().any(|x| x == "--cut");
    let corners = a.iter().any(|x| x == "--corners");
    programs.retain(|p| !cut && !corners || p.2.stage == Stage::Vertex);
    let options = if a.iter().any(|x| x == "--bare") {
        Options { barycentric: false, max_reconverge: false, quads: false, denorm_flush32: false, keep_nan: false, group_memory: 32 << 10, ..Options::default() }
    } else {
        Options::default()
    };
    let options = Options { subgroup_size: opt("--lanes").and_then(|n| n.parse().ok()).unwrap_or(options.subgroup_size), blends: a.iter().any(|x| x == "--blends"), ..options };
    println!("{} for the PS4 Pro's chip, left out", all - programs.len());
    println!("{} different programs read in {:.1} s", programs.len(), t0.elapsed().as_secs_f32());
    if let Some(d) = &write { std::fs::create_dir_all(d).unwrap(); }
    let (next, words, good) = (AtomicUsize::new(0), AtomicUsize::new(0), AtomicUsize::new(0));
    let errors: Mutex<BTreeMap<String, (usize, String)>> = Mutex::default();
    let warnings: Mutex<BTreeMap<String, (usize, String)>> = Mutex::default();
    let counts: Mutex<HashMap<&'static str, usize>> = Mutex::default();
    let own: Mutex<Vec<String>> = Mutex::default();
    // (`--slow`: each translation's time, the slowest told.)
    let times: Mutex<Vec<(f32, u64, usize)>> = Mutex::default();
    let t0 = std::time::Instant::now();
    std::thread::scope(|s| {
        let threads = opt("--threads").and_then(|n| n.parse().ok()).unwrap_or(std::thread::available_parallelism().map_or(8, |n| n.get()));
        for _ in 0..threads {
            s.spawn(|| loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                let Some((name, hash, p)) = programs.get(i) else { return };
                let t = std::time::Instant::now();
                let r = std::panic::catch_unwind(|| p.translate(&options, &Variant { cut, corners, ..Variant::default() })).unwrap_or_else(|_| Err("panicked".into()));
                times.lock().unwrap().push((t.elapsed().as_secs_f32() * 1e3, *hash, r.as_ref().map_or(0, |x| x.spirv.len())));
                match r {
                    Ok(x) => {
                        good.fetch_add(1, Ordering::Relaxed);
                        words.fetch_add(x.spirv.len(), Ordering::Relaxed);
                        let b = arrays(&x.spirv);
                        own.lock().unwrap().push(format!("{:6} {:6} {:?} {hash:016x} {name}", b[0], b[1], p.stage));
                        let mut c = counts.lock().unwrap();
                        for (n, on) in [("as a wave", x.wave), ("right only where 64 lanes run together", x.wave64), ("asking the other three pixels of their block on the way", asks(&x.spirv)), ("that read pictures they may write to, of any format", reads_written(&x.spirv)), ("with subgroup operations", x.subgroups), ("without structured control flow", !x.structured), ("that write memory", x.writes_memory), ("pixel programs that write memory", x.writes_memory && x.stage == Stage::Pixel)] {
                            if on { *c.entry(n).or_default() += 1; }
                        }
                        drop(c);
                        if let Some(t) = &list
                            && x.warnings.iter().any(|w| w.contains(t.as_str()))
                        {
                            println!("{hash:016x} {name}");
                        }
                        for w in &x.warnings {
                            let mut m = warnings.lock().unwrap();
                            let e = m.entry(kind(w)).or_insert((0, name.clone()));
                            e.0 += 1;
                        }
                        if let Some(d) = &write {
                            let b: Vec<u8> = x.spirv.iter().flat_map(|w| w.to_le_bytes()).collect();
                            std::fs::write(format!("{d}/{hash:016x}.spv"), b).unwrap();
                        }
                    }
                    Err(x) => {
                        let mut m = errors.lock().unwrap();
                        let e = m.entry(kind(&x)).or_insert((0, name.clone()));
                        e.0 += 1;
                    }
                }
            });
        }
    });
    println!("{} translated in {:.1} s, {:.1} MiB of SPIR-V", good.load(Ordering::Relaxed), t0.elapsed().as_secs_f32(), words.load(Ordering::Relaxed) as f32 * 4.0 / 1048576.0);
    for (n, c) in counts.lock().unwrap().iter() { println!("  {c:6} {n}"); }
    if let Some(f) = opt("--arrays") {
        let mut l = own.lock().unwrap().clone();
        l.sort_by(|a, b| b.cmp(a));
        std::fs::write(f, l.join("\n") + "\n").unwrap();
    }
    if a.iter().any(|x| x == "--slow") {
        let mut t = times.lock().unwrap().clone();
        t.sort_by(|a, b| b.0.total_cmp(&a.0));
        let all: f32 = t.iter().map(|x| x.0).sum();
        println!("translating took {:.1} ms on average; over 15 ms: {}; the slowest:", all / t.len().max(1) as f32, t.iter().filter(|x| x.0 >= 15.0).count());
        for (ms, h, w) in t.iter().take(12) { println!("  {h:016x} {ms:.1} ms, {w} words"); }
        for want in a.iter().filter_map(|x| x.strip_prefix("--hash=")) {
            if let Some((ms, h, w)) = t.iter().find(|x| format!("{:016x}", x.1) == want) { println!("  asked: {h:016x} {ms:.1} ms, {w} words"); }
        }
    }
    for (what, m) in [("not translated", &errors), ("warnings", &warnings)] {
        let m = m.lock().unwrap();
        println!("{what}: {} kinds", m.len());
        let mut v: Vec<_> = m.iter().collect();
        v.sort_by_key(|x| std::cmp::Reverse(x.1.0));
        for (k, (n, e)) in v { println!("  {n:6} {k}   e.g. {e}"); }
    }
    if let Some(d) = &write {
        let s: String = programs.iter().map(|(n, h, p)| format!("{h:016x} {:?} {n}\n", p.stage)).collect();
        std::fs::write(format!("{d}/index.txt"), s).unwrap();
    }
}
