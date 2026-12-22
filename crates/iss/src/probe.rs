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
    while let Some((t, depth)) = next.pop() {
        left -= 1;
        if t == 0 || left == 0 || depth > 12 {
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
pub fn list_tasks(file: &std::path::Path) -> Result<(), String> {
    let l = there(tasks)??;
    std::fs::write(file, &l).map_err(|e| e.to_string())?;
    say!("{} tasks", l.lines().count());
    Ok(())
}

fn word(at: usize) -> Result<u64, String> {
    let mut b = [0; 8];
    if sys::memory::peek(at, &mut b) { Ok(u64::from_le_bytes(b)) } else { Err(format!("nothing lies at {at:#x}")) }
}
/// The address a place names now.
pub fn place(text: &str) -> Result<usize, String> {
    let mut at = 0usize;
    let mut rest = text;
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
    }
    let mut sign = 1isize;
    while !rest.is_empty() {
        if let Some(r) = rest.strip_prefix('*') {
            at = word(at)? as usize;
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
pub fn track(every: u32, at: &str, kind: &str, n: u32) {
    let mut l = TRACKED.lock().unwrap();
    if every == 0 { l.clear() } else { l.push((every, at.into(), kind.into(), n)) }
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
