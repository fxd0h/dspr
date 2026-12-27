// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 fxd0h <weimaraner@gmail.com>

//! Two biquads in a row with the same coefficients, as steep low- and high-pass filters use them. The form is "direct form II
//! transposed": each section remembers two sums, `s1, s2` in the first and `s3, s4` in the second.
//!
//! With `fused(p, q, r)` = p q + r rounded once, and the old sums on all right sides:
//!
//! ```text
//! w   = fused(x[n], b0, s1)                                  y[n] = fused(w, b0, s3)
//! s1' = round(fused(x[n], b1, s2) - w a1)                    s3' = round(fused(w, b1, s4) - y[n] a1)
//! s2' = round(b2 x[n] - round(w a2))                         s4' = round(b2 w - round(y[n] a2))
//! ```
//!
//! Each `round` in the last two lines covers a product and a difference together, except for the inner one.
//!
//! ```
//! use dspr::{block::cascade, design};
//!
//! // 24 dB per octave above 1 kHz.
//! let steep = design::low_pass(48000.0, 1000.0, design::FLAT);
//! let (mut sound, mut state) = ([1.0; 256], [0.0; 4]);
//! cascade::fast(&mut sound, &steep, &mut state);
//! assert!((sound[255] - 1.0).abs() < 1e-3);
//! ```

use super::{ops::*, Block, BLOCK};
use crate::design::Coefficients;
use core::arch::aarch64::*;

/// `[s1, s2, s3, s4]`
pub type State = [f32; 4];

/// One sample through one section.
#[inline(always)]
fn section(x: f32, c: &Coefficients, [near, far]: &mut [f32; 2]) -> f32 {
    let y = fused(x, c.b0, *near);
    *near = fused_sub(y, c.a1, fused(x, c.b1, *far));
    *far = fused_less(c.b2, x, mul(y, c.a2));
    y
}

/// The formulas, one line at a time.
pub fn plain(buffer: &mut Block, c: &Coefficients, state: &mut State) {
    let [s1, s2, s3, s4] = *state;
    let (mut first, mut second) = ([s1, s2], [s3, s4]);
    for s in buffer.iter_mut() {
        let w = section(*s, c, &mut first);
        *s = section(w, c, &mut second);
    }
    *state = [first[0], first[1], second[0], second[1]];
}

/// Both sections in one vector, the second one a sample behind the first: half the arithmetic instructions of [`plain`].
///
/// The time is set by the longest path from one sample to the next, which no form can shorten without other bits: from `y` over
/// `s4` and `s3` to the `y` after the next, five steps for two samples. So one voice gains little here, and [`voices`] much.
pub fn fast(buffer: &mut Block, c: &Coefficients, state: &mut State) {
    if !rounds_both_signs_alike() {
        return plain(buffer, c, state);
    }
    let [s1, s2, s3, s4] = *state;
    let mut first = [s1, s2];
    let w = section(buffer[0], c, &mut first);
    // SAFETY: copies, lane moves, and loads from arrays of two.
    unsafe {
        let [b0, b1, b2, a1, m2] = [c.b0, c.b1, c.b2, c.a1, minus(c.a2)].map(|v| vdup_n_f32(v));
        // Lane 0 is the first section.
        let mut near = vld1_f32([first[0], s3].as_ptr());
        let mut far = vld1_f32([first[1], s4].as_ptr());
        let mut y = vdup_n_f32(w);
        for n in 1..BLOCK {
            let x = vzip1_f32(vdup_n_f32(buffer[n]), y);
            y = fused2(x, b0, near);
            near = fused_sub2(y, a1, fused2(x, b1, far));
            far = fused2(b2, x, mul2(y, m2));
            buffer[n - 1] = vget_lane_f32::<1>(y);
        }
        let mut second = [vget_lane_f32::<1>(near), vget_lane_f32::<1>(far)];
        buffer[BLOCK - 1] = section(vget_lane_f32::<0>(y), c, &mut second);
        *state = [vget_lane_f32::<0>(near), vget_lane_f32::<0>(far), second[0], second[1]];
    }
}

/// N independent voices, each with its own buffer, coefficients and state; the same bits as N calls of [`fast`]. Four voices share a
/// vector, one in each lane, so that four samples take the time of one, and two vectors run side by side. N must be a multiple of 4.
pub fn voices<const N: usize>(buffers: [&mut Block; N], c: &[Coefficients; N], mut states: [&mut State; N]) {
    const { assert!(N.is_multiple_of(4)) };
    if !rounds_both_signs_alike() {
        for v in 0..N {
            plain(buffers[v], &c[v], states[v]);
        }
        return;
    }
    let at = buffers.map(|b| b.as_mut_ptr());
    let mut first = 0;
    while first < N {
        // SAFETY: the pointers are different blocks; `first` and the lanes stay below N.
        unsafe {
            if N - first >= 8 {
                lanes::<2>(&at[first..], &c[first..], &mut states[first..]);
                first += 8;
            } else {
                lanes::<1>(&at[first..], &c[first..], &mut states[first..]);
                first += 4;
            }
        }
    }
}

/// Four voices.
#[derive(Clone, Copy)]
struct Four {
    b0: float32x4_t,
    b1: float32x4_t,
    b2: float32x4_t,
    a1: float32x4_t,
    /// `-a2`. There is no vector instruction for `p q - r`. The sign goes into the factor instead of the rounded product, where it would
    /// lie on the longest path. To nearest and toward zero both give the same bits; other directions do not come here.
    m2: float32x4_t,
    s: [float32x4_t; 4],
}

impl Four {
    #[inline(always)]
    fn new(c: &[Coefficients; 4], states: &[State; 4]) -> Four {
        let row = |of: fn(&Coefficients) -> f32| vector([of(&c[0]), of(&c[1]), of(&c[2]), of(&c[3])]);
        Four {
            b0: row(|c| c.b0),
            b1: row(|c| c.b1),
            b2: row(|c| c.b2),
            a1: row(|c| c.a1),
            m2: row(|c| minus(c.a2)),
            s: transpose([vector(states[0]), vector(states[1]), vector(states[2]), vector(states[3])]),
        }
    }

    /// One sample of each voice through both sections.
    #[inline(always)]
    fn step(&mut self, x: float32x4_t) -> float32x4_t {
        let Four { b0, b1, b2, a1, m2, s: [s1, s2, s3, s4] } = *self;
        let w = fused4(x, b0, s1);
        let y = fused4(w, b0, s3);
        self.s = [fused_sub4(w, a1, fused4(x, b1, s2)), fused4(b2, x, mul4(w, m2)), fused_sub4(y, a1, fused4(w, b1, s4)), fused4(b2, w, mul4(y, m2))];
        y
    }
}

/// Q vectors of four voices.
///
/// # Safety
/// The pointers are different blocks; all slices have 4 Q elements or more.
#[inline(always)]
unsafe fn lanes<const Q: usize>(at: &[*mut f32], c: &[Coefficients], states: &mut [&mut State]) {
    let at: [[*mut f32; 4]; Q] = core::array::from_fn(|q| core::array::from_fn(|v| at[4 * q + v]));
    let mut fours: [Four; Q] = core::array::from_fn(|q| Four::new(&core::array::from_fn(|v| c[4 * q + v]), &core::array::from_fn(|v| *states[4 * q + v])));
    for n in (0..BLOCK).step_by(4) {
        for q in 0..Q {
            // SAFETY: n + 3 is inside each block.
            let x = unsafe { load_turned(at[q], n) };
            // Written out: `x.map(..)` is not always inlined, and then the sums go through memory.
            let y0 = fours[q].step(x[0]);
            let y1 = fours[q].step(x[1]);
            let y2 = fours[q].step(x[2]);
            let y3 = fours[q].step(x[3]);
            // SAFETY: as above.
            unsafe { store_turned(at[q], n, [y0, y1, y2, y3]) };
        }
    }
    for q in 0..Q {
        for (v, s) in transpose(fours[q].s).into_iter().enumerate() {
            // SAFETY: a state is four floats.
            unsafe { vst1q_f32(states[4 * q + v].as_mut_ptr(), s) };
        }
    }
}
