// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 fxd0h <weimaraner@gmail.com>

//! Functions for fixed blocks of 256 samples, quicker for one voice. ARM64 only, with the feature `block`.
//!
//! | part | what it does |
//! |---|---|
//! | [`biquad`] | second-order filter, "direct form I" |
//! | [`cascade`] | two equal second-order filters in a row, "direct form II transposed" |
//! | [`one_pole`] | the simplest low-pass |
//! | [`envelope`] | follows a level that is given to it |
//! | [`comb`] | feedback comb with a delay of 1 to 8 samples |
//! | [`curve`] | reads a value from a drawn curve |
//!
//! ```
//! use dspr::{block, design};
//!
//! let low_pass = design::low_pass(48000.0, 1000.0, design::FLAT);
//! let mut state = [0.0; 4];               // the filter's memory: yours to keep from block to block
//! let mut sound: block::Block = [0.5; 256];
//! block::biquad::fast(&mut sound, &low_pass, &mut state);
//!
//! // Four voices, each with a buffer, settings and a memory of its own.
//! let mut four = [[0.5f32; 256]; 4];
//! let mut states = [[0.0; 4]; 4];
//! block::biquad::voices(four.each_mut(), &[low_pass; 4], states.each_mut());
//! assert_eq!(four[3], sound);
//! ```
//!
//! # These or the types of the crate root
//!
//! In a filter each output needs the one before it, so a single voice mostly waits. The biquad and the one-pole here put their formula into
//! itself until four outputs depend only on inputs and on outputs from before the four. That makes one voice quicker, and it has a price:
//!
//! - The rounding is another one. **The bits are not those of [`Biquad`](crate::Biquad), [`OnePole`](crate::OnePole) and the
//!   others**, and the two must not be mixed where bits are compared.
//! - A block has 256 samples, no more and no fewer.
//! - It exists on ARM64 only.
//!
//! Take the types of the crate root if a program must run on other processors too, if its blocks have another length, if the sound comes in
//! frames, or if 2 or 16 voices go together. Take this module on ARM64 if voices come one by one or in fours, each in a buffer of
//! its own, in blocks of 256.
//!
//! # Forms
//!
//! `plain` follows the formulas line by line, `fast` is the one to use for one voice, and `voices` does 4 or 8 voices in one call. All give the
//! same bits. In `voices` no voice may need the output of another one of the same call.
//! Where the page of a part does not give the order of all steps, the source of its `plain` does.
//!
//! # Floating-point mode
//!
//! The functions never change the mode of the thread, and each follows it: with "flush to zero" the results are others than without. But in
//! every mode `plain`, `fast` and `voices` agree, also with alternate NaN rules and with each direction of rounding. Where a result
//! is not a number (NaN), it is so in all forms, but its bits may differ.
//!
//! Nothing here allocates, locks or panics.

pub mod biquad;
pub mod cascade;
pub mod comb;
pub mod curve;
pub mod envelope;
pub mod one_pole;
mod ops;

/// Samples in one block. All block functions work in place on exactly this many.
pub const BLOCK: usize = 256;
/// The samples of one voice.
pub type Block = [f32; BLOCK];
