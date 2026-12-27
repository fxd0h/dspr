// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 fxd0h <weimaraner@gmail.com>

//! The module `block`: a filter on one voice in blocks of exactly 256 samples, and on four voices with a buffer each. On ARM64 only, and only with the feature:
//!
//!     cargo run --release --features block --example block

#[cfg(target_arch = "aarch64")]
fn main() {
    use dspr::{block, design};

    let settings = design::low_pass(48000.0, 1000.0, design::FLAT);
    // The memory of each filter is yours to keep from block to block.
    let (mut one, mut four) = ([0.0; 4], [[0.0; 4]; 4]);
    for n in 0..100 {
        let input: block::Block = std::array::from_fn(|k| if (n * 256 + k) % 96 < 48 { 0.5 } else { -0.5 });
        let (mut alone, mut together) = (input, [input; 4]);
        block::biquad::fast(&mut alone, &settings, &mut one);
        block::biquad::voices(together.each_mut(), &[settings; 4], four.each_mut());
        assert!(together.iter().all(|voice| *voice == alone));
    }
    println!("100 blocks, and each of four voices has the bits of one alone");
}

#[cfg(not(target_arch = "aarch64"))]
fn main() {
    println!("the module block is for ARM64; take the types of the crate root here");
}
