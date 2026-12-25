// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 fxd0h <weimaraner@gmail.com>

//! `impulse [TAP] [GAIN]`: what the comb makes of a single 1, sample by sample.
use dspr::{comb, BLOCK};

fn main() {
    let mut a = std::env::args().skip(1).map(|x| x.parse().expect("a number"));
    let (tap, gain) = (a.next().unwrap_or(3.5), a.next().unwrap_or(0.5));
    let (mut ring, mut block) = ([0; 8], [0.0f32; BLOCK]);
    block[0] = 1.0;
    comb::fast(&mut block, tap, gain, &mut ring);
    block[..24].iter().enumerate().for_each(|(n, x)| println!("{n:3} {x:.4}"));
}
