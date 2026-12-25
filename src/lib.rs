// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 fxd0h <weimaraner@gmail.com>

//! Sound functions that work on 1, 2, 4, 8 or 16 voices at once and give the same bits on every machine.
//!
//! | part | what it does |
//! |---|---|
//! | [`Biquad`] | second-order filter; [`design`] makes low-pass, high-pass, band-pass, notch, all-pass, peak and shelf |
//! | [`OnePole`] | the simplest low-pass, and smoothing of control values |
//! | [`Envelope`] | follows the level of a sound, with a time to rise and a time to fall |
//! | [`Comb`] | feedback comb: an echo of the output, with a delay that may lie between two samples |
//! | [`Curve`] | reads values from a drawn curve, such as volume over distance |
//!
//! [`how_it_works`] explains the inside with pictures.
//!
//! ```
//! use dspr::{design, frames, Biquad, Effect};
//!
//! let mut sound = vec![0.0f32; 480];
//! sound[0] = 1.0;
//! let mut filter = Biquad::<1>::new(design::low_pass(48000.0, 1000.0, design::FLAT));
//! filter.process(frames::of(&mut sound));
//! assert!(sound[1] > 0.0);
//! ```
//!
//! # Voices
//!
//! A block is a slice of frames, and a frame `[f32; N]` holds one sample of each of `N` voices. Stereo sound with left and right in turn
//! already has this form; [`frames::of`] looks at it that way without a copy. Every voice has settings and a memory of its own. Sound with
//! one buffer for each voice goes through [`Effect::process_planar`].
//!
//! # The same bits
//!
//! Every result is defined to the last bit by the formulas in the documentation, with a rounding after each `round`ed step. The same
//! signal and the same settings give the same bits
//!
//! - from [`Effect::process`] and from [`Effect::process_plain`], the slow form that follows the formulas line by line,
//! - for a voice alone and for the same voice beside others,
//! - for every way to cut the signal into blocks, if the settings change at the same samples,
//! - on every machine whose `f32` and `f64` follow IEEE 754. The filter design has its own sine and power functions for this reason,
//!   since those of the system differ. Tested on ARM64 and x86-64.
//!
//! Two limits. When a result is not a number (NaN), it is so everywhere, but its bits may differ. And the thread must be in
//! the default floating-point mode: many audio hosts switch it to "flush to zero", and then results below 1.2e-38 and what comes from
//! them may differ.
//!
//! # In the audio thread
//!
//! Processing calls and settings do not allocate, lock or wait. Only [`Comb::new`] and [`Curve::new`] allocate. A NaN or an infinity in the
//! input stays in the memory of a filter until [`Effect::reset`].

#![deny(unsafe_op_in_unsafe_fn)]

mod biquad;
mod comb;
mod curve;
pub mod design;
mod effect;
mod envelope;
pub mod frames;
mod lanes;
mod math;
mod one_pole;

#[doc = include_str!("../docs/how-it-works.md")]
pub mod how_it_works {}

pub use biquad::Biquad;
pub use comb::Comb;
pub use curve::{Curve, CurveError};
pub use effect::Effect;
pub use envelope::Envelope;
pub use lanes::{Voices, Width};
pub use one_pole::OnePole;

/// The code blocks of the README are compiled as tests.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct Readme;
