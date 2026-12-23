//! Text and memory.

use crate::{bytes, names};
use host::for_game;

/// What a character is, as the PS4's C library has it: bits of a table that the program looks into itself.
mod is {
    pub const HEX: i16 = 0x01;
    pub const UPPER: i16 = 0x02;
    pub const SPACE: i16 = 0x04;
    pub const PUNCTUATION: i16 = 0x08;
    pub const LOWER: i16 = 0x10;
    pub const DIGIT: i16 = 0x20;
    /// Tab, line feed, vertical tab, form feed, carriage return.
    pub const BREAK: i16 = 0x40;
    pub const CONTROL: i16 = 0x80;
    pub const BLANK: i16 = 0x400;
}
const fn kind(c: u8) -> i16 {
    use is::*;
    match c {
        b'\t' => BREAK | BLANK,
        b'\n'..=b'\r' => BREAK,
        0..=0x1F | 0x7F => CONTROL,
        b' ' => SPACE | BLANK,
        b'0'..=b'9' => DIGIT | HEX,
        b'A'..=b'F' => UPPER | HEX,
        b'G'..=b'Z' => UPPER,
        b'a'..=b'f' => LOWER | HEX,
        b'g'..=b'z' => LOWER,
        0x80.. => 0,
        _ => PUNCTUATION,
    }
}
/// Tables for -1 (no character) to 255.
static KINDS: [i16; 257] = {
    let (mut t, mut i) = ([0; 257], 0);
    while i < 256 {
        t[i + 1] = kind(i as u8);
        i += 1;
    }
    t
};
static TO_LOWER: [i16; 257] = {
    let (mut t, mut i) = ([-1; 257], 0);
    while i < 256 {
        t[i + 1] = (i as u8).to_ascii_lowercase() as i16;
        i += 1;
    }
    t
};
static TO_UPPER: [i16; 257] = {
    let (mut t, mut i) = ([-1; 257], 0);
    while i < 256 {
        t[i + 1] = (i as u8).to_ascii_uppercase() as i16;
        i += 1;
    }
    t
};

/// Less, equal, more: as the C functions say it.
fn order(a: impl Iterator<Item = u8>, b: impl Iterator<Item = u8>) -> i32 {
    match a.cmp(b) {
        std::cmp::Ordering::Less => -1,
        std::cmp::Ordering::Equal => 0,
        std::cmp::Ordering::Greater => 1,
    }
}
/// The first `n` bytes at most, up to the zero.
unsafe fn at_most<'a>(s: *const u8, n: usize) -> &'a [u8] {
    // SAFETY: nothing behind the zero or `n` is read.
    unsafe {
        let len = (0..n).find(|i| *s.add(*i) == 0).unwrap_or(n);
        std::slice::from_raw_parts(s, len)
    }
}

// SAFETY, for all of these: the program's own texts and memory, as the C functions' rules have them.
// (With nothing to copy or fill, the system's own functions touch neither address, so a null one does no harm there. Rust's copies want both
// addresses real even for 0 bytes, so 0 bytes do nothing here at all.)
for_game! {
    fn memcpy(to: *mut u8, from: *const u8, n: usize) -> *mut u8 {
        // (The C function's rule is that they don't overlap; where they do all the same, this one is right too.)
        if n != 0 {
            unsafe { std::ptr::copy(from, to, n) };
        }
        to
    }
    fn memmove(to: *mut u8, from: *const u8, n: usize) -> *mut u8 {
        if n != 0 {
            unsafe { std::ptr::copy(from, to, n) };
        }
        to
    }
    fn memset(to: *mut u8, v: i32, n: usize) -> *mut u8 {
        if n != 0 {
            unsafe { std::ptr::write_bytes(to, v as u8, n) };
        }
        to
    }
    fn memcmp(a: *const u8, b: *const u8, n: usize) -> i32 {
        if n == 0 {
            return 0;
        }
        let (a, b) = unsafe { (std::slice::from_raw_parts(a, n), std::slice::from_raw_parts(b, n)) };
        a.cmp(b) as i32
    }
    fn strlen(s: *const u8) -> usize {
        unsafe { std::ffi::CStr::from_ptr(s.cast()) }.count_bytes()
    }
    fn strcmp(a: *const u8, b: *const u8) -> i32 {
        unsafe { bytes(a).cmp(bytes(b)) as i32 }
    }
    fn strncmp(a: *const u8, b: *const u8, n: usize) -> i32 {
        unsafe { at_most(a, n).cmp(at_most(b, n)) as i32 }
    }
    fn strcasecmp(a: *const u8, b: *const u8) -> i32 {
        let low = |s| unsafe { bytes(s) }.iter().map(u8::to_ascii_lowercase);
        order(low(a), low(b))
    }
    fn strncasecmp(a: *const u8, b: *const u8, n: usize) -> i32 {
        let low = |s| unsafe { at_most(s, n) }.iter().map(u8::to_ascii_lowercase);
        order(low(a), low(b))
    }
    fn strcpy(to: *mut u8, from: *const u8) -> *mut u8 {
        unsafe { std::ptr::copy(from, to, bytes(from).len() + 1) };
        to
    }
    fn strncpy(to: *mut u8, from: *const u8, n: usize) -> *mut u8 {
        unsafe {
            let s = at_most(from, n);
            std::ptr::copy(s.as_ptr(), to, s.len());
            std::ptr::write_bytes(to.add(s.len()), 0, n - s.len());
        }
        to
    }
    fn strcat(to: *mut u8, from: *const u8) -> *mut u8 {
        unsafe { std::ptr::copy(from, to.add(bytes(to).len()), bytes(from).len() + 1) };
        to
    }
    fn strncat(to: *mut u8, from: *const u8, n: usize) -> *mut u8 {
        unsafe {
            let (s, end) = (at_most(from, n), to.add(bytes(to).len()));
            std::ptr::copy(s.as_ptr(), end, s.len());
            *end.add(s.len()) = 0;
        }
        to
    }
    fn strchr(s: *const u8, c: i32) -> *const u8 {
        unsafe {
            let b = std::ffi::CStr::from_ptr(s.cast()).to_bytes_with_nul();
            b.iter().position(|x| *x == c as u8).map_or(std::ptr::null(), |i| s.add(i))
        }
    }
    fn strrchr(s: *const u8, c: i32) -> *const u8 {
        unsafe {
            let b = std::ffi::CStr::from_ptr(s.cast()).to_bytes_with_nul();
            b.iter().rposition(|x| *x == c as u8).map_or(std::ptr::null(), |i| s.add(i))
        }
    }
    fn strstr(s: *const u8, what: *const u8) -> *const u8 {
        unsafe {
            let (b, w) = (bytes(s), bytes(what));
            if w.is_empty() {
                return s;
            }
            b.windows(w.len()).position(|x| x == w).map_or(std::ptr::null(), |i| s.add(i))
        }
    }
    fn strcspn(s: *const u8, of: *const u8) -> usize {
        unsafe {
            let (b, of) = (bytes(s), bytes(of));
            b.iter().position(|c| of.contains(c)).unwrap_or(b.len())
        }
    }
    fn wcslen(s: *const u16) -> usize {
        unsafe { (0..).find(|i| *s.add(*i) == 0).unwrap_unchecked() }
    }
    /// Wide text to UTF-8: as much as fits without cutting a character; `from` is left where it stopped (null: all done).
    fn wcsrtombs(to: *mut u8, from: *mut *const u16, room: usize, _state: usize) -> usize {
        unsafe {
            let (mut s, mut n) = (*from, 0);
            loop {
                let w = *s;
                if w == 0 {
                    if !to.is_null() {
                        if n < room {
                            *to.add(n) = 0;
                            *from = std::ptr::null();
                        } else {
                            *from = s;
                        }
                    }
                    return n;
                }
                let pair = [w, if w & 0xFC00 == 0xD800 { *s.add(1) } else { 0 }];
                let c = char::decode_utf16(pair).next().and_then(Result::ok).unwrap_or(char::REPLACEMENT_CHARACTER);
                let mut b = [0; 4];
                let b = c.encode_utf8(&mut b).as_bytes();
                if !to.is_null() {
                    if n + b.len() > room {
                        *from = s;
                        return n;
                    }
                    std::ptr::copy_nonoverlapping(b.as_ptr(), to.add(n), b.len());
                }
                n += b.len();
                s = s.add(c.len_utf16());
            }
        }
    }
    /// The kinds in the order of the C library's `iswalnum`, `iswalpha` and so on.
    fn _Iswctype(c: u16, kind: i32) -> i32 {
        let Some(c) = char::from_u32(c as u32) else { return 0 };
        (match kind {
            1 => c.is_alphanumeric(),
            2 => c.is_alphabetic(),
            3 => c.is_control(),
            4 => c.is_ascii_digit(),
            5 => !c.is_control() && !c.is_whitespace(),
            6 => c.is_lowercase(),
            7 => !c.is_control(),
            8 => !c.is_control() && !c.is_whitespace() && !c.is_alphanumeric(),
            9 => c.is_whitespace(),
            10 => c.is_uppercase(),
            11 => c.is_ascii_hexdigit(),
            _ => false,
        }) as i32
    }
    fn _Getpctype() -> *const i16 {
        &KINDS[1]
    }
    fn _Getptolower() -> *const i16 {
        &TO_LOWER[1]
    }
    fn _Getptoupper() -> *const i16 {
        &TO_UPPER[1]
    }
}
names! {
    memcpy, memmove, memset, memcmp, strlen, strcmp, strncmp, strcasecmp, strncasecmp, strcpy, strncpy, strcat, strncat, strchr, strrchr,
    strstr, strcspn, wcslen, wcsrtombs, _Iswctype, _Getpctype, _Getptolower, _Getptoupper,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn texts() {
        let (a, b) = (c"Fetch".as_ptr().cast(), c"fetcher".as_ptr().cast());
        assert!(strcmp(a, b) < 0 && strcasecmp(a, b) < 0 && strncasecmp(a, b, 5) == 0 && strncmp(a, a, 99) == 0 && strcmp(b, a) > 0);
        let mut t = [0xFFu8; 12];
        strncpy(t.as_mut_ptr(), a, 8);
        assert_eq!(&t, b"Fetch\0\0\0\xFF\xFF\xFF\xFF");
        strncat(t.as_mut_ptr(), b, 3);
        assert_eq!(&t[..9], b"Fetchfet\0");
        unsafe {
            assert_eq!(strrchr(t.as_ptr(), b'e' as i32).offset_from(t.as_ptr()), 6);
            assert_eq!(strchr(t.as_ptr(), 0).offset_from(t.as_ptr()), 8);
            assert_eq!(strstr(t.as_ptr(), c"hf".as_ptr().cast()).offset_from(t.as_ptr()), 4);
        }
        assert!(strstr(a, b).is_null() && strchr(a, b'z' as i32).is_null());
        assert_eq!(strcspn(a, c"ht".as_ptr().cast()), 2);
        assert!(memcmp(b"a\0b".as_ptr(), b"a\0c".as_ptr(), 3) < 0 && memcmp(a, b, 0) == 0);
    }
    #[test]
    fn nothing_to_copy_touches_nothing() {
        // (With 0 bytes the system's own functions touch no address, null ones neither, and so do these.)
        let mut t = [7u8; 4];
        assert!(memmove(std::ptr::null_mut(), std::ptr::null(), 0).is_null());
        assert!(memcpy(t.as_mut_ptr(), std::ptr::null(), 0) == t.as_mut_ptr() && memset(std::ptr::null_mut(), 0, 0).is_null());
        assert_eq!(t, [7; 4]);
        memmove(t.as_mut_ptr().wrapping_add(1), t.as_ptr(), 3);
        assert_eq!(t, [7; 4]);
    }
    #[test]
    fn kinds_are_those_the_program_tests_for() {
        let k = |c: u8| unsafe { *_Getpctype().add(c as usize) };
        // Space 0x144, letter 0x212, letter or digit 0x232, punctuation 8: the masks in its code.
        let all = |m: i16| (0..=255u8).filter(|c| k(*c) & m != 0).map(char::from).collect::<String>();
        assert_eq!(all(0x144), "\t\n\x0B\x0C\r ");
        assert!((0..=255u8).all(|c| (k(c) & 0x212 != 0) == c.is_ascii_alphabetic() && (k(c) & 0x232 != 0) == c.is_ascii_alphanumeric() && (k(c) & 8 != 0) == c.is_ascii_punctuation()));
        unsafe {
            assert_eq!((*_Getptolower().add(b'Q' as usize), *_Getptoupper().add(b'q' as usize), *_Getpctype().sub(1)), (b'q' as i16, b'Q' as i16, 0));
        }
    }
    #[test]
    fn wide_texts() {
        let w: Vec<u16> = "Señal 😀!".encode_utf16().chain([0]).collect();
        assert_eq!(wcslen(w.as_ptr()), 9);
        let (mut p, mut t) = (w.as_ptr(), [0xFFu8; 32]);
        assert_eq!(wcsrtombs(t.as_mut_ptr(), &mut p, 32, 0), 12);
        assert!(p.is_null() && &t[..13] == "Señal 😀!\0".as_bytes());
        // Only as much as fits, and whole characters.
        let mut p = w.as_ptr();
        assert_eq!(wcsrtombs(t.as_mut_ptr(), &mut p, 9, 0), 7);
        assert_eq!(unsafe { p.offset_from(w.as_ptr()) }, 6);
        assert!(_Iswctype(0x20, 9) == 1 && _Iswctype(b'x' as u16, 9) == 0);
    }
}
