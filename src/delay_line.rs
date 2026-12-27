// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 fxd0h <weimaraner@gmail.com>

//! Delay lines for the two heads, and how they are read while the delay moves.

use crate::kernel::Kernel;
use crate::lanes::{fused, transpose, Lanes, F4};

/// Samples that are done in one go.
pub const PART: usize = 64;
/// Samples of a slow move between two places for which weights are made.
pub const STEP: usize = 8;
/// A delay that moves by more than this for each sample gets weights of its own for each one.
pub const SLOW: f32 = 1.0 / 128.0;

/// The past of N voices, each in one row. When the room is used up, the part that is still needed moves to the beginning.
#[derive(Clone, Debug)]
pub struct Lines<const N: usize> {
    rows: Vec<f32>,
    length: usize,
    keep: usize,
    /// Where the next sample goes.
    at: usize,
}

impl<const N: usize> Lines<N> {
    /// For reading up to `reach` samples back.
    pub fn new(reach: usize) -> Self {
        // A step may have begun up to seven samples before the part.
        let keep = reach + STEP;
        let length = keep + 8 * PART + STEP;
        Lines { rows: vec![0.0; N * length], length, keep, at: keep }
    }

    /// Writes the next samples, at most [`PART`].
    #[inline(always)]
    pub fn put(&mut self, voices: &[[f32; N]]) {
        // Behind the newest sample the fast forms read up to seven places, without a use for them.
        if self.at + voices.len() + STEP > self.length {
            for row in self.rows.chunks_exact_mut(self.length) {
                row.copy_within(self.at - self.keep..self.at, 0);
            }
            self.at = self.keep;
        }
        let (fours, rest) = voices.as_chunks::<4>();
        for first in (0..N / 4 * 4).step_by(4) {
            let (a, rows) = self.rows[first * self.length..][..4 * self.length].split_at_mut(self.length);
            let (b, rows) = rows.split_at_mut(self.length);
            let (c, d) = rows.split_at_mut(self.length);
            let mut rows = [a, b, c, d].map(|row| row[self.at..][..voices.len()].as_chunks_mut::<4>().0.iter_mut());
            for four in fours {
                let mut columns = [F4::splat(0.0); 4];
                for k in 0..4 {
                    columns[k] = F4::load(&four[k][first..][..4]);
                }
                let columns = transpose(columns);
                for k in 0..4 {
                    if let Some(to) = rows[k].next() {
                        columns[k].store(to);
                    }
                }
            }
        }
        let done = if N >= 4 { 4 * fours.len() } else { 0 };
        for (v, row) in self.rows.chunks_exact_mut(self.length).enumerate() {
            for (to, frame) in row[self.at + done..].iter_mut().zip(if done > 0 { rest } else { voices }) {
                *to = frame[v];
            }
        }
    }

    /// One voice, and where in it the newest part begins.
    #[inline(always)]
    pub fn row(&self, v: usize) -> (&[f32], usize) {
        (&self.rows[v * self.length..][..self.length], self.at)
    }

    #[inline(always)]
    pub fn go_on(&mut self, count: usize) {
        self.at += count;
    }

    pub fn clear(&mut self) {
        self.rows.fill(0.0);
        self.at = self.keep;
    }
}

/// The whole samples of a delay, and the eight weights for the rest, newest sample first. The steps of a move are rounded, so the range is kept here once more.
#[inline(always)]
pub fn weights(kernel: &Kernel, longest: usize, delay: f32, fused: impl Fn(f32, f32, f32) -> f32) -> (usize, [f32; 8]) {
    let delay = if delay > 0.0 { delay } else { 0.0 };
    let whole = delay as usize;
    let (whole, part) = if whole >= longest { (longest, 0.0) } else { (whole, delay - whole as f32) };
    let (rows, t) = kernel.at((part * 4_294_967_296.0) as u32);
    let mut w = [0.0; 8];
    for k in 0..8 {
        w[k] = fused(rows[1].0[k] - rows[0].0[k], t, rows[0].0[k]);
    }
    (whole, w)
}

/// `T` weights, newest sample first, and how many samples lie before the first one.
type Reading<const T: usize> = (usize, [f32; T]);

/// One output, for the plain forms.
pub fn read<const T: usize>(row: &[f32], n: usize, (whole, w): Reading<T>) -> f32 {
    (0..T).rev().fold(0.0, |sum, k| fused(w[k], row[n - whole - k], sum))
}

/// Eight outputs from `n` on.
#[inline(always)]
fn read_eight<const T: usize>(row: &[f32], n: usize, (whole, w): &Reading<T>) -> [F4; 2] {
    let x = &row[n - whole - (T - 1)..][..T + 7];
    let mut sum = <[F4; 2]>::splat(0.0);
    for k in 0..T {
        sum = <[F4; 2]>::splat(w[T - 1 - k]).fused(<[F4; 2]>::load(&x[k..][..8]), sum);
    }
    sum
}

/// All outputs of a voice that stands still, from place `n` of the row on.
#[inline(always)]
pub fn read_still<const T: usize>(row: &[f32], n: usize, reading: Reading<T>, out: &mut [f32]) {
    let (eights, rest) = out.as_chunks_mut::<8>();
    let done = 8 * eights.len();
    for (k, eight) in eights.iter_mut().enumerate() {
        read_eight(row, n + 8 * k, &reading).store(eight);
    }
    if !rest.is_empty() {
        let mut eight = [0.0; 8];
        read_eight(row, n + done, &reading).store(&mut eight);
        rest.copy_from_slice(&eight[..rest.len()]);
    }
}

/// One output of a moving voice for the plain forms: sample `now` of its move, counted from 1. `at` gives the reading for a sample of the move.
pub fn read_moving_plain<const T: usize>(row: &[f32], n: usize, now: u32, slow: bool, at: impl Fn(f32) -> Reading<T>) -> f32 {
    if !slow {
        return read(row, n, at(now as f32));
    }
    let first = (u64::from(now) - 1) / STEP as u64 * STEP as u64;
    let old = read(row, n, at(first as f32));
    let new = read(row, n, at((first + STEP as u64) as f32));
    fused((u64::from(now) - first) as f32 / STEP as f32, new - old, old)
}

/// All outputs of a moving voice; `done` samples of its move are behind it.
#[inline(always)]
pub fn read_moving<const T: usize>(row: &[f32], n: usize, done: u32, slow: bool, at: impl Fn(f32) -> Reading<T>, out: &mut [f32]) {
    if !slow {
        for (k, y) in out.iter_mut().enumerate() {
            let (whole, w) = at((done + k as u32 + 1) as f32);
            let x = &row[n + k - whole - (T - 1)..][..T];
            let mut sum = 0.0;
            for k in 0..T {
                sum = w[T - 1 - k].mul_add(x[k], sum);
            }
            *y = sum;
        }
        return;
    }
    const PARTS: [f32; STEP] = [0.125, 0.25, 0.375, 0.5, 0.625, 0.75, 0.875, 1.0];
    let parts = <[F4; 2]>::load(&PARTS);
    let mut step = u64::from(done) / STEP as u64 * STEP as u64;
    let mut old = at(step as f32);
    // The place in the output where this step begins; the first one may have begun earlier.
    let mut skip = (u64::from(done) - step) as usize;
    let mut k = 0;
    while k < out.len() {
        step += STEP as u64;
        let new = at(step as f32);
        let (a, b) = (read_eight(row, n + k - skip, &old), read_eight(row, n + k - skip, &new));
        let y = parts.fused(b.sub(a), a);
        if skip == 0 && out.len() - k >= STEP {
            y.store(&mut out[k..][..STEP]);
            k += STEP;
        } else {
            let mut eight = [0.0; STEP];
            y.store(&mut eight);
            let count = (STEP - skip).min(out.len() - k);
            out[k..][..count].copy_from_slice(&eight[skip..][..count]);
            k += count;
            skip = 0;
        }
        old = new;
    }
}
