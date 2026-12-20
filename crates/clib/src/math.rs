//! Mathematics.

use crate::names;
use host::for_game;

for_game! {
    fn acosf(x: f32) -> f32 {
        x.acos()
    }
    fn asinf(x: f32) -> f32 {
        x.asin()
    }
    fn atanf(x: f32) -> f32 {
        x.atan()
    }
    fn atan2(y: f64, x: f64) -> f64 {
        y.atan2(x)
    }
    fn atan2f(y: f32, x: f32) -> f32 {
        y.atan2(x)
    }
    fn tanf(x: f32) -> f32 {
        x.tan()
    }
    fn expf(x: f32) -> f32 {
        x.exp()
    }
    fn exp2f(x: f32) -> f32 {
        x.exp2()
    }
    fn pow(x: f64, y: f64) -> f64 {
        x.powf(y)
    }
    fn powf(x: f32, y: f32) -> f32 {
        x.powf(y)
    }
    fn fmodf(x: f32, y: f32) -> f32 {
        x % y
    }
    /// Sine; with `quarters` of a turn added (1: cosine).
    fn _FSin(x: f32, quarters: u32) -> f32 {
        match quarters & 3 {
            0 => x.sin(),
            1 => x.cos(),
            2 => -x.sin(),
            _ => -x.cos(),
        }
    }
    fn _Sin(x: f64, quarters: u32) -> f64 {
        match quarters & 3 {
            0 => x.sin(),
            1 => x.cos(),
            2 => -x.sin(),
            _ => -x.cos(),
        }
    }
    fn _FSinh(x: f32, times: f32) -> f32 {
        x.sinh() * times
    }
    /// Natural logarithm, or to the base of ten.
    fn _FLog(x: f32, ten: i32) -> f32 {
        if ten != 0 { x.log10() } else { x.ln() }
    }
    fn _Log(x: f64, ten: i32) -> f64 {
        if ten != 0 { x.log10() } else { x.ln() }
    }
    fn __isfinitef(x: f32) -> i32 {
        x.is_finite() as i32
    }
    /// Fraction from a half to one, and the power of two.
    fn frexpf(x: f32, power: *mut i32) -> f32 {
        let (f, p) = if x == 0.0 || !x.is_finite() {
            (x, 0)
        } else {
            // (Very small numbers are made larger first, so that they have a power of their own.)
            let (b, less) = if x.is_subnormal() { ((x * 2f32.powi(32)).to_bits(), 32) } else { (x.to_bits(), 0) };
            (f32::from_bits(b & 0x807F_FFFF | 0x3F00_0000), (b >> 23 & 0xFF) as i32 - 126 - less)
        };
        // SAFETY: the program's own place.
        unsafe { *power = p };
        f
    }
    fn ldexpf(x: f32, power: i32) -> f32 {
        (x as f64 * 2f64.powi(power.clamp(-400, 400))) as f32
    }
}
names! { acosf, asinf, atanf, atan2, atan2f, tanf, expf, exp2f, pow, powf, fmodf, _FSin, _Sin, _FSinh, _FLog, _Log, __isfinitef, frexpf, ldexpf }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fractions_and_powers_of_two() {
        for x in [1.0f32, -3.7, 0.1, 1e-40, f32::MAX, f32::MIN_POSITIVE, 0.0] {
            let mut p = 0;
            let f = frexpf(x, &mut p);
            assert!(x == 0.0 || (0.5..1.0).contains(&f.abs()), "{x} {f}");
            assert_eq!(ldexpf(f, p), x);
        }
        assert_eq!((ldexpf(1.0, 200), ldexpf(-1.0, -300)), (f32::INFINITY, -0.0));
        assert!((_FSin(0.5, 1) - 0.5f32.cos()).abs() < 1e-7 && (_FLog(100.0, 1) - 2.0).abs() < 1e-6);
    }
}
