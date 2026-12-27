// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 fxd0h <weimaraner@gmail.com>

use crate::envelope::factor;
use crate::lanes::{fused, run, Lanes, Voices, Width, Work, V};
use crate::math::exp10;
use crate::Effect;

/// Keeps every sample at or below a ceiling. It hears each peak a little before it lets it out, so it can turn the sound down in time and
/// smoothly. The output is late by [`latency`](Limiter::latency) samples.
///
/// ```
/// use dspr::{Effect, Limiter};
///
/// let mut limiter = Limiter::<1>::new(48000.0, 0.0, 0.002, 0.1);    // 0 dB, 2 ms ahead, 100 ms to come back
/// let mut block: Vec<[f32; 1]> = (0..4800).map(|n| [3.0 * (n as f32 * 0.05).sin()]).collect();
/// limiter.process(&mut block);
/// assert!(block.iter().all(|x| x[0].abs() <= 1.0));
/// ```
///
/// For each voice, with L for the samples ahead:
///
/// ```text
/// need[n] = 1 if |x[n]| <= ceiling, else round(ceiling / |x[n]|)
/// hold[n] = smallest of the last L needs
/// r[n] = hold[n] if r[n-1] >= hold[n], else fused(release factor, round(r[n-1] - hold[n]), hold[n])
/// gain[n] = mean of the last L values of r
/// y[n] = round(x[n - L + 1] gain[n]), limited to the ceiling (for the rounding of the mean)
/// ```
///
/// The smallest and the sum of the last L are kept in two parts, one for the block of L samples that is under way and one for the block before (M. van
/// Herk, 1992, for the smallest). So no error can grow with time, and a quiet sound goes through unchanged. Once in L samples a short extra loop over L samples prepares the next
/// block.
#[derive(Clone, Debug)]
pub struct Limiter<const N: usize> {
    ceiling: [f32; N],
    release: [f32; N],
    linked: bool,
    /// Place in the block of L samples.
    at: usize,
    sound: Vec<[f32; N]>,
    /// Before the place: the needs of this block. From the place on: the smallest from there to the end of the block before.
    needs: Vec<[f32; N]>,
    /// The same with r and sums.
    parts: Vec<[f32; N]>,
    /// The smallest need and the sum of r of this block so far, and the last r.
    least: [f32; N],
    sum: [f32; N],
    r: [f32; N],
}

impl<const N: usize> Limiter<N>
where
    Voices: Width<N>,
{
    /// All voices with the same settings: the ceiling in decibels (0 is 1.0), and in seconds how far to hear ahead (at most 1) and how long
    /// it takes until 1 % of a reduction is left. This allocates.
    pub fn new(rate: f64, ceiling: f64, ahead: f64, release: f64) -> Self {
        let length = ((rate * ahead.clamp(0.0, 1.0) + 0.5) as usize).clamp(1, 1 << 20);
        let nothing = vec![[0.0; N]; length];
        let mut new = Limiter {
            ceiling: [0.0; N],
            release: [0.0; N],
            linked: false,
            at: 0,
            sound: nothing.clone(),
            needs: nothing.clone(),
            parts: nothing,
            least: [1.0; N],
            sum: [0.0; N],
            r: [1.0; N],
        };
        new.reset();
        (0..N).for_each(|voice| new.set(voice, rate, ceiling, release));
        new
    }

    /// New settings for one voice, from the next sample on. A lower ceiling holds at once, so it can be heard if the sound is above it just then.
    ///
    /// # Panics
    /// If there is no such voice.
    pub fn set(&mut self, voice: usize, rate: f64, ceiling: f64, release: f64) {
        self.ceiling[voice] = exp10(ceiling / 20.0).clamp(1e-10, 1e10) as f32;
        self.release[voice] = factor(rate, release);
    }

    /// If true, all voices are turned down together, as the two sides of a stereo sound should be: by the smallest need of all.
    pub fn link(&mut self, linked: bool) {
        self.linked = linked;
    }

    /// How many samples the output is late.
    pub fn latency(&self) -> usize {
        self.sound.len() - 1
    }
}

#[inline(always)]
fn smallest(needs: &[f32]) -> f32 {
    needs.iter().fold(1.0, |least, need| if *need <= least { *need } else { least })
}

struct Run<'a, const N: usize>(&'a mut Limiter<N>, &'a mut [[f32; N]]);

impl<const N: usize> Work for Run<'_, N>
where
    Voices: Width<N>,
{
    #[inline(always)]
    fn fast(self) {
        let Run(limiter, block) = self;
        let load = |from: &[f32; N]| V::<N>::load(from);
        let min = |a: V<N>, b: V<N>| b.pick_ge(a, a, b);
        let (ceiling, release) = (load(&limiter.ceiling), load(&limiter.release));
        let (one, zero) = (V::<N>::splat(1.0), V::<N>::splat(0.0));
        let below = zero.sub(ceiling);
        let length = limiter.sound.len();
        let all = V::<N>::splat(length as f32);
        let (mut least, mut sum, mut r) = (load(&limiter.least), load(&limiter.sum), load(&limiter.r));
        let (sound, needs, parts) = (&mut limiter.sound[..length], &mut limiter.needs[..length], &mut limiter.parts[..length]);
        for frame in block {
            let at = limiter.at;
            let next = if at + 1 == length { 0 } else { at + 1 };
            let x = load(frame);
            sound[at] = *frame;
            let a = x.abs();
            // A NaN is not above the ceiling.
            let mut need = ceiling.pick_ge(a, one, a.pick_ge(ceiling, ceiling.div(a), one));
            if limiter.linked {
                let mut all = [0.0; N];
                need.store(&mut all);
                need = V::<N>::splat(smallest(&all));
            }
            need.store(&mut needs[at]);
            least = min(least, need);
            let hold = if next == 0 { least } else { min(least, load(&needs[next])) };
            r = r.pick_ge(hold, hold, release.fused(r.sub(hold), hold));
            r.store(&mut parts[at]);
            sum = sum.add(r);
            let gain = if next == 0 { sum } else { sum.add(load(&parts[next])) }.div(all);
            let y = load(&sound[next]).mul(gain);
            let y = y.pick_ge(ceiling, ceiling, y);
            below.pick_ge(y, below, y).store(frame);
            if next == 0 {
                (least, sum) = (one, zero);
                for i in (0..length - 1).rev() {
                    min(load(&needs[i]), load(&needs[i + 1])).store(&mut needs[i]);
                    load(&parts[i]).add(load(&parts[i + 1])).store(&mut parts[i]);
                }
            }
            limiter.at = next;
        }
        least.store(&mut limiter.least);
        sum.store(&mut limiter.sum);
        r.store(&mut limiter.r);
    }

    fn plain(self) {
        self.0.process_plain(self.1);
    }
}

impl<const N: usize> Effect<N> for Limiter<N>
where
    Voices: Width<N>,
{
    fn process(&mut self, block: &mut [[f32; N]]) {
        run(Run(self, block));
    }

    fn process_plain(&mut self, block: &mut [[f32; N]]) {
        let length = self.sound.len();
        let min = |a: f32, b: f32| if a <= b { a } else { b };
        for frame in block {
            let (at, next) = (self.at, (self.at + 1) % length);
            self.sound[at] = *frame;
            let mut need: [f32; N] = core::array::from_fn(|v| {
                let (a, ceiling) = (frame[v].abs(), self.ceiling[v]);
                if a > ceiling {
                    ceiling / a
                } else {
                    1.0
                }
            });
            if self.linked {
                need = [smallest(&need); N];
            }
            for v in 0..N {
                self.needs[at][v] = need[v];
                self.least[v] = min(self.least[v], need[v]);
                let hold = if next == 0 { self.least[v] } else { min(self.least[v], self.needs[next][v]) };
                let r = if self.r[v] >= hold { hold } else { fused(self.release[v], self.r[v] - hold, hold) };
                self.r[v] = r;
                self.parts[at][v] = r;
                self.sum[v] += r;
                let sum = if next == 0 { self.sum[v] } else { self.sum[v] + self.parts[next][v] };
                let (y, ceiling) = (self.sound[next][v] * (sum / length as f32), self.ceiling[v]);
                let y = if y >= ceiling { ceiling } else { y };
                frame[v] = if y <= -ceiling { -ceiling } else { y };
                if next == 0 {
                    (self.least[v], self.sum[v]) = (1.0, 0.0);
                    for i in (0..length - 1).rev() {
                        self.needs[i][v] = min(self.needs[i][v], self.needs[i + 1][v]);
                        self.parts[i][v] += self.parts[i + 1][v];
                    }
                }
            }
            self.at = next;
        }
    }

    fn reset(&mut self) {
        self.at = 0;
        self.sound.fill([0.0; N]);
        self.needs.fill([1.0; N]);
        let length = self.parts.len();
        self.parts.iter_mut().enumerate().for_each(|(i, part)| *part = [(length - i) as f32; N]);
        (self.least, self.sum, self.r) = ([1.0; N], [0.0; N], [1.0; N]);
    }
}

impl<const N: usize> Limiter<N> {
    /// Makes one voice as new and leaves the others as they are, bit for bit: for a voice that gets another sound.
    /// Its settings stay. No memory is asked for, so it may be called from the thread of the sound.
    /// The sound of the voice that still waits to come out is dropped. If the voice was loud its output falls away at once, which is heard as a click: fade it out first.
    /// The voice is then as one that has heard only silence since the limiter was made or reset. Its samples are those of a new limiter to within the
    /// rounding of the running mean, whose blocks all voices share.
    ///
    /// With [`link`](Limiter::link) the gain belongs to all voices together and stays; only the waiting sound of the voice is dropped.
    ///
    /// # Panics
    /// If there is no such voice.
    pub fn reset_voice(&mut self, voice: usize) {
        assert!(voice < N, "there is no such voice");
        self.sound.iter_mut().for_each(|frame| frame[voice] = 0.0);
        if !self.linked {
            // With the needs and the last r of silence, no sample that comes from now on is turned down for what came before. The sums of r that are
            // left belong only to samples that now are silent.
            self.needs.iter_mut().for_each(|frame| frame[voice] = 1.0);
            (self.least[voice], self.r[voice]) = (1.0, 1.0);
        }
    }
}
