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

/// Adds N voices to a stereo sum, each with a gain for the left and one for the right side, which can move without a click. For other numbers of outputs see [`Matrix`].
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
pub type Mixer<const N: usize> = Matrix<N, 2>;

/// Adds N voices to M outputs, with a gain for each voice in each output. The gains can move without a click: M = 1 is a mono sum, 2 stereo
/// ([`Mixer`]), 6 a sum for 5.1 loudspeakers, and M may be any other number.
///
/// ```
/// use dspr::Matrix;
///
/// // A stereo sound to the front, and half of it to the back.
/// let mut matrix = Matrix::<2, 4>::new([0.0; 4]);
/// matrix.move_to(0, [1.0, 0.0, 0.5, 0.0], 0);
/// matrix.move_to(1, [0.0, 1.0, 0.0, 0.5], 0);
/// let mut sum = [[0.0f32; 4]; 64];
/// matrix.add(&[[0.5, -0.5]; 64], &mut sum);
/// assert_eq!(sum[0], [0.5, -0.5, 0.25, -0.25]);
/// ```
///
/// For each output: every voice is multiplied with its gain; the products of voice v and voice v + N/2 are added, and so on with
/// the half that is left, until one number stands; that is added to the sum. Each step is rounded.
#[derive(Clone, Debug)]
pub struct Matrix<const N: usize, const M: usize> {
    set: Ramp<N, M>,
}

struct Mix<'a, const N: usize, const M: usize>(&'a mut Matrix<N, M>, &'a [[f32; N]], &'a mut [[f32; M]]);

impl<const N: usize, const M: usize> Work for Mix<'_, N, M>
where
    Voices: Width<N>,
{
    #[inline(always)]
    fn fast(self) {
        let Mix(Matrix { set }, mut from, mut to) = self;
        while !from.is_empty() {
            let (count, _) = set.stretch(from.len());
            let (now, sum);
            (now, from) = from.split_at(count);
            (sum, to) = to.split_at_mut(count);
            // A voice at rest has a step that changes nothing, so one loop is enough here.
            let mut gains = set.now.each_ref().map(|v| V::<N>::load(v));
            let steps = set.step.each_ref().map(|v| V::<N>::load(v));
            for (frame, sum) in now.iter().zip(sum) {
                let x = V::<N>::load(frame);
                for m in 0..M {
                    gains[m] = gains[m].add(steps[m]);
                    sum[m] += gains[m].mul(x).sum();
                }
            }
            gains.iter().zip(&mut set.now).for_each(|(gain, to)| gain.store(to));
        }
    }

    fn plain(self) {
        self.0.add_plain(self.1, self.2);
    }
}

impl<const N: usize, const M: usize> Matrix<N, M>
where
    Voices: Width<N>,
{
    /// All voices with the same gains, one for each output.
    pub fn new(gains: [f32; M]) -> Self {
        Matrix { set: Ramp::new(gains) }
    }

    /// Moves the gains of one voice over the next `samples` samples; 0 sets them at once.
    ///
    /// # Panics
    /// If there is no such voice.
    pub fn move_to(&mut self, voice: usize, gains: [f32; M], samples: u32) {
        self.set.go(voice, gains, samples);
    }

    /// Adds a block of voices to the sum.
    ///
    /// # Panics
    /// If the two are not of the same length.
    pub fn add(&mut self, voices: &[[f32; N]], sum: &mut [[f32; M]]) {
        assert_eq!(voices.len(), sum.len(), "the voices and the sum are not of the same length");
        run(Mix(self, voices, sum));
    }

    /// The same bits as [`add`](Matrix::add), from the formulas line by line.
    ///
    /// # Panics
    /// If the two are not of the same length.
    pub fn add_plain(&mut self, voices: &[[f32; N]], sum: &mut [[f32; M]]) {
        assert_eq!(voices.len(), sum.len(), "the voices and the sum are not of the same length");
        for (frame, sum) in voices.iter().zip(sum) {
            let mut part = [[0.0; N]; M];
            for v in 0..N {
                let gains = self.set.next(v);
                for m in 0..M {
                    part[m][v] = gains[m] * frame[v];
                }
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

impl<const N: usize> Gain<N> {
    /// Makes one voice as new and leaves the others as they are, bit for bit: for a voice that gets another sound.
    /// A gain keeps no sound: this ends its move at the target, as [`reset`](crate::Effect::reset) does for all voices.
    ///
    /// # Panics
    /// If there is no such voice.
    pub fn reset_voice(&mut self, voice: usize) {
        self.set.finish_voice(voice);
    }
}

impl<const N: usize, const M: usize> Matrix<N, M> {
    /// Makes one voice as new and leaves the others as they are, bit for bit: for a voice that gets another sound.
    /// A matrix keeps no sound: this ends the move of the voice's gains at their targets.
    ///
    /// # Panics
    /// If there is no such voice.
    pub fn reset_voice(&mut self, voice: usize) {
        self.set.finish_voice(voice); // every output of this voice
    }
}
