// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 fxd0h <weimaraner@gmail.com>

//! One-pole filter: the simplest low-pass. Each output is a part of the input plus a part of the
//! output before it:
//!
//! ```text
//! y[n] = A x[n] - B y[n-1]
//! ```
//!
//! As in the biquad, the formula is put into itself so that four outputs depend only on four new
//! inputs and on one old output.

use super::{ops::*, Block, BLOCK};
use core::arch::aarch64::*;

/// Only element 0 is read (y[-1]). All four are written with the last output.
pub type State = [f32; 4];

/// Weights of one group, by term; element k belongs to output n+k.
struct Weights {
    x3: [f32; 4],
    x2: [f32; 4],
    x1: [f32; 4],
    x0: [f32; 4],
    y: [f32; 4],
}

/// The terms with `o`, `z` and `q` are zero for a finite B. They stay because they decide the sign
/// of zero results and carry infinities to all outputs.
#[inline(always)]
fn weights(a: f32, b: f32) -> Weights {
    let o = mul(b, 0.0);
    let z = neg(o);
    let q = mul(z, b);
    let a1 = sub(a, o);
    let a2 = sub(a, q);
    let a3 = fused(q, b, a);
    let bb = mul(b, b);
    Weights {
        x3: [0.0, z, mul(o, b), a3],
        x2: [0.0, z, a2, mul(neg(a2), b)],
        x1: [0.0, a1, mul(neg(a1), b), mul(mul(a1, b), b)],
        x0: [a, mul(neg(a), b), mul(mul(a, b), b), mul(mul(mul(neg(a), b), b), b)],
        y: [neg(b), bb, mul(neg(bb), b), mul(mul(bb, b), b)],
    }
}

/// The formulas, one line at a time.
pub fn plain(buffer: &mut Block, a: f32, b: f32, state: &mut State) {
    let w = weights(a, b);
    let mut last = state[0];
    for group in buffer.as_chunks_mut::<4>().0 {
        let x = [group[0], group[1], group[2], group[3]];
        for (k, out) in group.iter_mut().enumerate() {
            let s = mul(x[3], w.x3[k]);
            let s = fused(w.x2[k], x[2], s);
            let s = fused(w.x1[k], x[1], s);
            let s = fused(w.x0[k], x[0], s);
            *out = fused(w.y[k], last, s);
        }
        last = group[3];
    }
    *state = [last; 4];
}

/// The weights as vectors, and the last group of outputs (lane 3 is the newest).
struct Running {
    w: [float32x4_t; 5],
    y: float32x4_t,
}

impl Running {
    #[inline(always)]
    fn new(a: f32, b: f32, state: &State) -> Running {
        let w = weights(a, b);
        Running {
            w: [vector(w.x3), vector(w.x2), vector(w.x1), vector(w.x0), vector(w.y)],
            // SAFETY: a lane move.
            y: unsafe { vdupq_n_f32(state[0]) },
        }
    }

    /// Four outputs from four inputs. The old output enters in the last fused step only.
    #[inline(always)]
    fn step(&mut self, x: float32x4_t) -> float32x4_t {
        let [w3, w2, w1, w0, wy] = self.w;
        // SAFETY: a lane move.
        let s = mul4(unsafe { vdupq_laneq_f32::<3>(x) }, w3);
        let s = fused4_lane2(w2, x, s);
        let s = fused4_lane1(w1, x, s);
        let s = fused4_lane0(w0, x, s);
        self.y = fused4_lane3(wy, self.y, s);
        self.y
    }

    #[inline(always)]
    fn state(&self) -> State {
        // SAFETY: a lane move.
        [unsafe { vgetq_lane_f32::<3>(self.y) }; 4]
    }
}

/// Four outputs per step. Groups are one multiply-add apart, and the steps on the inputs of later
/// groups overlap with it.
pub fn fast(buffer: &mut Block, a: f32, b: f32, state: &mut State) {
    let mut r = Running::new(a, b, state);
    for groups in buffer.as_chunks_mut::<16>().0 {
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
/// calls of [`fast`]. N must be a multiple of 4; four run side by side, more were not faster.
pub fn voices<const N: usize>(buffers: [&mut Block; N], a: &[f32; N], b: &[f32; N], states: [&mut State; N]) {
    const { assert!(N.is_multiple_of(4)) };
    let at = buffers.map(|b| b.as_mut_ptr());
    for first in (0..N).step_by(4) {
        let mut r: [Running; 4] = core::array::from_fn(|v| Running::new(a[first + v], b[first + v], states[first + v]));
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
