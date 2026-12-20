//! Text from a format and values: the printf family.

use crate::{bytes, names, stdio};
use host::for_game;

/// The values behind a format, as the program's calling convention hands them over.
#[repr(C)]
pub struct Values {
    /// How much of the saved registers is used up: whole numbers (48 bytes), then fractions (to 176).
    whole: u32,
    fraction: u32,
    stack: *const u64,
    saved: *const u8,
}
impl Values {
    pub fn next(&mut self) -> u64 {
        // SAFETY: the format says what is there.
        unsafe {
            if self.whole < 48 {
                self.whole += 8;
                return self.saved.add(self.whole as usize - 8).cast::<u64>().read();
            }
            self.stack = self.stack.add(1);
            self.stack.sub(1).read_unaligned()
        }
    }
    fn fraction(&mut self) -> f64 {
        // SAFETY: as above.
        unsafe {
            if self.fraction < 176 {
                self.fraction += 16;
                return self.saved.add(self.fraction as usize - 16).cast::<f64>().read();
            }
            self.stack = self.stack.add(1);
            f64::from_bits(self.stack.sub(1).read_unaligned())
        }
    }
    /// For tests: values in memory, whole numbers and fractions as they come.
    #[cfg(test)]
    pub fn of(list: &[u64]) -> Values {
        Values { whole: 48, fraction: 176, stack: list.as_ptr(), saved: std::ptr::null() }
    }
}

#[derive(Default, Clone, Copy)]
struct Form {
    left: bool,
    plus: bool,
    space: bool,
    other: bool,
    zeroes: bool,
    width: usize,
    digits: Option<usize>,
}
impl Form {
    /// Sign or prefix, zeroes where wanted, the text, spaces around.
    fn put(&self, out: &mut Vec<u8>, sign: &[u8], text: &[u8], zeroes: bool) {
        let n = sign.len() + text.len();
        let fill = self.width.saturating_sub(n);
        if !self.left && !zeroes {
            out.resize(out.len() + fill, b' ');
        }
        out.extend_from_slice(sign);
        if !self.left && zeroes {
            out.resize(out.len() + fill, b'0');
        }
        out.extend_from_slice(text);
        if self.left {
            out.resize(out.len() + fill, b' ');
        }
    }
    fn sign(&self, negative: bool) -> &'static [u8] {
        match (negative, self.plus, self.space) {
            (true, ..) => b"-",
            (_, true, _) => b"+",
            (_, _, true) => b" ",
            _ => b"",
        }
    }
    fn whole(&self, out: &mut Vec<u8>, sign: &[u8], mut text: String) {
        if let Some(d) = self.digits {
            if d == 0 && text == "0" {
                text.clear();
            }
            while text.len() < d {
                text.insert(0, '0');
            }
        }
        // (Digits asked for make the zeroes of the width void.)
        self.put(out, sign, text.as_bytes(), self.zeroes && self.digits.is_none());
    }
    fn fraction(&self, out: &mut Vec<u8>, kind: u8, v: f64) {
        let (sign, v, upper) = (self.sign(v.is_sign_negative()), v.abs(), kind.is_ascii_uppercase());
        let mut t = if v.is_nan() {
            return self.put(out, b"", if upper { b"NAN" } else { b"nan" }, false);
        } else if v.is_infinite() {
            return self.put(out, sign, if upper { b"INF" } else { b"inf" }, false);
        } else {
            let d = self.digits.unwrap_or(6);
            match kind | 0x20 {
                b'f' => fixed(v, d, self.other),
                b'e' => power(v, d, self.other),
                b'a' => hexadecimal(v, self.digits),
                _ => {
                    let d = d.max(1);
                    let e = power(v, d - 1, false);
                    let x: i32 = e[e.find('e').unwrap_or(0) + 1..].parse().unwrap_or(0);
                    let mut t = if x < -4 || x >= d as i32 { e } else { fixed(v, (d as i32 - 1 - x) as usize, false) };
                    if !self.other && t.contains('.') {
                        let (a, b) = t.split_at(t.find('e').unwrap_or(t.len()));
                        t = format!("{}{b}", a.trim_end_matches('0').trim_end_matches('.'));
                    }
                    t
                }
            }
        };
        if upper {
            t.make_ascii_uppercase();
        }
        self.put(out, sign, t.as_bytes(), self.zeroes)
    }
}
fn fixed(v: f64, digits: usize, point: bool) -> String {
    format!("{v:.digits$}{}", if point && digits == 0 { "." } else { "" })
}
fn power(v: f64, digits: usize, point: bool) -> String {
    let t = format!("{v:.digits$e}");
    let (a, x) = t.split_once('e').unwrap_or((&t, "0"));
    let x: i32 = x.parse().unwrap_or(0);
    format!("{a}{}e{}{:02}", if point && digits == 0 { "." } else { "" }, if x < 0 { '-' } else { '+' }, x.abs())
}
fn hexadecimal(v: f64, digits: Option<usize>) -> String {
    if v == 0.0 {
        return "0x0p+0".into();
    }
    let b = v.to_bits();
    let (mut x, mut m) = ((b >> 52 & 0x7FF) as i32 - 1023, b & ((1 << 52) - 1));
    let mut lead = 1;
    if x == -1023 {
        (x, lead) = (-1022, 0);
    }
    let mut t = match digits {
        Some(d) if d < 13 => {
            let cut = 52 - 4 * d as u32;
            m = (m + (1 << (cut - 1))) >> cut;
            lead += m >> (4 * d);
            if d == 0 { String::new() } else { format!("{:0d$x}", m & ((1 << (4 * d)) - 1)) }
        }
        Some(d) => format!("{m:013x}{}", "0".repeat(d - 13)),
        None => format!("{m:013x}").trim_end_matches('0').to_string(),
    };
    if !t.is_empty() {
        t.insert(0, '.');
    }
    format!("0x{lead}{t}p{x:+}")
}

/// Appends what the format says.
///
/// # Safety
/// The values must be what the format says they are.
pub unsafe fn print(out: &mut Vec<u8>, format: &[u8], values: &mut Values) {
    let start = out.len();
    let mut i = 0;
    while i < format.len() {
        if format[i] != b'%' {
            let n = format[i..].iter().position(|c| *c == b'%').unwrap_or(format.len() - i);
            out.extend_from_slice(&format[i..i + n]);
            i += n;
            continue;
        }
        let from = i;
        i += 1;
        let at = |i: usize| format.get(i).copied().unwrap_or(0);
        let mut f = Form::default();
        loop {
            match at(i) {
                b'-' => f.left = true,
                b'+' => f.plus = true,
                b' ' => f.space = true,
                b'#' => f.other = true,
                b'0' => f.zeroes = true,
                b'\'' => {}
                _ => break,
            }
            i += 1;
        }
        let number = |i: &mut usize, values: &mut Values| {
            if at(*i) == b'*' {
                *i += 1;
                return values.next() as i32 as i64;
            }
            let mut n = 0i64;
            while at(*i).is_ascii_digit() {
                n = (n * 10 + (at(*i) - b'0') as i64).min(1 << 20);
                *i += 1;
            }
            n
        };
        let w = number(&mut i, values);
        f.left |= w < 0;
        f.width = w.unsigned_abs() as usize;
        if at(i) == b'.' {
            i += 1;
            f.digits = usize::try_from(number(&mut i, values)).ok();
        }
        // How long the value is: bytes of a whole number.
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
        let cut = |v: u64| if size == 8 { v } else { v & ((1 << (size * 8)) - 1) };
        match kind {
            b'd' | b'i' => {
                let v = values.next();
                let v = match size {
                    1 => v as i8 as i64,
                    2 => v as i16 as i64,
                    4 => v as i32 as i64,
                    _ => v as i64,
                };
                f.whole(out, f.sign(v < 0), v.unsigned_abs().to_string());
            }
            b'u' => f.whole(out, b"", cut(values.next()).to_string()),
            b'x' | b'X' => {
                let v = cut(values.next());
                let prefix: &[u8] = match (f.other && v != 0, kind) {
                    (true, b'x') => b"0x",
                    (true, _) => b"0X",
                    _ => b"",
                };
                f.whole(out, prefix, if kind == b'x' { format!("{v:x}") } else { format!("{v:X}") });
            }
            b'o' => {
                let v = cut(values.next());
                f.whole(out, if f.other && v != 0 { b"0" } else { b"" }, format!("{v:o}"));
            }
            b'p' => f.put(out, b"0x", format!("{:x}", values.next()).as_bytes(), false),
            b'f' | b'F' | b'e' | b'E' | b'g' | b'G' | b'a' | b'A' => f.fraction(out, kind, values.fraction()),
            b'c' if size == 8 => {
                let c = char::from_u32(values.next() as u16 as u32).unwrap_or('?');
                f.put(out, b"", c.to_string().as_bytes(), false);
            }
            b'c' => f.put(out, b"", &[values.next() as u8], false),
            b's' | b'S' => {
                let (p, most) = (values.next() as *const u8, f.digits.unwrap_or(usize::MAX));
                let wide;
                // SAFETY: the caller's word; nothing is read behind the zero or the digits asked for.
                let t: &[u8] = unsafe {
                    if p.is_null() {
                        b"(null)"
                    } else if size == 8 || kind == b'S' {
                        let w = p.cast::<u16>();
                        let n = (0..most).take_while(|n| *w.add(*n) != 0).count();
                        wide = String::from_utf16_lossy(std::slice::from_raw_parts(w, n));
                        wide.as_bytes()
                    } else {
                        std::slice::from_raw_parts(p, (0..most).take_while(|n| *p.add(*n) != 0).count())
                    }
                };
                f.put(out, b"", t, false);
            }
            b'n' => {
                // SAFETY: the caller's word.
                unsafe {
                    let (p, n) = (values.next() as *mut u8, out.len() - start);
                    match size {
                        1 => *p = n as u8,
                        2 => p.cast::<u16>().write_unaligned(n as u16),
                        4 => p.cast::<u32>().write_unaligned(n as u32),
                        _ => p.cast::<u64>().write_unaligned(n as u64),
                    }
                }
            }
            b'%' => out.push(b'%'),
            // Not a format: as it stands.
            _ => out.extend_from_slice(&format[from..i.min(format.len())]),
        }
    }
}

/// Puts text with its zero into `room` bytes, cut where it doesn't fit; how long all of it is.
unsafe fn fit(to: *mut u8, room: usize, t: &[u8]) -> i32 {
    if room != 0 {
        let n = t.len().min(room - 1);
        // SAFETY: the caller's room.
        unsafe {
            std::ptr::copy_nonoverlapping(t.as_ptr(), to, n);
            *to.add(n) = 0;
        }
    }
    t.len() as i32
}

// SAFETY, for all of these: the program's own formats, values and rooms.
for_game! {
    fn vsnprintf(to: *mut u8, room: usize, format: *const u8, values: *mut Values) -> i32 {
        let mut t = Vec::new();
        unsafe {
            print(&mut t, bytes(format), &mut *values);
            fit(to, room, &t)
        }
    }
    fn vsprintf(to: *mut u8, format: *const u8, values: *mut Values) -> i32 {
        vsnprintf(to, usize::MAX, format, values)
    }
    fn vfprintf(to: *mut stdio::Stream, format: *const u8, values: *mut Values) -> i32 {
        let mut t = Vec::new();
        unsafe { print(&mut t, bytes(format), &mut *values) };
        stdio::write(to, &t);
        t.len() as i32
    }
    fn vprintf(format: *const u8, values: *mut Values) -> i32 {
        vfprintf(stdio::out(), format, values)
    }
}

/// Functions with any number of values: the registers are saved as the convention has it, and `$to` gets them as `Values`.
#[cfg(target_arch = "x86_64")]
macro_rules! any_number {
    ($($name:ident: $fixed:literal before them, then $register:literal => $to:path;)*) => {$(
        #[unsafe(naked)]
        pub(crate) extern "sysv64" fn $name() -> i32 {
            core::arch::naked_asm!(
                "sub rsp, 0xd8",
                "mov [rsp + 0x20], rdi",
                "mov [rsp + 0x28], rsi",
                "mov [rsp + 0x30], rdx",
                "mov [rsp + 0x38], rcx",
                "mov [rsp + 0x40], r8",
                "mov [rsp + 0x48], r9",
                "test al, al",
                "je 2f",
                "movaps [rsp + 0x50], xmm0",
                "movaps [rsp + 0x60], xmm1",
                "movaps [rsp + 0x70], xmm2",
                "movaps [rsp + 0x80], xmm3",
                "movaps [rsp + 0x90], xmm4",
                "movaps [rsp + 0xa0], xmm5",
                "movaps [rsp + 0xb0], xmm6",
                "movaps [rsp + 0xc0], xmm7",
                "2:",
                "mov dword ptr [rsp], {used}",
                "mov dword ptr [rsp + 4], 48",
                "lea r10, [rsp + 0xe0]",
                "mov [rsp + 8], r10",
                "lea r10, [rsp + 0x20]",
                "mov [rsp + 0x10], r10",
                concat!("mov ", $register, ", rsp"),
                "call {to}",
                "add rsp, 0xd8",
                "ret",
                used = const $fixed * 8,
                to = sym $to,
            )
        }
    )*};
}
/// (Other processors: the translator hands the values over its own way.)
#[cfg(not(target_arch = "x86_64"))]
macro_rules! any_number {
    ($($name:ident: $fixed:literal before them, then $register:literal => $to:path;)*) => {$(
        pub(crate) extern "C" fn $name() -> i32 {
            let _ = ($fixed, $register, $to as *const ());
            unimplemented!("values behind a format on this processor")
        }
    )*};
}
pub(crate) use any_number;
any_number! {
    snprintf: 3 before them, then "rcx" => vsnprintf;
    sprintf: 2 before them, then "rdx" => vsprintf;
    fprintf: 2 before them, then "rdx" => vfprintf;
    printf: 1 before them, then "rsi" => vprintf;
}
names! { vsnprintf, vsprintf, vfprintf, snprintf, sprintf, fprintf, printf }

#[cfg(test)]
mod tests {
    use super::*;

    fn p(format: &str, values: &[u64]) -> String {
        let mut t = Vec::new();
        unsafe { print(&mut t, format.as_bytes(), &mut Values::of(values)) };
        String::from_utf8(t).unwrap()
    }
    #[test]
    fn whole_numbers() {
        assert_eq!(p("%d|%5d|%-5d|%05d|%+d|% d|%.3d", &[-7i64 as u64, 42, 42, -42i64 as u64, 1, 1, 5]), "-7|   42|42   |-0042|+1| 1|005");
        assert_eq!(p("%u %x %#X %#x %08.3x|%o", &[u64::MAX, 0xBEEF, 0xBEEF, 0, 0xA, 8]), "4294967295 beef 0XBEEF 0      00a|10");
        assert_eq!(p("%lld %hhd %hu %lx %zu", &[u64::MAX, 0x1FF, 0x1_FFFF, u64::MAX, 3]), "-1 -1 65535 ffffffffffffffff 3");
        assert_eq!(p("%*d|%-*d|%.0d|%%|%c", &[4, 7, 4, 7, 0, b'x' as u64]), "   7|7   ||%|x");
    }
    #[test]
    fn fractions() {
        let f = |v: f64| v.to_bits();
        assert_eq!(p("%f %.2f %8.3f|%-8.1f|%08.2f %+.0f %#.0f", &[f(1.5), f(2.675), f(-1.0), f(9.96), f(-3.14159), f(2.5), f(2.0)]), "1.500000 2.67   -1.000|10.0    |-0003.14 +2 2.");
        assert_eq!(p("%e %.1E %g %g %g %g %G", &[f(12345.678), f(0.00012), f(0.0001), f(0.00001), f(1e6), f(123456.0), f(1e-10)]), "1.234568e+04 1.2E-04 0.0001 1e-05 1e+06 123456 1E-10");
        assert_eq!(p("%g %#g %f %F %a %.1a", &[f(100.0), f(1.0), f(f64::INFINITY), f(f64::NAN), f(1.0), f(0.75)]), "100 1.00000 inf NAN 0x1p+0 0x1.8p-1");
        assert_eq!(p("%.1f", &[f(0.05)]), "0.1");
    }
    #[test]
    fn texts_and_counts() {
        let w: Vec<u16> = "né".encode_utf16().chain([0]).collect();
        let mut n = 0u32;
        let s = c"Seattle".as_ptr() as u64;
        assert_eq!(p("%s|%10s|%-10s|%.3s|%ls|%s%n", &[s, s, s, s, w.as_ptr() as u64, 0, &raw mut n as u64]), "Seattle|   Seattle|Seattle   |Sea|né|(null)");
        assert_eq!(n, 44);
        assert_eq!(p("%y %", &[]), "%y %");
        let mut b = [0xFFu8; 8];
        assert_eq!(unsafe { fit(b.as_mut_ptr(), 4, b"abcdef") }, 6);
        assert_eq!(&b[..5], b"abc\0\xFF");
        assert_eq!(unsafe { fit(b.as_mut_ptr(), 0, b"xyz") }, 3);
        assert_eq!(b[0], b'a');
    }
    /// Called as the program calls them: the first values in registers, the others on the stack.
    #[cfg(target_arch = "x86_64")]
    #[test]
    fn values_in_registers_and_on_the_stack() {
        type Many = unsafe extern "sysv64" fn(*mut u8, usize, *const u8, u64, u64, u64, u64, u64) -> i32;
        let f: Many = unsafe { std::mem::transmute(snprintf as *const ()) };
        let mut b = [0u8; 64];
        // (al, the number of registers with fractions, is whatever it is: saving them does no harm.)
        let n = unsafe { f(b.as_mut_ptr(), 64, c"%d %d %d %d %d".as_ptr().cast(), 1, 2, 3, 4, 5) };
        assert_eq!((&b[..n as usize], n), (&b"1 2 3 4 5"[..], 9));
        #[repr(C)]
        struct Saved([u64; 6], [[f64; 2]; 8]);
        let s = Saved([0, 0, 0, 7, 0, 0], [[1.5, 0.0], [2.5, 0.0], [0.0; 2], [0.0; 2], [0.0; 2], [0.0; 2], [0.0; 2], [0.0; 2]]);
        let mut v = Values { whole: 24, fraction: 48, stack: std::ptr::null(), saved: (&raw const s).cast() };
        let mut t = Vec::new();
        unsafe { print(&mut t, b"%.1f %d %.1f", &mut v) };
        assert_eq!(t, b"1.5 7 2.5");
    }
}
