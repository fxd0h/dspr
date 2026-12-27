// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 fxd0h <weimaraner@gmail.com>

//! Envelope follower: a smooth curve that follows the level of a signal, as in a compressor or a
//! level meter. It moves up with the "attack" speed and down with the "release" speed. The caller
//! gives the level; the function does not take absolute values.
//!
//! For each sample, with the level `p` from the sample before:
//!
//! ```text
//! c = release if x <= p, else attack
//! p = fused(c, round(p - x), x)
//! output = p if floor <= p, else 0
//! ```
//!
//! The settings are factors per sample. To come within 1 % of a steady level after a time `T` in seconds, take `0.01^(1 / (rate T))`:
//!
//! ```
//! use dspr::block::envelope::{self, Settings};
//!
//! let factor = |seconds: f64| 0.01f64.powf(1.0 / (48000.0 * seconds)) as f32;
//! let settings = Settings { attack: factor(0.005), release: factor(0.2), floor: 1e-17 };
//! let (mut level, mut state) = ([0.8f32; 256], [0.0; 4]);
//! envelope::fast(&mut level, &settings, &mut state);
//! assert!((level[239] / 0.8 - 0.99).abs() < 1e-3); // 240 samples are 5 ms
//! ```
//!
//! `powf` comes from the system and may differ in its last bits from one to another. Where bits are compared between machines, compute the factors once
//! and keep them.

use super::{ops::*, Block, BLOCK};
use core::arch::aarch64::*;

/// Only element 0 is read. All four are written with the last level.
pub type State = [f32; 4];

/// How the curve moves, and where it ends.
#[derive(Clone, Copy, Debug)]
pub struct Settings {
    /// Factor per sample while the level rises: the part of the distance to the input that is left after one sample. From 0 to 1.
    pub attack: f32,
    /// The same while the level falls.
    pub release: f32,
    /// Outputs below this level are written as zero. The memory keeps the level itself.
    pub floor: f32,
}

/// The formulas, one line at a time.
pub fn plain(buffer: &mut Block, settings: &Settings, state: &mut State) {
    let Settings { attack, release, floor } = *settings;
    let mut p = state[0];
    for s in buffer.iter_mut() {
        let x = *s;
        let c = if x <= p { release } else { attack };
        p = fused(c, sub(p, x), x);
        *s = if floor <= p { p } else { 0.0 };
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
pub fn fast(buffer: &mut Block, settings: &Settings, state: &mut State) {
    let Settings { attack, release, floor } = *settings;
    let mut p = state[0];
    for eight in buffer.as_chunks_mut::<8>().0 {
        let x: [f32; 8] = core::array::from_fn(|i| eight[i]);
        let mut out = [0.0; 8];
        for i in 0..8 {
            let c = select(mask_ge(p, x[i]), release, attack);
            p = fused(c, sub(p, x[i]), x[i]);
            out[i] = p;
        }
        eight.copy_from_slice(&out);
    }
    // SAFETY: copies to all lanes.
    let floor = unsafe { vdupq_n_f32(floor) };
    for sixteen in buffer.as_chunks_mut::<16>().0 {
        for i in [0, 4, 8, 12] {
            // SAFETY: four floats at i, inside the 16.
            unsafe {
                let at = sixteen.as_mut_ptr().add(i);
                vst1q_f32(at, silence(vld1q_f32(at), floor));
            }
        }
    }
    *state = [p; 4];
}

/// Zero in each lane that is not at least the limit.
#[inline(always)]
fn silence(p: float32x4_t, floor: float32x4_t) -> float32x4_t {
    // SAFETY: a comparison and a bitwise step on values.
    unsafe {
        let loud = vcgeq_f32(p, floor);
        vreinterpretq_f32_u32(vandq_u32(vreinterpretq_u32_f32(p), loud))
    }
}

/// N independent channels, each with its own buffer, settings and state; the same bits as N calls of
/// [`fast`]. Four channels share a vector, one in each lane, so that four levels take the time of
/// one, and two vectors run side by side. N must be a multiple of 4.
pub fn voices<const N: usize>(buffers: [&mut Block; N], settings: &[Settings; N], states: [&mut State; N]) {
    const { assert!(N.is_multiple_of(4)) };
    let at = buffers.map(|b| b.as_mut_ptr());
    let mut level: [f32; N] = core::array::from_fn(|v| states[v][0]);
    let mut first = 0;
    while first < N {
        // SAFETY: the pointers are different blocks; `first` and the lanes stay below N.
        unsafe {
            if N - first >= 8 {
                lanes::<2>(&at[first..], &settings[first..], &mut level[first..]);
                first += 8;
            } else {
                lanes::<1>(&at[first..], &settings[first..], &mut level[first..]);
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

/// Q vectors of four channels.
///
/// # Safety
/// The pointers are different blocks; all slices have 4 Q
/// elements or more.
#[inline(always)]
unsafe fn lanes<const Q: usize>(at: &[*mut f32], settings: &[Settings], level: &mut [f32]) {
    let four = |of: &dyn Fn(usize) -> f32| -> [float32x4_t; Q] { core::array::from_fn(|q| vector(core::array::from_fn(|v| of(4 * q + v)))) };
    let at: [[*mut f32; 4]; Q] = core::array::from_fn(|q| core::array::from_fn(|v| at[4 * q + v]));
    let (attack, release) = (four(&|v| settings[v].attack), four(&|v| settings[v].release));
    let floor = four(&|v| settings[v].floor);
    let mut p = four(&|v| level[v]);
    for n in (0..BLOCK).step_by(4) {
        for q in 0..Q {
            // SAFETY: n + 3 is inside each block.
            let x = unsafe { load_turned(at[q], n) };
            let (attack, release, floor) = (attack[q], release[q], floor[q]);
            // Written out: `x.map(..)` is not always inlined, and then the levels go through memory.
            let p0 = step(p[q], x[0], attack, release);
            let p1 = step(p0, x[1], attack, release);
            let p2 = step(p1, x[2], attack, release);
            let p3 = step(p2, x[3], attack, release);
            p[q] = p3;
            let y = [silence(p0, floor), silence(p1, floor), silence(p2, floor), silence(p3, floor)];
            // SAFETY: as above.
            unsafe { store_turned(at[q], n, y) };
        }
    }
    for q in 0..Q {
        // SAFETY: the slice is four floats.
        unsafe { vst1q_f32(level[4 * q..][..4].as_mut_ptr(), p[q]) };
    }
}
