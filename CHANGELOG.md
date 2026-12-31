# Changes

## Not yet released

The bits of all results of 0.5.1 stay the same.

- New: `Loudness`, a loudness meter after ITU-R BS.1770 and EBU R 128, for up to 16 channels side by side: momentary, short-term, integrated with its gates, and range.

## 0.5.1

Only the documentation: the link to `Mixer` in the README opens its page. No code changed.

## 0.5.0

The bits of all results of 0.4.0 stay the same.

- New: `Resampler::following`, whose filter follows the speed of each voice at every sample. `Resampler::new` keeps its one filter: that is faster above the speed 1 and
  needs less memory.
- New: `Recording` and `Player`, for sounds in memory with halved copies: a fast voice takes hardly more time than a slow one. A loop may have any length; the copies take less than
  the sound itself.
- New: `Player::place`, `go_to_place` and `speed`, so that a second voice starts in step with a first one, and `Recording::sample_at`, which tells the sample in the loop.
- New: `Resampler::sharing` and `Player::sharing`, for more of them with the same tables.
- All of them have a C interface.
- Faster on x86-64: `Resampler` with 4 voices or more. The compiler had put their loop into a function without the vector instructions.
- Examples: an engine, a voice in step, a room with sends, six outputs, a passing car, the module `block`, the memory of each type, and a player in C and in Swift.
- The package holds the Apache licence and a notice for the numbers of `Ears`. The documentation shows which part needs which feature, the C interface among them.

## 0.4.0

The bits of all results of 0.3.0 stay the same.

- New: `Resampler`, for other sample rates and pitches, with a speed that may move, loops, and five qualities.
- New: `Matrix`, from N voices to any number of outputs. `Mixer` is now its form for two; programs need no change.
- New: `samples`, from and to whole numbers of 16 and 24 bits.
- New: `space`, for the volume over a distance, the Doppler effect and the direction of a sound.
- New: `AllPass` and `Reverb`.
- New: `Head` and `Ears`, for voices around a listener with headphones. The numbers of `Ears` come from the SADIE II database.
- New: `EarFilters`, one bank of filters for any number of `Ears`, for more than 16 voices.
- All of them have a C interface.
- New: `reset_voice` in every type with several voices, those of 0.3.0 too: one voice as new, the others as they were. In C `dspr_reset_voice` and its kind.

## 0.3.0

The bits of all results of 0.2.0 stay the same.

- New: the module `block`, with the feature `block` and on ARM64 only. Biquad, two equal biquads in a row, one-pole, envelope, comb and curve for blocks of
  exactly 256 samples, for one voice and for 4 or 8. The bits are not those of the types of the crate root: they follow the rounding rules of 0.0.1.
- `cargo bench --bench times --features block` measures it too.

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
