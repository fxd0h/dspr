// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 fxd0h <weimaraner@gmail.com>

//! Envelope follower: a smooth curve that follows the level of a signal, as in a compressor or a
//! level meter. It moves up with the "attack" speed and down with the "release" speed. The caller
//! gives the level; the function does not take absolute values.

use super::{ops::*, Block, BLOCK};
use core::arch::aarch64::*;

/// Only element 0 is read. All four are written with the last level.
pub type State = [f32; 4];

/// Outputs below this level (1e-17) are written as zero.
const SILENCE: f32 = f32::from_bits(0x2338_77AA);

/// Time in seconds to the factor per sample: `100^(-1/(48000 T))`, so that the distance to the
/// target falls to 1 % in the time T at 48 kHz. The steps are fixed, because the bits are.
#[inline(always)]
pub fn coefficient(time: f32) -> f32 {
    const SHORTEST: f32 = f32::from_bits(0x3727_C5AC); // 1e-5 s
    const SCALE: f32 = f32::from_bits(0xB911_2323); // -log2(100) / 48000
    const LOWEST: f32 = f32::from_bits(0xC2FD_FFFF); // -126.99999
    let time = if SHORTEST > time { SHORTEST } else { time };

    // 1 / time: the hardware's estimate and one Newton-Raphson step.
    let r = reciprocal_estimate(time);
    let d = fused(r, time, -1.0);
    let q = fused_sub(d, r, r);

    // 2^e, with e split into an integer and a fraction in -0.5 ..= 1. A NaN gives the upper limit.
    let e = mul(q, SCALE);
    let e = if e < 129.0 { e } else { 129.0 };
    let e = if e > LOWEST { e } else { LOWEST };
    let i = round_even(add(e, -0.5));
    let f = sub(e, i);
    let g = f32::from_bits(0x3C5D_BE69);
    let g = fused(f, g, f32::from_bits(0x3D55_09F9));
    let g = fused(f, g, f32::from_bits(0x3E77_3CC5));
    let g = fused(f, g, f32::from_bits(0x3F31_68B3));
    let g = fused(f, g, f32::from_bits(0x3F80_0016));
    let power = (i as i32).wrapping_shl(23).wrapping_add(0x3F80_0000);
    mul(g, f32::from_bits(power as u32))
}

/// The formulas, one line at a time.
pub fn plain(buffer: &mut Block, attack: f32, release: f32, state: &mut State) {
    let attack = coefficient(attack);
    let release = coefficient(release);
    let mut p = state[0];
    for s in buffer.iter_mut() {
        let x = *s;
        let c = if x <= p { release } else { attack };
        p = fused(c, sub(p, x), x);
        *s = if SILENCE <= p { p } else { 0.0 };
    }
    *state = [p; 4];
}

/// Every level needs the one before it with two roundings in between, so nothing can be done four at
/// a time for one channel. What counts is the length of that path. Measured on an M5: 8.1 cycles, for
/// comparison, bit select and multiply-add, with the subtraction beside the first two; this loop
/// takes 8.1. Other ways to choose were slower: both candidates and then the larger (9.1), a select
/// by flags (8.1 to 9.1), and a branch (6.3 on a steady tone, but 15 on noise around the level).
///
/// The levels are stored as they are and set to zero below the limit at the end, four at a time.
pub fn fast(buffer: &mut Block, attack: f32, release: f32, state: &mut State) {
    let attack = coefficient(attack);
    let release = coefficient(release);
    let mut p = state[0];
    for eight in buffer.chunks_exact_mut(8) {
        let x: [f32; 8] = core::array::from_fn(|i| eight[i]);
        let mut out = [0.0; 8];
        for i in 0..8 {
            let c = select(mask_ge(p, x[i]), release, attack);
            p = fused(c, sub(p, x[i]), x[i]);
            out[i] = p;
        }
        eight.copy_from_slice(&out);
    }
    for sixteen in buffer.chunks_exact_mut(16) {
        for i in [0, 4, 8, 12] {
            // SAFETY: four floats at i, inside the 16.
            unsafe {
                let at = sixteen.as_mut_ptr().add(i);
                vst1q_f32(at, silence(vld1q_f32(at)));
            }
        }
    }
    *state = [p; 4];
}

/// Zero in each lane that is not at least the limit.
#[inline(always)]
fn silence(p: float32x4_t) -> float32x4_t {
    // SAFETY: a comparison and a bitwise step on values.
    unsafe {
        let loud = vcgeq_f32(p, vdupq_n_f32(SILENCE));
        vreinterpretq_f32_u32(vandq_u32(vreinterpretq_u32_f32(p), loud))
    }
}

/// N independent channels, each with its own buffer, times and state; the same bits as N calls of
/// [`fast`]. Four channels share a vector, one in each lane, so that four levels take the time of
/// one, and two vectors run side by side. N must be a multiple of 4.
pub fn voices<const N: usize>(
    buffers: [&mut Block; N],
    attack: &[f32; N],
    release: &[f32; N],
    states: [&mut State; N],
) {
    const { assert!(N % 4 == 0) };
    let at = buffers.map(|b| b.as_mut_ptr());
    let attack = attack.map(coefficient);
    let release = release.map(coefficient);
    let mut level: [f32; N] = core::array::from_fn(|v| states[v][0]);
    let mut first = 0;
    while first < N {
        // SAFETY: the pointers are different blocks; `first` and the lanes stay below N.
        unsafe {
            if N - first >= 8 {
                lanes::<2>(&at[first..], &attack[first..], &release[first..], &mut level[first..]);
                first += 8;
            } else {
                lanes::<1>(&at[first..], &attack[first..], &release[first..], &mut level[first..]);
                first += 4;
            }
        }
    }
    for (state, level) in states.into_iter().zip(level) {
        *state = [level; 4];
    }
}

/// The next level of four channels.
#[inline(always)]
fn step(p: float32x4_t, x: float32x4_t, attack: float32x4_t, release: float32x4_t) -> float32x4_t {
    // SAFETY: a comparison and a bit select on values.
    let c = unsafe { vbslq_f32(vcgeq_f32(p, x), release, attack) };
    fused4(c, sub4(p, x), x)
}

/// Q vectors of four channels. SAFETY: the pointers are different blocks; all slices have 4 Q
/// elements or more.
#[inline(always)]
unsafe fn lanes<const Q: usize>(at: &[*mut f32], attack: &[f32], release: &[f32], level: &mut [f32]) {
    let four = |s: &[f32]| -> [float32x4_t; Q] { core::array::from_fn(|q| vld1q_f32(s[4 * q..][..4].as_ptr())) };
    let at: [[*mut f32; 4]; Q] = core::array::from_fn(|q| core::array::from_fn(|v| at[4 * q + v]));
    let (attack, release) = (four(attack), four(release));
    let mut p = four(level);
    for n in (0..BLOCK).step_by(4) {
        for q in 0..Q {
            let [a, b, c, d] = at[q];
            let x = transpose([
                vld1q_f32(a.add(n)),
                vld1q_f32(b.add(n)),
                vld1q_f32(c.add(n)),
                vld1q_f32(d.add(n)),
            ]);
            let (attack, release) = (attack[q], release[q]);
            // Written out: `x.map(..)` is not always inlined, and then the levels go through memory.
            let p0 = step(p[q], x[0], attack, release);
            let p1 = step(p0, x[1], attack, release);
            let p2 = step(p1, x[2], attack, release);
            let p3 = step(p2, x[3], attack, release);
            p[q] = p3;
            let y = [silence(p0), silence(p1), silence(p2), silence(p3)];
            for (at, y) in at[q].iter().zip(transpose(y)) {
                vst1q_f32(at.add(n), y);
            }
        }
    }
    for q in 0..Q {
        vst1q_f32(level[4 * q..][..4].as_mut_ptr(), p[q]);
    }
}
