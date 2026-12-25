// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 fxd0h <weimaraner@gmail.com>

//! Numbers for the tests, and a comparison by bits.
#![allow(dead_code)]

pub struct Random(pub u64);

/// How many kinds of numbers [`Random::value`] makes.
pub const KINDS: usize = 6;

const EDGES: [f32; 16] = [
    0.0,
    -0.0,
    1.0,
    -1.0,
    f32::MIN_POSITIVE,
    -f32::MIN_POSITIVE,
    1e-45,
    -1e-45,
    1e-17,
    f32::MAX,
    f32::MIN,
    f32::INFINITY,
    f32::NEG_INFINITY,
    f32::NAN,
    f32::EPSILON,
    16777217.0,
];

impl Random {
    pub fn bits(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 24) as u32
    }
    pub fn below(&mut self, end: usize) -> usize {
        self.bits() as usize % end
    }
    /// From -1 to 1.
    pub fn unit(&mut self) -> f32 {
        self.bits() as i32 as f32 / 2147483648.0
    }
    /// Kind 0: sound. 1: sound with rare edge values. 2: all sizes. 3: results below the normal range. 4: any 32 bits. 5: edge values only.
    pub fn value(&mut self, kind: usize) -> f32 {
        match kind {
            0 => self.unit(),
            1 if self.below(200) != 0 => self.unit(),
            2 => self.unit() * 2f32.powi(self.below(120) as i32 - 60),
            3 => self.unit() * 1e-38,
            4 => f32::from_bits(self.bits()),
            _ => EDGES[self.below(EDGES.len())],
        }
    }
    pub fn block<const N: usize>(&mut self, kind: usize, length: usize) -> Vec<[f32; N]> {
        (0..length).map(|_| std::array::from_fn(|_| self.value(kind))).collect()
    }
}

pub fn same(a: f32, b: f32) -> bool {
    a.to_bits() == b.to_bits() || a.is_nan() && b.is_nan()
}

#[track_caller]
pub fn assert_same<const N: usize>(what: &str, a: &[[f32; N]], b: &[[f32; N]]) {
    assert_eq!(a.len(), b.len());
    for (n, (a, b)) in a.iter().zip(b).enumerate() {
        for v in 0..N {
            assert!(same(a[v], b[v]), "{what}: sample {n} of voice {v} of {N}: {:e} and {:e}", a[v], b[v]);
        }
    }
}
