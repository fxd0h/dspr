// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 fxd0h <weimaraner@gmail.com>

//! The results as fixed numbers. They were written down once; every machine must give them again, from both forms.

use dspr::design::{self, SvfCoefficients};
use dspr::*;

/// A hash of all bits (FNV-1a, 64 bits).
fn hash(values: impl IntoIterator<Item = f32>) -> u64 {
    values.into_iter().flat_map(|v| v.to_le_bytes()).fold(0xcbf2_9ce4_8422_2325, |h, byte| (h ^ byte as u64).wrapping_mul(0x100_0000_01b3))
}

/// Noise that falls into silence, so that the smallest numbers come up too.
fn sound() -> Vec<[f32; 4]> {
    let mut s = 1u32;
    let mut noise = || {
        s = s.wrapping_mul(1664525).wrapping_add(1013904223);
        s as i32 as f32 / 2147483648.0
    };
    (0..20000).map(|n| [0; 4].map(|_| if n < 6000 { noise() } else { 0.0 })).collect()
}

fn both(mut effect: impl Effect<4> + Clone) -> u64 {
    let (mut fast, mut plain) = (sound(), sound());
    effect.clone().process(&mut fast);
    effect.process_plain(&mut plain);
    let of = |block: Vec<[f32; 4]>| hash(block.into_iter().flatten());
    let fast = of(fast);
    assert_eq!(fast, of(plain));
    fast
}

#[test]
fn the_bits_are_the_written_ones() {
    let mut filters = Vec::new();
    for n in 1..400 {
        let (f, q, g) = (n as f64 * 60.0, 0.1 + n as f64 / 40.0, n as f64 / 8.0 - 25.0);
        for c in [
            design::low_pass(48000.0, f, q),
            design::high_pass(48000.0, f, q),
            design::band_pass(44100.0, f, q),
            design::notch(48000.0, f, q),
            design::all_pass(96000.0, f, q),
            design::peak(48000.0, f, q, g),
            design::low_shelf(48000.0, f, q, g),
            design::high_shelf(48000.0, f, q, g),
        ] {
            filters.extend([c.b0, c.b1, c.b2, c.a1, c.a2]);
        }
        let c = design::one_pole_low_pass(48000.0, f);
        filters.extend([c.a, c.b]);
    }
    let mut biquad = Biquad::new(design::low_pass(48000.0, 900.0, 3.0));
    biquad.set(1, design::high_pass(48000.0, 4000.0, design::FLAT));
    biquad.set(2, design::peak(48000.0, 100.0, 2.0, -9.0));
    biquad.set(3, design::high_shelf(48000.0, 7000.0, design::FLAT, 5.0));
    let mut comb = Comb::new(2000, 1.25, 0.9);
    comb.set(1, 5.75, -0.8);
    comb.set(2, 441.3, 0.7);
    comb.set(3, 1999.5, 0.99);
    let curve = Curve::new(&[[0.0, 1.0], [0.3, 0.5], [1.0, 0.0]], &[[0.1, 0.4], [0.5, 0.05]]).unwrap();
    let mut read: Vec<f32> = (0..5000).map(|n| n as f32 / 4500.0 - 0.05).collect();
    curve.read(&mut read);

    let mut moving = Vec::new();
    for n in 1..400 {
        let (f, q, g) = (n as f64 * 60.0, 0.1 + n as f64 / 40.0, n as f64 / 8.0 - 25.0);
        for c in [
            SvfCoefficients::low_pass(48000.0, f, q),
            SvfCoefficients::high_pass(48000.0, f, q),
            SvfCoefficients::band_pass(48000.0, f, q),
            SvfCoefficients::notch(48000.0, f, q),
            SvfCoefficients::peak(48000.0, f, q, g),
            SvfCoefficients::low_shelf(48000.0, f, q, g),
            SvfCoefficients::high_shelf(48000.0, f, q, g),
        ] {
            moving.extend([c.g, c.k]);
            moving.extend(c.mix);
        }
        moving.extend(pan(n as f64 / 200.0 - 1.0));
    }
    let mut svf = Svf::new(SvfCoefficients::low_pass(48000.0, 200.0, 2.0));
    svf.move_to(1, SvfCoefficients::low_pass(48000.0, 9000.0, 6.0), 7000);
    svf.set(2, SvfCoefficients::peak(48000.0, 50.0, 2.0, 9.0));
    svf.move_to(3, SvfCoefficients::high_shelf(48000.0, 5000.0, 1.0, -9.0), 11);
    let mut gain = Gain::new(0.7);
    gain.move_to(2, 0.1, 12345);
    let mut delay = Delay::new(3000, 100.3);
    delay.move_to(1, 2222.2, 9999);
    delay.move_to(3, 1.5, 15000);
    let settings = CompressorSettings::default();
    let mut compressor = Compressor::new(48000.0, settings);
    compressor.set(1, 48000.0, CompressorSettings { ratio: f64::INFINITY, knee: 0.0, attack: 0.0, ..settings });
    compressor.set(2, 44100.0, CompressorSettings { threshold: -60.0, makeup: 20.0, ..settings });
    let mut limiter = Limiter::new(48000.0, -6.0, 0.0015, 0.1);
    limiter.set(1, 48000.0, -20.0, 0.01);
    let mut mixer = Mixer::new(pan(-0.3));
    mixer.move_to(1, pan(0.8), 5000);
    let mut sums = [vec![[0.25f32; 2]; 20000], vec![[0.25f32; 2]; 20000]];
    mixer.clone().add(&sound(), &mut sums[0]);
    mixer.add_plain(&sound(), &mut sums[1]);
    assert_eq!(sums[0], sums[1]);

    let mut all_pass = AllPass::new(2000, 149, 0.75);
    all_pass.set(1, 1, -0.5);
    all_pass.set(2, 1999, 0.6);
    let settings = ReverbSettings::default();
    let mut reverb = Reverb::new(48000.0, 0.7, 0.003, settings);
    reverb.move_to(1, ReverbSettings { time: 0.4, high_time: 0.1, high: 3000.0, diffusion: 0.5, other_side: true }, 9999);
    let voice = sound().into_iter().flatten().collect::<Vec<_>>();
    let mut played = Vec::new();
    for (n, quality) in [Quality::Linear, Quality::Cubic, Quality::Quick, Quality::Good, Quality::Fine].into_iter().enumerate() {
        let mut resampler = Resampler::<4>::new(quality, 1.0 + n as f64 / 3.0);
        resampler.move_to(1, 0.3, 4000);
        resampler.move_to(2, 7.7, 5000);
        let looped = Looped { sound: &voice, start: 5000, end: 5000 + 37 * n };
        let mut blocks = [vec![[0.0f32; 4]; 6000], vec![[0.0f32; 4]; 6000]];
        resampler.clone().process_loops(&[looped; 4], &mut [0; 4], &mut blocks[0]);
        resampler.process_loops_plain(&[looped; 4], &mut [0; 4], &mut blocks[1]);
        assert_eq!(blocks[0], blocks[1]);
        played.extend(blocks[0].iter().flatten());
    }
    let mut fast = Vec::new();
    for (n, quality) in [Quality::Quick, Quality::Good, Quality::Fine].into_iter().enumerate() {
        let mut resampler = Resampler::<4>::following(quality, 1.0 + n as f64, 8.0);
        let mut player = Player::<4>::new(quality, 1.0 + n as f64);
        for (v, speed, time) in [(1, 0.3, 4000), (2, 8.0, 5000), (3, 4.7, 0)] {
            resampler.move_to(v, speed, time);
            player.move_to(v, speed, time);
        }
        let recording = Recording::new(&voice, 5000, 5000 + 37 * n, 8.0);
        let mut blocks = [(); 4].map(|_| vec![[0.0f32; 4]; 6000]);
        resampler.clone().process(&[&voice; 4], &mut blocks[0]);
        resampler.process_plain(&[&voice; 4], &mut blocks[1]);
        player.clone().process(&[&recording; 4], &mut blocks[2]);
        player.process_plain(&[&recording; 4], &mut blocks[3]);
        assert!(blocks[0] == blocks[1] && blocks[2] == blocks[3]);
        fast.extend(blocks[0].iter().chain(&blocks[2]).flatten().copied());
    }
    let mut head = Head::<4>::new(48000.0, 0.0875);
    head.move_to(0, -0.8, 1.0, 0);
    head.move_to(1, 0.33, 0.7, 5000);
    head.move_to(2, 1.0, 0.2, 20000);
    let mut ears = [vec![[0.25f32; 2]; 20000], vec![[0.25f32; 2]; 20000]];
    head.clone().add(&sound(), &mut ears[0]);
    head.add_plain(&sound(), &mut ears[1]);
    assert_eq!(ears[0], ears[1]);
    let mut around = Vec::new();
    for (rate, model) in [(48000.0, Model::Ku100), (44100.0, Model::Kemar)] {
        let mut ears = Ears::<4>::new(rate, model);
        ears.move_to(1, [-1.0, 0.5, -0.2], 0.7, 5000);
        ears.move_to(2, [0.3, -9.0, 0.2], 0.2, 20000);
        let mut sums = [vec![[0.25f32; 2]; 20000], vec![[0.25f32; 2]; 20000]];
        ears.clone().add(&sound(), &mut sums[0]);
        ears.add_plain(&sound(), &mut sums[1]);
        assert_eq!(sums[0], sums[1]);
        around.extend(sums[0].iter().flatten());
    }
    let mut settings = Vec::new();
    for n in 0..500 {
        let x = n as f64 / 250.0 - 1.0;
        for fall in [space::Fall::Inverse, space::Fall::Linear, space::Fall::Power] {
            settings.push(space::Distance { fall, rolloff: 1.3, ..Default::default() }.gain((x + 1.0) * 700.0));
        }
        settings.push(space::doppler(343.2, [x, 1.0, 2.0], [3.0, x, 9.0], [0.3, 0.0, x], [-20.0, 5.0 * x, 70.0]));
        let seen = space::seen_from([x, 1.0, 2.0], [0.1, x, 1.0], [0.0, 5.0, x]);
        settings.extend([seen.distance, seen.side]);
    }

    let found = [
        ("design", hash(filters)),
        ("biquad", both(biquad)),
        ("one-pole", both(OnePole::new(design::one_pole_low_pass(48000.0, 350.0)))),
        ("envelope", both(Envelope::new(48000.0, 0.001, 0.02))),
        ("comb", both(comb)),
        ("curve", hash(read)),
        ("svf design", hash(moving)),
        ("svf", both(svf)),
        ("gain", both(gain)),
        ("delay", both(delay)),
        ("compressor", both(compressor)),
        ("limiter", both(limiter)),
        ("mixer", hash(sums[0].iter().flatten().copied())),
        ("all-pass", both(all_pass)),
        ("reverb", both(reverb)),
        ("resampler", hash(played)),
        ("following", hash(fast)),
        ("head", hash(ears[0].iter().flatten().copied())),
        ("ears", hash(around)),
        // Both halves of each f64.
        ("space", hash(settings.iter().flat_map(|x| [f32::from_bits(x.to_bits() as u32), f32::from_bits((x.to_bits() >> 32) as u32)]))),
    ];
    let written = [
        ("design", 0x6472d09c3197ab1e),
        ("biquad", 0x21e8c7256daeb53e),
        ("one-pole", 0xf9927171a0f324b4),
        ("envelope", 0xcaa33193d9a5158b),
        ("comb", 0x3375a0b553d7b4bd),
        ("curve", 0xc5a8418ebfe11bef),
        ("svf design", 0xfdbc3c22bdf8ce4c),
        ("svf", 0x236ca36c564da250),
        ("gain", 0x3c14757ac5395eeb),
        ("delay", 0xdbfaa63a8b91de88),
        ("compressor", 0x61c996774d558288),
        ("limiter", 0xd61c99eb12edee0e),
        ("mixer", 0x78c9de23158be749),
        ("all-pass", 0x6bd9603d9931245b),
        ("reverb", 0x85306be24905c088),
        ("resampler", 0x12565c1aadef4d03),
        ("following", 0x3871a64df10aee15),
        ("head", 0x5c795e122c547b07),
        ("ears", 0x88c18025daa31cff),
        ("space", 0x958cd5eb4df3613c),
    ];
    for (f, w) in found.iter().zip(written) {
        println!("{:<10} {:#018x} {}", f.0, f.1, if f.1 == w.1 { "as written" } else { "NOT as written" });
    }
    assert_eq!(found, written);
}
