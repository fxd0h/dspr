// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 fxd0h <weimaraner@gmail.com>

//! Voices for six loudspeakers with `Matrix`: left, right, centre, low, left behind and right behind. One voice stands in the centre, one goes from the left front
//! to the right rear, and both send their share to the low one.
//!
//!     cargo run --release --example outputs

use dspr::Matrix;

fn main() {
    let centre = [0.0, 0.0, 1.0, 0.25, 0.0, 0.0];
    let left_front = [1.0, 0.0, 0.0, 0.25, 0.0, 0.0];
    let right_rear = [0.0, 0.0, 0.0, 0.25, 0.0, 1.0];
    let mut matrix = Matrix::<2, 6>::new(centre);
    matrix.move_to(1, left_front, 0); // at once
    matrix.move_to(1, right_rear, 48000); // from there on over one second

    let voices = [[0.5f32, 0.25]; 256];
    let mut last = [0.0f32; 6];
    for block in 0..200 {
        // The matrix adds to what is there, so more matrices can go into the same sum.
        let mut sum = [[0.0f32; 6]; 256];
        matrix.add(&voices, &mut sum);
        last = sum[255];
        if block % 47 == 0 {
            println!("{:.2} s: {last:.3?}", (block + 1) as f32 * 256.0 / 48000.0);
        }
    }
    assert_eq!(last, [0.0, 0.0, 0.5, 0.1875, 0.0, 0.25]);
}
