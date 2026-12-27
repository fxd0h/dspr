// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 fxd0h <weimaraner@gmail.com>

use crate::lanes::{fused, run, Lanes, Voices, Width, Work, V};
use crate::math::exp2;
use crate::Effect;
use core::f64::consts::LOG2_10;

/// Follows the level of a sound, as a level meter or a compressor needs it. The block holds the sound before and its level after.
///
/// The level rises with the `attack` time and falls with the `release` time: after that time, 1 % of the way to a new steady level is left.
///
/// ```
/// use dspr::{Effect, Envelope};
///
/// // A simple compressor: what is louder than 0.25 is turned down to a quarter of the excess in decibels.
/// let sound: Vec<[f32; 1]> = (0..4800).map(|n| [(n as f32 * 0.2).sin()]).collect();
/// let mut level = sound.clone();
/// Envelope::new(48000.0, 0.005, 0.1).process(&mut level);
/// let quieter = |(x, level): (&[f32; 1], &[f32; 1])| if level[0] > 0.25 { x[0] * (level[0] / 0.25).powf(1.0 / 4.0 - 1.0) } else { x[0] };
/// let out: Vec<f32> = sound.iter().zip(&level).map(quieter).collect();
/// assert!(out[2400..].iter().all(|x| x.abs() < 0.5));
/// ```
///
/// For each voice, with `fused(p, q, r)` = p q + r rounded once:
///
/// ```text
/// x = |input[n]|
/// c = release factor if p[n-1] >= x, else attack factor
/// p[n] = fused(c, round(p[n-1] - x), x)
/// output[n] = p[n] if p[n] >= 1e-17, else 0
/// factor = 100^(-1 / (rate time))
/// ```
#[derive(Clone, Debug)]
pub struct Envelope<const N: usize> {
    attack: [f32; N],
    release: [f32; N],
    level: [f32; N],
}

/// Levels below this are written as zero.
pub(crate) const SILENCE: f32 = 1e-17;

/// `rate` in samples a second, `time` in seconds. No time, a negative one and NaN give 0: the level follows at once.
pub(crate) fn factor(rate: f64, time: f64) -> f32 {
    let samples = rate * time;
    if samples > 0.0 {
        exp2(-2.0 * LOG2_10 / samples) as f32
    } else {
        0.0
    }
}

impl<const N: usize> Envelope<N>
where
    Voices: Width<N>,
{
    /// All voices with the same times, in seconds. `rate` is the number of samples in a second.
    pub fn new(rate: f64, attack: f64, release: f64) -> Self {
        Envelope { attack: [factor(rate, attack); N], release: [factor(rate, release); N], level: [0.0; N] }
    }

    /// New times for one voice, from the next sample on.
    ///
    /// # Panics
    /// If there is no such voice.
    pub fn set(&mut self, voice: usize, rate: f64, attack: f64, release: f64) {
        self.attack[voice] = factor(rate, attack);
        self.release[voice] = factor(rate, release);
    }
}

struct Run<'a, const N: usize>(&'a mut Envelope<N>, &'a mut [[f32; N]]);

impl<const N: usize> Work for Run<'_, N>
where
    Voices: Width<N>,
{
    #[inline(always)]
    fn fast(self) {
        let Run(Envelope { attack, release, level }, block) = self;
        let (attack, release, mut p) = (V::<N>::load(attack), V::<N>::load(release), V::<N>::load(level));
        let (silence, zero) = (V::<N>::splat(SILENCE), V::<N>::splat(0.0));
        for frame in block {
            let x = V::<N>::load(frame).abs();
            p = p.pick_ge(x, release, attack).fused(p.sub(x), x);
            p.pick_ge(silence, p, zero).store(frame);
        }
        p.store(level);
    }

    fn plain(self) {
        self.0.process_plain(self.1);
    }
}

impl<const N: usize> Effect<N> for Envelope<N>
where
    Voices: Width<N>,
{
    fn process(&mut self, block: &mut [[f32; N]]) {
        run(Run(self, block));
    }

    fn process_plain(&mut self, block: &mut [[f32; N]]) {
        for v in 0..N {
            for frame in block.iter_mut() {
                let x = frame[v].abs();
                let before = self.level[v];
                let factor = if before >= x { self.release[v] } else { self.attack[v] };
                let level = fused(factor, before - x, x);
                self.level[v] = level;
                frame[v] = if level >= SILENCE { level } else { 0.0 };
            }
        }
    }

    fn reset(&mut self) {
        self.level = [0.0; N];
    }
}

impl<const N: usize> Envelope<N> {
    /// Makes one voice as new and leaves the others as they are, bit for bit: for a voice that gets another sound.
    /// The level of the voice is 0 again. Its settings stay. No memory is asked for, so it may be called from the thread of the sound.
    ///
    /// # Panics
    /// If there is no such voice.
    pub fn reset_voice(&mut self, voice: usize) {
        self.level[voice] = 0.0;
    }
}
