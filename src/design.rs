// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 fxd0h <weimaraner@gmail.com>

//! Coefficients for common filters, by the formulas of Robert Bristow-Johnson's "Cookbook formulae for audio EQ biquad filter coefficients".
//! `frequency` and `rate` in Hz, `frequency` above 0 and below half the rate; `q` above 0 (0.7071 gives a flat pass band).

use crate::biquad::Coefficients;

fn parts(frequency: f64, rate: f64, q: f64) -> (f64, f64) {
    let w = 2.0 * std::f64::consts::PI * frequency / rate;
    (w.cos(), w.sin() / (2.0 * q))
}
fn divide(b0: f64, b1: f64, b2: f64, a0: f64, a1: f64, a2: f64) -> Coefficients {
    Coefficients { b0: (b0 / a0) as f32, b1: (b1 / a0) as f32, b2: (b2 / a0) as f32, a1: (a1 / a0) as f32, a2: (a2 / a0) as f32 }
}

/// Lets low frequencies pass.
pub fn low_pass(frequency: f64, rate: f64, q: f64) -> Coefficients {
    let (c, a) = parts(frequency, rate, q);
    divide((1.0 - c) / 2.0, 1.0 - c, (1.0 - c) / 2.0, 1.0 + a, -2.0 * c, 1.0 - a)
}
/// Lets high frequencies pass.
pub fn high_pass(frequency: f64, rate: f64, q: f64) -> Coefficients {
    let (c, a) = parts(frequency, rate, q);
    divide((1.0 + c) / 2.0, -1.0 - c, (1.0 + c) / 2.0, 1.0 + a, -2.0 * c, 1.0 - a)
}
/// Raises or lowers a band around `frequency` by `gain_db`.
pub fn peak(frequency: f64, rate: f64, q: f64, gain_db: f64) -> Coefficients {
    let (c, a) = parts(frequency, rate, q);
    let g = 10f64.powf(gain_db / 40.0);
    divide(1.0 + a * g, -2.0 * c, 1.0 - a * g, 1.0 + a / g, -2.0 * c, 1.0 - a / g)
}
