// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 fxd0h <weimaraner@gmail.com>

//! Sound functions that work on 1, 2, 4, 8 or 16 voices at once and give the same bits on every machine.
//!
//! | part | what it does |
//! |---|---|
//! | [`Biquad`] | second-order filter; [`design`] makes low-pass, high-pass, band-pass, notch, all-pass, peak and shelf |
//! | [`OnePole`] | the simplest low-pass, and smoothing of control values |
//! | [`Envelope`] | follows the level of a sound, with a time to rise and a time to fall |
//! | [`Svf`] | second-order filter whose settings may move while it runs |
//! | [`Gain`], [`Mixer`], [`Matrix`] | volume of each voice, and the way into a stereo sum or one with any number of outputs, all moving without clicks |
//! | [`samples`] | from and to whole numbers of 16 and 24 bits |
//! | [`Delay`] | delay that may lie between two samples and may move |
//! | [`Comb`] | feedback comb: a delay whose output goes back in |
//! | [`Resampler`] | plays each voice at a speed of its own, which may move: another sample rate, another pitch |
//! | [`Player`], [`Recording`] | the same for sounds that lie in memory, where a fast voice costs hardly more than a slow one |
//! | [`AllPass`], [`Reverb`] | an all-pass with a delay, and a room made of such parts |
//! | [`space`] | how loud a sound is over a distance, its pitch when it moves, and its side |
//! | [`Head`], [`Ears`] | put voices around a listener with headphones: left and right, or with height, front and back too; [`EarFilters`] for more than 16 voices |
//! | [`Compressor`], [`Limiter`] | turn loud parts down; keep every sample below a ceiling |
//! | [`Loudness`] | how loud a programme is, after ITU-R BS.1770 and EBU R 128: momentary, short-term, integrated, range |
//! | [`Curve`] | reads values from a drawn curve, such as volume over distance |
//! | [`block`](https://docs.rs/dspr/latest/dspr/block/index.html) | functions for fixed blocks of 256 samples, quicker for filters of one voice; ARM64 only, with the feature `block` |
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
//! The module `block` stands apart: it has other roundings and runs on ARM64 only. What follows is about the types of the crate root.
//!
//! Two limits. When a result is not a number (NaN), it is so everywhere, but its bits may differ. And the thread must be in
//! the default floating-point mode: many audio hosts switch it to "flush to zero", and then results below 1.2e-38 and what comes from
//! them may differ.
//!
//! # In the audio thread
//!
//! Processing calls and settings do not allocate, lock or wait. Only the `new` of [`Comb`], [`Delay`], [`AllPass`], [`Reverb`],
//! [`Resampler`], [`Recording`], [`Player`], [`Head`], [`Ears`], [`EarFilters`], [`Limiter`], [`Loudness`] and [`Curve`] allocates. A NaN or an infinity in the
//! input stays in the memory of a filter until [`Effect::reset`].

#![deny(missing_docs, unsafe_op_in_unsafe_fn)]
// docs.rs shows beside each part which feature it needs.
#![cfg_attr(docsrs, feature(doc_cfg))]

mod all_pass;
mod biquad;
#[cfg(all(feature = "block", target_arch = "aarch64"))]
pub mod block;
#[cfg(feature = "c-api")]
pub mod c_api;
mod comb;
mod compressor;
mod curve;
mod delay;
mod delay_line;
pub mod design;
mod ears;
mod ears_table;
mod effect;
mod envelope;
pub mod frames;
mod gain;
mod head;
mod kernel;
mod lanes;
mod limiter;
mod loudness;
mod math;
mod one_pole;
mod player;
mod ramp;
mod resampler;
mod reverb;
pub mod samples;
pub mod space;
mod svf;

#[doc = include_str!("../docs/how-it-works.md")]
pub mod how_it_works {}

pub use all_pass::AllPass;
pub use biquad::Biquad;
pub use comb::Comb;
pub use compressor::{Compressor, CompressorSettings};
pub use curve::{Curve, CurveError};
pub use delay::Delay;
pub use ears::{EarFilters, Ears, Model};
pub use effect::Effect;
pub use envelope::Envelope;
pub use gain::{pan, Gain, Matrix, Mixer};
pub use head::Head;
pub use lanes::{Voices, Width};
pub use limiter::Limiter;
pub use loudness::{Loudness, LoudnessSettings, K_WEIGHTING_48000};
pub use one_pole::OnePole;
pub use player::{Player, Recording};
pub use resampler::{Looped, Quality, Resampler};
pub use reverb::{Reverb, ReverbSettings};
pub use svf::Svf;

/// The code blocks of the README are compiled as tests.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct Readme;
