// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 fxd0h <weimaraner@gmail.com>

//! An engine whose speed follows the pedal: one short loop, made at 1,500 turns in a minute, played from idle to 7,000 and back. Once with `Player`, for a sound that lies in
//! memory, and once with `Resampler::following`, which also takes sound that comes in piece by piece.
//!
//!     cargo run --release --example engine -- out.wav        the file is not needed

mod wav;

use dspr::{Looped, Player, Quality, Recording, Resampler};

const RATE: f64 = 48000.0;
const BLOCK: usize = 256;
/// Turns in a minute at which the loop was made, and the fastest ones.
const MADE_AT: f64 = 1500.0;
const FASTEST: f64 = 7000.0;

/// Turns in a minute after so many seconds.
fn turns(time: f64) -> f64 {
    match time {
        t if t < 1.0 => 900.0,
        t if t < 4.0 => 900.0 + (FASTEST - 900.0) * (t - 1.0) / 3.0,
        t if t < 5.0 => FASTEST,
        t => (FASTEST - 2500.0 * (t - 5.0)).max(900.0),
    }
}

fn main() -> std::io::Result<()> {
    // Two turns, with a stroke of each of four cylinders, that is 3,840 samples; a real engine would come from a file.
    let length = (RATE * 60.0 / MADE_AT * 2.0) as usize;
    let sound: Vec<f32> = (0..length)
        .map(|n| {
            let turn = std::f64::consts::TAU * n as f64 / length as f64;
            (1..60).map(|k| (turn * (4 * k) as f64 + k as f64).sin() / k as f64 + 0.2 * (turn * k as f64).sin() / k as f64).sum::<f64>() as f32 * 0.15
        })
        .collect();

    // Both get to know the fastest speed when they are made, outside of the audio thread.
    let start = turns(0.0) / MADE_AT;
    let recording = Recording::new(&sound, 0, length, FASTEST / MADE_AT);
    let mut player = Player::<1>::new(Quality::Good, start);
    let mut resampler = Resampler::<1>::following(Quality::Good, start, FASTEST / MADE_AT);
    let (looped, mut at) = ([Looped { sound: &sound, start: 0, end: length }], [0]);

    let (mut out, mut other) = (Vec::new(), Vec::new());
    for block in 1..=(8.0 * RATE) as usize / BLOCK {
        // The speed goes to its next value over the whole block, so it never jumps.
        let speed = turns((block * BLOCK) as f64 / RATE) / MADE_AT;
        let mut frames = [[0.0f32]; BLOCK];
        player.move_to(0, speed, BLOCK as u32);
        player.process(&[&recording], &mut frames);
        out.extend(frames);
        resampler.move_to(0, speed, BLOCK as u32);
        resampler.process_loops(&looped, &mut at, &mut frames);
        other.extend(frames);
    }

    let apart = out.iter().zip(&other).map(|(a, b)| (a[0] - b[0]).abs()).fold(0.0, f32::max);
    let loudest = out.iter().map(|y| y[0].abs()).fold(0.0, f32::max);
    println!("{length} samples of sound, {} with the copies; loudest output {loudest:.2}, the two ways part by {apart:.4} at most", recording.samples());
    assert!(loudest < 1.0 && apart < 0.02 * loudest);
    wav::write_if_asked(&out)
}
