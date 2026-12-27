// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 fxd0h <weimaraner@gmail.com>

//! Writes a stereo WAV file for headphones: soft bursts of noise that go once around the listener, then over the head from front to back, then from the front to the
//! back along the ground, each in 8 seconds.
//!
//!     cargo run --release --example around -- out.wav        with the KU 100
//!     cargo run --release --example around -- out.wav kemar

use dspr::{samples, space, Ears, Model};
use std::f64::consts::{PI, TAU};

const RATE: usize = 48000;
const BLOCK: usize = 256;

fn main() -> std::io::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let Some(path) = args.get(1) else {
        println!("give the name of the file to write");
        return Ok(());
    };
    let model = if args.get(2).is_some_and(|name| name == "kemar") { Model::Kemar } else { Model::Ku100 };
    let mut ears = Ears::<1>::new(RATE as f64, model);
    let mut seed = 1u32;
    let mut out = Vec::new();
    for part in 0..3 {
        for n in 0..8 * RATE / BLOCK {
            let way = (n * BLOCK) as f64 / (8 * RATE) as f64;
            // x to the right, y to the front, z up.
            let place = match part {
                0 => [(TAU * way).sin(), (TAU * way).cos(), 0.0],
                1 => [0.0, (PI * way).cos(), (PI * way).sin()],
                _ => [0.3, 3.0 - 6.0 * way, 0.0],
            };
            let distance = space::seen_from([0.0; 3], [1.0, 0.0, 0.0], place).distance;
            let toward = space::direction([0.0; 3], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], place);
            ears.move_to(0, toward, space::Distance::default().gain(distance) as f32, if n == 0 { 0 } else { BLOCK as u32 });
            let mut voice = [[0.0f32]; BLOCK];
            for (k, x) in voice.iter_mut().enumerate() {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                // Five bursts in a second, each with a soft beginning and end.
                let time = ((n * BLOCK + k) as f64 / RATE as f64 * 5.0).fract();
                let loud = if time < 0.5 { (time * TAU).sin().powi(2) } else { 0.0 };
                *x = [seed as i32 as f32 / 2147483648.0 * 0.2 * loud as f32];
            }
            let mut sum = [[0.0f32; 2]; BLOCK];
            ears.add(&voice, &mut sum);
            out.extend(sum);
        }
    }
    let mut whole = vec![[0u8; 3]; 2 * out.len()];
    samples::to_i24(out.as_flattened(), &mut whole);
    let bytes = whole.as_flattened();
    let mut file = Vec::new();
    file.extend(b"RIFF");
    file.extend((36 + bytes.len() as u32).to_le_bytes());
    file.extend(b"WAVEfmt \x10\0\0\0\x01\0\x02\0");
    file.extend((RATE as u32).to_le_bytes());
    file.extend((RATE as u32 * 6).to_le_bytes());
    file.extend([6, 0, 24, 0]);
    file.extend(b"data");
    file.extend((bytes.len() as u32).to_le_bytes());
    file.extend(bytes);
    std::fs::write(path, file)?;
    println!("wrote {path}");
    Ok(())
}
