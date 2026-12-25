![dspr: eight noisy sound waves pass through one filter together and come out smooth](https://raw.githubusercontent.com/fxd0h/dspr/main/docs/assets/banner.webp)

# dspr

[![crates.io](https://img.shields.io/crates/v/dspr)](https://crates.io/crates/dspr)
[![docs.rs](https://img.shields.io/docsrs/dspr)](https://docs.rs/dspr)
[![downloads](https://img.shields.io/crates/d/dspr)](https://crates.io/crates/dspr)
[![check](https://github.com/fxd0h/dspr/actions/workflows/check.yml/badge.svg?branch=main)](https://github.com/fxd0h/dspr/actions/workflows/check.yml)
[![licence](https://img.shields.io/badge/licence-GPL--3.0--only-blue)](https://github.com/fxd0h/dspr/blob/main/LICENSE)
[![rust](https://img.shields.io/badge/rust-%E2%89%A5%201.88-orange)](https://github.com/fxd0h/dspr/blob/main/Cargo.toml)
![platform](https://img.shields.io/badge/ARM64%20%7C%20x86--64-macOS%20%7C%20Linux%20%7C%20Windows-black)

Sound functions in Rust that do 1, 2, 4, 8 or 16 voices in one call and give the same result to the last bit: on every machine,
in every block size, for a voice alone or beside others. So a test can compare sound by its bits, and a replay sounds exactly like the first time.

| | what it does |
|---|---|
| [`Biquad`](https://docs.rs/dspr/latest/dspr/struct.Biquad.html) | second-order filter for equalizer bands, low-pass, high-pass and more |
| [`design`](https://docs.rs/dspr/latest/dspr/design/index.html) | its settings: low-pass, high-pass, band-pass, notch, all-pass, peak, low and high shelf |
| [`OnePole`](https://docs.rs/dspr/latest/dspr/struct.OnePole.html) | the simplest low-pass, also for smoothing a control value |
| [`Envelope`](https://docs.rs/dspr/latest/dspr/struct.Envelope.html) | follows the level of a sound, as a meter or a compressor needs it |
| [`Comb`](https://docs.rs/dspr/latest/dspr/struct.Comb.html) | feedback comb with any delay, also between two samples |
| [`Curve`](https://docs.rs/dspr/latest/dspr/struct.Curve.html) | reads values from a drawn curve, such as volume over distance |

- No allocation, no lock and no wait while sound is processed. Only making a `Comb` or a `Curve` allocates.
- Every function has a plain form beside the fast one, to read and to test against.
- No dependencies.

## Use

```bash
cargo add dspr
```

A low-pass on one voice. The filter remembers what the next block needs:

```rust
use dspr::{design, frames, Biquad, Effect};

let mut filter = Biquad::<1>::new(design::low_pass(48000.0, 1000.0, design::FLAT));
let mut block = [0.5f32; 100];
for _ in 0..10 {
    block = [0.5; 100];                         // the next samples come in here
    filter.process(frames::of(&mut block));
}
assert!((block[99] - 0.5).abs() < 1e-4);        // a steady value passes a low-pass unchanged
```

Four voices in one call, each with its own filter. The bits are those of four single calls:

```rust
use dspr::{design, Biquad, Effect};

let settings = [200.0, 400.0, 800.0, 1600.0].map(|freq| design::low_pass(48000.0, freq, 1.0));
let mut together = Biquad::<4>::new(settings[0]);
for (voice, settings) in settings.iter().enumerate() {
    together.set(voice, *settings);
}
let mut four = [[1.0f32, 0.5, 0.25, -1.0]; 256]; // 256 frames with a sample of each voice
together.process(&mut four);

let mut third = [[0.25f32]; 256];
Biquad::<1>::new(settings[2]).process(&mut third);
assert!(four.iter().zip(&third).all(|(four, third)| four[2] == third[0]));
```

If each voice has a buffer of its own, `process_planar` takes them:

```rust
use dspr::{Comb, Effect};

let (mut left, mut right) = ([0.0f32; 480], [0.0f32; 480]);
left[0] = 1.0;
let mut echo = Comb::<2>::new(4800, 100.0, 0.5); // room for 4,800 samples, now 100, half goes back in
echo.process_planar([&mut left, &mut right]);
assert_eq!((left[100], left[200], left[300]), (1.0, 0.5, 0.25));
```

A program that puts three equalizer bands on a WAV file is in
[examples/equalize_wav.rs](https://github.com/fxd0h/dspr/blob/main/examples/equalize_wav.rs):

```bash
cargo run --release --example equalize_wav in.wav out.wav
```

## How it works

<img src="https://raw.githubusercontent.com/fxd0h/dspr/main/docs/assets/block.svg" alt="A block of frames goes through the fast or the plain form; settings and memory belong to each voice, and both forms leave the same bits" width="100%">

<img src="https://raw.githubusercontent.com/fxd0h/dspr/main/docs/assets/voices.svg" alt="One filter alone waits for its own last output most of the time; eight voices in two vectors take the same steps" width="100%">

[docs/how-it-works.md](https://github.com/fxd0h/dspr/blob/main/docs/how-it-works.md) explains both pictures, why the bits are the same, and
how that is tested.

## Where it runs

| processor | `process` uses | tested |
|---|---|---|
| ARM64 | NEON | macOS on an Apple M5; Linux and Windows on GitHub's machines |
| x86-64 with AVX2 and FMA (most since 2013) | the same loops with AVX2 | Linux on an Intel Core Ultra; Windows on GitHub's machines |
| others that Rust supports, with IEEE 754 numbers | the plain form | no |

## Limits

- The promise about the bits holds in the default floating-point mode. Many audio hosts switch their thread to "flush to zero"; then
  results below 1.2e-38, and what comes from them, may differ.
- Where a result is not a number (NaN), it is so everywhere, but its bits may differ.
- A NaN or an infinity in the input stays in a filter until `reset`.
- On Intel and AMD processors, numbers below 1.2e-38 can make a filter much slower while its sound dies away. dspr does not remove them.
- The filters use `f32`. At 48 kHz a low-pass at 20 Hz can miss its gain by 0.1 dB, and at 5 Hz by 2 dB.
- New settings take effect at once and may click. Settings that move smoothly are planned, and so are a C interface, a compressor, a limiter and
  a filter made for movement.
- This version makes no statement about its speed beside other libraries. The times are still being measured.

## Checks

`./check.sh` runs the word and format checks, clippy, all tests and the examples. `./check.sh --faults` also puts faults into a copy and expects the tests
to find each of them. GitHub runs the tests on macOS, Linux and Windows.

## Where it comes from

dspr began as five functions of another program. Their rounding rules followed a description of an existing sound engine, written down as
formulas. Three of those rules are still here: the step of the envelope, the interpolation of the comb, and the reading of the curve. The
biquad, the one-pole and all the rest were worked out anew. The code was written from formulas, in large part by Claude, an AI model;
no code of others was copied.

The filter design uses Robert Bristow-Johnson's "Cookbook formulae for audio EQ biquad filter coefficients".

## Contributing

See [CONTRIBUTING.md](https://github.com/fxd0h/dspr/blob/main/CONTRIBUTING.md). A sister project is [binkr](https://github.com/fxd0h/binkr), a
decoder for Bink video.

## Licence

GNU General Public License, version 3 only (`GPL-3.0-only`). See [LICENSE](https://github.com/fxd0h/dspr/blob/main/LICENSE).

Copyright (C) 2026 fxd0h <weimaraner@gmail.com>

<!-- SPDX-License-Identifier: GPL-3.0-only
     Copyright (C) 2026 fxd0h <weimaraner@gmail.com> -->
