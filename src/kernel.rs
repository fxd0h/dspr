// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 fxd0h <weimaraner@gmail.com>

//! The table for reading a sound between its samples: a sine cardinal under a Kaiser window, as rows of weights for places from one sample to the next.

use crate::math::{bessel, sin};
use core::f64::consts::PI;

/// Eight weights, so placed that no cache line cuts them.
#[derive(Clone, Copy, Debug)]
#[repr(C, align(32))]
pub struct Weights(pub [f32; 8]);

/// `(1 << steps) + 1` rows of `taps` weights, a multiple of 8. Weight k of row r belongs to the sample `k - (taps / 2 - 1)` when the place is `r / 2^steps`.
#[derive(Debug)]
pub struct Kernel {
    /// Eights in a row.
    eights: usize,
    steps: u32,
    rows: Vec<Weights>,
}

impl Kernel {
    /// `half` is the frequency where half of the level is left, as a part of half the sample rate, and `beta` the shape of the window.
    pub fn new(taps: usize, steps: u32, half: f64, beta: f64) -> Self {
        let count = (1 << steps) + 1;
        let mut rows = Vec::with_capacity(taps / 8 * count);
        let mut row = vec![0.0; taps];
        for r in 0..count {
            let place = r as f64 / f64::from(1u32 << steps);
            for (k, w) in row.iter_mut().enumerate() {
                let x = k as f64 - (taps / 2 - 1) as f64 - place;
                let edge = 2.0 * x / taps as f64;
                *w = cardinal(half * x) * bessel(beta * (1.0 - edge * edge).max(0.0).sqrt());
            }
            // A steady sound must come out at its level from every row.
            let sum: f64 = row.iter().sum();
            rows.extend(row.as_chunks::<8>().0.iter().map(|eight| Weights(eight.map(|w| (w / sum) as f32))));
        }
        Kernel { eights: taps / 8, steps, rows }
    }

    /// The two rows around a place in 1 / 2^32 of a sample, one after the other, and how far it is from the first to the second.
    #[inline(always)]
    pub fn at(&self, place: u32) -> (&[Weights], f32) {
        let row = (place >> (32 - self.steps)) as usize;
        (&self.rows[row * self.eights..][..2 * self.eights], crate::resampler::part(place << self.steps))
    }
}

/// The kernel for one place, not as a table: `reach` samples to each side, and `half` as in [`Kernel::new`].
pub fn windowed(x: f64, reach: f64, half: f64) -> f64 {
    let edge = x / reach;
    if edge * edge < 1.0 {
        cardinal(half * x) * bessel(4.0 * (1.0 - edge * edge).sqrt()) / bessel(4.0)
    } else {
        0.0
    }
}

/// sin(pi x) / (pi x).
fn cardinal(x: f64) -> f64 {
    let x = x.abs();
    let part = x % 2.0;
    let sine = if part > 1.0 { -sin(PI * (part - 1.0)) } else { sin(PI * part) };
    if x == 0.0 {
        1.0
    } else {
        sine / (PI * x)
    }
}
