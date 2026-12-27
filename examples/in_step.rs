// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 fxd0h <weimaraner@gmail.com>

//! A second voice that joins a loop while it plays: it takes place and speed of the first one, and both then give the same bits. That is how a layer of a song, or the
//! same sound for another listener, comes in without an echo.
//!
//!     cargo run --release --example in_step

use dspr::{Player, Quality, Recording};

fn main() {
    let beat: Vec<f32> = (0..30001).map(|n| (n as f32 * 0.05).sin() * (-(n % 6000) as f32 / 900.0).exp()).collect();
    let recording = Recording::new(&beat, 0, beat.len(), 2.0);
    let mut first = Player::<1>::new(Quality::Good, 1.0);
    let mut block = [[0.0f32]; 256];
    first.move_to(0, 1.37, 48000);
    for _ in 0..500 {
        first.process(&[&recording], &mut block);
    }

    // Now a voice of another player joins; `sharing` computes no tables again.
    let mut second = first.sharing::<1>(first.speed(0));
    second.go_to_place(0, first.place(0));
    println!("the second voice begins at sample {:.3} of the loop", recording.sample_at(second.place(0)));

    let mut other = [[0.0f32]; 256];
    for _ in 0..500 {
        first.process(&[&recording], &mut block);
        second.process(&[&recording], &mut other);
        assert_eq!(block, other);
    }
    println!("128,000 samples later the two still give the same bits");
}
