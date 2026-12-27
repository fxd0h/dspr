// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 fxd0h <weimaraner@gmail.com>

//! Delay lines for the two heads: every sample is written twice, one length apart, so that every piece up to that length lies in one row.

use crate::kernel::Kernel;

#[derive(Clone, Debug)]
pub struct Doubled<const N: usize> {
    rings: Vec<f32>,
    length: usize,
    at: usize,
}

impl<const N: usize> Doubled<N> {
    /// Room for `room` samples of each voice, those of the part under way with them.
    pub fn new(room: usize) -> Self {
        // The fast form reads up to three samples behind the newest.
        let length = (room + 4).next_power_of_two();
        Doubled { rings: vec![0.0; 2 * N * length], length, at: 0 }
    }

    /// Writes sample `n` of this part.
    #[inline(always)]
    pub fn put(&mut self, v: usize, n: usize, x: f32) {
        let at = (self.at + n) & (self.length - 1);
        let ring = &mut self.rings[2 * v * self.length..][..2 * self.length];
        ring[at] = x;
        ring[at + self.length] = x;
    }

    #[inline(always)]
    fn from(&self, v: usize, first: usize) -> &[f32] {
        &self.rings[2 * v * self.length..][..2 * self.length][first & (self.length - 1)..]
    }

    /// The `T` samples that end `whole` samples before sample `n` of this part, oldest first.
    #[inline(always)]
    pub fn last<const T: usize>(&self, v: usize, n: usize, whole: usize) -> &[f32] {
        &self.from(v, (self.at + n).wrapping_sub(whole + T - 1))[..T]
    }

    /// The same for all `count` samples of this part, and three more places.
    #[inline(always)]
    pub fn row<const T: usize>(&self, v: usize, count: usize, whole: usize) -> &[f32] {
        &self.from(v, self.at.wrapping_sub(whole + T - 1))[..count + T + 2]
    }

    #[inline(always)]
    pub fn go_on(&mut self, count: usize) {
        self.at = (self.at + count) & (self.length - 1);
    }

    pub fn clear(&mut self) {
        self.rings.fill(0.0);
        self.at = 0;
    }
}

/// The whole samples of a delay, and the eight weights for the rest, newest sample first. The steps of a move are rounded, so the range is kept here once more.
#[inline(always)]
pub fn weights(kernel: &Kernel, longest: usize, delay: f32, fused: impl Fn(f32, f32, f32) -> f32) -> (usize, [f32; 8]) {
    let delay = if delay > 0.0 { delay } else { 0.0 };
    let whole = delay as usize;
    let (whole, part) = if whole >= longest { (longest, 0.0) } else { (whole, delay - whole as f32) };
    let (rows, t) = kernel.at((part * 4_294_967_296.0) as u32);
    let (low, high) = (&rows[..8], &rows[8..16]);
    (whole, core::array::from_fn(|k| fused(high[k] - low[k], t, low[k])))
}
