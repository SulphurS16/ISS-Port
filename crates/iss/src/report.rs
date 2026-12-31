//! What is written down when the game stops by a fault: what happened, where in whose code, and the way there.

use crate::say;
use sys::fault::{Fault, Kind};

/// The port's own code in memory, from where to where.
fn own_code() -> (u64, u64) {
    // (From a place that is surely in it; far enough around for all of the program.)
    let here = own_code as *const () as u64;
    (here.saturating_sub(64 << 20), here + (64 << 20))
}
/// An address as a place: "game+0x…" as in the engine notes, "port+0x…" from this function's own place.
pub fn place(a: u64) -> String {
    let base = host::base() as u64;
    if base != 0 && (base..base + host::program().size as u64 + (1 << 20)).contains(&a) {
        return format!("game+{:#x}", a - base);
    }
    let (lo, hi) = own_code();
    if (lo..hi).contains(&a) {
        return format!("port{:+#x}", a as i64 - own_code as *const () as i64);
    }
    // (A library's: the graphics driver, say.)
    match sys::module(a as usize) {
        Some((name, at)) if !name.is_empty() => format!("{name}+{at:#x}"),
        _ => format!("{a:#x}"),
    }
}
/// The calls a stack holds, innermost first: words that point behind a call in the game's code. (Some may be left from earlier.)
pub fn callers(sp: u64, most: usize) -> Vec<u64> {
    let Some(base) = (host::base() != 0).then(|| host::base() as u64) else { return Vec::new() };
    let code = host::program().code;
    let (low, high) = sys::thread::stack();
    let sp = sp as usize & !7;
    if !(low..high).contains(&sp) {
        return Vec::new();
    }
    let mut l = Vec::new();
    for at in (sp..high).step_by(8).take(1500) {
        // SAFETY: within the calling thread's stack, above its pointer.
        let v = unsafe { (at as *const u64).read_volatile() };
        if v > base + 8 && v < base + code.1 as u64 {
            // SAFETY: the game's code.
            let b = unsafe { std::slice::from_raw_parts((v - 7) as *const u8, 7) };
            if b[2] == 0xE8 || b[5] == 0xFF || b[4] == 0xFF || b[1] == 0xFF || b[0] == 0xFF {
                l.push(v - base);
                if l.len() == most {
                    break;
                }
            }
        }
    }
    l
}
pub fn fault(f: &Fault) {
    let what = match f.kind {
        Kind::Reading(a) => format!("read at {}", place(a)),
        Kind::Writing(a) => format!("wrote at {}", place(a)),
        Kind::Running(a) => format!("ran at {}", place(a)),
        Kind::Instruction => "came to an instruction that can't run".into(),
        Kind::Breakpoint => "came to code that isn't used any more".into(),
        Kind::Division => "divided by zero".into(),
        Kind::Stack => "ran out of stack".into(),
        Kind::Other(n) => format!("stopped ({n:#x})"),
    };
    let ends = crate::ending();
    say!("{}: the code at {} {what}", if ends { "a fault on the way out" } else { "FAULT" }, place(f.at));
    crate::ends_anyway();
    const NAMES: [&str; 16] = ["rax", "rcx", "rdx", "rbx", "rsp", "rbp", "rsi", "rdi", "r8", "r9", "r10", "r11", "r12", "r13", "r14", "r15"];
    for l in NAMES.iter().zip(&f.registers).collect::<Vec<_>>().chunks(4) {
        say!("  {}", l.iter().map(|(n, v)| format!("{n} {:<22}", place(**v))).collect::<String>().trim_end());
    }
    let l = callers(f.registers[4], 24);
    say!("  called from: {}", l.iter().map(|a| format!("{a:x}")).collect::<Vec<_>>().join(" "));
    crate::tell_the_player(config::exit::CRASH);
    sys::leave(config::exit::CRASH as i32);
}
