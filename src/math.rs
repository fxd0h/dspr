// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 fxd0h <weimaraner@gmail.com>

//! Sine, cosine and powers that give the same bits everywhere: only additions, multiplications and divisions of `f64`, each rounded as IEEE 754
//! says. The functions of the system may differ in the last bits from one system to another.
//!
//! All are Taylor series, cut where the next term is below the rounding of an `f64`.

use core::f64::consts::{FRAC_PI_2, LN_2, LOG2_10, LOG2_E, PI};

/// `1 + z/(a) (1 + z/(b) (1 + ...))` for the divisors of the series, last first.
fn series(z: f64, divisors: &[f64]) -> f64 {
    divisors.iter().fold(1.0, |sum, d| 1.0 + sum * z / d)
}

/// For x from 0 to pi.
pub fn sin(x: f64) -> f64 {
    let x = if x > FRAC_PI_2 { PI - x } else { x };
    // x^(2k+1) / (2k+1)!: each term is the one before it times -x^2 / (2k (2k+1)).
    x * series(-x * x, &[506.0, 420.0, 342.0, 272.0, 210.0, 156.0, 110.0, 72.0, 42.0, 20.0, 6.0])
}

/// For x from 0 to pi.
pub fn cos(x: f64) -> f64 {
    let (x, sign) = if x > FRAC_PI_2 { (PI - x, -1.0) } else { (x, 1.0) };
    sign * series(-x * x, &[552.0, 462.0, 380.0, 306.0, 240.0, 182.0, 132.0, 90.0, 56.0, 30.0, 12.0, 2.0])
}

/// 2^x. Below 2^-1000 and above 2^1000 the end is used.
pub fn exp2(x: f64) -> f64 {
    let x = x.clamp(-1000.0, 1000.0);
    let whole = (x + 0.5).floor();
    let z = (x - whole) * LN_2;
    let part = series(z, &[15.0, 14.0, 13.0, 12.0, 11.0, 10.0, 9.0, 8.0, 7.0, 6.0, 5.0, 4.0, 3.0, 2.0, 1.0]);
    part * f64::from_bits(((whole as i64 + 1023) as u64) << 52)
}

/// e^x.
pub fn exp(x: f64) -> f64 {
    exp2(x * LOG2_E)
}

/// 10^x.
pub fn exp10(x: f64) -> f64 {
    exp2(x * LOG2_10)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn close_to_the_functions_of_the_system() {
        for n in 0..=100_000 {
            let part = n as f64 / 100_000.0;
            let x = part * PI;
            assert!((sin(x) - x.sin()).abs() < 1e-15, "sin {x}");
            assert!((cos(x) - x.cos()).abs() < 1e-15, "cos {x}");
            let x = part * 400.0 - 200.0;
            assert!((exp2(x) / x.exp2() - 1.0).abs() < 1e-15, "2^{x}");
            assert!((exp(x) / x.exp() - 1.0).abs() < 1e-13, "e^{x}");
            assert!((exp10(x) / 10f64.powf(x) - 1.0).abs() < 1e-12, "10^{x}");
        }
        assert!(exp2(f64::NAN).is_nan() && exp2(1e300).is_finite() && exp2(-1e300) > 0.0);
    }
}
