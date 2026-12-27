// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 fxd0h <weimaraner@gmail.com>

//! The results as fixed numbers, in the default mode. They were written down once; every ARM64 machine must give them again, from all forms.

use dspr::block::{biquad, cascade, comb, curve, envelope, one_pole, Block};
use dspr::design;
use std::array::from_fn;

/// A hash of all bits (FNV-1a, 64 bits).
fn hash(bytes: impl IntoIterator<Item = u8>) -> u64 {
    bytes.into_iter().fold(0xcbf2_9ce4_8422_2325, |h, byte| (h ^ byte as u64).wrapping_mul(0x100_0000_01b3))
}

/// 80 blocks for each of four voices: noise that falls into silence, so that the smallest numbers come up too.
fn sound() -> Vec<[Block; 4]> {
    let mut s = 1u32;
    let mut noise = || {
        s = s.wrapping_mul(1664525).wrapping_add(1013904223);
        s as i32 as f32 / 2147483648.0
    };
    (0..80).map(|n| from_fn(|_| from_fn(|_| if n < 24 { noise() } else { 0.0 }))).collect()
}

/// One hash over the output and the last state, the same from all three forms.
fn all<S: Copy + Default, T>(
    mut one: impl FnMut(bool, usize, &mut Block, &mut S),
    mut four: impl FnMut([&mut Block; 4], [&mut S; 4]),
    bytes: impl Fn(S) -> T,
) -> u64
where
    T: IntoIterator<Item = u8>,
{
    let found: [u64; 3] = from_fn(|form| {
        let (mut sound, mut states) = (sound(), [S::default(); 4]);
        for block in &mut sound {
            if form == 2 {
                four(block.each_mut(), states.each_mut());
            } else {
                (0..4).for_each(|v| one(form == 1, v, &mut block[v], &mut states[v]));
            }
        }
        hash(sound.as_flattened().as_flattened().iter().flat_map(|x| x.to_le_bytes()).chain(states.into_iter().flat_map(&bytes)))
    });
    assert_eq!(found, [found[0]; 3]);
    found[0]
}

fn floats(state: [f32; 4]) -> impl Iterator<Item = u8> {
    state.into_iter().flat_map(f32::to_le_bytes)
}

#[test]
fn block_bits_are_the_written_ones() {
    let filters = [
        design::low_pass(48000.0, 900.0, 3.0),
        design::high_pass(48000.0, 4000.0, design::FLAT),
        design::peak(48000.0, 100.0, 2.0, -9.0),
        design::high_shelf(48000.0, 7000.0, design::FLAT, 5.0),
    ];
    let (a, b) = ([0.05, 0.5, 0.9, 0.3], [-0.95, -0.5, 0.1, 0.6]);
    let followers = [(0.99, 0.999, 1e-17), (0.0, 0.9995, 1e-3), (0.9, 0.5, 0.0), (0.999, 0.99, 0.1)].map(|(attack, release, floor)| envelope::Settings {
        attack,
        release,
        floor,
    });
    let (near, apart, gains) = ([2.25f32, 2.75, 10.5, 2.0], [0.0f32, 3.3, 6.9, -5.5], [0.9f32, -0.8, 0.7, 0.99]);
    let comb = |taps: [f32; 4]| {
        all::<comb::Ring, _>(
            |fast, v, x, s| {
                if fast {
                    comb::fast(x, taps[v], gains[v], s);
                } else {
                    comb::plain(x, taps[v], gains[v], s);
                }
            },
            |x, s| assert_eq!(comb::voices(x, &taps, &gains, s), taps.map(|tap| tap.abs() as u32)),
            |s| s.into_iter().flat_map(u16::to_le_bytes),
        )
    };
    let points = [[0.0, 1.0], [0.3, 0.5], [0.6, 0.4], [1.0, 0.0]];
    let controls = [[0.1, 0.4], [0.5, 0.55], [0.7, 0.05]];
    let read = |count: usize| {
        let curve = curve::Curve::new(&points[..count], &controls).unwrap();
        let of = |f: fn(&curve::Curve, f32) -> f32| hash((0..5000).flat_map(|n| f(&curve, n as f32 / 4500.0 - 0.05).to_le_bytes()));
        assert_eq!(of(curve::fast), of(curve::plain));
        of(curve::fast)
    };

    let found = [
        (
            "biquad",
            all(
                |fast, v, x, s| if fast { biquad::fast(x, &filters[v], s) } else { biquad::plain(x, &filters[v], s) },
                |x, s| biquad::voices(x, &filters, s),
                floats,
            ),
        ),
        (
            "cascade",
            all(
                |fast, v, x, s| if fast { cascade::fast(x, &filters[v], s) } else { cascade::plain(x, &filters[v], s) },
                |x, s| cascade::voices(x, &filters, s),
                floats,
            ),
        ),
        (
            "one-pole",
            all(
                |fast, v, x, s| if fast { one_pole::fast(x, a[v], b[v], s) } else { one_pole::plain(x, a[v], b[v], s) },
                |x, s| one_pole::voices(x, &a, &b, s),
                floats,
            ),
        ),
        (
            "envelope",
            all(
                |fast, v, x, s| if fast { envelope::fast(x, &followers[v], s) } else { envelope::plain(x, &followers[v], s) },
                |x, s| envelope::voices(x, &followers, s),
                floats,
            ),
        ),
        ("comb, one place", comb(near)),
        ("comb, four places", comb(apart)),
        ("curve, 3 points", read(3)),
        ("curve, 4 points", read(4)),
    ];
    let written = [
        ("biquad", 0xa7a28071b64d6edb),
        ("cascade", 0x45fb2d8e47430e3a),
        ("one-pole", 0xdb33ad9610610a2b),
        ("envelope", 0x132eadeeddc56eb8),
        ("comb, one place", 0x705cc3fbba9e8fc9),
        ("comb, four places", 0x0cc4b7a303a2265a),
        ("curve, 3 points", 0x99ef8d5c07447afe),
        ("curve, 4 points", 0xf68c6ac2606fd916),
    ];
    for (f, w) in found.iter().zip(written) {
        println!("{:<18} {:#018x} {}", f.0, f.1, if f.1 == w.1 { "as written" } else { "NOT as written" });
    }
    assert_eq!(found, written);
}
