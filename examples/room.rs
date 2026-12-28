// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 fxd0h <weimaraner@gmail.com>

//! Four voices into one room: each goes straight into the stereo sum and, with a level of its own, into a send to one reverb.
//!
//!     cargo run --release --example room -- out.wav        the file is not needed

mod wav;

use dspr::{pan, Effect, Mixer, Reverb, ReverbSettings};

const RATE: f64 = 48000.0;
const BLOCK: usize = 256;

fn main() -> std::io::Result<()> {
    let (mut dry, mut send) = (Mixer::<4>::new([0.0; 2]), Mixer::<4>::new([0.0; 2]));
    for voice in 0..4 {
        let [left, right] = pan(voice as f64 / 1.5 - 1.0);
        dry.move_to(voice, [0.5 * left, 0.5 * right], 0);
        // The farther back a voice shall stand, the more of it goes into the room.
        let far = voice as f32 / 3.0;
        send.move_to(voice, [far * left, far * right], 0);
    }
    // The two voices of the reverb are left and right. `other_side` makes the right one listen in another way, so that the room is wide.
    let settings = ReverbSettings { time: 1.8, high_time: 0.8, ..ReverbSettings::default() };
    let mut reverb = Reverb::<2>::new(RATE, 1.0, 0.015, settings);
    reverb.move_to(1, ReverbSettings { other_side: true, ..settings }, 0);

    let mut out = Vec::new();
    for block in 0..(4.0 * RATE) as usize / BLOCK {
        // One short tone after the other, one second in all.
        let voices: [[f32; 4]; BLOCK] = std::array::from_fn(|n| {
            let time = (block * BLOCK + n) as f32 / RATE as f32;
            std::array::from_fn(|voice| {
                let since = time - 0.25 * voice as f32;
                let tone = (since * 440.0 * (1.0 + 0.25 * voice as f32) * std::f32::consts::TAU).sin();
                if since > 0.0 {
                    0.5 * tone * (-since * 20.0).exp()
                } else {
                    0.0
                }
            })
        });
        let (mut sum, mut room) = ([[0.0f32; 2]; BLOCK], [[0.0f32; 2]; BLOCK]);
        dry.add(&voices, &mut sum);
        send.add(&voices, &mut room);
        reverb.process(&mut room);
        sum.iter_mut().zip(&room).for_each(|(sum, room)| (0..2).for_each(|side| sum[side] += 0.3 * room[side]));
        out.extend(sum);
    }
    let level = |from: f64| {
        let part = &out[(from * RATE) as usize..][..4800];
        10.0 * (part.iter().flatten().map(|y| y * y).sum::<f32>() / 9600.0).log10()
    };
    println!("the room after the last tone: {:.1} dB at 1.5 s, {:.1} dB at 3.3 s", level(1.5), level(3.3));
    assert!((40.0..80.0).contains(&(level(1.5) - level(3.3))));
    wav::write_if_asked(&out)
}
