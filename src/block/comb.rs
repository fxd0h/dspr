// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 fxd0h <weimaraner@gmail.com>

//! Feedback comb: the input plus a delayed copy of the output, which gives evenly spaced peaks, the
//! building block of flangers, short echoes and reverbs. The delay line is a ring of 8 samples. The
//! tap may lie between two samples; then the value is interpolated on a straight line.
//!
//! The output is read before the input is written, so a tap `t` from 0 to 7 is a delay of `8 - t` samples. With `w` the whole part of the tap, `f` the
//! rest, and `r` the ring:
//!
//! ```text
//! y[n] = fused(f, round(r[(w+n+1) mod 8] - r[(w+n) mod 8]), r[(w+n) mod 8])
//! r[n mod 8] = fused(y[n], gain, x[n])
//! ```
//!
//! Between 7 and 8 the tap lies between the newest sample and the oldest. A negative tap counts as its positive value. Between two calls the
//! ring is kept in 16-bit floating-point numbers, cut toward zero; within a block it has 32 bits.

use super::{ops::*, Block, BLOCK};
use core::arch::aarch64::*;

/// Eight binary16 numbers, slot 0 first.
pub type Ring = [u16; 8];

/// The tap position as a whole number and a fraction.
#[inline(always)]
fn split(tap: f32) -> (u32, f32) {
    let d = if 0.0 > tap { neg(tap) } else { tap };
    // Not below 2^31, or NaN: the fixed value.
    let whole = if d < 2147483648.0 { d as i32 as u32 } else { 0x8000_0000 };
    (whole, sub(d, floor(d)))
}

/// The formulas, one line at a time. Returns the whole part of the tap position.
pub fn plain(buffer: &mut Block, tap: f32, gain: f32, ring: &mut Ring) -> u32 {
    let (whole, phi) = split(tap);
    let mut r = widen(ring);
    for (n, s) in buffer.iter_mut().enumerate() {
        let at = whole as usize + n;
        let t0 = r[at % 8];
        let t1 = r[(at + 1) % 8];
        let y = fused(phi, sub(t1, t0), t0);
        r[n % 8] = fused(y, gain, *s);
        *s = y;
    }
    *ring = narrow_toward_zero(&r);
    whole
}

/// One version of the loop for each place of the tap.
///
/// With the place known, eight samples in a row use fixed slots, so the ring lives in eight
/// registers and no value goes through memory. The samples stay single on purpose: an output needs
/// one that is only 1 to 7 samples old, and the processor overlaps single samples exactly as far as
/// that distance allows. Groups of four would have to wait for the newest lane.
pub fn fast(buffer: &mut Block, tap: f32, gain: f32, ring: &mut Ring) -> u32 {
    let (whole, phi) = split(tap);
    let r = widen(ring);
    let r = match whole % 8 {
        0 => run::<0>(buffer, phi, gain, r),
        1 => run::<1>(buffer, phi, gain, r),
        2 => run::<2>(buffer, phi, gain, r),
        3 => run::<3>(buffer, phi, gain, r),
        4 => run::<4>(buffer, phi, gain, r),
        5 => run::<5>(buffer, phi, gain, r),
        6 => run::<6>(buffer, phi, gain, r),
        _ => run::<7>(buffer, phi, gain, r),
    };
    *ring = narrow_toward_zero(&r);
    whole
}

#[inline(always)]
fn run<const TAP: usize>(buffer: &mut Block, phi: f32, gain: f32, mut r: [f32; 8]) -> [f32; 8] {
    for eight in buffer.as_chunks_mut::<8>().0 {
        macro_rules! sample {
            ($($n:literal)*) => {$(
                let t0 = r[(TAP + $n) % 8];
                let t1 = r[(TAP + 1 + $n) % 8];
                let y = fused(phi, sub(t1, t0), t0);
                r[$n] = fused(y, gain, eight[$n]);
                eight[$n] = y;
            )*};
        }
        sample!(0 1 2 3 4 5 6 7);
    }
    r
}

/// N independent channels, each with its own buffer, tap, gain and ring; the same bits as N calls of
/// [`fast`]. Returns the whole parts of the taps. N must be a multiple of 4.
///
/// The gain comes only when four neighbours (0..4, 4..8) have taps on the same slot, that is, the
/// same whole part modulo 8; then they share vectors, one lane each. Others are done one by one.
pub fn voices<const N: usize>(buffers: [&mut Block; N], taps: &[f32; N], gains: &[f32; N], rings: [&mut Ring; N]) -> [u32; N] {
    const { assert!(N.is_multiple_of(4)) };
    let split = taps.map(split);
    let at = buffers.map(|b| b as *mut Block);
    for first in (0..N).step_by(4) {
        let slot = split[first].0 % 8;
        if (1..4).any(|v| split[first + v].0 % 8 != slot) {
            for v in first..first + 4 {
                // SAFETY: the only use of this block at this time.
                fast(unsafe { &mut *at[v] }, taps[v], gains[v], rings[v]);
            }
            continue;
        }
        let at: [*mut f32; 4] = core::array::from_fn(|v| at[first + v].cast());
        let phi = vector(core::array::from_fn(|v| split[first + v].1));
        let gain = vector(core::array::from_fn(|v| gains[first + v]));
        let r: [[f32; 8]; 4] = core::array::from_fn(|v| widen(rings[first + v]));
        // SAFETY: four different blocks.
        let r = unsafe {
            match slot {
                0 => together::<0>(at, phi, gain, r),
                1 => together::<1>(at, phi, gain, r),
                2 => together::<2>(at, phi, gain, r),
                3 => together::<3>(at, phi, gain, r),
                4 => together::<4>(at, phi, gain, r),
                5 => together::<5>(at, phi, gain, r),
                6 => together::<6>(at, phi, gain, r),
                _ => together::<7>(at, phi, gain, r),
            }
        };
        for v in 0..4 {
            *rings[first + v] = narrow_toward_zero(&r[v]);
        }
    }
    split.map(|(whole, _)| whole)
}

/// # Safety
/// `at` are four different blocks.
#[inline(always)]
unsafe fn together<const TAP: usize>(at: [*mut f32; 4], phi: float32x4_t, gain: float32x4_t, rings: [[f32; 8]; 4]) -> [[f32; 8]; 4] {
    // SAFETY: eight floats each.
    let half = |from: usize| transpose(rings.map(|r| unsafe { vld1q_f32(r.as_ptr().add(from)) }));
    let ([r0, r1, r2, r3], [r4, r5, r6, r7]) = (half(0), half(4));
    let mut r = [r0, r1, r2, r3, r4, r5, r6, r7];
    for n in (0..BLOCK).step_by(8) {
        macro_rules! four {
            ($from:literal: $($n:literal)*) => {
                // SAFETY: eight samples from n on are inside each block.
                let x = unsafe { load_turned(at, n + $from) };
                let y = [$({
                    let t0 = r[(TAP + $from + $n) % 8];
                    let t1 = r[(TAP + 1 + $from + $n) % 8];
                    let y = fused4(phi, sub4(t1, t0), t0);
                    r[$from + $n] = fused4(y, gain, x[$n]);
                    y
                }),*];
                // SAFETY: as above.
                unsafe { store_turned(at, n + $from, y) };
            };
        }
        four!(0: 0 1 2 3);
        four!(4: 0 1 2 3);
    }
    let (low, high) = (transpose([r[0], r[1], r[2], r[3]]), transpose([r[4], r[5], r[6], r[7]]));
    core::array::from_fn(|v| {
        let mut out = [0.0; 8];
        // SAFETY: eight floats.
        unsafe {
            vst1q_f32(out.as_mut_ptr(), low[v]);
            vst1q_f32(out.as_mut_ptr().add(4), high[v]);
        }
        out
    })
}
