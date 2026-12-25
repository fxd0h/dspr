// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 fxd0h <weimaraner@gmail.com>

//! Biquad: the second-order filter behind most equalizer bands and simple low- and high-pass filters.
//! "Direct form I" means that it remembers the last two inputs and the last two outputs:
//!
//! ```text
//! y[n] = b0 x[n] + b1 x[n-1] + b2 x[n-2] - a1 y[n-1] - a2 y[n-2]
//! ```
//!
//! Each output needs the one before it, which leaves nothing to do in parallel. So the formula is
//! put into itself until four outputs depend only on four new inputs and on the history from before
//! the group (block look-ahead). Every output is then a weighted sum of the same eight terms, and
//! the weights are computed once per block. The rounded result is not that of the simple formula.

use super::{ops::*, Block, BLOCK};
use core::arch::aarch64::*;

#[derive(Clone, Copy, Debug)]
pub struct Coefficients {
    pub b0: f32,
    pub b1: f32,
    pub b2: f32,
    pub a1: f32,
    pub a2: f32,
}

/// `[y[-1], y[-2], x[-1], x[-2]]`
pub type State = [f32; 4];

/// The formulas, one line at a time.
pub fn plain(buffer: &mut Block, c: &Coefficients, state: &mut State) {
    let Coefficients { b0, b1, b2, a1, a2 } = *c;
    let (m1, m2) = (neg(a1), neg(a2));

    // Weight tables. Term order: x[n+3] x[n+2] x[n+1] x[n] x[n-1] x[n-2] y[n-1] y[n-2].
    let s1 = [0.0, 0.0, b0, b1, b2, 0.0, m2, 0.0];
    let s2 = [0.0, b0, b1, b2, 0.0, 0.0, 0.0, 0.0];
    let s3 = [b0, b1, b2, 0.0, 0.0, 0.0, 0.0, 0.0];
    let k0 = [0.0, 0.0, 0.0, b0, b1, b2, m1, m2];
    let mut k = [k0; 4];
    for e in 0..8 {
        k[1][e] = fused(k[0][e], m1, s1[e]);
        k[2][e] = fused(k[0][e], m2, fused(k[1][e], m1, s2[e]));
        k[3][e] = fused(k[1][e], m2, fused(k[2][e], m1, s3[e]));
    }

    let [mut y1, mut y2, mut x1, mut x2] = *state;
    for group in buffer.chunks_exact_mut(4) {
        let x = [group[0], group[1], group[2], group[3]];
        for (out, k) in group.iter_mut().zip(&k) {
            let l = mul(x1, k[4]);
            let l = fused(k[6], y1, l);
            let l = fused(x[3], k[0], l);
            let l = fused(k[2], x[1], l);
            let h = mul(x2, k[5]);
            let h = fused(k[7], y2, h);
            let h = fused(x[2], k[1], h);
            let h = fused(k[3], x[0], h);
            *out = add(h, l);
        }
        (y1, y2, x1, x2) = (group[3], group[2], x[3], x[2]);
    }
    *state = [y1, y2, x1, x2];
}

/// The weight table as columns, and the history. Lane 3 is the newest value and lane 2 the one before
/// it: the same place as in a finished group of four.
struct Running {
    /// By term: x[n+3] x[n+2] x[n+1] x[n] x[n-1] x[n-2] y[n-1] y[n-2]; lane k belongs to output n+k.
    k: [float32x4_t; 8],
    x: float32x4_t,
    y: float32x4_t,
}

impl Running {
    #[inline(always)]
    fn new(c: &Coefficients, state: &State) -> Running {
        let Coefficients { b0, b1, b2, a1, a2 } = *c;
        let m = vector([neg(a1), neg(a2), 0.0, 0.0]);
        let m2 = neg(a2);
        // One half of the table: K_0 and the shifted rows S1, S2, S3 of these four terms.
        let half = |k0: float32x4_t, s1: [f32; 4], s2: [f32; 4], s3: [f32; 4]| {
            let k1 = fused4_lane0(k0, m, vector(s1));
            let k2 = fused4_lane1(k0, m, fused4_lane0(k1, m, vector(s2)));
            let k3 = fused4_lane1(k1, m, fused4_lane0(k2, m, vector(s3)));
            transpose([k0, k1, k2, k3])
        };
        let [k0, k1, k2, k3] =
            half(vector([0.0, 0.0, 0.0, b0]), [0.0, 0.0, b0, b1], [0.0, b0, b1, b2], [b0, b1, b2, 0.0]);
        let [k4, k5, k6, k7] =
            half(vector([b1, b2, neg(a1), m2]), [b2, 0.0, m2, 0.0], [0.0; 4], [0.0; 4]);
        Running {
            k: [k0, k1, k2, k3, k4, k5, k6, k7],
            x: vector([0.0, 0.0, state[3], state[2]]),
            y: vector([0.0, 0.0, state[1], state[0]]),
        }
    }

    /// Four outputs from four inputs. Only the old y is on the path from group to group; it goes
    /// into the multiply as a lane, which is shorter than a copy to all lanes first.
    #[inline(always)]
    fn step(&mut self, x: float32x4_t) -> float32x4_t {
        let k = &self.k;
        // SAFETY: lane moves.
        unsafe {
            let l = mul4(vdupq_laneq_f32::<3>(self.x), k[4]);
            let h = mul4(vdupq_laneq_f32::<2>(self.x), k[5]);
            let l = fused4_lane3(k[6], self.y, l);
            let h = fused4_lane2(k[7], self.y, h);
            let l = fused4(vdupq_laneq_f32::<3>(x), k[0], l);
            let h = fused4(vdupq_laneq_f32::<2>(x), k[1], h);
            let l = fused4(k[2], vdupq_laneq_f32::<1>(x), l);
            let h = fused4(k[3], vdupq_laneq_f32::<0>(x), h);
            self.y = add4(h, l);
        }
        self.x = x;
        self.y
    }

    #[inline(always)]
    fn state(&self) -> State {
        // SAFETY: lane moves.
        unsafe {
            [
                vgetq_lane_f32::<3>(self.y),
                vgetq_lane_f32::<2>(self.y),
                vgetq_lane_f32::<3>(self.x),
                vgetq_lane_f32::<2>(self.x),
            ]
        }
    }
}

/// Four outputs per step.
///
/// Measured on an M5: the shortest possible path through a group (three fused steps and a sum, and
/// both history values meet in that sum) takes 13.2 cycles, this function 14.7. A form that computes
/// the two history values a second time as single values takes 14.5, with two and a half times the
/// instructions; it is not worth the energy.
pub fn fast(buffer: &mut Block, c: &Coefficients, state: &mut State) {
    let mut r = Running::new(c, state);
    for groups in buffer.chunks_exact_mut(16) {
        for i in [0, 4, 8, 12] {
            // SAFETY: four floats at i, inside the 16.
            unsafe {
                let at = groups.as_mut_ptr().add(i);
                vst1q_f32(at, r.step(vld1q_f32(at)));
            }
        }
    }
    *state = r.state();
}

/// N independent channels, each with its own buffer, coefficients and state; the same bits as N
/// calls of [`fast`]. One channel mostly waits for its own history; here three others use that time.
/// N must be a multiple of 4. More than four side by side were not faster (the weights no longer fit
/// in the registers), so 8 are two times 4.
pub fn voices<const N: usize>(buffers: [&mut Block; N], c: &[Coefficients; N], states: [&mut State; N]) {
    const { assert!(N % 4 == 0) };
    let at = buffers.map(|b| b.as_mut_ptr());
    for first in (0..N).step_by(4) {
        let mut r: [Running; 4] = core::array::from_fn(|v| Running::new(&c[first + v], states[first + v]));
        for n in (0..BLOCK).step_by(4) {
            for v in 0..4 {
                // SAFETY: n + 3 is inside the block.
                unsafe {
                    let at = at[first + v].add(n);
                    vst1q_f32(at, r[v].step(vld1q_f32(at)));
                }
            }
        }
        for v in 0..4 {
            *states[first + v] = r[v].state();
        }
    }
}
