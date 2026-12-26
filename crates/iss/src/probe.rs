//! For test runs: reads and writes the game's numbers, and calls its functions, on its main thread between two frames' scripts.
//!
//! A place is the program's offset in hex (or an address, where it is too large for one), then steps: `+2dc`, `-8`, and `*` for "what
//! stands there is the next address". `f8e800*+2dc` is what the code reads as `*(*(base + 0xf8e800) + 0x2dc)`.

use crate::say;
use host::game_fn;
use std::sync::mpsc::{Sender, channel};
use std::sync::Mutex;
use std::time::Duration;

type Job = Box<dyn FnOnce() + Send>;
static JOBS: Mutex<Vec<Job>> = Mutex::new(Vec::new());
/// Places whose numbers go into the log every so many frames.
static TRACKED: Mutex<Vec<(u32, String, String, u32)>> = Mutex::new(Vec::new());

/// Called on the game's main thread, once a frame.
pub fn frame() {
    let l = std::mem::take(&mut *JOBS.lock().unwrap());
    l.into_iter().for_each(|j| j());
    static FRAME: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let n = FRAME.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    for (every, at, kind, count) in TRACKED.lock().unwrap().iter() {
        if n % every == 0 {
            say!("{at} = {}", read(at, kind, *count).unwrap_or_else(|e| e));
        }
    }
}
/// Has something done there, without waiting for it.
pub fn soon(f: impl FnOnce() + Send + 'static) {
    JOBS.lock().unwrap().push(Box::new(f));
}
/// Has something done there and waits for it.
fn there<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Result<T, String> {
    let (tx, rx): (Sender<T>, _) = channel();
    JOBS.lock().unwrap().push(Box::new(move || {
        let _ = tx.send(f());
    }));
    rx.recv_timeout(Duration::from_secs(60)).map_err(|_| "the game's main thread doesn't come by".to_string())
}

/// The game's tree of missions, checkpoints and the rest (at 0x7f77a80), a line each, as it stands now: depth, number of its name,
/// kind (3 a mission, 4 a checkpoint), state (1 under way, 2 and more done), what else is known of it.
/// (A task: its name's number, kind at 8, parent at 0xa, state at 0x10, how many children at 0x18 and where they are listed at 0x1a,
/// its parts at 0x28, flags at 0x44.)
fn tasks() -> Result<String, String> {
    let half = |a: u64| word(a as usize & !7).map(|w| (w >> (8 * (a & 6))) as u16);
    let byte = |a: u64| word(a as usize & !7).map(|w| (w >> (8 * (a & 7))) as u8);
    let m = host::at(0x7f77a80) as u64;
    let (top, all, lists) = (word(m as usize)?, word(m as usize + 0x10)?, word(host::at(0x7f78b60))?);
    if top == 0 {
        return Err("no tasks are loaded".into());
    }
    let children = |of: u64| -> Result<Vec<u64>, String> {
        if of == 0 {
            return Ok(vec![]);
        }
        let (n, at) = (half(of + 0x18)?.max(half(of + 0x10)?) as u64, half(of + 0x1a)? as u64);
        (0..n.min(4000)).map(|i| word((all + half(lists + (at + i) * 2)? as i16 as u64 * 8) as usize)).collect()
    };
    let mut out = String::new();
    let mut next: Vec<(u64, usize)> = children(word(top as usize + 0x18)?)?.into_iter().rev().map(|t| (t, 0)).collect();
    let mut left = 20_000;
    // (The root doesn't name all of them: the Paper Trail's missions and what belongs to them hang on nothing it lists. Those come behind the others, each with what is part of it.)
    let every = (0..(half(m + 0x18)? as i16).max(0) as u64).map(|i| word((all + i * 8) as usize)).collect::<Result<Vec<_>, _>>()?;
    let mut told = std::collections::HashSet::new();
    let mut more = every.iter();
    loop {
        let Some((t, depth)) = next.pop() else {
            match more.find(|t| **t != 0 && !told.contains(*t) && byte(**t + 8).is_ok_and(|k| k == 3)) {
                Some(t) => next.push((*t, 0)),
                None => break,
            }
            continue;
        };
        left -= 1;
        if t == 0 || left <= 0 || depth > 12 || !told.insert(t) {
            continue;
        }
        let kind = byte(t + 8)?;
        out += &format!("{}{:016x} kind {kind} state {} flags {:x} {:x} at {t:x}\n", "  ".repeat(depth), word(t as usize)?, byte(t + 0x10)?, byte(t + 0x44)?, byte(t + 0x45)?);
        if kind == 3 {
            next.extend(children(word(t as usize + 0x28)?)?.into_iter().rev().map(|c| (c, depth + 1)));
        }
    }
    Ok(out)
}
/// All tasks of a name, found as the game finds them (0x52af90): rows of them by the number (how many at 0x7f77a80 +0x20, where +0x28; the number's halves together, the number +8, the task +0x10, the next +0x18).
/// (The tree above has most of them, not all: the story's last mission hangs elsewhere.)
fn called(name: u64) -> Result<Vec<u64>, String> {
    let m = host::at(0x7f77a80);
    let (n, rows) = (word(m + 0x20)? & 0xffff_ffff, word(m + 0x28)?);
    let short = (name >> 32) ^ (name & 0xffff_ffff);
    let mut at = if n == 0 { 0 } else { word((rows + short % n * 8) as usize)? };
    let mut out = vec![];
    while at != 0 && out.len() < 100 {
        if word(at as usize + 8)? == name {
            out.push(word(at as usize + 0x10)?);
        }
        at = word(at as usize + 0x18)?;
    }
    Ok(out)
}
/// Another state for the task of that name (1 under way, 2 done): for what the story opens only at its end.
pub fn set_task(name: &str, state: u8) -> Result<(), String> {
    let number = number(name);
    let l = there(move || called(number))??;
    for t in &l {
        poke(&format!("{:x}", t + 0x10), "b", &[&format!("{state:x}")])?;
    }
    say!("{} tasks called {name} in state {state} now", l.len());
    if l.is_empty() { Err("there is no such task".into()) } else { Ok(()) }
}
pub fn list_tasks(file: &std::path::Path) -> Result<(), String> {
    let l = there(tasks)??;
    std::fs::write(file, &l).map_err(|e| e.to_string())?;
    say!("{} tasks", l.lines().count());
    Ok(())
}

/// The map (0x7f8e900): its layers from +0x20 on, the next at +0x198, each with the signs it is given (+0x130, how many +0x138, 0x60 bytes each: where twice, what it stands for +0x18, its colour
/// +0x34, its number +0x38, its name +0x48, its text +0x50, its kind the byte +0x59) and how the kinds look (+0x160, +0x168, 0x30 bytes each). All of it as numbers, for `tools/re/signs.py`.
const MAP: u32 = 0x7f8e900;
/// Where the task under way wants the player: its sign's place (kind 0x49; with several the nearest to the hero).
fn goal() -> Result<[f32; 3], String> {
    let me = in_world(crate::scripts::hero() as usize)?;
    let far = |p: &[f32; 3]| p.iter().zip(me).map(|(a, b)| (a - b) * (a - b)).sum::<f32>();
    let mut l = Vec::new();
    let mut layer = word(host::at(MAP) + 0x20)? as usize;
    for _ in 0..64 {
        if layer == 0 {
            break;
        }
        let (list, n) = (word(layer + 0x130)? as usize, word(layer + 0x138)? as i32);
        for s in (0..n.clamp(0, 5000) as usize).map(|i| list + i * 0x60) {
            if word(s + 0x58)? >> 8 & 0xff == 0x49 {
                let of = word(s + 0x18)? as usize;
                l.push(if of != 0 { in_world(of)? } else { [float(s)?, float(s + 4)?, float(s + 8)?] });
            }
        }
        layer = word(layer + 0x198)? as usize;
    }
    l.into_iter().min_by(|a, b| far(a).total_cmp(&far(b))).ok_or("no sign of a task stands on the map".into())
}
pub fn list_map(file: &std::path::Path) -> Result<(), String> {
    fn signs() -> Result<String, String> {
        let mut out = String::new();
        let (mut layer, mut k) = (word(host::at(MAP) + 0x20)? as usize, 0);
        while layer != 0 && k < 64 {
            for (which, size) in [(0x130, 0x60), (0x160, 0x30)] {
                let (list, n) = (word(layer + which)? as usize, word(layer + which + 8)? as i32);
                for s in (0..n.clamp(0, 5000) as usize).map(|i| list + i * size) {
                    let words = (0..size).step_by(4).map(|d| word(s + d).map(|w| format!("{:x}", w as u32))).collect::<Result<Vec<_>, _>>()?;
                    let of = if which == 0x130 { word(s + 0x18)? as usize } else { 0 };
                    // (What an object is made from stands at +0x28 of it, its name's number at +0x18 of that.)
                    let name = if of == 0 { 0 } else { word(of + 0x28).and_then(|p| word(p as usize + 0x18)).unwrap_or(0) };
                    let place = if of == 0 { String::new() } else { in_world(of).map_or(String::new(), |p| format!(" {:.0} {:.0} {:.0}", p[0], p[1], p[2])) };
                    let mut b = [0u8; 48];
                    let there = which == 0x130 && word(s + 0x50).is_ok_and(|t| sys::memory::peek((t as usize).wrapping_add(2), &mut b));
                    let text: String = b.iter().take_while(|c| there && **c != 0).map(|c| *c as char).collect();
                    // (What a kind's looks point at: numbers of names stand among it.)
                    let looks: Vec<String> = if which == 0x160 { [8, 16, 24].iter().flat_map(|d| (0..12).map(move |i| (*d, i))).filter_map(|(d, i)| word(word(s + d).ok()? as usize + i * 8).ok()).map(|w| format!("{w:x}")).collect() } else { vec![] };
                    out += &format!("{k} {which:x} {} | {name:016x}{place} | {text}{}\n", words.join(" "), looks.join(" "));
                }
            }
            (layer, k) = (word(layer + 0x198)? as usize, k + 1);
        }
        Ok(out)
    }
    let l = there(signs)??;
    std::fs::write(file, &l).map_err(|e| e.to_string())?;
    say!("{} signs on the map", l.lines().count());
    Ok(())
}

fn word(at: usize) -> Result<u64, String> {
    let mut b = [0; 8];
    if sys::memory::peek(at, &mut b) { Ok(u64::from_le_bytes(b)) } else { Err(format!("nothing lies at {at:#x}")) }
}
/// The people in the world, the nearest to the hero first: who, the number of the name, how far away in metres, where.
fn near_people() -> Vec<(usize, u64, f32, [f32; 3])> {
    let me = in_world(crate::scripts::hero() as usize).unwrap_or_default();
    let through = |a: usize, k: usize| word(a + k).ok().filter(|w| *w != 0 && *w >> 47 == 0 && w & 7 == 0).map(|w| w as usize);
    let mut l: Vec<_> = crate::menus::of_class(crate::fighter::PEOPLE)
        .filter_map(|o| {
            let p = in_world(o).ok()?;
            let name = through(o, 0x30).and_then(|a| through(a, 0x28)).and_then(|a| word(a + 0x18).ok()).unwrap_or(0);
            Some((o, name, p.iter().zip(me).map(|(a, b)| (a - b) * (a - b)).sum::<f32>().sqrt() / 100.0, p))
        })
        .collect();
    l.sort_by(|a, b| a.2.total_cmp(&b.2));
    l
}
/// `people [<metres>]`: who is that near, with what the fighter goes by. They are `object0` and so on afterwards.
pub fn people(within: f32) -> Result<(), String> {
    let l = there(move || {
        let l: Vec<_> = near_people().into_iter().filter(|p| p.2 <= within).collect();
        *crate::steps::FOUND.lock().unwrap() = l.iter().map(|p| p.0 as u64).collect();
        l.iter().map(|(o, name, far, p)| format!("{o:x} called {name:016x}, {far:.0} m away at {:.0},{:.0},{:.0}, {}", p[0], p[1], p[2], crate::fighter::how(*o))).collect::<Vec<_>>()
    })?;
    say!("{} people within {within} m", l.len());
    l.iter().enumerate().for_each(|(i, p)| say!("  object{i} {p}"));
    Ok(())
}
/// The address a place names now.
pub fn place(text: &str) -> Result<usize, String> {
    let mut at = 0usize;
    let mut rest = text;
    // (`who:<number of a name>`: the nearest of the people called so, as `people` names them.)
    if let Some(r) = rest.strip_prefix("who:") {
        let n = r.find(|c: char| !c.is_ascii_hexdigit()).unwrap_or(r.len());
        let name = u64::from_str_radix(&r[..n], 16).map_err(|e| e.to_string())?;
        at = near_people().iter().find(|p| p.1 == name).ok_or("nobody is called so")?.0;
        rest = &r[n..];
    } else
    // (`thing:<class>:<number of a name>`: the nearest thing of the engine's of that class called so, as `tools/re/live.py of <class>` lists them.)
    if let Some(r) = rest.strip_prefix("thing:") {
        use crate::menus::{name_of, of_class};
        let n = r.find(|c: char| !c.is_ascii_hexdigit() && c != ':').unwrap_or(r.len());
        let hex = |t: &str| u64::from_str_radix(t, 16).ok();
        let (class, name) = r[..n].split_once(':').and_then(|(c, m)| Some((hex(c)?, hex(m)?))).ok_or("thing:<class>:<number of its name>, both in hex")?;
        let me = in_world(crate::scripts::hero() as usize)?;
        let far = |o: usize| in_world(o).map_or(f32::MAX, |p| p.iter().zip(me).map(|(a, b)| (a - b) * (a - b)).sum());
        at = of_class(class as usize).filter(|o| name_of(*o) == name).map(|o| (far(o), o)).min_by(|a, b| a.0.total_cmp(&b.0)).ok_or("there is no such thing")?.1;
        rest = &r[n..];
    } else
    // (`hero`: the hero's object, as the scripts know it. `player`: the object of the hero's states, as his recovery (0x20ab30) is handed it; the hero at
    // +0x38 of it. `reserve`: the power's reserve last spent from.)
    if let Some(r) = rest.strip_prefix("player") {
        at = crate::scripts::PLAYER.load(std::sync::atomic::Ordering::Relaxed) as usize;
        if at == 0 {
            return Err("the hero's recovery hasn't come by yet".into());
        }
        rest = r;
    } else if let Some(r) = rest.strip_prefix("hero") {
        at = crate::scripts::hero() as usize;
        if at == 0 {
            return Err("the hero isn't in the world".into());
        }
        rest = r;
    } else if let Some(r) = rest.strip_prefix("source").filter(|r| r.starts_with(|c: char| c.is_ascii_digit())) {
        // (`source<n>`: the nth nearest to the hero of the power sources the last `sources` found.)
        let n = r.find(|c: char| !c.is_ascii_digit()).unwrap_or(r.len());
        let k = r[..n].parse::<usize>().unwrap_or(0);
        at = SOURCES.lock().unwrap().get(k).ok_or("`sources` didn't find so many")?.0 as usize;
        rest = &r[n..];
    } else if let Some(r) = rest.strip_prefix("source") {
        at = crate::steps::SOURCE.load(std::sync::atomic::Ordering::Relaxed);
        if at == 0 {
            return Err("no power source was asked about yet".into());
        }
        rest = r;
    } else if let Some(r) = rest.strip_prefix("reserve") {
        at = crate::steps::RESERVE.load(std::sync::atomic::Ordering::Relaxed);
        if at == 0 {
            return Err("no reserve was spent from yet".into());
        }
        rest = r;
    } else if let Some(r) = rest.strip_prefix("object") {
        // (`object<n>`: the nth nearest to the hero of what the last `objects` found, the nearest without a number.)
        let n = r.find(|c: char| !c.is_ascii_digit()).unwrap_or(r.len());
        let k = r[..n].parse::<usize>().unwrap_or(0);
        at = *crate::steps::FOUND.lock().unwrap().get(k).ok_or("`objects` didn't find so many")? as usize;
        rest = &r[n..];
    }
    let mut sign = 1isize;
    while !rest.is_empty() {
        if let Some(r) = rest.strip_prefix('*') {
            at = word(at)? as usize;
            if at == 0 {
                return Err(format!("nothing is behind a pointer of {text}"));
            }
            rest = r;
            continue;
        }
        if let Some(r) = rest.strip_prefix(['+', '-']) {
            sign = if rest.starts_with('-') { -1 } else { 1 };
            rest = r;
            continue;
        }
        let n = rest.find(|c: char| !c.is_ascii_hexdigit()).unwrap_or(rest.len());
        let v = usize::from_str_radix(&rest[..n], 16).map_err(|_| format!("{text} is no place"))?;
        at = if at == 0 && v < 0x900_0000 { host::at(v as u32) } else { at.wrapping_add_signed(sign * v as isize) };
        rest = &rest[n..];
    }
    Ok(at)
}
/// Kinds: x (32 bits in hex), q (64), d (a number with a sign), f, b (bytes), s (text).
fn read(at: &str, kind: &str, n: u32) -> Result<String, String> {
    let a = place(at)?;
    if kind == "s" {
        let mut t = vec![];
        while t.len() < 400 {
            let w = word(a + t.len())?.to_le_bytes();
            let end = w.iter().position(|b| *b == 0);
            t.extend(&w[..end.unwrap_or(8)]);
            if end.is_some() {
                break;
            }
        }
        return Ok(format!("{:?}", String::from_utf8_lossy(&t)));
    }
    let size = match kind {
        "q" => 8,
        "b" => 1,
        _ => 4,
    };
    let mut b = vec![0; size * n as usize];
    if !sys::memory::peek(a, &mut b) {
        return Err(format!("nothing lies at {a:#x}"));
    }
    let one = |c: &[u8]| match kind {
        "q" => format!("{:x}", u64::from_le_bytes(c.try_into().unwrap())),
        "b" => format!("{:02x}", c[0]),
        "f" => format!("{}", f32::from_le_bytes(c.try_into().unwrap())),
        "d" => format!("{}", i32::from_le_bytes(c.try_into().unwrap())),
        _ => format!("{:x}", u32::from_le_bytes(c.try_into().unwrap())),
    };
    Ok(b.chunks(size).map(one).collect::<Vec<_>>().join(" "))
}
pub fn peek(at: &str, kind: &str, n: u32) -> Result<(), String> {
    let (a, k) = (at.to_string(), kind.to_string());
    let v = there(move || read(&a, &k, n))??;
    say!("{at} = {v}");
    Ok(())
}
/// Has the processor tell every write to a place (8 bytes), with who wrote it: the first 40 and then every 100th.
/// `writes <place> [rise]`: every write there is told (the first 40, then every hundredth), or with `rise` only those that make the
/// float there greater (what heals, fills up).
pub fn writes(at: &str, rise: bool) -> Result<(), String> {
    let a = place(at)?;
    WRITTEN.store(a as u64, std::sync::atomic::Ordering::Relaxed);
    // SAFETY: the place to be watched, which `place` found.
    RISE.store(if rise { (unsafe { (a as *const u32).read_unaligned() }) as u64 | 1 << 32 } else { 0 }, std::sync::atomic::Ordering::Relaxed);
    let on = sys::fault::watch_writes(a, written);
    say!("writes to {a:#x} are watched: {on}{}", if rise { " (those that make it greater)" } else { "" });
    Ok(())
}
static WRITTEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
/// With `rise`: the float there before the last write, and bit 32.
static RISE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
fn written(f: &sys::fault::Fault) -> bool {
    static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let rise = RISE.load(std::sync::atomic::Ordering::Relaxed);
    let told = if rise >> 32 != 0 {
        // SAFETY: the place watched, just written.
        let now = unsafe { (WRITTEN.load(std::sync::atomic::Ordering::Relaxed) as *const u32).read_unaligned() };
        RISE.store(now as u64 | 1 << 32, std::sync::atomic::Ordering::Relaxed);
        f32::from_bits(now) > f32::from_bits(rise as u32)
    } else {
        n < 40 || n % 100 == 0
    };
    if told {
        let a = WRITTEN.load(std::sync::atomic::Ordering::Relaxed);
        // SAFETY: the place watched, just written.
        let v = unsafe { (a as *const u64).read_unaligned() };
        let by = crate::report::callers(f.registers[4], 12).iter().map(|x| format!("{x:x}")).collect::<Vec<_>>().join(" ");
        say!("{a:#x} becomes {v:#x} ({n}) at {}, by {by}", crate::report::place(f.at));
    }
    true
}
/// `objects+<steps>`: the same for each of what the last `objects` found, by its address (`<address>+<steps> = ...` in the log), so that
/// what another `objects` finds afterwards changes nothing here.
pub fn track(every: u32, at: &str, kind: &str, n: u32) {
    let mut l = TRACKED.lock().unwrap();
    if every == 0 {
        l.clear()
    } else if let Some(rest) = at.strip_prefix("objects") {
        for o in crate::steps::FOUND.lock().unwrap().iter() {
            l.push((every, format!("{o:x}{rest}"), kind.into(), n));
        }
    } else {
        l.push((every, at.into(), kind.into(), n))
    }
}
pub fn poke(at: &str, kind: &str, values: &[&str]) -> Result<(), String> {
    let mut b = vec![];
    for v in values {
        let hex = || u64::from_str_radix(v, 16).map_err(|_| format!("{v} isn't a number"));
        match kind {
            "f" => b.extend(v.parse::<f32>().map_err(|e| e.to_string())?.to_le_bytes()),
            "d" => b.extend(v.parse::<i32>().map_err(|e| e.to_string())?.to_le_bytes()),
            "b" => b.push(hex()? as u8),
            "q" => b.extend(hex()?.to_le_bytes()),
            _ => b.extend((hex()? as u32).to_le_bytes()),
        }
    }
    let t = at.to_string();
    there(move || -> Result<(), String> {
        let a = place(&t)?;
        let mut there = vec![0; b.len()];
        if !sys::memory::peek(a, &mut there) {
            return Err(format!("nothing lies at {a:#x}"));
        }
        // SAFETY: memory of the game's, just looked at, on the thread that uses it.
        unsafe { std::ptr::copy_nonoverlapping(b.as_ptr(), a as *mut u8, b.len()) };
        Ok(())
    })?
}

/// The engine's object of particle effects: two tables of places, each with a chain of effects from +0x30 on, the next at +0xb0 (0x3edef0 walks them so once a frame).
const EFFECTS: u32 = 0x7d3eb10;
/// Every particle effect there is (`effects`): its definition's name (a hash), how many particles it had and has, how many wait to be born and were born in all, what the
/// card counted of the frame before (how many live, how many are drawn, the box around them), how many are born a second, and the programs for births and moves. The
/// fullest first, into `<own folder>/<name>.txt`. (After the owner's First Light port, `probe.rs` there.)
pub fn effects(name: &str) -> Result<(), String> {
    let mut l = there(|| -> Result<Vec<(u32, String)>, String> {
        let mut l = Vec::new();
        for table in [0x260usize, 0x290] {
            let at = host::at(EFFECTS) + table;
            let (all, n) = (word(at)? as usize, word(at + 8)? as u32 as usize);
            for i in 0..n.min(100_000) {
                let node = word(all + 8 * i)? as usize;
                let mut s = if node == 0 { 0 } else { word(node + 0x30)? as usize };
                while s != 0 && l.len() < 100_000 {
                    let (def, own, seen) = (word(s + 0x28)? as usize, word(s + 0xe8)? as usize, word(s + 0xf0)? as usize);
                    let four = |at: usize| word(at).map(|x| x as u32);
                    let (mut live, mut counted) = (0, "nothing counted".to_string());
                    if seen != 0 {
                        let b: Vec<f32> = (0..6).map(|i| float(seen + 0x10 + 4 * i)).collect::<Result<_, _>>()?;
                        live = four(seen + 4)?;
                        counted = format!("{live} live, {} drawn from {} on, x {:.0}..{:.0} y {:.0}..{:.0} z {:.0}..{:.0}", four(seen + 0xc)?, four(seen + 8)?, b[0], b[3], b[1], b[4], b[2], b[5]);
                    }
                    let named = |at: usize| {
                        let p = word(s + at).ok().and_then(|p| word(p as usize + 8).ok()).and_then(|p| word(p as usize + 0x30).ok()).unwrap_or(0) as usize;
                        crate::graphics::name_of_compute(p).unwrap_or("-".into())
                    };
                    let rate = format!("{} to {} a second over {} s", float(s + 0x44)?, float(s + 0x48)?, float(s + 0x40)?);
                    // (What its emitter gives its programs, from 0x200 on: the clock, how old its particles get, how bright they are...)
                    let given = word(s + 0x30).and_then(|e| word(e as usize + 0x70)).and_then(|b| (0..24).map(|i| float(b as usize + 0x200 + 4 * i)).collect::<Result<Vec<_>, _>>()).unwrap_or_default();
                    l.push((live, format!(
                        "{:016x} ({table:x}, flags {:x}): had {}, has {}, {} wait to be born, {} born in all; {counted}; {rate}; from {:016x}; births {}, moves {}; {given:?}",
                        word(def + 0x18)?, four(def + 0x60)?, four(own + 8)?, four(own + 4)?, four(s + 0x78)? as i32, four(s + 0x84)?, word(def + 0x108)?, named(0xa0), named(0xa8)
                    )));
                    s = word(s + 0xb0)? as usize;
                }
            }
        }
        Ok(l)
    })??;
    l.sort_by_key(|x| std::cmp::Reverse(x.0));
    let to = crate::places::get().own.join(format!("{name}.txt"));
    std::fs::write(&to, l.iter().map(|x| x.1.as_str()).collect::<Vec<_>>().join("\n") + "\n").map_err(|e| e.to_string())?;
    crate::say!("effects in {name}: {} of them, {} particles live", l.len(), l.iter().map(|x| x.0 as u64).sum::<u64>());
    Ok(())
}
/// Where the particles of the first effect of that name lie for the card, as it left them last (`card <name> <bytes> effect:<its name>`).
pub fn particles_of(name: &str) -> Result<usize, String> {
    for table in [0x260usize, 0x290] {
        let at = host::at(EFFECTS) + table;
        let (all, n) = (word(at)? as usize, word(at + 8)? as u32 as usize);
        for i in 0..n.min(100_000) {
            let node = word(all + 8 * i)? as usize;
            let mut s = if node == 0 { 0 } else { word(node + 0x30)? as usize };
            while s != 0 {
                if format!("{:016x}", word(word(s + 0x28)? as usize + 0x18)?) == name && word(s + 0xf8)? != 0 {
                    return Ok(word(s + 0xf8)? as usize);
                }
                s = word(s + 0xb0)? as usize;
            }
        }
    }
    Err(format!("no effect {name} lives"))
}
fn float(at: usize) -> Result<f32, String> {
    let mut b = [0; 4];
    if sys::memory::peek(at, &mut b) { Ok(f32::from_le_bytes(b)) } else { Err(format!("nothing lies at {at:#x}")) }
}
/// Where an object is in the world, as the game's own getter of its place works it out (0x5acc80): its place (+0x120), through its
/// parent's joint where it hangs on one.
/// (Whatever `o` is: a word taken for an object may be anything, so the sums wrap and what can't be read says so.)
pub fn in_world(o: usize) -> Result<[f32; 3], String> {
    let at = |d: usize| o.wrapping_add(d);
    let local = [float(at(0x120))?, float(at(0x124))?, float(at(0x128))?];
    let parent = word(at(0x38))? as usize;
    if parent == 0 || word(at(0xf0))? as u8 == 0 {
        return Ok(local);
    }
    let joint = (word(at(0xe8))? >> 32) as u32 as i32 as isize;
    let m = (word(parent.wrapping_add(0x288))? as usize).wrapping_add_signed(joint.wrapping_mul(64));
    let mut p = [0.0; 3];
    for (k, x) in p.iter_mut().enumerate() {
        let row = |r: usize| float(m.wrapping_add(r + 4 * k));
        *x = local[0] * row(0x40)? + local[1] * row(0x50)? + local[2] * row(0x60)? + row(0x70)?;
    }
    Ok(p)
}
/// The power sources the last `sources` found, the nearest to the hero first, with where each is in the world.
static SOURCES: Mutex<Vec<(u64, [f32; 3])>> = Mutex::new(Vec::new());

/// Every power source in the world (`sources`), as the game keeps them: a list from 0x7d3bcd8, entries of the sources of objects that
/// entered the world (0x3df3b0 adds an object's, 0x3df4a0 takes them out), the next at +0x50. An entry (0x80 bytes) has its definition at
/// +0x28 (its place on its object's joint at +0, the joint as a float at +0xc, as much as it holds when full at +0x2c, its element at +0x50),
/// a pointer to its object at +0x30, its state at +0x38, what it holds at +0x40. Where it is in the world as 0x3dcc60 works it out. Into
/// the log, nearest to the hero first, and `<own folder>/sources.txt`; `source<n>` in a place is the nth of them. `sources <element>`: only
/// those of that element (0 neon, 1 smoke).
pub fn sources(only: Option<i32>) -> Result<(), String> {
    let (lines, all) = there(move || -> Result<(Vec<String>, Vec<(u64, [f32; 3])>), String> {
        let hero = crate::scripts::hero() as usize;
        let me = if hero != 0 { in_world(hero).ok() } else { None };
        let mut l: Vec<(f32, String, u64, [f32; 3])> = Vec::new();
        let mut e = word(host::at(0x7d3bcd8))? as usize;
        while e != 0 && l.len() < 100_000 {
            let def = word(e + 0x28)? as usize;
            let owner = word(word(e + 0x30)? as usize)? as usize;
            let joint = float(def + 0xc)? as i32 as isize;
            let m = (word(owner + 0x288)? as usize).wrapping_add_signed(joint * 0x40);
            let local = [float(def)?, float(def + 4)?, float(def + 8)?];
            let mut p = [0.0; 3];
            for (k, x) in p.iter_mut().enumerate() {
                *x = local[0] * float(m + 0x40 + 4 * k)? + local[1] * float(m + 0x50 + 4 * k)? + local[2] * float(m + 0x60 + 4 * k)? + float(m + 0x70 + 4 * k)?;
            }
            let far = me.map_or(f32::INFINITY, |m| p.iter().zip(m).map(|(a, b)| (a - b) * (a - b)).sum::<f32>().sqrt());
            let element = (word(def + 0x50)? as u32) as i32;
            let next = word(e + 0x50)? as usize;
            if only.is_some_and(|x| x != element) {
                e = next;
                continue;
            }
            let line = format!(
                "{e:x} of element {element}, {} of {} (state {}), at {:.1} {:.1} {:.1}, {:.1} m away, on {owner:x} (table +{:x})",
                float(e + 0x40)?, float(def + 0x2c)?, (word(e + 0x38)? as u32) as i32, p[0], p[1], p[2], far / 100.0,
                (word(owner)? as usize).wrapping_sub(host::base())
            );
            l.push((far, line, e as u64, p));
            e = next;
        }
        l.sort_by(|a, b| a.0.total_cmp(&b.0));
        Ok((l.iter().map(|x| x.1.clone()).collect(), l.iter().map(|x| (x.2, x.3)).collect()))
    })??;
    say!("sources: {} in the world", lines.len());
    for l in lines.iter().take(40) {
        say!("  {l}");
    }
    let _ = std::fs::write(crate::places::get().own.join("sources.txt"), lines.join("\n"));
    *SOURCES.lock().unwrap() = all;
    Ok(())
}

/// Puts the hero beside an object (`goto <place> <ahead> [<up>]`): so many centimetres from where it is in the world along its own first
/// axis (+0x160, its forward one, level; from a power source of the last `sources`, towards where the hero stands), so many higher, and
/// turned to face it. The place as the game's own setter does it (0x5ad8d0:
/// written at +0x120, then the function at +0x118 of the object's table with 1), the heading by the game's setter of it (0x5abe80).
/// Three numbers with commas between them are a place too: `goto 382,-8791,778 150`. A third number says from where instead: so many degrees round it from the
/// world's first axis (90: from the second one's side).
pub fn goto(at: &str, ahead: f32, up: f32, round: Option<f32>) -> Result<(), String> {
    let at = at.to_string();
    let told = there(move || -> Result<String, String> {
        let numbers: Vec<f32> = at.split(',').filter_map(|n| n.parse().ok()).collect();
        // (`goal`: where the task's sign stands on the map.)
        let free = if at == "goal" { Some(goal()?) } else { <[f32; 3]>::try_from(numbers).ok() };
        let o = if free.is_some() { 0 } else { place(&at)? };
        let hero = crate::scripts::hero() as usize;
        if hero == 0 {
            return Err("the hero isn't in the world".into());
        }
        // (A power source of the last `sources` has no axes of its own: there the way from it towards where the hero stands.)
        let listed = SOURCES.lock().unwrap().iter().find(|s| s.0 == o as u64).map(|s| s.1);
        let (p, (fx, fy)) = match free.or(listed) {
            Some(p) if free.is_some() => (p, (1.0, 0.0)),
            Some(p) => {
                let me = in_world(hero)?;
                (p, (me[0] - p[0], me[1] - p[1]))
            }
            None => (in_world(o)?, (float(o + 0x160)?, float(o + 0x164)?)),
        };
        // (A place a scene starts from has no axis: along the first of the world then.)
        let (fx, fy) = if fx.hypot(fy) > 1e-3 { (fx, fy) } else { (1.0, 0.0) };
        let (fx, fy) = round.map_or((fx, fy), |r| (r.to_radians().cos(), r.to_radians().sin()));
        let n = fx.hypot(fy);
        let to = [p[0] + fx / n * ahead, p[1] + fy / n * ahead, p[2] + up];
        let mut b = Vec::new();
        to.iter().for_each(|x| b.extend(x.to_le_bytes()));
        // SAFETY: the hero's object, between two of the game's frames on its main thread; its place and then what the game's setter calls.
        unsafe {
            std::ptr::copy_nonoverlapping(b.as_ptr(), (hero + 0x120) as *mut u8, b.len());
            let set = word(word(hero)? as usize + 0x118)? as usize;
            std::mem::transmute::<usize, game_fn!(fn(u64, u32))>(set)(hero as u64, 1);
            let heading = (p[1] - to[1]).atan2(p[0] - to[0]);
            std::mem::transmute::<usize, game_fn!(fn(u64, f32))>(host::at(0x5abe80))(hero as u64, heading);
            Ok(format!("the hero put at {:.1} {:.1} {:.1}, facing {:.1} {:.1} {:.1} ({heading:.4})", to[0], to[1], to[2], p[0], p[1], p[2]))
        }
    })??;
    say!("{told}");
    Ok(())
}

/// The number the game has for a name.
pub fn number(name: &str) -> u64 {
    name.bytes().fold(0, |h: u64, c| h.wrapping_mul(0x65).wrapping_add(c.to_ascii_lowercase() as u64))
}
/// What a function leaves, whichever kind it has: the first whole number and the first float.
#[repr(C)]
#[derive(Clone, Copy)]
struct Left(u64, f64);
/// Arguments: numbers in hex, `f:1.5`, `@<place>` (its address), `*<place>` (what stands there), `#name` (the game's number for it),
/// `$text` (where it lies; `_` for a space).
pub fn call(function: &str, arguments: &[&str]) -> Result<(), String> {
    let (f, l): (String, Vec<String>) = (function.into(), arguments.iter().map(|a| a.to_string()).collect());
    let (whole, float) = there(move || -> Result<(u64, f32), String> {
        let f = place(&f)?;
        let (mut n, mut x) = (vec![], vec![]);
        for a in &l {
            match a.as_bytes()[0] {
                b'f' if a.starts_with("f:") => x.push(a[2..].parse::<f32>().map_err(|e| e.to_string())?),
                b'@' => n.push(place(&a[1..])? as u64),
                b'*' => n.push(word(place(&a[1..])?)?),
                b'#' => n.push(number(&a[1..])),
                b'$' => n.push(Box::leak(format!("{}\0", a[1..].replace('_', " ")).into_boxed_str()).as_ptr() as u64),
                _ => n.push(u64::from_str_radix(a, 16).map_err(|_| format!("{a} isn't a number"))?),
            }
        }
        n.resize(6, 0);
        x.resize(4, 0.0);
        type Any = game_fn!(fn(u64, u64, u64, u64, u64, u64, f32, f32, f32, f32) -> Left);
        // SAFETY: a test's word that this is a function of the game's that takes these.
        let r = unsafe { std::mem::transmute::<usize, Any>(f)(n[0], n[1], n[2], n[3], n[4], n[5], x[0], x[1], x[2], x[3]) };
        Ok((r.0, f32::from_bits(r.1.to_bits() as u32)))
    })??;
    say!("{function} gives {whole:x} or {float}");
    Ok(())
}

/// `holds <place>`: the fixed places of the program's own data that hold this address (or one up to `within` bytes behind it, told with how far).
pub fn holds(at: &str, within: u64) -> Result<(), String> {
    let a = at.to_string();
    let l = there(move || -> Result<Vec<String>, String> {
        let a = place(&a)? as u64;
        // SAFETY: the program's own memory from the end of its code on, there as long as it runs.
        let p = host::program();
        let from = (p.base + p.code.1).next_multiple_of(4096);
        let words = unsafe { std::slice::from_raw_parts(from as *const u64, (p.base + p.size - from) / 8) };
        Ok(words.iter().enumerate().filter(|(_, w)| w.wrapping_sub(a) <= within).take(40).map(|(i, w)| format!("{:x}{}", from + 8 * i - host::base(), if *w > a { format!(" (+{:x})", *w - a) } else { String::new() })).collect())
    })??;
    say!("{at} is held at: {}", l.join(", "));
    Ok(())
}
