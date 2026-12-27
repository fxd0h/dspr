// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 fxd0h <weimaraner@gmail.com>

//! Settings that move in a straight line to a new value, sample by sample.

use crate::lanes::fused;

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
pub const REST: f32 = -0.0;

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

    /// Goes to the end of the move of one voice.
    pub fn finish_voice(&mut self, voice: usize) {
        self.go(voice, core::array::from_fn(|k| self.target[k][voice]), 0);
    }

    /// Goes to the end of all moves.
    pub fn finish(&mut self) {
        (0..N).for_each(|voice| self.finish_voice(voice));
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

/// K settings for each of N voices, where every sample of a move can be reached at once.
///
/// Sample n of a move over `samples` samples, counted from 1, has the value `fused(n, step, from)`, and the last one exactly the target.
#[derive(Clone, Debug)]
pub struct Glide<const N: usize, const K: usize> {
    pub from: [[f32; N]; K],
    pub step: [[f32; N]; K],
    target: [[f32; N]; K],
    /// Samples of the move that are over, and those to come. Both are 0 for a voice that stands still, and its `from` is the target.
    pub done: [u32; N],
    left: [u32; N],
}

impl<const N: usize, const K: usize> Glide<N, K> {
    pub fn new(values: [f32; K]) -> Self {
        let from = values.map(|v| [v; N]);
        Glide { from, step: [[REST; N]; K], target: from, done: [0; N], left: [0; N] }
    }

    pub fn go(&mut self, voice: usize, to: [f32; K], samples: u32) {
        let done = self.done[voice] as f32;
        for (k, to) in to.into_iter().enumerate() {
            self.target[k][voice] = to;
            if samples == 0 {
                self.from[k][voice] = to;
                self.step[k][voice] = REST;
            } else {
                let from = if done > 0.0 { fused(done, self.step[k][voice], self.from[k][voice]) } else { self.from[k][voice] };
                self.from[k][voice] = from;
                self.step[k][voice] = (to - from) / samples as f32;
            }
        }
        (self.done[voice], self.left[voice]) = (0, samples);
    }

    /// Goes to the end of the move of one voice.
    pub fn finish_voice(&mut self, voice: usize) {
        self.go(voice, core::array::from_fn(|k| self.target[k][voice]), 0);
    }

    /// Goes to the end of all moves.
    pub fn finish(&mut self) {
        (0..N).for_each(|voice| self.finish_voice(voice));
    }

    pub fn moves(&self, voice: usize) -> bool {
        self.left[voice] > 0
    }

    /// How many of the next `length` samples can go in one loop, in which each voice either moves or stands still, and whether one moves.
    #[inline(always)]
    pub fn stretch(&mut self, length: usize) -> (usize, bool) {
        let (mut count, mut moving) = (length, false);
        for voice in 0..N {
            if self.left[voice] == 1 {
                self.finish_voice(voice);
            } else if self.left[voice] > 1 {
                moving = true;
                count = count.min(self.left[voice] as usize - 1);
            }
        }
        (count, moving)
    }

    /// Behind a loop of `count` samples that [`stretch`](Glide::stretch) allowed.
    #[inline(always)]
    pub fn go_on(&mut self, count: usize) {
        for voice in 0..N {
            if self.left[voice] > 0 {
                self.done[voice] += count as u32;
                self.left[voice] -= count as u32;
            }
        }
    }
}
