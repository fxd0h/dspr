// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 fxd0h <weimaraner@gmail.com>

//! Settings for the [`Biquad`](crate::Biquad) and the [`OnePole`](crate::OnePole) from frequencies, widths and gains.
//!
//! The formulas are those of Robert Bristow-Johnson's "Cookbook formulae for audio EQ biquad filter coefficients". They are computed with
//! `f64` and rounded to `f32` at the end.
//!
//! `rate` is the number of samples in a second and `freq` a frequency in the same unit, limited to the range from
//! 0.0001 of the rate (4.8 Hz at 48,000) to 0.4999 of it. `q` sets how narrow the filter is, from 0.001 to 1000; [`FLAT`] gives a low-pass or high-pass filter without a peak.
//! `gain` is in decibels, from -200 to 200. Whatever
//! the settings, the filter is stable: without input its output dies away.
//!
//! The coefficients are `f32`, and that limits low frequencies. At a rate of 48,000 a low-pass filter at 20 Hz can miss its gain by
//! about 0.1 dB, and at 5 Hz by about 2 dB.
//!
//! ```
//! use dspr::design;
//!
//! let filter = design::low_pass(48000.0, 1000.0, design::FLAT);
//! let decibels = |freq| 20.0 * filter.response(48000.0, freq).log10();
//! assert!(decibels(100.0).abs() < 0.01);
//! assert!((decibels(1000.0) + 3.01).abs() < 0.01);
//! assert!(decibels(10000.0) < -40.0);
//! ```

use crate::math::{cos, exp, exp10, sin};
use core::f64::consts::{FRAC_1_SQRT_2, PI};

/// The largest `q` that gives a low-pass or high-pass filter no peak, 0.7071 (a Butterworth filter).
pub const FLAT: f64 = FRAC_1_SQRT_2;

/// The five numbers of a second-order filter: `y[n] = b0 x[n] + b1 x[n-1] + b2 x[n-2] - a1 y[n-1] - a2 y[n-2]`.
#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(C)]
pub struct Coefficients {
    /// Part of the input.
    pub b0: f32,
    /// Part of the input before.
    pub b1: f32,
    /// Part of the second input before.
    pub b2: f32,
    /// Part of the output before, taken away.
    pub a1: f32,
    /// Part of the second output before, taken away.
    pub a2: f32,
}

impl Coefficients {
    /// Changes nothing.
    pub const THROUGH: Coefficients = Coefficients { b0: 1.0, b1: 0.0, b2: 0.0, a1: 0.0, a2: 0.0 };

    /// How much louder the filter makes a steady tone: 1 is no change, 0.5 is half.
    pub fn response(&self, rate: f64, freq: f64) -> f64 {
        let w = angle(rate, freq);
        let (c1, s1) = (cos(w), sin(w));
        let (c2, s2) = (c1 * c1 - s1 * s1, 2.0 * s1 * c1);
        let [b0, b1, b2, a1, a2] = [self.b0, self.b1, self.b2, self.a1, self.a2].map(f64::from);
        let length = |re: f64, im: f64| (re * re + im * im).sqrt();
        length(b0 + b1 * c1 + b2 * c2, b1 * s1 + b2 * s2) / length(1.0 + a1 * c1 + a2 * c2, a1 * s1 + a2 * s2)
    }
}

/// Radians in a sample.
fn angle(rate: f64, freq: f64) -> f64 {
    2.0 * PI * limited(freq / rate, 1e-6, 0.4999)
}

/// Written so that a NaN gives the lower end.
pub(crate) fn limited(v: f64, low: f64, high: f64) -> f64 {
    let v = if v > low { v } else { low };
    if v < high {
        v
    } else {
        high
    }
}

struct Terms {
    cos: f64,
    /// `1 - cos`, without the loss of digits at low frequencies.
    rise: f64,
    alpha: f64,
}

fn terms(rate: f64, freq: f64, q: f64) -> Terms {
    let w = 2.0 * PI * limited(freq / rate, 1e-4, 0.4999);
    let half = sin(w / 2.0);
    let q = limited(q, 0.001, 1000.0);
    Terms { cos: cos(w), rise: 2.0 * half * half, alpha: sin(w) / (2.0 * q) }
}

fn scaled(b: [f64; 3], a: [f64; 3]) -> Coefficients {
    let of = |v: f64| (v / a[0]) as f32;
    // Stable means a2 < 1 and |a1| < 1 + a2. The rounding to f32 can break that for very narrow filters.
    let a2 = of(a[2]).min(1f32.next_down());
    let most = ((1.0 + f64::from(a2)) as f32).next_down();
    Coefficients { b0: of(b[0]), b1: of(b[1]), b2: of(b[2]), a1: of(a[1]).clamp(-most, most), a2 }
}

/// Keeps what is below `freq`; above it the level falls by 12 dB for each doubling of the frequency.
pub fn low_pass(rate: f64, freq: f64, q: f64) -> Coefficients {
    let Terms { cos, rise, alpha } = terms(rate, freq, q);
    scaled([rise / 2.0, rise, rise / 2.0], [1.0 + alpha, -2.0 * cos, 1.0 - alpha])
}

/// Keeps what is above `freq`.
pub fn high_pass(rate: f64, freq: f64, q: f64) -> Coefficients {
    let Terms { cos, alpha, .. } = terms(rate, freq, q);
    let side = (1.0 + cos) / 2.0;
    scaled([side, -2.0 * side, side], [1.0 + alpha, -2.0 * cos, 1.0 - alpha])
}

/// Keeps what is near `freq`, at its own level there.
pub fn band_pass(rate: f64, freq: f64, q: f64) -> Coefficients {
    let Terms { cos, alpha, .. } = terms(rate, freq, q);
    scaled([alpha, 0.0, -alpha], [1.0 + alpha, -2.0 * cos, 1.0 - alpha])
}

/// Takes `freq` out.
pub fn notch(rate: f64, freq: f64, q: f64) -> Coefficients {
    let Terms { cos, alpha, .. } = terms(rate, freq, q);
    scaled([1.0, -2.0 * cos, 1.0], [1.0 + alpha, -2.0 * cos, 1.0 - alpha])
}

/// Keeps all levels and turns the phase, by half a turn at `freq`.
pub fn all_pass(rate: f64, freq: f64, q: f64) -> Coefficients {
    let Terms { cos, alpha, .. } = terms(rate, freq, q);
    scaled([1.0 - alpha, -2.0 * cos, 1.0 + alpha], [1.0 + alpha, -2.0 * cos, 1.0 - alpha])
}

/// The square root of the gain, so that the cookbook's formulas can use it on both sides of the fraction.
fn amplitude(gain: f64) -> f64 {
    exp10(limited(gain, -200.0, 200.0) / 40.0)
}

/// Raises or lowers what is near `freq` by `gain`.
pub fn peak(rate: f64, freq: f64, q: f64, gain: f64) -> Coefficients {
    let Terms { cos, alpha, .. } = terms(rate, freq, q);
    let a = amplitude(gain);
    scaled([1.0 + alpha * a, -2.0 * cos, 1.0 - alpha * a], [1.0 + alpha / a, -2.0 * cos, 1.0 - alpha / a])
}

/// Raises or lowers what is below `freq` by `gain`. At `freq` it is half of that, in decibels.
pub fn low_shelf(rate: f64, freq: f64, q: f64, gain: f64) -> Coefficients {
    shelf(terms(rate, freq, q), gain, 1.0)
}

/// Raises or lowers what is above `freq` by `gain`. At `freq` it is half of that, in decibels.
pub fn high_shelf(rate: f64, freq: f64, q: f64, gain: f64) -> Coefficients {
    shelf(terms(rate, freq, q), gain, -1.0)
}

/// `side` is 1 for the low shelf and -1 for the high one; the cookbook's two sets of formulas differ in the signs of these terms only.
fn shelf(Terms { cos, alpha, .. }: Terms, gain: f64, side: f64) -> Coefficients {
    let a = amplitude(gain);
    let (up, down, root) = (a + 1.0, a - 1.0, 2.0 * a.sqrt() * alpha);
    scaled(
        [a * (up - side * down * cos + root), side * 2.0 * a * (down - side * up * cos), a * (up - side * down * cos - root)],
        [up + side * down * cos + root, side * -2.0 * (down + side * up * cos), up + side * down * cos - root],
    )
}

/// Settings of the state-variable filter [`Svf`](crate::Svf), after Andrew Simper, "Solving the continuous SVF equations using trapezoidal
/// integration and equivalent currents" (Cytomic, 2013). The levels are those of the biquad with the same name; the
/// numbers keep their precision at low frequencies too.
#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(C)]
pub struct SvfCoefficients {
    /// Tangent of half the angle that the frequency goes through in a sample.
    pub g: f32,
    /// 1 / q.
    pub k: f32,
    /// Parts of the input, of the band and of the low output that make the result.
    pub mix: [f32; 3],
}

impl SvfCoefficients {
    fn new(rate: f64, freq: f64, bend: f64, k: f64, mix: [f64; 3]) -> SvfCoefficients {
        let w = PI * limited(freq / rate, 1e-6, 0.4999);
        SvfCoefficients { g: (sin(w) / cos(w) * bend) as f32, k: k as f32, mix: mix.map(|m| m as f32) }
    }

    /// Keeps what is below `freq`.
    pub fn low_pass(rate: f64, freq: f64, q: f64) -> SvfCoefficients {
        SvfCoefficients::new(rate, freq, 1.0, 1.0 / limited(q, 0.001, 1000.0), [0.0, 0.0, 1.0])
    }
    /// Keeps what is above `freq`.
    pub fn high_pass(rate: f64, freq: f64, q: f64) -> SvfCoefficients {
        let k = 1.0 / limited(q, 0.001, 1000.0);
        SvfCoefficients::new(rate, freq, 1.0, k, [1.0, -k, -1.0])
    }
    /// Keeps what is near `freq`, at its own level there.
    pub fn band_pass(rate: f64, freq: f64, q: f64) -> SvfCoefficients {
        let k = 1.0 / limited(q, 0.001, 1000.0);
        SvfCoefficients::new(rate, freq, 1.0, k, [0.0, k, 0.0])
    }
    /// Takes `freq` out.
    pub fn notch(rate: f64, freq: f64, q: f64) -> SvfCoefficients {
        let k = 1.0 / limited(q, 0.001, 1000.0);
        SvfCoefficients::new(rate, freq, 1.0, k, [1.0, -k, 0.0])
    }
    /// Raises or lowers what is near `freq` by `gain`.
    pub fn peak(rate: f64, freq: f64, q: f64, gain: f64) -> SvfCoefficients {
        let a = amplitude(gain);
        let k = 1.0 / (limited(q, 0.001, 1000.0) * a);
        SvfCoefficients::new(rate, freq, 1.0, k, [1.0, k * (a * a - 1.0), 0.0])
    }
    /// Raises or lowers what is below `freq` by `gain`.
    pub fn low_shelf(rate: f64, freq: f64, q: f64, gain: f64) -> SvfCoefficients {
        let a = amplitude(gain);
        let k = 1.0 / limited(q, 0.001, 1000.0);
        SvfCoefficients::new(rate, freq, 1.0 / a.sqrt(), k, [1.0, k * (a - 1.0), a * a - 1.0])
    }
    /// Raises or lowers what is above `freq` by `gain`.
    pub fn high_shelf(rate: f64, freq: f64, q: f64, gain: f64) -> SvfCoefficients {
        let a = amplitude(gain);
        let k = 1.0 / limited(q, 0.001, 1000.0);
        SvfCoefficients::new(rate, freq, a.sqrt(), k, [a * a, k * (1.0 - a) * a, 1.0 - a * a])
    }
}

/// The two numbers of a one-pole filter: `y[n] = a x[n] - b y[n-1]`.
#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(C)]
pub struct OnePoleCoefficients {
    /// Part of the input.
    pub a: f32,
    /// Part of the output before, taken away.
    pub b: f32,
}

/// Low-pass with one pole: above `freq` the level falls by 6 dB for each doubling, near half the rate by less. The pole lies at
/// `e^(-2 pi freq / rate)`.
pub fn one_pole_low_pass(rate: f64, freq: f64) -> OnePoleCoefficients {
    let pole = exp(-angle(rate, freq)) as f32;
    OnePoleCoefficients { a: 1.0 - pole, b: -pole }
}
