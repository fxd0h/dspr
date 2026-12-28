// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 fxd0h <weimaraner@gmail.com>

//! A car that drives past at 30 metres in a second: its volume over the distance, its pitch from the Doppler effect, and its place around the listener's head.
//!
//!     cargo run --release --example passing_car -- out.wav        for headphones; the file is not needed

mod wav;

use dspr::{space, Ears, Model, Player, Quality, Recording};

const RATE: f64 = 48000.0;
const BLOCK: usize = 256;

fn main() -> std::io::Result<()> {
    let hum: Vec<f32> = (0..4800).map(|n| (1..12).map(|k| (n as f32 * k as f32 * std::f32::consts::TAU / 480.0).sin() / k as f32).sum::<f32>() * 0.3).collect();
    let recording = Recording::new(&hum, 0, hum.len(), 1.2);
    // x to the right, y to the front, z up. The car comes from the left, 4 metres in front.
    let (listener, looks, up) = ([0.0; 3], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]);
    let velocity = [30.0, 0.0, 0.0];
    let volume = space::Distance { nearest: 4.0, ..space::Distance::default() };

    let mut player = Player::<1>::new(Quality::Good, 1.0);
    let mut ears = Ears::<1>::new(RATE, Model::Ku100);
    let (mut out, mut pitches) = (Vec::new(), Vec::new());
    for block in 0..(4.0 * RATE) as usize / BLOCK {
        let time = (block * BLOCK) as f64 / RATE - 2.0;
        let car = [velocity[0] * time, 4.0, 0.0];
        let pitch = space::doppler(space::SOUND, listener, [0.0; 3], car, velocity);
        let toward = space::direction(listener, looks, up, car);
        let gain = volume.gain(toward.iter().map(|x| x * x).sum::<f64>().sqrt());
        // All settings go to their next values over the whole block; the first ones are there at once.
        let samples = if block == 0 { 0 } else { BLOCK as u32 };
        player.move_to(0, pitch, samples);
        ears.move_to(0, toward, gain as f32, samples);

        let (mut voice, mut sum) = ([[0.0f32]; BLOCK], [[0.0f32; 2]; BLOCK]);
        player.process(&[&recording], &mut voice);
        ears.add(&voice, &mut sum);
        out.extend(sum);
        pitches.push(pitch);
    }
    println!("pitch {:.3} as it comes, {:.3} as it goes", pitches[0], pitches[pitches.len() - 1]);
    assert!((pitches[0] - 1.096).abs() < 0.001 && (pitches[pitches.len() - 1] - 0.92).abs() < 0.001);
    wav::write_if_asked(&out)
}
