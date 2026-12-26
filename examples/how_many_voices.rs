// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 fxd0h <weimaraner@gmail.com>

//! How many voices can one core carry? Each voice is a noise that goes through two filters (one of them moving), a volume and a place
//! between left and right. All are added to one stereo sound, which goes through a compressor and a limiter.
//!
//!     cargo run --release --example how_many_voices

use dspr::design::{self, SvfCoefficients};
use dspr::{pan, Biquad, Compressor, CompressorSettings, Effect, Gain, Limiter, Mixer, Svf, Voices, Width};
use std::time::{Duration, Instant};

const RATE: f64 = 48000.0;
const FRAMES: usize = 256;
/// As many as a full mix might have. They must be a multiple of 16.
const VOICES: usize = 256;

/// N voices with all their effects.
struct Group<const N: usize> {
    noise: Vec<[f32; N]>,
    body: Svf<N>,
    air: Biquad<N>,
    volume: Gain<N>,
    place: Mixer<N>,
}

/// The time that one block of all voices takes, the median of some hundred blocks.
fn block_time<const N: usize>() -> Duration
where
    Voices: Width<N>,
{
    let mut s = 1u32;
    let mut noise = || {
        s = s.wrapping_mul(1664525).wrapping_add(1013904223);
        s as i32 as f32 / 2147483648.0 / 16.0
    };
    let mut groups: Vec<Group<N>> = (0..VOICES / N)
        .map(|g| {
            let mut group = Group {
                noise: (0..FRAMES).map(|_| [0; N].map(|_| noise())).collect(),
                body: Svf::new(SvfCoefficients::low_pass(RATE, 200.0, 2.0)),
                air: Biquad::new(design::high_shelf(RATE, 8000.0, design::FLAT, -6.0)),
                volume: Gain::new(0.5),
                place: Mixer::new([0.0; 2]),
            };
            for v in 0..N {
                let part = (g * N + v) as f64 / VOICES as f64;
                group.body.move_to(v, SvfCoefficients::low_pass(RATE, 300.0 + 9000.0 * part, 2.0), 10_000_000);
                group.volume.move_to(v, 0.9, 10_000_000);
                group.place.move_to(v, pan(2.0 * part - 1.0), 0);
            }
            group
        })
        .collect();
    let mut compressor = Compressor::<2>::new(RATE, CompressorSettings::default());
    let mut limiter = Limiter::<2>::new(RATE, -1.0, 0.0015, 0.1);
    compressor.link(true);
    limiter.link(true);
    let (mut part, mut sum) = (vec![[0.0f32; N]; FRAMES], vec![[0.0f32; 2]; FRAMES]);
    let mut times: Vec<Duration> = (0..400)
        .map(|_| {
            let start = Instant::now();
            sum.fill([0.0; 2]);
            for group in &mut groups {
                part.copy_from_slice(&group.noise);
                group.body.process(&mut part);
                group.air.process(&mut part);
                group.volume.process(&mut part);
                group.place.add(&part, &mut sum);
            }
            compressor.process(&mut sum);
            limiter.process(&mut sum);
            assert!(sum.iter().flatten().all(|x| x.abs() <= 1.0));
            start.elapsed()
        })
        .collect();
    times.sort();
    times[times.len() / 2]
}

fn report<const N: usize>()
where
    Voices: Width<N>,
{
    let time = block_time::<N>().as_secs_f64();
    let share = time / (FRAMES as f64 / RATE);
    println!(
        "{N:>2} at once: {VOICES} voices take {:6.1} us for a block of {:.2} ms, {:4.1} % of one core; in real time it carries about {:.0}",
        time * 1e6,
        FRAMES as f64 / RATE * 1e3,
        share * 100.0,
        VOICES as f64 / share
    );
}

fn main() {
    report::<1>();
    report::<2>();
    report::<4>();
    report::<8>();
    report::<16>();
}
