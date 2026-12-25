// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 fxd0h <weimaraner@gmail.com>

//! Settings that move in a straight line to a new value, sample by sample.

/// K settings for each of N voices.
///
/// A move over `samples` samples uses, at its n-th sample, the value before it plus one step, and at the last one exactly the target.
#[derive(Clone, Debug)]
pub struct Ramp<const N: usize, const K: usize> {
    pub now: [[f32; N]; K],
    pub step: [[f32; N]; K],
    target: [[f32; N]; K],
    /// Samples to the end of the move, for each voice.
    left: [u32; N],
}

/// A step that changes no number, not even a -0.
const REST: f32 = -0.0;

impl<const N: usize, const K: usize> Ramp<N, K> {
    pub fn new(values: [f32; K]) -> Self {
        let now = values.map(|v| [v; N]);
        Ramp { now, step: [[REST; N]; K], target: now, left: [0; N] }
    }

    pub fn go(&mut self, voice: usize, to: [f32; K], samples: u32) {
        for (k, to) in to.into_iter().enumerate() {
            self.target[k][voice] = to;
            if samples == 0 {
                self.now[k][voice] = to;
                self.step[k][voice] = REST;
            } else {
                self.step[k][voice] = (to - self.now[k][voice]) / samples as f32;
            }
        }
        self.left[voice] = samples;
    }

    /// Goes to the end of all moves.
    pub fn finish(&mut self) {
        for voice in 0..N {
            self.go(voice, self.target.map(|k| k[voice]), 0);
        }
    }

    /// For the fast forms. Gives how many of the next `length` samples can go in one loop, which adds `step` to `now` before each sample, or
    /// leaves that out if the second value is false.
    #[inline(always)]
    pub fn stretch(&mut self, length: usize) -> (usize, bool) {
        let mut count = length;
        let mut moving = false;
        for voice in 0..N {
            if self.left[voice] == 1 {
                self.go(voice, core::array::from_fn(|k| self.target[k][voice]), 0);
            } else if self.left[voice] > 1 {
                moving = true;
                count = count.min(self.left[voice] as usize - 1);
            }
        }
        if moving {
            self.left.iter_mut().filter(|left| **left > 0).for_each(|left| *left -= count as u32);
        }
        (count, moving)
    }

    /// For the plain forms: the settings of one voice for the next sample.
    #[inline]
    pub fn next(&mut self, voice: usize) -> [f32; K] {
        match self.left[voice] {
            0 => {}
            1 => self.go(voice, core::array::from_fn(|k| self.target[k][voice]), 0),
            _ => {
                self.left[voice] -= 1;
                for k in 0..K {
                    self.now[k][voice] += self.step[k][voice];
                }
            }
        }
        core::array::from_fn(|k| self.now[k][voice])
    }
}
