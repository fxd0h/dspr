// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 fxd0h <weimaraner@gmail.com>

//! Blocks of frames, and the way from and to one buffer for each voice.
//!
//! ```
//! use dspr::frames;
//!
//! let mut stereo = [1.0, -1.0, 2.0, -2.0, 3.0, -3.0];
//! let block = frames::of::<2>(&mut stereo);
//! assert_eq!(block[1], [2.0, -2.0]);
//!
//! let (mut left, mut right) = ([0.0; 3], [0.0; 3]);
//! frames::scatter(block, &mut [&mut left, &mut right], 0);
//! assert_eq!(left, [1.0, 2.0, 3.0]);
//! ```

use crate::lanes::{transpose, Lanes, F4};

/// Looks at samples that hold the voices in turn (left, right, left, right for two) as frames, without a copy.
///
/// # Panics
/// If the length is not a multiple of `N`.
#[inline]
pub fn of<const N: usize>(samples: &mut [f32]) -> &mut [[f32; N]] {
    let (frames, rest) = samples.as_chunks_mut();
    assert!(rest.is_empty(), "the samples do not fill the last frame");
    frames
}

/// Reads frames from one buffer for each voice, beginning at sample `at` of each.
///
/// # Panics
/// If a buffer ends before the last frame.
#[inline]
pub fn gather<const N: usize>(voices: &[&mut [f32]; N], at: usize, to: &mut [[f32; N]]) {
    gather_from(voices, at, to);
}

/// [`gather`] from buffers of any kind, also such that may only be read.
#[inline]
pub(crate) fn gather_from<const N: usize, B: AsRef<[f32]>>(voices: &[B; N], at: usize, to: &mut [[f32; N]]) {
    let from: [&[f32]; N] = core::array::from_fn(|v| &voices[v].as_ref()[at..][..to.len()]);
    let (fours, rest) = to.as_chunks_mut::<4>();
    let done = 4 * fours.len();
    for (n, four) in fours.iter_mut().enumerate() {
        for v in (0..N / 4 * 4).step_by(4) {
            let columns = transpose(core::array::from_fn(|k| F4::load(&from[v + k][4 * n..][..4])));
            for (frame, column) in four.iter_mut().zip(columns) {
                column.store(&mut frame[v..][..4]);
            }
        }
        for v in N / 4 * 4..N {
            for (k, frame) in four.iter_mut().enumerate() {
                frame[v] = from[v][4 * n + k];
            }
        }
    }
    for (n, frame) in rest.iter_mut().enumerate() {
        *frame = core::array::from_fn(|v| from[v][done + n]);
    }
}

/// Writes frames into one buffer for each voice, beginning at sample `at` of each.
///
/// # Panics
/// If a buffer ends before the last frame.
#[inline]
pub fn scatter<const N: usize>(from: &[[f32; N]], voices: &mut [&mut [f32]; N], at: usize) {
    let to = voices.each_mut().map(|voice| &mut voice[at..][..from.len()]);
    let (fours, rest) = from.as_chunks::<4>();
    let done = 4 * fours.len();
    for (n, four) in fours.iter().enumerate() {
        for v in (0..N / 4 * 4).step_by(4) {
            let rows = transpose(core::array::from_fn(|k| F4::load(&four[k][v..][..4])));
            for (k, row) in rows.into_iter().enumerate() {
                row.store(&mut to[v + k][4 * n..][..4]);
            }
        }
        for v in N / 4 * 4..N {
            for (k, frame) in four.iter().enumerate() {
                to[v][4 * n + k] = frame[v];
            }
        }
    }
    for (n, frame) in rest.iter().enumerate() {
        for v in 0..N {
            to[v][done + n] = frame[v];
        }
    }
}
