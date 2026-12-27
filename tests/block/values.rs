// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 fxd0h <weimaraner@gmail.com>

//! Inputs for the functions, and a tally of what was compared.

use crate::common::Random;
use dspr::block::{biquad, curve::Curve};
use std::array::from_fn;

pub const KINDS: usize = 6;

const EDGES: [u32; 20] = [
    0,
    0x8000_0000,
    1,
    0x8000_0001,
    0x007F_FFFF,
    0x807F_FFFF,
    0x0080_0000,
    0x8080_0000,
    0x3F80_0000,
    0xBF80_0000,
    0x7F7F_FFFF,
    0xFF7F_FFFF,
    0x7F80_0000,
    0xFF80_0000,
    0x3400_0000,
    0x4B80_0001,
    0x3F7F_FFFF,
    0x3F80_0001,
    0x0100_0000,
    0x7FC0_1234,
];

pub fn edge(r: &mut Random) -> f32 {
    f32::from_bits(EDGES[r.below(EDGES.len())])
}

/// Kind 0: sound. 1: sound with some edge values. 2: any 32 bits. 3: edge values only. 4: so small that products lie near the end of the normal
/// range. 5: any finite number.
pub fn value(r: &mut Random, kind: usize) -> f32 {
    match kind {
        1 if r.below(16) == 0 => edge(r),
        0 | 1 => r.unit(),
        2 => f32::from_bits(r.bits()),
        3 => edge(r),
        4 => r.unit() * f32::from_bits((40 + r.below(30) as u32) << 23),
        _ => loop {
            let v = f32::from_bits(r.bits());
            if v.is_finite() {
                return v;
            }
        },
    }
}

pub fn values<const N: usize>(r: &mut Random, kind: usize) -> [f32; N] {
    from_fn(|_| value(r, kind))
}

/// Often like a setting for sound, else of the kind.
pub fn setting(r: &mut Random, kind: usize, size: f32) -> f32 {
    if kind == 0 || r.below(3) == 0 {
        r.unit() * size
    } else {
        value(r, kind)
    }
}

pub fn coefficients(r: &mut Random, kind: usize) -> biquad::Coefficients {
    let [b0, b1, b2] = from_fn(|_| setting(r, kind, 1.0));
    biquad::Coefficients { b0, b1, b2, a1: setting(r, kind, 1.2), a2: setting(r, kind, 0.7) }
}

/// A tap position: mostly 0 to 9 with a fraction, sometimes anything.
pub fn tap(r: &mut Random) -> f32 {
    match r.below(8) {
        0 => value(r, 2),
        1 => edge(r),
        2 => r.below(9) as f32,
        3 => 2147483648.0 * (1.0 + r.unit()),
        _ => r.unit() * 9.0,
    }
}

/// Points, control points and an abscissa.
pub struct Drawn(pub Vec<[f32; 2]>, pub Vec<[f32; 2]>, pub f32);

impl Drawn {
    pub fn curve(&self) -> Curve<'_> {
        Curve::new(&self.0, &self.1).unwrap()
    }
}

pub fn drawn(r: &mut Random, kind: usize) -> Drawn {
    let count = [3, 3, 3, 1, 2, 4, 5, 9][r.below(8)];
    let mut points: Vec<[f32; 2]> = (0..count).map(|_| values(r, kind)).collect();
    match r.below(4) {
        // As they should be: sorted.
        0 | 1 => points.sort_by(|a, b| a[0].total_cmp(&b[0])),
        // Few different x, so that neighbours are often equal, and not sorted.
        2 => points.iter_mut().for_each(|p| p[0] = r.below(4) as f32),
        _ => {}
    }
    let controls = (1..count)
        .map(|j| {
            let (a, b) = (points[j - 1][0], points[j][0]);
            [if r.below(4) == 0 { value(r, kind) } else { a + (b - a) * r.unit().abs() }, value(r, kind)]
        })
        .collect();
    let x = match r.below(5) {
        0 => points[r.below(count)][0],
        1 => f32::from_bits(points[r.below(count)][0].to_bits() ^ 1),
        2 => value(r, kind),
        _ => points[0][0] + (points[count - 1][0] - points[0][0]) * r.unit().abs(),
    };
    Drawn(points, controls, x)
}

/// Counts what was equal: the same bits, or not a number in both.
#[derive(Default)]
pub struct Tally {
    numbers: u64,
    nan: u64,
    nan_bits_differ: u64,
}

impl Tally {
    #[track_caller]
    pub fn compare(&mut self, what: &str, a: &[f32], b: &[f32]) {
        assert_eq!(a.len(), b.len());
        for (n, (a, b)) in a.iter().zip(b).enumerate() {
            assert!(crate::common::same(*a, *b), "{what}, value {n}: {a:e} ({:#010x}) and {b:e} ({:#010x})", a.to_bits(), b.to_bits());
            if a.is_nan() {
                self.nan += 1;
                self.nan_bits_differ += (a.to_bits() != b.to_bits()) as u64;
            } else {
                self.numbers += 1;
            }
        }
    }

    pub fn print(&self, what: &str) {
        println!("{what}: {} numbers with the same bits; {} times NaN in both, {} of them with other bits", self.numbers, self.nan, self.nan_bits_differ);
        assert!(self.numbers > 0);
    }
}
