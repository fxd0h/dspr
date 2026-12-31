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

This page is for `dspr` 0.5.1. Coming from 0.1? See [what is new](#what-is-new-since-01).

| | what it does |
|---|---|
| [`Biquad`](https://docs.rs/dspr/latest/dspr/struct.Biquad.html) | second-order filter for equalizer bands, low-pass, high-pass and more |
| [`design`](https://docs.rs/dspr/latest/dspr/design/index.html) | its settings: low-pass, high-pass, band-pass, notch, all-pass, peak, low and high shelf |
| [`Svf`](https://docs.rs/dspr/latest/dspr/struct.Svf.html) | second-order filter whose settings may move while it runs, for sweeps and wah |
| [`OnePole`](https://docs.rs/dspr/latest/dspr/struct.OnePole.html) | the simplest low-pass, also for smoothing a control value |
| [`Envelope`](https://docs.rs/dspr/latest/dspr/struct.Envelope.html) | follows the level of a sound, as a meter or a compressor needs it |
| [`Compressor`](https://docs.rs/dspr/latest/dspr/struct.Compressor.html) | turns loud parts down, with a soft knee, each voice alone or all together |
| [`Loudness`](https://docs.rs/dspr/latest/dspr/struct.Loudness.html) | how loud a programme is, after ITU-R BS.1770 and EBU R 128: momentary, short-term, integrated with its gates, and range |
| [`Limiter`](https://docs.rs/dspr/latest/dspr/struct.Limiter.html) | keeps every sample at or below a ceiling; it hears a peak before it lets it out |
| [`Gain`](https://docs.rs/dspr/latest/dspr/struct.Gain.html), [`Mixer`](https://docs.rs/dspr/latest/dspr/type.Mixer.html) | volume of each voice, and the way into a stereo sum, both moving without clicks |
| [`Matrix`](https://docs.rs/dspr/latest/dspr/struct.Matrix.html) | the same into 1 or any other number of outputs, with a gain for each voice in each |
| [`Resampler`](https://docs.rs/dspr/latest/dspr/struct.Resampler.html) | plays each voice at its own speed, which may move: other sample rates, other pitches; loops |
| [`Player`](https://docs.rs/dspr/latest/dspr/struct.Player.html), [`Recording`](https://docs.rs/dspr/latest/dspr/struct.Recording.html) | the same for sounds that lie in memory, with halved copies: above the speed 1.5 a voice costs about the same at any speed |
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

```toml
[dependencies]
dspr = "0.5"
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

An engine in a loop, whose speed goes from 1 to 4.7. The recording knows the fastest speed from the start; making it takes memory and time, so do that outside of
the audio thread. A second voice then joins the first one in step:

```rust
use dspr::{Player, Quality, Recording};

let engine: Vec<f32> = (0..4801).map(|n| (n as f32 * 40.0 / 4801.0 * std::f32::consts::TAU).sin()).collect();
let recording = Recording::new(&engine, 0, 4801, 4.7); // the whole sound is the loop
let mut player = Player::<2>::new(Quality::Good, 1.0);
player.move_to(0, 4.7, 24000);                  // half a second to get there
let mut block = [[0.0f32; 2]; 256];
for _ in 0..100 {
    player.process(&[&recording, &recording], &mut block);
}
player.move_to(1, player.speed(0), 0);
player.go_to_place(1, player.place(0));         // a cut: it clicks if the second voice was loud
player.process(&[&recording, &recording], &mut block);
assert!(block.iter().all(|[first, second]| first == second));
```

A sound that comes in piece by piece, from a file or a net, goes through `Resampler::following`, whose filter follows the speed as well:

```rust
use dspr::{Quality, Resampler};

let mut resampler = Resampler::<1>::following(Quality::Good, 1.0, 4.7);
resampler.move_to(0, 4.7, 24000);
let (mut waiting, mut block) = (Vec::new(), [[0.0f32]; 256]);
for _ in 0..100 {
    let wanted = resampler.needs(0, block.len());
    while waiting.len() < wanted {
        waiting.push(0.25f32);                  // the next sample of the stream
    }
    let [taken] = resampler.process(&[&waiting], &mut block);
    waiting.drain(..taken);
}
assert!((block[255][0] - 0.25).abs() < 1e-4);
```

A car that passes: its volume over the distance, its pitch, and its place between left and right. One room gets a share of it, through a second mixer:

```rust
use dspr::{pan, space, Effect, Mixer, Player, Quality, Recording, Reverb, ReverbSettings};

let hum: Vec<f32> = (0..4800).map(|n| (n as f32 * 0.0131).sin()).collect();
let recording = Recording::new(&hum, 0, 4800, 1.2);
let mut player = Player::<1>::new(Quality::Good, 1.0);
let (mut dry, mut send) = (Mixer::<1>::new([0.0; 2]), Mixer::<1>::new([0.3; 2]));
let mut room = Reverb::<2>::new(48000.0, 1.0, 0.015, ReverbSettings::default());
for block in 0..375 {
    let car = [30.0 * (block as f64 / 187.5 - 1.0), 4.0, 0.0]; // metres; it drives to the right, 4 m in front of us
    let pitch = space::doppler(space::SOUND, [0.0; 3], [0.0; 3], car, [30.0, 0.0, 0.0]);
    let seen = space::seen_from([0.0; 3], [1.0, 0.0, 0.0], car);
    let volume = space::Distance::default().gain(seen.distance) as f32;
    player.move_to(0, pitch, 256);
    dry.move_to(0, pan(seen.side).map(|side| side * volume), 256);

    let (mut voice, mut stereo, mut wet) = ([[0.0f32]; 256], [[0.0f32; 2]; 256], [[0.0f32; 2]; 256]);
    player.process(&[&recording], &mut voice);
    dry.add(&voice, &mut stereo);
    send.add(&voice, &mut wet);
    room.process(&mut wet);                     // add it to the stereo sound
}
```

`Matrix` does the same for any number of outputs, here six:

```rust
use dspr::Matrix;

let mut matrix = Matrix::<2, 6>::new([0.0, 0.0, 1.0, 0.25, 0.0, 0.0]); // both voices in the centre, a quarter to the low one
matrix.move_to(1, [0.0, 0.0, 0.0, 0.25, 0.0, 1.0], 256);               // the second one goes to the right behind
let mut sum = [[0.0f32; 6]; 256];
matrix.add(&[[0.5, 0.25]; 256], &mut sum);
assert_eq!(sum[255], [0.0, 0.0, 0.5, 0.1875, 0.0, 0.25]);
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

From C, C++ and Swift: see [docs/c-api.md](https://github.com/fxd0h/dspr/blob/main/docs/c-api.md).

```c
dspr_effect* filter = dspr_biquad_new(4, dspr_low_pass(48000, 1000, DSPR_FLAT));
dspr_process(filter, frames, frame_count);
dspr_free(filter);
```

Whole programs are in [examples](https://github.com/fxd0h/dspr/tree/main/examples). Those that end in `.wav` write a file to listen to:

| `cargo run --release --example ...` | |
|---|---|
| `engine -- out.wav` | an engine whose speed follows the pedal, with `Player` and with `Resampler::following` |
| `in_step` | a voice that joins another one, to the last bit |
| `around -- out.wav` | noise around the head and over it, for headphones |
| `room -- out.wav` | four voices with sends of their own into one reverb |
| `outputs` | `Matrix` to six loudspeakers |
| `passing_car -- out.wav` | distance, Doppler effect and direction |
| `equalize_wav -- in.wav out.wav` | three equalizer bands on a file |
| `block --features block` | the module `block`, on ARM64 |
| `how_many_voices` | how many voices one core of your machine carries |
| `how_much_memory` | what each type asks for |

For C and C++ there are `c_example.c` and `c_player.c`, for Swift `example.swift` and `player.swift`.

## Which one to take

| for | take | because |
|---|---|---|
| a sound at one speed for good, such as from 44.1 to 48 kHz | `Resampler::new` | one table made for that speed: the least time and memory |
| speeds from 0 to 1 | `Resampler::new(quality, 1.0)` | nothing folds back there, so no filter has to follow |
| speeds that go above 1 and come back, sound in pieces | `Resampler::following` | full band at each speed. With `new` made for 4.7, a tone of 10 kHz played at the speed 1 loses 92 dB (Good) |
| the same, sound in memory | `Recording` and `Player` | the same sound for much less time above 2, but the recording takes up to twice the memory of the sound |
| voices into a stereo sum | `Mixer`, with `pan` | |
| voices into 1, 6 or any other number of outputs, sends | `Matrix` | |
| headphones, left and right only | `Head` | a ball for a head: 1.59 ns for one voice |
| headphones with height, front and back | `Ears` | a measured head. 15.95 ns for one voice alone, 1.84 for each of 16 |
| headphones, more than 16 voices | `Ears` with one `EarFilters` | the filters run once for all |
| a room | `Reverb`, one with two voices as a send | |
| a room of your own design | `AllPass`, `Comb`, `Delay` | |
| one voice on ARM64 in blocks of 256 | `block` | other bits, see [below](#blocks-of-256-samples-on-arm64) |

## What is new since 0.1

0.1 had `Biquad`, `OnePole`, `Envelope`, `Comb`, `Curve` and `design`. Programs for it need no change, and the bits of its results are still the same.

- 0.2: `Svf`, `Gain`, `Mixer`, `Delay`, `Compressor`, `Limiter`, and the interface for C, C++ and Swift.
- 0.3: the module `block`.
- 0.4: `Resampler`, `Matrix`, `samples`, `space`, `AllPass`, `Reverb`, `Head`, `Ears` and `EarFilters`, and `reset_voice` everywhere.
- 0.5: `Resampler::following`, `Recording` and `Player`.

0.2 to 0.4 were not on crates.io. [CHANGELOG.md](https://github.com/fxd0h/dspr/blob/main/CHANGELOG.md) has the details.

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

```rust
#[cfg(all(feature = "block", target_arch = "aarch64"))]
{
    use dspr::{block, design};

    let low_pass = design::low_pass(48000.0, 1000.0, design::FLAT);
    let mut state = [0.0; 4];                   // the memory of the filter is yours to keep
    let mut sound = [0.5f32; 256];
    block::biquad::fast(&mut sound, &low_pass, &mut state);
}
```

The price: its bits are not those of the types above, a block has 256 samples and no other number, and it exists on ARM64 only. Take the types above if a
program must run on other processors too, if its blocks have another length, or if the sound comes in frames. For two equal biquads in a row the module gains
little with one voice; use its `voices`.

Nanoseconds for one sample of one voice, measured with the tables under [Speed](#speed):

| | `plain` | `fast` | 4 voices | 8 voices |
|---|---|---|---|---|
| `block::biquad` | 0.84 | 0.82 | 0.28 | 0.27 |
| `block::cascade` | 1.93 | 1.90 | 0.54 | 0.40 |
| `block::one_pole` | 0.32 | 0.27 | 0.13 | 0.13 |
| `block::envelope` | 1.77 | 1.79 | 0.49 | 0.28 |
| `block::comb`, all taps at one place | 1.46 | 0.98 | 0.30 | 0.30 |
| `block::comb`, taps at many places | | | 0.41 | 0.79 |

With one voice `block::one_pole` takes 0.27 where `OnePole` takes 0.77, and `block::biquad` 0.82 where `Biquad` takes
0.98. With 8 voices `Biquad` is the faster one: 0.15 in frames, 0.24 with a buffer for each voice.

## How it works

<img src="https://raw.githubusercontent.com/fxd0h/dspr/main/docs/assets/block.svg" alt="A block of frames goes through the fast or the plain form; settings and memory belong to each voice, and both forms leave the same bits" width="100%">

<img src="https://raw.githubusercontent.com/fxd0h/dspr/main/docs/assets/voices.svg" alt="One filter alone waits for its own last output most of the time; eight voices in two vectors take the same steps" width="100%">

[docs/how-it-works.md](https://github.com/fxd0h/dspr/blob/main/docs/how-it-works.md) explains both pictures, why the bits are the same, and
how that is tested.

## Speed

<img src="https://raw.githubusercontent.com/fxd0h/dspr/main/docs/assets/times.svg" alt="Bars with the times of a biquad for 1, 4, 8 and 16 voices, dspr beside Apple's Accelerate and the crate biquad" width="100%">

- For one voice Apple's Accelerate is faster than dspr: 1.4 times for one filter, and 2.0 times for four filters in a row.
- From 4 voices on dspr is faster than Accelerate's filter for many channels. With 8 voices it takes 2.6 times less time for one filter, and 3.2
  times less for four in a row. With a buffer for each voice it is 1.7 times less for one filter.
- Accelerate has much that dspr does not, above all Fourier transforms.
- The bits of Accelerate's results depended on the pieces: 4,096 samples in one call and in calls of 1 or 7 samples differed in most samples, while
  calls of 64 and 256 gave the same bits. Its two filter functions differ from each other too. That is no fault, but it is what dspr avoids.
- More voices at once make each voice cheaper, except for the gain, the delays and the resamplers, which are as fast for one.

All times here are nanoseconds for one sample of one voice, in blocks of 256 samples, on one core of an Apple M5 Pro at 4.2 to 4.6 GHz with no other job running (macOS 27.3, high power
mode, Rust 1.98). Each is the median of five runs, and each run the median of 31 rounds. For 446 of the 450 numbers taken the runs lie within 10 % of each other. The times of dspr include a copy of the input, since it works in place. At 48 kHz a sample lasts 20,833 ns.

| biquad | 1 voice | 2 | 4 | 8 | 16 |
|---|---|---|---|---|---|
| dspr, frames | 0.98 | 0.50 | 0.27 | 0.15 | 0.12 |
| dspr, a buffer for each voice | 1.06 | 0.59 | 0.34 | 0.24 | 0.22 |
| Accelerate `vDSP_biquad` | 0.68 |  |  |  |  |
| Accelerate `vDSP_biquadm` | 0.76 | 1.13 | 0.42 | 0.39 | 0.39 |
| crate `biquad` 0.6 | 1.80 |  |  |  |  |
| **four filters in a row:** dspr, frames | 3.40 | 1.68 | 0.88 | 0.49 | 0.38 |
| Accelerate `vDSP_biquad`, 4 sections | 2.16 |  |  |  |  |
| Accelerate `vDSP_biquadm`, 4 sections | 1.72 | 2.27 | 1.56 | 1.55 | 1.55 |

| other effects, frames | 1 voice | 2 | 4 | 8 | 16 |
|---|---|---|---|---|---|
| OnePole | 0.77 | 0.41 | 0.23 | 0.14 | 0.09 |
| Svf | 2.52 | 1.31 | 0.68 | 0.39 | 0.23 |
| Svf, moving | 2.70 | 1.41 | 0.72 | 0.42 | 0.42 |
| Envelope | 1.76 | 0.92 | 0.48 | 0.27 | 0.16 |
| Compressor | 3.75 | 1.95 | 1.11 | 1.05 | 0.96 |
| Limiter, 1.5 ms ahead | 4.67 | 2.58 | 1.39 | 0.83 | 0.60 |
| Gain | 0.09 | 0.17 | 0.11 | 0.08 | 0.06 |
| Mixer | 0.61 | 0.34 | 0.19 | 0.14 | 0.11 |
| Matrix, to 1 | 0.54 | 0.31 | 0.18 | 0.09 | 0.06 |
| Matrix, to 6 | 0.88 | 0.83 | 0.59 | 0.42 | 0.35 |
| Delay, 1000.5 samples | 0.54 | 0.55 | 0.64 | 0.80 | 0.86 |
| Delay, moving | 3.06 | 1.21 | 1.06 | 1.23 | 1.97 |
| Comb, 1000.5 samples | 0.32 | 0.38 | 0.36 | 0.41 | 0.45 |
| Comb, 2.5 samples | 1.39 | 0.82 | 0.72 | 0.68 | 0.89 |
| AllPass, 1000 samples | 0.27 | 0.33 | 0.33 | 0.37 | 0.37 |
| Reverb | 1.68 | 1.88 | 1.05 | 1.09 | 1.12 |
| Head | 1.59 | 1.11 | 0.85 | 0.75 | 0.68 |
| Head, moving | 2.56 | 2.00 | 1.72 | 1.56 | 1.50 |
| Ears | 15.95 | 8.46 | 4.59 | 2.77 | 1.84 |
| Ears, moving | 16.84 | 9.34 | 5.58 | 3.82 | 2.88 |

The filters of `Ears` run once for all its voices, so one voice alone is dear. With one bank of filters (`EarFilters`) for many `Ears`, a voice costs
1.42 with 32 voices, 1.22 with 64 and 1.11 with 128; moving, 2.47, 2.27 and 2.16.

### Sounds at other speeds

`Resampler::new`, each voice at a speed of its own near 0.92, as from 44.1 to 48 kHz:

| | 1 voice | 2 | 4 | 8 | 16 |
|---|---|---|---|---|---|
| Linear | 0.75 | 0.73 | 0.71 | 0.71 | 0.72 |
| Cubic | 0.89 | 0.86 | 0.84 | 0.84 | 0.84 |
| Quick | 1.08 | 1.07 | 1.05 | 1.05 | 1.05 |
| Good | 1.93 | 1.88 | 1.85 | 1.86 | 1.87 |
| Fine | 5.53 | 5.44 | 5.41 | 5.47 | 5.62 |
| Good, twice as fast | 2.04 | 2.85 | 3.25 | 3.46 | 3.59 |
| Good, moving | 2.20 | 2.15 | 2.13 | 2.14 | 2.13 |
| Good, voices in step | 1.93 | 1.59 | 1.23 | 1.23 | 1.24 |

Voices that stand at the same place and speed share their weights and cost less.

The filter that follows the speed, 16 voices in one call. The first five columns are for speeds that move, one for each voice. In "standing" each voice keeps its own speed, and in
"in step" all have the same one:

| at the speed | 0.92 | 1.5 | 3.3 | 4.7 | 8 | 4.7, standing | 4.7, in step |
|---|---|---|---|---|---|---|---|
| `Resampler::following`, Quick | 1.09 | 3.28 | 4.54 | 5.57 | 8.30 | 3.22 | 1.72 |
| `Player`, Quick | 1.04 | 3.45 | 3.41 | 3.40 | 3.35 | 1.79 | 1.02 |
| `Resampler::following`, Good | 2.28 | 5.56 | 10.49 | 13.75 | 22.70 | 8.34 | 4.16 |
| `Player`, Good | 2.08 | 5.59 | 5.90 | 5.06 | 6.66 | 3.19 | 1.46 |
| `Resampler::following`, Fine | 6.03 | 16.85 | 34.90 | 49.89 | 69.61 | 25.33 | 10.45 |
| `Player`, Fine | 5.43 | 16.28 | 19.63 | 14.93 | 17.11 | 9.45 | 3.95 |

The same on x86-64, at speeds that stand still: one core of an Intel Core Ultra 7 155H on Linux with AVX2. Other programs ran beside it, so this is the processor time of the
thread, the least of 60 rounds, the mean of two runs. The first number is for one voice, the second for each of 16.

| at the speed | 1.5 | 1.9 | 1.95 | 4.7 |
|---|---|---|---|---|
| `Resampler::new`, made for it, Quick | 3.15, 3.26 | 3.17, 3.26 | 3.16, 3.25 | 4.59, 4.65 |
| `Resampler::following`, Quick | 3.24, 3.57 | 3.25, 3.62 | 3.26, 3.62 | 4.56, 4.99 |
| `Player`, Quick | 3.38, 3.62 | 3.36, 3.67 | 6.14, 3.83 | 3.44, 3.88 |
| `Resampler::new`, made for it, Good | 4.53, 4.65 | 4.92, 5.23 | 5.02, 5.22 | 11.02, 12.53 |
| `Resampler::following`, Good | 4.47, 5.10 | 5.17, 5.90 | 5.17, 5.86 | 11.08, 11.51 |
| `Player`, Good | 4.72, 4.96 | 5.17, 5.78 | 9.02, 6.08 | 4.18, 5.09 |

A voice whose speed stands still keeps a table made for it, so it costs what a filter for one speed costs. A `Player` reads two copies while its speed lies in the last sixteenth
before 2, 4 or 8, and there it costs more: that is the column 1.95.

### Whole numbers

| one sample | |
|---|---|
| `samples::from_i16` | 0.05 |
| `samples::to_i16` | 0.25 |
| `samples::from_i24` | 0.24 |
| `samples::to_i24` | 0.35 |
| `samples::from_i24_in_32` | 0.06 |
| `samples::to_i24_in_32` | 0.23 |

Measure on your own machine with `cargo bench --bench times`.

## Memory

What the types ask for when they are made, in KB of 1,000 bytes, as `cargo run --release --example how_much_memory` counts it. "Each further voice" is one that shares the tables of the
first (`sharing`, or more voices in one object).

| | the first voice | each further voice |
|---|---|---|
| `Resampler::new` for the speed 1: Quick, Good, Fine | 2.5, 13, 134 | 0.4, 1.0, 2.4 |
| `Resampler::following` to 2 | 79, 399, 3,946 | 5.0, 27, 268 |
| `Resampler::following` to 4.7 | 157, 810, 8,045 | 5.9, 30, 274 |
| `Resampler::following` to 8 | 208, 1,095, 10,951 | 6.9, 33, 283 |
| `Player`, to any speed | 78, 398, 3,941 | 4.4, 25, 263 |
| `Ears` | 26 | 2.5 |
| `Head` | 4.6 | |
| `Reverb` of size 1 at 48 kHz | 132 | |

A `Recording` of 480,000 samples, 1,920 KB as `f32`, takes 1,927 KB for speeds up to 1.9, 2,891 up to 3.8, 3,373 up to 7.7 and 3,615 up to 8. The length of its loop hardly matters. Voices share one recording.
The other types take a few hundred bytes for each voice, and a delay line where they have one: `Delay` and `Comb` 4 bytes for each sample of the longest delay, up to the next power of two.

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
- The filter of `Resampler::new` is made for one fastest speed and is dull at slower ones. Above the fastest speed given to it, to `Resampler::following` or to a
  `Recording`, high tones fold back. `Linear` and `Cubic` have no filter against that. The largest error of any quality is in the documentation of
  [`Quality`](https://docs.rs/dspr/latest/dspr/enum.Quality.html).
- A loop in a `Player` cannot be let go to its end; a `Resampler` can do that. A `Recording` holds the sound of one voice, so stereo takes two, at the same place.
- Loops whose length is no multiple of 8 come around in the copies at another place between the samples each time. Against the loop written out that changes the small error of
  reading between samples: for noise by at most -41 dB (Quick), -58 dB (Good) and -68 dB (Fine) below 16 kHz. Tones of up to 15 kHz stay within the limits of `Quality`, but for Quick at
  whole speeds, where 43 dB remain in place of 46.
- `Ears` uses the measured heads of two dummies. No head fits everybody, and with headphones front, back and height are what listeners mistake most. How
  well it works has been compared with the measurements, not with listeners. `Head` is a ball: it knows left and right only.
- A voice of `Head` or `Ears` that moves costs more than one that stands, and one whose delay changes by more than 1/128 of a sample from one output
  to the next costs more again.
- `samples` rounds to the nearest number and adds no dither. The matrix in C has 1, 2, 4, 6 or 8 outputs.
- The size of a `Reverb` belongs to all its voices and cannot change while it runs.

## Checks

`./check.sh` runs the word and format checks, clippy, all tests, the examples and the code of this page, and builds the package from its own files alone. `./check.sh --faults` also puts faults into a copy and expects the tests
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
reconstruction"; J. O. Smith, "Digital Audio Resampling", for the filter that follows the speed.

## Contributing

See [CONTRIBUTING.md](https://github.com/fxd0h/dspr/blob/main/CONTRIBUTING.md). A sister project is [binkr](https://github.com/fxd0h/binkr), a
decoder for Bink video.

## Licence

GNU General Public License, version 3 only (`GPL-3.0-only`). See [LICENSE](https://github.com/fxd0h/dspr/blob/main/LICENSE), and
[NOTICE.md](https://github.com/fxd0h/dspr/blob/main/NOTICE.md) for the tables of `Ears`.

Copyright (C) 2026 fxd0h <weimaraner@gmail.com>

<!-- SPDX-License-Identifier: GPL-3.0-only
     Copyright (C) 2026 fxd0h <weimaraner@gmail.com> -->
