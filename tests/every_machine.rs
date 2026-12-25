// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 fxd0h <weimaraner@gmail.com>

//! The results as fixed numbers. They were written down once; every machine must give them again, from both forms.

use dspr::{design, Biquad, Comb, Curve, Effect, Envelope, OnePole};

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

    let found = [
        ("design", hash(filters)),
        ("biquad", both(biquad)),
        ("one-pole", both(OnePole::new(design::one_pole_low_pass(48000.0, 350.0)))),
        ("envelope", both(Envelope::new(48000.0, 0.001, 0.02))),
        ("comb", both(comb)),
        ("curve", hash(read)),
    ];
    let written = [
        ("design", 0x6472d09c3197ab1e),
        ("biquad", 0x21e8c7256daeb53e),
        ("one-pole", 0xf9927171a0f324b4),
        ("envelope", 0xcaa33193d9a5158b),
        ("comb", 0x3375a0b553d7b4bd),
        ("curve", 0xc5a8418ebfe11bef),
    ];
    for (f, w) in found.iter().zip(written) {
        println!("{:<10} {:#018x} {}", f.0, f.1, if f.1 == w.1 { "as written" } else { "NOT as written" });
    }
    assert_eq!(found, written);
}
