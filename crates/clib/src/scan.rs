//! Values out of a text by a format: sscanf.

use crate::print::{Values, any_number};
use crate::{bytes, names};
use host::for_game;

/// Reads values; how many were stored (-1: the text ended before the first).
///
/// # Safety
/// The values must be places of the kinds the format names.
pub unsafe fn scan(text: &[u8], format: &[u8], values: &mut Values) -> i32 {
    let (mut t, mut i, mut stored) = (0, 0, 0);
    let space = |c: u8| matches!(c, b' ' | b'\t'..=b'\r');
    let skip = |t: &mut usize| {
        while text.get(*t).is_some_and(|c| space(*c)) {
            *t += 1;
        }
    };
    let at = |i: usize| format.get(i).copied().unwrap_or(0);
    while i < format.len() {
        let c = at(i);
        if space(c) {
            skip(&mut t);
            i += 1;
            continue;
        }
        if c != b'%' || at(i + 1) == b'%' {
            if c == b'%' {
                skip(&mut t);
                i += 1;
            }
            match text.get(t) {
                Some(x) if *x == c => (t, i) = (t + 1, i + 1),
                None if stored == 0 => return -1,
                _ => return stored,
            }
            continue;
        }
        i += 1;
        let drop = at(i) == b'*';
        i += drop as usize;
        let mut width = 0usize;
        while at(i).is_ascii_digit() {
            width = width * 10 + (at(i) - b'0') as usize;
            i += 1;
        }
        let mut size = 4;
        loop {
            size = match at(i) {
                b'h' if size == 2 => 1,
                b'h' => 2,
                b'l' | b'j' | b'z' | b't' | b'q' | b'L' => 8,
                _ => break,
            };
            i += 1;
        }
        let kind = at(i);
        i += 1;
        if !matches!(kind, b'c' | b'[' | b'n') {
            skip(&mut t);
        }
        if kind == b'n' {
            if !drop {
                // SAFETY: the caller's word.
                unsafe { store(values.next() as *mut u8, size, t as u64) };
            }
            continue;
        }
        if t >= text.len() {
            return if stored == 0 { -1 } else { stored };
        }
        let most = if width == 0 { usize::MAX } else { width };
        let rest = &text[t..text.len().min(t.saturating_add(most))];
        match kind {
            b'd' | b'i' | b'u' | b'x' | b'X' | b'o' | b'p' => {
                let base = match kind {
                    b'd' | b'u' => 10,
                    b'i' => 0,
                    b'o' => 8,
                    _ => 16,
                };
                let (v, n) = crate::number::whole(rest, base);
                if n == 0 {
                    return stored;
                }
                t += n;
                if !drop {
                    // SAFETY: the caller's word.
                    unsafe { store(values.next() as *mut u8, if kind == b'p' { 8 } else { size }, v as u64) };
                    stored += 1;
                }
            }
            b'f' | b'F' | b'e' | b'E' | b'g' | b'G' | b'a' | b'A' => {
                let (v, n) = crate::number::fraction(rest);
                if n == 0 {
                    return stored;
                }
                t += n;
                if !drop {
                    let p = values.next();
                    // SAFETY: the caller's word.
                    unsafe { if size == 8 { (p as *mut f64).write_unaligned(v) } else { (p as *mut f32).write_unaligned(v as f32) } };
                    stored += 1;
                }
            }
            b's' | b'c' | b'[' => {
                let n = match kind {
                    b's' => rest.iter().take_while(|c| !space(**c)).count(),
                    b'c' => {
                        if rest.len() < width.max(1) {
                            return stored;
                        }
                        width.max(1)
                    }
                    _ => {
                        let not = at(i) == b'^';
                        i += not as usize;
                        let from = i;
                        // (A bracket that comes first is one of the characters.)
                        i += 1;
                        while i < format.len() && at(i) != b']' {
                            i += 1;
                        }
                        let set = &format[from..i.min(format.len())];
                        i += 1;
                        let has = |c: u8| (0..set.len()).any(|k| if k > 0 && k + 1 < set.len() && set[k] == b'-' { (set[k - 1]..=set[k + 1]).contains(&c) } else { set[k] == c });
                        rest.iter().take_while(|c| has(**c) != not).count()
                    }
                };
                if n == 0 {
                    return stored;
                }
                if !drop {
                    // SAFETY: the caller's word.
                    unsafe {
                        let p = values.next() as *mut u8;
                        std::ptr::copy_nonoverlapping(rest.as_ptr(), p, n);
                        if kind != b'c' {
                            *p.add(n) = 0;
                        }
                    }
                    stored += 1;
                }
                t += n;
            }
            _ => return stored,
        }
    }
    stored
}
unsafe fn store(p: *mut u8, size: usize, v: u64) {
    // SAFETY: the caller's word.
    unsafe { std::ptr::copy_nonoverlapping(v.to_le_bytes().as_ptr(), p, size) }
}

for_game! {
    fn vsscanf(text: *const u8, format: *const u8, values: *mut Values) -> i32 {
        // SAFETY: the program's own.
        unsafe { scan(bytes(text), bytes(format), &mut *values) }
    }
}
any_number! {
    sscanf: 2 before them, then "rdx" => vsscanf;
}
names! { sscanf }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_out_of_texts() {
        let go = |t: &str, f: &str, v: &[u64]| unsafe { scan(t.as_bytes(), f.as_bytes(), &mut Values::of(v)) };
        let (mut a, mut b, mut f, mut n, mut s) = (0i32, 0i32, 0f32, 0i32, [0xFFu8; 16]);
        let (pa, pb, pf, pn, ps) = (&raw mut a as u64, &raw mut b as u64, &raw mut f as u64, &raw mut n as u64, s.as_mut_ptr() as u64);
        assert_eq!(go(" 12 -7", "%d%d", &[pa, pb]), 2);
        assert_eq!((a, b), (12, -7));
        assert_eq!(go("ff08", "%02x%2x", &[pa, pb]), 2);
        assert_eq!((a, b), (255, 8));
        assert_eq!(go("1.25e2 rest of it", "%f %s%n", &[pf, ps, pn]), 2);
        assert_eq!((f, &s[..5], n), (125.0, &b"rest\0"[..], 11));
        assert_eq!(go("v1.04", "v%d.%d", &[pa, pb]), 2);
        assert_eq!((a, b), (1, 4));
        assert_eq!(go("abc=5", "%[a-c]=%d", &[ps, pa]), 2);
        assert_eq!((&s[..4], a), (&b"abc\0"[..], 5));
        assert_eq!(go("a,b", "%[^,],%c", &[ps, pb]), 2);
        assert_eq!((s[0], b as u8), (b'a', b'b'));
        assert_eq!(go("", "%d", &[pa]), -1);
        assert_eq!(go("x", "%d", &[pa]), 0);
        assert_eq!(go("3 4", "%*d %d", &[pa]), 1);
        assert_eq!(a, 4);
    }
}
