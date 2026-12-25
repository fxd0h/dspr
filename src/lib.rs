// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 fxd0h <weimaraner@gmail.com>

#![doc = include_str!("../README.md")]

#[cfg(not(target_arch = "aarch64"))]
compile_error!("dspr 0.0 runs on 64-bit Arm only; other processors come with a later version");

pub mod biquad;
pub mod comb;
pub mod design;
pub mod envelope;
pub mod one_pole;
#[doc(hidden)]
pub mod ops;

/// Samples in one block. In this version every function works in place on exactly this many.
pub const BLOCK: usize = 256;
pub type Block = [f32; BLOCK];
