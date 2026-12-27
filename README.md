![dspr: eight noisy sound waves pass through one filter together and come out smooth](https://raw.githubusercontent.com/fxd0h/dspr/main/docs/assets/banner.webp)

# dspr

[![crates.io](https://img.shields.io/crates/v/dspr)](https://crates.io/crates/dspr)
[![docs.rs](https://img.shields.io/docsrs/dspr)](https://docs.rs/dspr)
[![downloads](https://img.shields.io/crates/d/dspr)](https://crates.io/crates/dspr)
[![check](https://github.com/fxd0h/dspr/actions/workflows/check.yml/badge.svg?branch=main)](https://github.com/fxd0h/dspr/actions/workflows/check.yml)
[![licence](https://img.shields.io/badge/licence-GPL--3.0--only-blue)](https://github.com/fxd0h/dspr/blob/main/LICENSE)
[![rust](https://img.shields.io/badge/rust-%E2%89%A5%201.88-orange)](https://github.com/fxd0h/dspr/blob/main/Cargo.toml)
![platform](https://img.shields.io/badge/ARM64%20%7C%20x86--64-macOS%20%7C%20Linux%20%7C%20Windows-black)
[![API](https://img.shields.io/badge/API-Rust%20%7C%20C%20%7C%20C%2B%2B%20%7C%20Swift-informational)](https://github.com/fxd0h/dspr/blob/main/docs/c-api.md)

Sound functions in Rust that do 1, 2, 4, 8 or 16 voices in one call and give the same result to the last bit: on every machine,
in every block size, for a voice alone or beside others. So a test can compare sound by its bits, and a replay sounds exactly like the first time.

| | what it does |
|---|---|
| [`Biquad`](https://docs.rs/dspr/latest/dspr/struct.Biquad.html) | second-order filter for equalizer bands, low-pass, high-pass and more |
| [`design`](https://docs.rs/dspr/latest/dspr/design/index.html) | its settings: low-pass, high-pass, band-pass, notch, all-pass, peak, low and high shelf |
| [`Svf`](https://docs.rs/dspr/latest/dspr/struct.Svf.html) | second-order filter whose settings may move while it runs, for sweeps and wah |
| [`OnePole`](https://docs.rs/dspr/latest/dspr/struct.OnePole.html) | the simplest low-pass, also for smoothing a control value |
| [`Envelope`](https://docs.rs/dspr/latest/dspr/struct.Envelope.html) | follows the level of a sound, as a meter or a compressor needs it |
| [`Compressor`](https://docs.rs/dspr/latest/dspr/struct.Compressor.html) | turns loud parts down, with a soft knee, each voice alone or all together |
| [`Limiter`](https://docs.rs/dspr/latest/dspr/struct.Limiter.html) | keeps every sample at or below a ceiling; it hears a peak before it lets it out |
| [`Gain`](https://docs.rs/dspr/latest/dspr/struct.Gain.html), [`Mixer`](https://docs.rs/dspr/latest/dspr/struct.Mixer.html) | volume of each voice, and the way into a stereo sum, both moving without clicks |
| [`Matrix`](https://docs.rs/dspr/latest/dspr/struct.Matrix.html) | the same into 1 or any other number of outputs, with a gain for each voice in each |
| [`Resampler`](https://docs.rs/dspr/latest/dspr/struct.Resampler.html) | plays each voice at its own speed, which may move: other sample rates, other pitches; loops |
| [`Player`](https://docs.rs/dspr/latest/dspr/struct.Player.html), [`Recording`](https://docs.rs/dspr/latest/dspr/struct.Recording.html) | the same for sounds that lie in memory, with halved copies, so that fast voices cost little more than slow ones |
| [`samples`](https://docs.rs/dspr/latest/dspr/samples/index.html) | from and to whole numbers of 16 and 24 bits |
| [`space`](https://docs.rs/dspr/latest/dspr/space/index.html) | volume over distance, Doppler effect, and the direction of a sound for a listener who turns |
| [`Ears`](https://docs.rs/dspr/latest/dspr/struct.Ears.html), [`Head`](https://docs.rs/dspr/latest/dspr/struct.Head.html) | voices around a listener with headphones: with height, front and back, or left and right only; [`EarFilters`](https://docs.rs/dspr/latest/dspr/struct.EarFilters.html) for more than 16 voices |
| [`Reverb`](https://docs.rs/dspr/latest/dspr/struct.Reverb.html), [`AllPass`](https://docs.rs/dspr/latest/dspr/struct.AllPass.html) | a room for each voice, and the all-pass with a delay that such rooms are made of |
| [`Delay`](https://docs.rs/dspr/latest/dspr/struct.Delay.html) | delay that may lie between two samples and may move, for vibrato and chorus |
| [`Comb`](https://docs.rs/dspr/latest/dspr/struct.Comb.html) | feedback comb with any delay, also between two samples |
| [`Curve`](https://docs.rs/dspr/latest/dspr/struct.Curve.html) | reads values from a drawn curve, such as volume over distance |
| [`block`](https://docs.rs/dspr/latest/dspr/block/index.html) | functions for blocks of exactly 256 samples, quicker for filters of one voice; [ARM64 only](#blocks-of-256-samples-on-arm64) |

- No allocation, no lock and no wait while sound is processed. Only making an effect with a delay line or a table allocates.
- Every function has a plain form beside the fast one, to read and to test against.
- No dependencies. Usable from C, C++ and Swift.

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

A filter that sweeps, and a limiter for the sum:

```rust
use dspr::{design::SvfCoefficients, Effect, Limiter, Svf};

let at = |freq| SvfCoefficients::low_pass(48000.0, freq, 3.0);
let mut sweep = Svf::<2>::new(at(200.0));
sweep.move_to(0, at(8000.0), 48000);            // the left voice opens in one second
sweep.move_to(1, at(4000.0), 24000);            // the right one in half a second
let mut limiter = Limiter::<2>::new(48000.0, -1.0, 0.0015, 0.1);
limiter.link(true);                             // both sides go down together

let mut block = [[2.0f32, -2.0]; 480];
for _ in 0..50 {
    sweep.process(&mut block);
    limiter.process(&mut block);
}
assert!(block.iter().flatten().all(|x| x.abs() <= 0.8913)); // -1 dB
```

Two sounds that play at other speeds, one of them in a loop, into a room and around a listener with headphones:

```rust
use dspr::{space, Ears, Effect, Looped, Model, Quality, Resampler, Reverb, ReverbSettings};

let engine: Vec<f32> = (0..480).map(|n| (n as f32 * 0.0131).sin()).collect();
let mut speeds = Resampler::<2>::new(Quality::Good, 1.0);
speeds.move_to(0, 1.3, 4800);                   // the first voice rises to 1.3 times its pitch in 0.1 s
let mut ears = Ears::<2>::new(48000.0, Model::Ku100);
let mut room = Reverb::<2>::new(48000.0, 1.0, 0.01, ReverbSettings::default());

let sounds = [Looped { sound: &engine, start: 0, end: 480 }, Looped::once(&engine)];
let (mut at, mut voices, mut stereo) = ([0; 2], [[0.0f32; 2]; 256], [[0.0f32; 2]; 256]);
let (looks, up) = ([0.0, 1.0, 0.0], [0.0, 0.0, 1.0]); // the listener's head; give its turn for every block if it is known
for block in 0..100 {
    speeds.process_loops(&sounds, &mut at, &mut voices);
    let bird = [2.0, 5.0 - block as f64 / 10.0, 4.0];
    ears.move_to(0, space::direction([0.0; 3], looks, up, bird), 0.5, 256);
    stereo.fill([0.0; 2]);
    ears.add(&voices, &mut stereo);
    room.process(&mut voices);                  // now the reverb of both voices alone
}
assert!(stereo.iter().flatten().any(|y| *y != 0.0));
```

[examples/around.rs](https://github.com/fxd0h/dspr/blob/main/examples/around.rs) writes a file to hear `Ears` with headphones.

From C, C++ and Swift: see [docs/c-api.md](https://github.com/fxd0h/dspr/blob/main/docs/c-api.md).

```c
dspr_effect* filter = dspr_biquad_new(4, dspr_low_pass(48000, 1000, DSPR_FLAT));
dspr_process(filter, frames, frame_count);
dspr_free(filter);
```

A program that puts three equalizer bands on a WAV file is in
[examples/equalize_wav.rs](https://github.com/fxd0h/dspr/blob/main/examples/equalize_wav.rs):

```bash
cargo run --release --example equalize_wav in.wav out.wav
```

[examples/how_many_voices.rs](https://github.com/fxd0h/dspr/blob/main/examples/how_many_voices.rs) tells how many voices one core of your machine carries.

## One voice made new

When a voice gets another sound, `reset_voice` makes that one voice as new and leaves the others as they are, bit for bit:

```rust
use dspr::{Effect, Quality, Resampler, Comb};

let mut speeds = Resampler::<4>::new(Quality::Good, 1.0);
let mut echo = Comb::<4>::new(4800, 100.0, 0.5);
let (sound, mut block) = ([0.25f32; 1000], [[0.0f32; 4]; 256]);
speeds.process(&[&sound; 4], &mut block);
echo.process(&mut block);
speeds.reset_voice(2);                          // the third voice forgets what it has heard; its place begins anew
echo.reset_voice(2);
```

Every type with several voices has it, and in C `dspr_reset_voice` and its kind. It asks for no memory, so the thread of the sound may call it.

- The settings stay, and a move of them ends at its target.
- The voice's output falls to what a new voice gives. If it was loud this is heard as a click: fade it to silence first.
- A voice of a `Resampler` begins exactly on a sample, never between two. Set its place in the sound yourself.
- `Head` and `Ears` pass all voices together through filters. What a voice has already sent there cannot be taken out: it dies away within a few
  milliseconds.
- A linked `Compressor` or `Limiter` keeps its gain, which belongs to all voices; the limiter drops the voice's waiting sound.
- A `Limiter` that is not linked leaves a voice as one that has heard only silence, which is a new one to within the rounding of its running mean.

## Blocks of 256 samples on ARM64

A single voice in a filter mostly waits for its own last output. The module `block`, behind the feature of the same name, puts the formula of the biquad and
the one-pole into itself, so that four outputs come out of one step. It also has two equal biquads in a row (`cascade`), an envelope, a short comb and a curve.
`plain` and `fast` do one voice, `voices` does 4 or 8, each in a buffer of its own, and all give the same bits.

```bash
cargo add dspr --features block
```

```rust,ignore
use dspr::{block, design};

let low_pass = design::low_pass(48000.0, 1000.0, design::FLAT);
let mut state = [0.0; 4];                       // the memory of the filter is yours to keep
let mut sound = [0.5f32; 256];
block::biquad::fast(&mut sound, &low_pass, &mut state);
```

The price: its bits are not those of the types above, a block has 256 samples and no other number, and it exists on ARM64 only. Take the types above if a
program must run on other processors too, if its blocks have another length, or if the sound comes in frames. For two equal biquads in a row the module gains
little with one voice; use its `voices`.

Nanoseconds for one sample of one voice, measured like the table under [Speed](#speed), with less than one other core busy:

| | `plain` | `fast` | 4 voices | 8 voices |
|---|---|---|---|---|
| `block::biquad` | 0.85 | 0.85 | 0.28 | 0.28 |
| `block::cascade` | 2.03 | 1.98 | 0.55 | 0.40 |
| `block::one_pole` | 0.32 | 0.28 | 0.13 | 0.13 |
| `block::envelope` | 1.87 | 1.91 | 0.50 | 0.28 |
| `block::comb`, all taps at one place | 1.54 | 1.04 | 0.31 | 0.31 |
| `block::comb`, taps at many places | | | 0.42 | 0.82 |

One reading of a `block::curve` takes 2.2 ns. With one voice `block::one_pole` takes a third of the time of `OnePole` (0.82), and `block::biquad` 0.85 where
`Biquad` takes 1.00. With 8 voices `Biquad` is the faster one: 0.15 in frames, 0.24 with a buffer for each voice.

## How it works

<img src="https://raw.githubusercontent.com/fxd0h/dspr/main/docs/assets/block.svg" alt="A block of frames goes through the fast or the plain form; settings and memory belong to each voice, and both forms leave the same bits" width="100%">

<img src="https://raw.githubusercontent.com/fxd0h/dspr/main/docs/assets/voices.svg" alt="One filter alone waits for its own last output most of the time; eight voices in two vectors take the same steps" width="100%">

[docs/how-it-works.md](https://github.com/fxd0h/dspr/blob/main/docs/how-it-works.md) explains both pictures, why the bits are the same, and
how that is tested.

## Speed

<img src="https://raw.githubusercontent.com/fxd0h/dspr/main/docs/assets/times.svg" alt="Bars with the times of a biquad for 1, 4, 8 and 16 voices, dspr beside Apple's Accelerate and the crate biquad" width="100%">

- For one voice Apple's Accelerate is faster than dspr: about 1.4 times for one filter, and about 2 times for four filters in a row.
- From 4 voices on dspr is faster than Accelerate's filter for many channels. With 8 voices it takes 2.6 times less time for one filter, and 3.1
  times less for four in a row. With a buffer for each voice it is 1.7 times less for one filter.
- Accelerate has much that dspr does not, above all Fourier transforms.
- The bits of Accelerate's results depended on the pieces: 4,096 samples in one call and in calls of 1 or 7 samples differed in most samples, while
  calls of 64 and 256 gave the same bits. Its two filter functions differ from each other too. That is no fault, but it is what dspr avoids.
- More voices at once make each voice cheaper, except for the gain, the delay and the long comb, which are fast for one voice already.

<!-- times -->
Nanoseconds for one sample of one voice: the median of 31 rounds, on one core of an Apple M5 Max (macOS 27.3, normal power mode, Rust 1.99), in blocks of 256 samples at 48 kHz. Other programs used about 1.5 of the 18 cores. The times of dspr include a copy of the input, since it works in place.

| biquad | 1 voice | 2 | 4 | 8 | 16 |
|---|---|---|---|---|---|
| dspr, frames | 0.97 | 0.50 | 0.27 | 0.15 | 0.12 |
| dspr, a buffer for each voice | 1.02 | 0.59 | 0.35 | 0.24 | 0.22 |
| Accelerate `vDSP_biquad` | 0.69 |  |  |  |  |
| Accelerate `vDSP_biquadm` | 0.77 | 1.16 | 0.43 | 0.40 | 0.39 |
| crate `biquad` 0.6 | 1.75 |  |  |  |  |
| **four filters in a row:** dspr, frames | 3.42 | 1.69 | 0.88 | 0.50 | 0.39 |
| Accelerate `vDSP_biquad`, 4 sections | 2.17 |  |  |  |  |
| Accelerate `vDSP_biquadm`, 4 sections | 1.72 | 2.29 | 1.57 | 1.55 | 1.56 |

| other effects, frames | 1 voice | 2 | 4 | 8 | 16 |
|---|---|---|---|---|---|
| OnePole | 0.78 | 0.42 | 0.23 | 0.14 | 0.09 |
| Svf | 2.57 | 1.32 | 0.68 | 0.39 | 0.23 |
| Svf, moving | 2.69 | 1.39 | 0.73 | 0.42 | 0.43 |
| Envelope | 1.80 | 0.92 | 0.48 | 0.27 | 0.16 |
| Compressor | 3.91 | 2.09 | 1.17 | 1.11 | 1.01 |
| Limiter, 1.5 ms ahead | 4.84 | 2.58 | 1.38 | 0.80 | 0.58 |
| Gain | 0.09 | 0.18 | 0.12 | 0.08 | 0.06 |
| Mixer | 0.62 | 0.34 | 0.19 | 0.14 | 0.11 |
| Delay, 1000.5 samples | 0.53 | 0.54 | 0.64 | 0.79 | 0.88 |
| Delay, moving | 3.06 | 1.24 | 1.07 | 1.23 | 1.82 |
| Comb, 1000.5 samples | 0.32 | 0.37 | 0.37 | 0.42 | 0.44 |
| Comb, 2.5 samples | 1.41 | 0.83 | 0.74 | 0.69 | 0.93 |
<!-- end of times -->

What came with 0.4 was measured later, on another machine: one core of an Apple M5 Pro at 4.3 GHz, high power mode, Rust 1.99, with no other job
running. Each number is the median of five runs, each the median of 31 rounds; most runs lay within 1 % of each other, the widest within 11 %.
The same unit; do not compare these numbers closely with those above.

| 0.4 | 1 voice | 2 | 4 | 8 | 16 |
|---|---|---|---|---|---|
| Resampler, Linear | 0.66 | 0.64 | 0.60 | 0.62 | 0.62 |
| Resampler, Cubic | 0.74 | 0.71 | 0.69 | 0.69 | 0.69 |
| Resampler, Quick | 1.13 | 1.10 | 1.07 | 1.08 | 1.08 |
| Resampler, Good | 1.99 | 2.00 | 1.88 | 1.89 | 1.90 |
| Resampler, Fine | 5.94 | 5.97 | 5.64 | 5.75 | 5.89 |
| Resampler, Good, twice as fast | 2.06 | 3.03 | 3.35 | 3.63 | 3.77 |
| Resampler, Good, speed moving | 2.28 | 2.32 | 2.24 | 2.26 | 2.25 |
| Resampler, Good, voices in step | 1.99 | 1.62 | 1.24 | 1.23 | 1.22 |
| Matrix, to 1 | 0.55 | 0.31 | 0.18 | 0.09 | 0.06 |
| Matrix, to 6 | 0.90 | 0.83 | 0.59 | 0.43 | 0.35 |
| AllPass, 1000 samples | 0.27 | 0.33 | 0.32 | 0.38 | 0.38 |
| Reverb | 1.68 | 1.86 | 1.05 | 1.09 | 1.12 |
| Head | 1.63 | 1.14 | 0.87 | 0.76 | 0.69 |
| Head, moving | 2.61 | 2.07 | 1.78 | 1.63 | 1.57 |
| Ears | 16.00 | 8.51 | 4.65 | 2.77 | 1.86 |
| Ears, moving | 16.96 | 9.48 | 5.69 | 3.83 | 2.91 |

A resampler costs the same for each voice, since each has a place of its own; voices that stand at the same place and speed share their weights and
cost less. The filters of `Ears` run once for all its voices, so one voice alone is dear: 16 voices in one call take less than twice the time of one.
With one bank of filters (`EarFilters`) for many `Ears`, a voice costs 1.44 with 32 voices, 1.23 with 64 and 1.13 with 128; moving, 2.55, 2.33 and 2.21.

The filter that follows the speed, on the same kind of machine with nothing else running, median of 5 runs. 16 voices, each at its own speed, which moves; in the last column all of them
have the same one.

| nanoseconds for a sample of one voice, at the speed | 0.919 | 1.5 | 3.3 | 4.7 | 8 | 4.7, one pace |
|---|---|---|---|---|---|---|
| `Resampler::following`, Quick | 1.13 | 3.27 | 4.46 | 5.53 | 8.28 | 2.42 |
| `Player`, Quick | 1.10 | 3.37 | 3.39 | 3.38 | 3.35 | 1.29 |
| `Resampler::following`, Good | 2.37 | 5.68 | 10.52 | 13.83 | 22.75 | 6.28 |
| `Player`, Good | 2.11 | 5.71 | 6.12 | 5.20 | 6.99 | 2.08 |
| `Resampler::following`, Fine | 6.17 | 16.39 | 34.75 | 49.70 | 71.63 | 16.79 |
| `Player`, Fine | 5.54 | 16.40 | 19.56 | 14.73 | 16.73 | 4.91 |

| one sample | |
|---|---|
| `samples::from_i16` | 0.05 |
| `samples::to_i16` | 0.31 |
| `samples::from_i24` | 0.24 |
| `samples::to_i24` | 0.41 |
| `samples::from_i24_in_32` | 0.05 |
| `samples::to_i24_in_32` | 0.31 |

Measure on your own machine with `cargo bench --bench times`.

## Where it runs

| processor | `process` uses | tested |
|---|---|---|
| ARM64 | NEON | macOS on an Apple M5; Linux and Windows on GitHub's machines |
| x86-64 with AVX2 and FMA (most since 2013) | the same loops with AVX2 | Linux on an Intel Core Ultra; Windows on GitHub's machines |
| others that Rust supports, with IEEE 754 numbers | the plain form | no |

## Limits

- The module `block` runs on ARM64 only and has bits of its own. In exchange its forms agree in every floating-point mode, also with "flush to zero".
  The other lines here are about the types of the crate root.
- The promise about the bits holds in the default floating-point mode. Many audio hosts switch their thread to "flush to zero"; then
  results below 1.2e-38, and what comes from them, may differ.
- Where a result is not a number (NaN), it is so everywhere, but its bits may differ.
- A NaN or an infinity in the input stays in a filter until `reset`.
- On Intel and AMD processors, numbers below 1.2e-38 can make a filter much slower while its sound dies away. dspr does not remove them.
- The filters use `f32`. At 48 kHz a `Biquad` low-pass at 20 Hz can miss its gain by 0.1 dB, and at 5 Hz by 2 dB. `Svf` does not have this
  fault.
- New settings of `Biquad`, `OnePole`, `Envelope`, `Comb`, `Compressor` and `Limiter` take effect at once. `Svf`, `Gain`, `Delay`, `Mixer`,
  `Matrix`, `Resampler`, `Reverb`, `Head` and `Ears` can move to theirs.
- The compressor and the limiter look at the samples, not at the wave between them, whose peaks can be higher.
- There is no Fourier transform and no convolution reverb. For the first see the crate [realfft](https://crates.io/crates/realfft).
- The filter of `Resampler::new` is made for one fastest speed and is dull at slower ones; that of `Resampler::following` follows the speed, for more time and memory. Above the
  fastest speed high tones fold back. `Linear` and `Cubic` have no such filter. The largest error of any quality is
  in the documentation of [`Quality`](https://docs.rs/dspr/latest/dspr/enum.Quality.html).
- `Ears` uses the measured heads of two dummies. No head fits everybody, and with headphones front, back and height are what listeners mistake most. How
  well it works has been compared with the measurements, not with listeners. `Head` is a ball: it knows left and right only.
- A voice of `Head` or `Ears` that moves costs more than one that stands, and one whose delay changes by more than 1/128 of a sample from one output
  to the next costs more again.
- `samples` rounds to the nearest number and adds no dither. The matrix in C has 1, 2, 4, 6 or 8 outputs.
- The size of a `Reverb` belongs to all its voices and cannot change while it runs.

## Checks

`./check.sh` runs the word and format checks, clippy, all tests and the examples. `./check.sh --faults` also puts faults into a copy and expects the tests
to find each of them. GitHub runs the tests on macOS, Linux and Windows, and the planted faults on Linux ARM64 in parts side by side.

## Where it comes from

dspr began as five functions of another program. Their rounding rules followed a description of an existing sound engine, written down as
formulas. Three of those rules are still in the types of the crate root: the step of the envelope, the interpolation of the comb, and the reading of the
curve. Their biquad, their one-pole and all the rest were worked out anew. The module `block` goes back to that description: all its functions, the cascade
too, round as it says. The code was written from formulas, in large part by Claude, an AI model;
no code of others was copied. The tables of `Ears` are worked out from the SADIE II database, Copyright 2018, University of York, under the
[Apache License 2.0](https://www.apache.org/licenses/LICENSE-2.0), by `tools/ears.py`; C. Armstrong, L. Thresh, D. Murphy and G. Kearney, "A Perceptual
Evaluation of Individual and Non-Individual HRTFs: A Case Study of the SADIE II Database".

Formulas come from these texts, named again where they are used: Robert Bristow-Johnson, "Cookbook formulae for audio EQ biquad filter
coefficients"; Andrew Simper, "Solving the continuous SVF equations using trapezoidal integration and equivalent currents"; D. Giannoulis, M.
Massberg and J. D. Reiss, "Digital Dynamic Range Compressor Design"; S. Boldo and G. Melquiond, "Emulation of a FMA and correctly rounded
sums"; J. O. Smith and P. Gossett, "A Flexible Sampling-Rate Conversion Method"; M. R. Schroeder, "Natural Sounding Artificial Reverberation"; J.-M. Jot and A.
Chaigne, "Digital delay networks for designing artificial reverberators"; J. Dattorro, "Effect Design, Part 1"; C. P. Brown and R. O. Duda, "A Structural Model for Binaural
Sound Synthesis"; D. J. Kistler and F. L. Wightman, "A model of head-related transfer functions based on principal components analysis and minimum-phase
reconstruction".

## Contributing

See [CONTRIBUTING.md](https://github.com/fxd0h/dspr/blob/main/CONTRIBUTING.md). A sister project is [binkr](https://github.com/fxd0h/binkr), a
decoder for Bink video.

## Licence

GNU General Public License, version 3 only (`GPL-3.0-only`). See [LICENSE](https://github.com/fxd0h/dspr/blob/main/LICENSE).

Copyright (C) 2026 fxd0h <weimaraner@gmail.com>

<!-- SPDX-License-Identifier: GPL-3.0-only
     Copyright (C) 2026 fxd0h <weimaraner@gmail.com> -->
