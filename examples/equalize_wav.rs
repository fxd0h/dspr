// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 fxd0h <weimaraner@gmail.com>

//! Puts three equalizer bands on a WAV file.
//!
//!     cargo run --release --example equalize_wav in.wav out.wav
//!     cargo run --release --example equalize_wav -- --make in.wav     writes two seconds of noise to try it with
//!
//! Reads 16-bit and 32-bit float files with one or two channels, and writes 32-bit float.

use dspr::{design, frames, Biquad, Effect, Voices, Width};
use std::{error::Error, fs};

struct Sound {
    rate: u32,
    channels: u16,
    samples: Vec<f32>,
}

fn read(file: &[u8]) -> Result<Sound, Box<dyn Error>> {
    if file.get(..4) != Some(b"RIFF") || file.get(8..12) != Some(b"WAVE") {
        return Err("this is not a WAV file".into());
    }
    let u16_at = |b: &[u8], at: usize| u16::from_le_bytes([b[at], b[at + 1]]);
    let u32_at = |b: &[u8], at: usize| u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]);
    let mut format = None;
    let mut rest = &file[12..];
    while rest.len() >= 8 {
        let length = u32_at(rest, 4) as usize;
        let body = &rest[8..rest.len().min(8 + length)];
        match &rest[..4] {
            b"fmt " if body.len() >= 16 => {
                // 1 is whole numbers, 3 is float; 0xFFFE means that the real number stands further back.
                let kind = if u16_at(body, 0) == 0xFFFE && body.len() >= 26 { u16_at(body, 24) } else { u16_at(body, 0) };
                format = Some((kind, u16_at(body, 14), u16_at(body, 2), u32_at(body, 4)));
            }
            b"data" => {
                let samples = match format {
                    Some((1, 16, ..)) => body.as_chunks().0.iter().map(|b| i16::from_le_bytes(*b) as f32 / 32768.0).collect(),
                    Some((3, 32, ..)) => body.as_chunks().0.iter().map(|b| f32::from_le_bytes(*b)).collect(),
                    _ => return Err("only 16-bit and 32-bit float files".into()),
                };
                let (_, _, channels, rate) = format.unwrap();
                return Ok(Sound { rate, channels, samples });
            }
            _ => {}
        }
        // Parts begin at even places.
        rest = rest.get(8 + length + length % 2..).unwrap_or(&[]);
    }
    Err("there is no sound in this file".into())
}

fn write(sound: &Sound) -> Vec<u8> {
    let (data, frame) = (sound.samples.len() as u32 * 4, sound.channels * 4);
    let mut file = Vec::with_capacity(44 + data as usize);
    file.extend(b"RIFF");
    file.extend((36 + data).to_le_bytes());
    file.extend(b"WAVEfmt ");
    file.extend(16u32.to_le_bytes());
    file.extend(3u16.to_le_bytes());
    file.extend(sound.channels.to_le_bytes());
    file.extend(sound.rate.to_le_bytes());
    file.extend((sound.rate * frame as u32).to_le_bytes());
    file.extend(frame.to_le_bytes());
    file.extend(32u16.to_le_bytes());
    file.extend(b"data");
    file.extend(data.to_le_bytes());
    file.extend(sound.samples.iter().flat_map(|s| s.to_le_bytes()));
    file
}

fn equalize<const N: usize>(sound: &mut Sound)
where
    Voices: Width<N>,
{
    let rate = sound.rate as f64;
    let whole = sound.samples.len() / N * N;
    let block = frames::of::<N>(&mut sound.samples[..whole]);
    for band in [design::high_pass(rate, 30.0, design::FLAT), design::peak(rate, 300.0, 1.0, -3.0), design::high_shelf(rate, 8000.0, design::FLAT, 4.0)] {
        Biquad::<N>::new(band).process(block);
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [from, to] = args.as_slice() else {
        return Err("give the names of two files, or --make and one".into());
    };
    if from == "--make" {
        let mut s = 1u32;
        let noise = |_| {
            s = s.wrapping_mul(1664525).wrapping_add(1013904223);
            s as i32 as f32 / 8589934592.0
        };
        fs::write(to, write(&Sound { rate: 48000, channels: 2, samples: (0..192000).map(noise).collect() }))?;
        return Ok(());
    }
    let mut sound = read(&fs::read(from)?)?;
    let loudest = |sound: &Sound| sound.samples.iter().fold(0f32, |most, s| most.max(s.abs()));
    let before = loudest(&sound);
    match sound.channels {
        1 => equalize::<1>(&mut sound),
        2 => equalize::<2>(&mut sound),
        n => return Err(format!("{n} channels; only one or two").into()),
    }
    fs::write(to, write(&sound))?;
    println!("{} samples in {} channel(s) at {} Hz; loudest before {before:.3}, after {:.3}", sound.samples.len(), sound.channels, sound.rate, loudest(&sound));
    Ok(())
}
