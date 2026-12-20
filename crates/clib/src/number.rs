//! Numbers out of texts, random numbers, sorting and searching.

use crate::{bytes, names};
use host::{for_game, game_fn};
use std::sync::atomic::{AtomicU64, Ordering::*};

/// What the number types can hold, as the C library's own data: its users read single places of it (the physics takes the smallest
/// step of `f32` from here to keep away from dividing by zero).
#[repr(C, align(16))]
pub struct Limits<T> {
    /// Digits that survive; digits needed; bits; the largest powers of ten and two; the smallest ones.
    counts: [i32; 7],
    step: Wide<T>,
    largest: Wide<T>,
    smallest: Wide<T>,
}
#[repr(C, align(16))]
struct Wide<T>(T);
static FLT: Limits<f32> = Limits { counts: [6, 9, 24, 38, 128, -37, -125], step: Wide(f32::EPSILON), largest: Wide(f32::MAX), smallest: Wide(f32::MIN_POSITIVE) };
static DBL: Limits<f64> = Limits { counts: [15, 17, 53, 308, 1024, -307, -1021], step: Wide(f64::EPSILON), largest: Wide(f64::MAX), smallest: Wide(f64::MIN_POSITIVE) };

/// A whole number at the start of a text (after spaces), and how many bytes it takes; none: no number. Too large: the largest.
pub fn whole(text: &[u8], mut base: u32) -> (i128, usize) {
    let mut i = text.iter().take_while(|c| matches!(c, b' ' | b'\t'..=b'\r')).count();
    let negative = text.get(i) == Some(&b'-');
    if matches!(text.get(i), Some(b'-' | b'+')) {
        i += 1;
    }
    let digit = |i: usize, base: u32| text.get(i).and_then(|c| (*c as char).to_digit(base));
    if matches!(base, 0 | 16) && text.get(i) == Some(&b'0') && matches!(text.get(i + 1), Some(b'x' | b'X')) && digit(i + 2, 16).is_some() {
        i += 2;
        base = 16;
    }
    if base == 0 {
        base = if text.get(i) == Some(&b'0') { 8 } else { 10 };
    }
    let (from, mut v) = (i, 0i128);
    while let Some(d) = digit(i, base) {
        v = (v * base as i128 + d as i128).min(1 << 100);
        i += 1;
    }
    if i == from { (0, 0) } else { (if negative { -v } else { v }, i) }
}
/// The same for a fraction.
pub fn fraction(text: &[u8]) -> (f64, usize) {
    let start = text.iter().take_while(|c| matches!(c, b' ' | b'\t'..=b'\r')).count();
    let t = &text[start..];
    let sign = matches!(t.first(), Some(b'-' | b'+')) as usize;
    let negative = t.first() == Some(&b'-');
    let is = |w: &str| t.len() >= sign + w.len() && t[sign..sign + w.len()].eq_ignore_ascii_case(w.as_bytes());
    let with = |v: f64, n: usize| (if negative { -v } else { v }, start + sign + n);
    if is("inf") {
        return with(f64::INFINITY, if is("infinity") { 8 } else { 3 });
    }
    if is("nan") {
        return with(f64::NAN, 3);
    }
    let digits = |i: usize| t[i.min(t.len())..].iter().take_while(|c| c.is_ascii_digit()).count();
    if is("0x") {
        let hex = |i: usize| t[i.min(t.len())..].iter().take_while(|c| c.is_ascii_hexdigit()).count();
        let a = sign + 2;
        let n = hex(a);
        let m = if t.get(a + n) == Some(&b'.') { hex(a + n + 1) } else { 0 };
        if n + m > 0 {
            let mut v = 0.0f64;
            t[a..a + n].iter().chain(&t[(a + n + 1).min(t.len())..(a + n + 1 + m).min(t.len())]).for_each(|c| v = v * 16.0 + (*c as char).to_digit(16).unwrap_or(0) as f64);
            let mut i = a + n + if m > 0 { m + 1 } else { 0 };
            let mut x = -4 * m as i32;
            if matches!(t.get(i), Some(b'p' | b'P')) {
                let s = matches!(t.get(i + 1), Some(b'-' | b'+')) as usize;
                let k = digits(i + 1 + s);
                if k > 0 {
                    let p = std::str::from_utf8(&t[i + 1 + s..i + 1 + s + k]).unwrap_or("0").parse::<i32>().unwrap_or(9999).min(9999);
                    x += if t[i + 1] == b'-' { -p } else { p };
                    i += 1 + s + k;
                }
            }
            return with(v * 2f64.powi(x), i - sign);
        }
    }
    let n = digits(sign);
    let m = if t.get(sign + n) == Some(&b'.') { digits(sign + n + 1) } else { 0 };
    if n + m == 0 {
        return (0.0, 0);
    }
    let mut i = sign + n + (t.get(sign + n) == Some(&b'.')) as usize + m;
    if matches!(t.get(i), Some(b'e' | b'E')) {
        let s = matches!(t.get(i + 1), Some(b'-' | b'+')) as usize;
        let k = digits(i + 1 + s);
        if k > 0 {
            i += 1 + s + k;
        }
    }
    let v = std::str::from_utf8(&t[sign..i]).ok().and_then(|s| s.parse().ok()).unwrap_or(0.0);
    with(v, i - sign)
}
/// Where the number ended, for the caller.
unsafe fn end(text: *const u8, to: *mut *const u8, n: usize) {
    if !to.is_null() {
        // SAFETY: the caller's word.
        unsafe { *to = text.add(n) };
    }
}

/// One sequence for all threads, as the C function has it.
static SEED: AtomicU64 = AtomicU64::new(1);

type Compare = game_fn!(fn(*const u8, *const u8) -> i32);

// SAFETY, for all of these: the program's own texts and lists.
for_game! {
    fn strtod(text: *const u8, to: *mut *const u8) -> f64 {
        unsafe {
            let (v, n) = fraction(bytes(text));
            end(text, to, n);
            v
        }
    }
    /// (With a power of ten on top.)
    fn _Stod(text: *const u8, to: *mut *const u8, tens: i64) -> f64 {
        let v = strtod(text, to);
        if tens == 0 { v } else { v * 10f64.powi(tens as i32) }
    }
    fn _Stoll(text: *const u8, to: *mut *const u8, base: i32) -> i64 {
        unsafe {
            let (v, n) = whole(bytes(text), base as u32);
            end(text, to, n);
            v.clamp(i64::MIN as i128, i64::MAX as i128) as i64
        }
    }
    fn _Stoull(text: *const u8, to: *mut *const u8, base: i32) -> u64 {
        unsafe {
            let (v, n) = whole(bytes(text), base as u32);
            end(text, to, n);
            // (A minus sign turns the number around, as in C.)
            if v.unsigned_abs() > u64::MAX as u128 { u64::MAX } else { v as u64 }
        }
    }
    fn srand(seed: u32) {
        SEED.store(seed as u64, Relaxed);
    }
    /// 0 to 2^30 - 1: the program divides by 2^30.
    fn rand() -> i32 {
        const STEP: u64 = 0x5851_F42D_4C95_7F2D;
        let s = SEED.fetch_update(Relaxed, Relaxed, |s| Some(s.wrapping_mul(STEP).wrapping_add(1))).unwrap_or(0);
        (s.wrapping_mul(STEP).wrapping_add(1) >> 34) as i32
    }
    /// Equal ones keep their order. A comparison that contradicts itself gives some order, and nothing worse.
    fn qsort(list: *mut u8, n: usize, size: usize, compare: Compare) {
        if n < 2 || size == 0 {
            return;
        }
        unsafe {
            let mut order: Vec<u32> = (0..n as u32).collect();
            let mut other = order.clone();
            let one = |i: u32| list.add(i as usize * size).cast_const();
            let mut run = 1;
            while run < n {
                for from in (0..n).step_by(run * 2) {
                    let (mid, to) = ((from + run).min(n), (from + run * 2).min(n));
                    let (mut a, mut b) = (from, mid);
                    for o in &mut other[from..to] {
                        let first = b >= to || a < mid && compare(one(order[a]), one(order[b])) <= 0;
                        let next = if first { &mut a } else { &mut b };
                        *o = order[*next];
                        *next += 1;
                    }
                }
                std::mem::swap(&mut order, &mut other);
                run *= 2;
            }
            let old = std::slice::from_raw_parts(list, n * size).to_vec();
            for (i, o) in order.iter().enumerate() {
                std::ptr::copy_nonoverlapping(old.as_ptr().add(*o as usize * size), list.add(i * size), size);
            }
        }
    }
    fn bsearch(what: *const u8, list: *const u8, n: usize, size: usize, compare: Compare) -> *const u8 {
        let (mut from, mut to) = (0, n);
        while from < to {
            let mid = from + (to - from) / 2;
            let p = unsafe { list.add(mid * size) };
            match compare(what, p) {
                0 => return p,
                x if x < 0 => to = mid,
                _ => from = mid + 1,
            }
        }
        std::ptr::null()
    }
}
names! { strtod, _Stod, _Stoul = _Stoull as *const () as usize, _Stoll, _Stoull, srand, rand, qsort, bsearch, _Flt = &raw const FLT as usize, _Dbl = &raw const DBL as usize }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_limits_lie_where_they_are_read() {
        use std::mem::offset_of;
        assert_eq!((offset_of!(Limits<f32>, step), offset_of!(Limits<f32>, largest), offset_of!(Limits<f32>, smallest)), (0x20, 0x30, 0x40));
        assert_eq!((offset_of!(Limits<f64>, step), offset_of!(Limits<f64>, smallest), size_of::<Limits<f64>>()), (0x20, 0x40, 0x50));
        assert_eq!((FLT.step.0.to_bits(), FLT.smallest.0.to_bits(), FLT.largest.0), (0x3400_0000, 0x0080_0000, f32::MAX));
        assert_eq!((FLT.counts[2], DBL.counts[2], DBL.step.0), (24, 53, 2.0f64.powi(-52)));
        assert!(DBL.largest.0.is_finite() && DBL.smallest.0 > 0.0);
    }
    #[test]
    fn numbers_out_of_texts() {
        assert_eq!((whole(b" 42x", 10), whole(b"-0x1F", 0), whole(b"017", 0), whole(b"0x", 16), whole(b"z", 10)), ((42, 3), (-31, 5), (15, 3), (0, 1), (0, 0)));
        assert_eq!((fraction(b"-1.5e-1,"), fraction(b" .5"), fraction(b"3."), fraction(b"1e"), fraction(b"."), fraction(b"-inf")), ((-0.15, 7), (0.5, 3), (3.0, 2), (1.0, 1), (0.0, 0), (f64::NEG_INFINITY, 4)));
        assert_eq!((fraction(b"0x1.8p1"), fraction(b"0x10"), fraction(b"+7")), ((3.0, 7), (16.0, 4), (7.0, 2)));
        let t = c"18446744073709551615";
        assert_eq!((_Stoull(t.as_ptr().cast(), std::ptr::null_mut(), 10), _Stoll(t.as_ptr().cast(), std::ptr::null_mut(), 10)), (u64::MAX, i64::MAX));
        assert_eq!(_Stoull(c"-1".as_ptr().cast(), std::ptr::null_mut(), 10), u64::MAX);
    }
    for_game! {
        fn by_tens(a: *const u8, b: *const u8) -> i32 {
            let v = |p: *const u8| unsafe { p.cast::<u32>().read_unaligned() } / 10;
            v(a) as i32 - v(b) as i32
        }
        fn nonsense(_a: *const u8, _b: *const u8) -> i32 {
            1
        }
    }
    #[test]
    fn sorting_keeps_equal_ones_in_order() {
        let mut l: Vec<u32> = (0..997).map(|i| (i * 7919) % 1000).collect();
        let mut want = l.clone();
        want.sort_by_key(|v| v / 10);
        qsort(l.as_mut_ptr().cast(), l.len(), 4, by_tens);
        assert_eq!(l, want);
        let k = 555u32;
        let f = bsearch((&raw const k).cast(), l.as_ptr().cast(), l.len(), 4, by_tens).cast::<u32>();
        assert_eq!(unsafe { *f } / 10, 55);
        let k = 5555u32;
        assert!(bsearch((&raw const k).cast(), l.as_ptr().cast(), l.len(), 4, by_tens).is_null());
        qsort(l.as_mut_ptr().cast(), l.len(), 4, nonsense);
        l.sort();
        want.sort();
        assert_eq!(l, want);
    }
    #[test]
    fn random_numbers_stay_in_their_range() {
        srand(7);
        let a: Vec<i32> = (0..1000).map(|_| rand()).collect();
        srand(7);
        assert!(a.iter().all(|v| (0..1 << 30).contains(v)) && a == (0..1000).map(|_| rand()).collect::<Vec<_>>());
        let mean = a.iter().map(|v| *v as f64).sum::<f64>() / 1000.0 / (1u64 << 30) as f64;
        assert!((mean - 0.5).abs() < 0.05, "{mean}");
    }
}
