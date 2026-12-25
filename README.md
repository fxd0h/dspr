![dspr: eight noisy sound waves pass through one filter together and come out smooth](https://raw.githubusercontent.com/fxd0h/dspr/main/docs/assets/banner.webp)

# dspr

[![crates.io](https://img.shields.io/crates/v/dspr)](https://crates.io/crates/dspr)
[![docs.rs](https://img.shields.io/docsrs/dspr)](https://docs.rs/dspr)
[![downloads](https://img.shields.io/crates/d/dspr)](https://crates.io/crates/dspr)
[![licence](https://img.shields.io/badge/licence-GPL--3.0--only-blue)](https://github.com/fxd0h/dspr/blob/main/LICENSE)
![platform](https://img.shields.io/badge/platform-64--bit%20Arm-black)

Audio filters that do one voice, or 4 or 8 voices in one call. The result is the same to the last bit whichever way you call them, so
a program can be tested, or a session replayed, by comparing bits.

This is a first, small version. The interface will change.

| module | what it does |
|---|---|
| `biquad` | second-order filter for equalizer bands, low-pass and high-pass |
| `one_pole` | the simplest low-pass |
| `envelope` | follows the level of a signal, as in a compressor or a meter |
| `comb` | feedback comb with a delay of up to 8 samples, which may lie between two samples |
| `design` | coefficients for `biquad`: low-pass, high-pass, peak |

Each of the first four has three forms:

- `plain` follows the formula line by line, to be read and to test against;
- `fast` is for one voice;
- `voices` is for several independent ones.

## Use

```bash
cargo add dspr
```

A low-pass on one voice. The state belongs to the voice and is kept from block to block:

```rust
use dspr::{biquad, design, BLOCK};

let low = design::low_pass(1000.0, 48000.0, 0.7071);
let mut state = [0.0; 4];
let mut block = [0.5f32; BLOCK];
for _ in 0..10 {
    block = [0.5; BLOCK];                       // the next 256 samples come in here
    biquad::fast(&mut block, &low, &mut state);
}
assert!((block[255] - 0.5).abs() < 1e-4);       // a steady value passes a low-pass unchanged
```

Four voices in one call, each with its own filter. The bits are those of four single calls:

```rust
use dspr::{biquad, design, BLOCK};

let filters = [200.0, 400.0, 800.0, 1600.0].map(|f| design::low_pass(f, 48000.0, 0.7071));
let input = [[1.0f32; BLOCK]; 4];
let (mut together, mut states) = (input, [[0.0; 4]; 4]);
biquad::voices(together.each_mut(), &filters, states.each_mut());

let (mut alone, mut state) = (input[2], [0.0; 4]);
biquad::fast(&mut alone, &filters[2], &mut state);
assert_eq!(alone, together[2]);
```

A simple compressor: the envelope follows the level (it rises in 5 ms and falls in 100 ms), and what is louder than the threshold is turned
down to a quarter of the excess in dB:

```rust
use dspr::{envelope, BLOCK};

let mut state = [0.0; 4];
let mut sound: [f32; BLOCK] = std::array::from_fn(|n| (n as f32 * 0.2).sin());
let mut level = sound.map(f32::abs);
envelope::fast(&mut level, 0.005, 0.1, &mut state);
for (x, level) in sound.iter_mut().zip(level) {
    let threshold = 0.25;
    if level > threshold {
        *x *= (level / threshold).powf(1.0 / 4.0 - 1.0);
    }
}
assert!(sound.iter().all(|x| x.abs() <= 1.0));
```

A comb, half of the output fed back. The second argument is the place in a ring of 8 samples, so the delay is 8 minus it, here 3 samples:

```rust
use dspr::{comb, BLOCK};

let mut ring = [0; 8];                          // the delay line
let mut block = [0.0f32; BLOCK];
block[0] = 1.0;
comb::fast(&mut block, 5.0, 0.5, &mut ring);
assert_eq!(block[..10], [0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.5, 0.0, 0.0, 0.25]);
```

## Limits

- 64-bit Arm only: it does not build for Intel and AMD processors yet. A portable form is planned. It was tested on macOS with an Apple M5 chip; 64-bit Arm Linux and
  Windows should work, but nobody has tried.
- A block is always 256 samples.
- `envelope` counts its times at 48 kHz.
- Nothing is allocated or locked. The floating-point mode of the thread is left as it is; the bits are the same in all forms for the same mode.
- Not-a-number values may differ in their bits between the forms.

## Where it comes from

The rounding rules of the four functions follow a description of an existing sound engine, written down as formulas; the code was written
from those formulas, in large part by Claude. The filter design uses Robert Bristow-Johnson's cookbook formulas.

## Licence

GNU General Public License, version 3 only (`GPL-3.0-only`). Copyright (C) 2026 fxd0h <weimaraner@gmail.com>

<!-- SPDX-License-Identifier: GPL-3.0-only
     Copyright (C) 2026 fxd0h <weimaraner@gmail.com> -->
