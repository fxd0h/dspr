// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 fxd0h <weimaraner@gmail.com>

use crate::frames;

/// What all effects have in common: they change a block in place and remember what the next block needs.
pub trait Effect<const N: usize> {
    /// Works on a block of any length, also none.
    fn process(&mut self, block: &mut [[f32; N]]);

    /// The same bits as [`process`](Effect::process), from the formulas line by line, one voice after another and with no vector.
    /// To read, and to compare with.
    fn process_plain(&mut self, block: &mut [[f32; N]]);

    /// Forgets the sound so far, as if new. The settings stay.
    fn reset(&mut self);

    /// [`process`](Effect::process) for one buffer for each voice. It costs a little more time, for the way there and back.
    ///
    /// # Panics
    /// If the buffers are not all of the same length.
    fn process_planar(&mut self, mut voices: [&mut [f32]; N]) {
        const PART: usize = 64;
        let length = voices[0].len();
        assert!(voices.iter().all(|voice| voice.len() == length), "the voices are not of the same length");
        let mut part = [[0.0; N]; PART];
        for at in (0..length).step_by(PART) {
            let part = &mut part[..PART.min(length - at)];
            frames::gather(&voices, at, part);
            self.process(part);
            frames::scatter(part, &mut voices, at);
        }
    }
}
