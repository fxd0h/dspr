# Changes

## 0.2.0

The bits of all results of 0.1.0 stay the same.

- New effects: `Svf`, a filter that may move; `Gain` and `Mixer`; `Delay`; `Compressor` and `Limiter`.
- A C interface with the feature `c-api`: `include/dspr.h`, with examples for C, C++ and Swift.
- `examples/how_many_voices.rs` and `cargo bench --bench times`, which also measures Apple's Accelerate and the crate `biquad`.

## 0.1.0

A new interface; programs for 0.0.1 must be changed. The results differ from 0.0.1 in their last bits.

- Effects are types that keep their settings and memory: `Biquad`, `OnePole`, `Envelope`, `Comb`. The trait `Effect` has `process`,
  `process_plain`, `process_planar` and `reset`.
- Blocks of any length, and the same bits however the sound is cut. 1, 2, 4, 8 or 16 voices.
- Runs on x86-64 too, on Linux and Windows, with the same bits.
- `Comb` takes its delay in samples, of any length. `Envelope` works at any sample rate and takes the sound itself.
- New: `Curve`; band-pass, notch, all-pass and shelf designs; `Coefficients::response`.

## 0.0.1

First version: biquad, one-pole, envelope and comb in blocks of 256 samples, for 64-bit Arm.

<!-- SPDX-License-Identifier: GPL-3.0-only
     Copyright (C) 2026 fxd0h <weimaraner@gmail.com> -->
