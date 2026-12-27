// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 fxd0h <weimaraner@gmail.com>

//! Whole numbers of 16 and 24 bits to `f32` and back.
//!
//! ```
//! use dspr::samples;
//!
//! let mut sound = [0.0f32; 3];
//! samples::from_i16(&[16384, -32768, 1], &mut sound);
//! assert_eq!(sound, [0.5, -1.0, 1.0 / 32768.0]);
//! let mut back = [0i16; 3];
//! samples::to_i16(&[0.5, 1.0, -7.0], &mut back);
//! assert_eq!(back, [16384, 32767, -32768]);
//! ```
//!
//! Full scale is 1: a sample of B bits is divided by `2^(B-1)`, which is exact. On the way back it is multiplied with the same number, what lies outside goes to
//! the nearest end of the range, and the rest is rounded to the nearest whole number; one that lies in the middle goes to the even one. NaN becomes 0. So every number of
//! 16 or 24 bits comes back as it was. There is no dither.
//!
//! These functions do sound of one voice and of many in turn alike. [`frames`](crate::frames) splits it into voices and puts it together.

use crate::lanes::{run, Work};

/// A loop that the compiler turns into vector instructions; it has one form only.
struct Loop<F>(F);

impl<F: FnOnce()> Work for Loop<F> {
    #[inline(always)]
    fn fast(self) {
        (self.0)();
    }
    fn plain(self) {
        (self.0)();
    }
}

#[inline(always)]
fn each<A: Copy, B>(from: &[A], to: &mut [B], one: impl Fn(A) -> B) {
    assert_eq!(from.len(), to.len(), "the two are not of the same length");
    run(Loop(
        #[inline(always)]
        || from.iter().zip(to).for_each(|(from, to)| *to = one(*from)),
    ));
}

/// The nearest whole number from `-scale` to `scale - 1`. A number of 2^52 and a half leaves no place behind the point, so the sum is rounded there, to even.
#[inline(always)]
fn whole(x: f32, scale: f64) -> i32 {
    const PLACE: f64 = 6_755_399_441_055_744.0;
    let x = if x.is_nan() { 0.0 } else { f64::from(x) * scale };
    let x = if x < scale - 1.0 { x } else { scale - 1.0 };
    let x = if x > -scale { x } else { -scale };
    // The whole number stands in the low bits.
    (x + PLACE).to_bits() as i32
}

const SCALE_16: f64 = 32_768.0;
const SCALE_24: f64 = 8_388_608.0;

/// 16 bits to `f32`.
///
/// # Panics
/// If the two are not of the same length. So do all functions here.
pub fn from_i16(from: &[i16], to: &mut [f32]) {
    each(from, to, |x| f32::from(x) * (1.0 / SCALE_16 as f32));
}

/// `f32` to 16 bits.
pub fn to_i16(from: &[f32], to: &mut [i16]) {
    each(from, to, |x| whole(x, SCALE_16) as i16);
}

/// 24 bits in three bytes, the lowest first, as in a WAV file, to `f32`.
pub fn from_i24(from: &[[u8; 3]], to: &mut [f32]) {
    each(from, to, |[a, b, c]| (i32::from_le_bytes([0, a, b, c]) >> 8) as f32 * (1.0 / SCALE_24 as f32));
}

/// `f32` to 24 bits in three bytes, the lowest first.
pub fn to_i24(from: &[f32], to: &mut [[u8; 3]]) {
    each(from, to, |x| {
        let [a, b, c, _] = whole(x, SCALE_24).to_le_bytes();
        [a, b, c]
    });
}

/// 24 bits in the lower part of an `i32` to `f32`. The highest eight bits are not looked at.
pub fn from_i24_in_32(from: &[i32], to: &mut [f32]) {
    each(from, to, |x| (x << 8 >> 8) as f32 * (1.0 / SCALE_24 as f32));
}

/// `f32` to 24 bits in the lower part of an `i32`, whose highest eight bits repeat the sign.
pub fn to_i24_in_32(from: &[f32], to: &mut [i32]) {
    each(from, to, |x| whole(x, SCALE_24));
}
