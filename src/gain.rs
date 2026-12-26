// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 fxd0h <weimaraner@gmail.com>

use crate::lanes::{run, Lanes, Voices, Width, Work, V};
use crate::math::{cos, sin};
use crate::ramp::Ramp;
use crate::Effect;

/// Volume of each voice, which can move without a click.
///
/// ```
/// use dspr::{Effect, Gain};
///
/// let mut gain = Gain::<1>::new(1.0);
/// gain.move_to(0, 0.0, 4);
/// let mut block = [[1.0f32]; 6];
/// gain.process(&mut block);
/// assert_eq!(block.as_flattened(), [0.75, 0.5, 0.25, 0.0, 0.0, 0.0]);
/// ```
///
/// `y[n] = round(gain[n] x[n])`. A move goes in equal steps: each sample adds `round(round(target - start) / samples)`, and the last one uses
/// the target itself.
#[derive(Clone, Debug)]
pub struct Gain<const N: usize> {
    set: Ramp<N, 1>,
}

impl<const N: usize> Gain<N>
where
    Voices: Width<N>,
{
    /// All voices with the same gain; 1 changes nothing.
    pub fn new(gain: f32) -> Self {
        Gain { set: Ramp::new([gain]) }
    }

    /// Moves the gain of one voice to `gain` over the next `samples` samples; 0 sets it at once.
    ///
    /// # Panics
    /// If there is no such voice.
    pub fn move_to(&mut self, voice: usize, gain: f32, samples: u32) {
        self.set.go(voice, [gain], samples);
    }
}

struct Run<'a, const N: usize>(&'a mut Gain<N>, &'a mut [[f32; N]]);

impl<const N: usize> Work for Run<'_, N>
where
    Voices: Width<N>,
{
    #[inline(always)]
    fn fast(self) {
        let Run(Gain { set }, mut block) = self;
        while !block.is_empty() {
            let (count, moving) = set.stretch(block.len());
            let (now, rest) = block.split_at_mut(count);
            block = rest;
            let mut gain = V::<N>::load(&set.now[0]);
            if moving {
                let step = V::<N>::load(&set.step[0]);
                for frame in now {
                    gain = gain.add(step);
                    gain.mul(V::<N>::load(frame)).store(frame);
                }
                gain.store(&mut set.now[0]);
            } else {
                for frame in now {
                    gain.mul(V::<N>::load(frame)).store(frame);
                }
            }
        }
    }

    fn plain(self) {
        self.0.process_plain(self.1);
    }
}

impl<const N: usize> Effect<N> for Gain<N>
where
    Voices: Width<N>,
{
    fn process(&mut self, block: &mut [[f32; N]]) {
        run(Run(self, block));
    }

    fn process_plain(&mut self, block: &mut [[f32; N]]) {
        for v in 0..N {
            for frame in block.iter_mut() {
                let [gain] = self.set.next(v);
                frame[v] *= gain;
            }
        }
    }

    /// Ends all moves at their targets.
    fn reset(&mut self) {
        self.set.finish();
    }
}

/// Gains for left and right that put a sound at a place from -1 (left) to 1 (right), equally loud everywhere: a quarter of a circle.
pub fn pan(place: f64) -> [f32; 2] {
    let place = if place > -1.0 { place } else { -1.0 };
    let angle = (if place < 1.0 { place } else { 1.0 } + 1.0) * core::f64::consts::FRAC_PI_4;
    [cos(angle) as f32, sin(angle) as f32]
}

/// Adds N voices to a stereo sum, each with a gain for the left and one for the right side, which can move without a click.
///
/// ```
/// use dspr::{pan, Mixer};
///
/// let voices = [[0.5f32, 0.25, 0.0, 0.125]; 64];
/// let mut mixer = Mixer::<4>::new([0.0, 0.0]);
/// mixer.move_to(0, pan(-1.0), 0);             // the first voice left, the second right, at once
/// mixer.move_to(1, pan(1.0), 0);
/// let mut sum = [[0.0f32; 2]; 64];
/// mixer.add(&voices, &mut sum);
/// assert_eq!(sum[0], [0.5, 0.25]);
/// ```
///
/// For each side: every voice is multiplied with its gain; the products of voice v and voice v + N/2 are added, and so on with
/// the half that is left, until one number stands; that is added to the sum. Each step is rounded.
#[derive(Clone, Debug)]
pub struct Mixer<const N: usize> {
    set: Ramp<N, 2>,
}

struct Mix<'a, const N: usize>(&'a mut Mixer<N>, &'a [[f32; N]], &'a mut [[f32; 2]]);

impl<const N: usize> Work for Mix<'_, N>
where
    Voices: Width<N>,
{
    #[inline(always)]
    fn fast(self) {
        let Mix(Mixer { set }, mut from, mut to) = self;
        while !from.is_empty() {
            let (count, _) = set.stretch(from.len());
            let (now, sum);
            (now, from) = from.split_at(count);
            (sum, to) = to.split_at_mut(count);
            // A voice at rest has a step that changes nothing, so one loop is enough here.
            let [mut left, mut right] = set.now.each_ref().map(|v| V::<N>::load(v));
            let [dl, dr] = set.step.each_ref().map(|v| V::<N>::load(v));
            for (frame, sum) in now.iter().zip(sum) {
                let x = V::<N>::load(frame);
                (left, right) = (left.add(dl), right.add(dr));
                sum[0] += left.mul(x).sum();
                sum[1] += right.mul(x).sum();
            }
            left.store(&mut set.now[0]);
            right.store(&mut set.now[1]);
        }
    }

    fn plain(self) {
        self.0.add_plain(self.1, self.2);
    }
}

impl<const N: usize> Mixer<N>
where
    Voices: Width<N>,
{
    /// All voices with the same gains for left and right.
    pub fn new(gains: [f32; 2]) -> Self {
        Mixer { set: Ramp::new(gains) }
    }

    /// Moves the gains of one voice over the next `samples` samples; 0 sets them at once.
    ///
    /// # Panics
    /// If there is no such voice.
    pub fn move_to(&mut self, voice: usize, gains: [f32; 2], samples: u32) {
        self.set.go(voice, gains, samples);
    }

    /// Adds a block of voices to the sum.
    ///
    /// # Panics
    /// If the two are not of the same length.
    pub fn add(&mut self, voices: &[[f32; N]], sum: &mut [[f32; 2]]) {
        assert_eq!(voices.len(), sum.len(), "the voices and the sum are not of the same length");
        run(Mix(self, voices, sum));
    }

    /// The same bits as [`add`](Mixer::add), from the formulas line by line.
    ///
    /// # Panics
    /// If the two are not of the same length.
    pub fn add_plain(&mut self, voices: &[[f32; N]], sum: &mut [[f32; 2]]) {
        assert_eq!(voices.len(), sum.len(), "the voices and the sum are not of the same length");
        for (frame, sum) in voices.iter().zip(sum) {
            let mut part = [[0.0; N]; 2];
            for v in 0..N {
                let gains = self.set.next(v);
                part[0][v] = gains[0] * frame[v];
                part[1][v] = gains[1] * frame[v];
            }
            for (sum, mut part) in sum.iter_mut().zip(part) {
                let mut half = N / 2;
                while half > 0 {
                    for v in 0..half {
                        part[v] += part[v + half];
                    }
                    half /= 2;
                }
                *sum += part[0];
            }
        }
    }
}
