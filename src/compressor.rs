// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 fxd0h <weimaraner@gmail.com>

use crate::envelope::{factor, SILENCE};
use crate::lanes::{exp2, exp2_plain, fused, log2, log2_plain, run, Lanes, Voices, Width, Work, V};
use crate::Effect;

/// Settings of the [`Compressor`].
#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(C)]
pub struct CompressorSettings {
    /// Level in decibels from which on the sound is turned down; 0 is a peak of 1.
    pub threshold: f64,
    /// How many decibels more at the input give one more at the output, 1 or more. Infinity is allowed.
    pub ratio: f64,
    /// Width in decibels of the bend at the threshold; 0 is a sharp corner.
    pub knee: f64,
    /// Seconds until 99 % of a louder level is reached.
    pub attack: f64,
    /// Seconds until 99 % of the way to a lower level is gone.
    pub release: f64,
    /// Decibels to add to the result.
    pub makeup: f64,
}

impl Default for CompressorSettings {
    /// -20 dB, 4 to 1, 6 dB knee, 5 ms, 200 ms, no makeup.
    fn default() -> Self {
        CompressorSettings { threshold: -20.0, ratio: 4.0, knee: 6.0, attack: 0.005, release: 0.2, makeup: 0.0 }
    }
}

/// Turns loud parts down, by a level that follows the peaks of the sound.
///
/// ```
/// use dspr::{Compressor, CompressorSettings, Effect};
///
/// let settings = CompressorSettings { threshold: -20.0, ratio: 4.0, knee: 0.0, ..Default::default() };
/// let mut stereo = Compressor::<2>::new(48000.0, settings);
/// stereo.link(true);                          // left and right are turned down together
/// let mut block = [[1.0f32, 0.1]; 4800];
/// stereo.process(&mut block);
/// // The left side is 20 dB over the threshold; 5 dB of that stay, so 15 dB go away on both.
/// assert!((20.0 * block[4799][0].log10() + 15.0).abs() < 0.1);
/// assert!((20.0 * block[4799][1].log10() + 35.0).abs() < 0.1);
/// ```
///
/// The level comes from the same step as in [`Envelope`](crate::Envelope). The curve with its soft knee is the usual one: D. Giannoulis, M. Massberg and J. D.
/// Reiss, "Digital Dynamic Range Compressor Design", 2012. Counted in powers of two instead of decibels, with `w` for half the knee and each
/// step rounded:
///
/// ```text
/// over = log2(max(level, 1e-17)) - threshold
/// t = over + w, limited to 0 ..= 2 w
/// down = fused(t t, 1 / (4 w), over - w if over >= w, else 0)
/// y = x exp2(fused(down, 1 / ratio - 1, makeup))
/// ```
///
/// `log2` and `exp2` are series of the library's own, good to about 0.000003 dB.
#[derive(Clone, Debug)]
pub struct Compressor<const N: usize> {
    /// attack, release, threshold, w, 1 / (4 w), slope, makeup
    set: [[f32; N]; 7],
    level: [f32; N],
    linked: bool,
}

impl<const N: usize> Compressor<N>
where
    Voices: Width<N>,
{
    /// All voices with the same settings. `rate` is the number of samples in a second.
    pub fn new(rate: f64, settings: CompressorSettings) -> Self {
        let mut new = Compressor { set: [[0.0; N]; 7], level: [0.0; N], linked: false };
        (0..N).for_each(|voice| new.set(voice, rate, settings));
        new
    }

    /// New settings for one voice, from the next sample on.
    ///
    /// # Panics
    /// If there is no such voice.
    pub fn set(&mut self, voice: usize, rate: f64, settings: CompressorSettings) {
        let octaves = |decibels: f64| decibels / (20.0 * core::f64::consts::LOG10_2);
        let CompressorSettings { threshold, ratio, knee, attack, release, makeup } = settings;
        // Written so that a NaN gives 0 and 1.
        let w = if knee > 0.0 { octaves(knee) / 2.0 } else { 0.0 };
        let ratio = if ratio > 1.0 { ratio } else { 1.0 };
        let bend = if w > 0.0 { 1.0 / (4.0 * w) } else { 0.0 };
        let row =
            [factor(rate, attack), factor(rate, release), octaves(threshold) as f32, w as f32, bend as f32, (1.0 / ratio - 1.0) as f32, octaves(makeup) as f32];
        self.set.iter_mut().zip(row).for_each(|(to, value)| to[voice] = value);
    }

    /// If true, all voices are turned down by the loudest one, as the two sides of a stereo sound should be, each with its own settings.
    pub fn link(&mut self, linked: bool) {
        self.linked = linked;
    }
}

/// The largest of all lanes in every lane. A NaN counts as 0.
#[inline(always)]
pub fn loudest<const N: usize, L: Lanes>(x: L) -> L {
    let mut all = [0.0; N];
    x.store(&mut all);
    L::splat(loudest_plain(&all))
}

#[inline(always)]
pub fn loudest_plain(all: &[f32]) -> f32 {
    all.iter().fold(0.0, |most, x| if *x >= most { *x } else { most })
}

struct Run<'a, const N: usize>(&'a mut Compressor<N>, &'a mut [[f32; N]]);

impl<const N: usize> Work for Run<'_, N>
where
    Voices: Width<N>,
{
    #[inline(always)]
    fn fast(self) {
        let Run(Compressor { set, level, linked }, block) = self;
        let [attack, release, threshold, w, bend, slope, makeup] = set.each_ref().map(|v| V::<N>::load(v));
        let mut p = V::<N>::load(level);
        let (zero, least, width) = (V::<N>::splat(0.0), V::<N>::splat(SILENCE), w.add(w));
        for frame in block {
            let input = V::<N>::load(frame);
            let mut x = input.abs();
            if *linked {
                x = loudest::<N, _>(x);
            }
            p = p.pick_ge(x, release, attack).fused(p.sub(x), x);
            let over = log2(p.pick_ge(least, p, least)).sub(threshold);
            let t = over.add(w);
            let t = t.pick_ge(zero, t, zero);
            let t = width.pick_ge(t, t, width);
            let down = t.mul(t).fused(bend, over.pick_ge(w, over.sub(w), zero));
            input.mul(exp2(down.fused(slope, makeup))).store(frame);
        }
        p.store(level);
    }

    fn plain(self) {
        self.0.process_plain(self.1);
    }
}

impl<const N: usize> Effect<N> for Compressor<N>
where
    Voices: Width<N>,
{
    fn process(&mut self, block: &mut [[f32; N]]) {
        run(Run(self, block));
    }

    fn process_plain(&mut self, block: &mut [[f32; N]]) {
        for frame in block {
            let all = frame.map(f32::abs);
            for v in 0..N {
                let [attack, release, threshold, w, bend, slope, makeup] = self.set.map(|row| row[v]);
                let x = if self.linked { loudest_plain(&all) } else { all[v] };
                let before = self.level[v];
                let level = fused(if before >= x { release } else { attack }, before - x, x);
                self.level[v] = level;
                let over = log2_plain(if level >= SILENCE { level } else { SILENCE }) - threshold;
                let t = over + w;
                let t = if t >= 0.0 { t } else { 0.0 };
                let t = if t <= w + w { t } else { w + w };
                let down = fused(t * t, bend, if over >= w { over - w } else { 0.0 });
                frame[v] *= exp2_plain(fused(down, slope, makeup));
            }
        }
    }

    fn reset(&mut self) {
        self.level = [0.0; N];
    }
}

impl<const N: usize> Compressor<N> {
    /// Makes one voice as new and leaves the others as they are, bit for bit: for a voice that gets another sound.
    /// Its settings stay. No memory is asked for, so it may be called from the thread of the sound.
    /// With [`link`](Compressor::link) the level belongs to all voices together and stays: there is nothing of one voice to forget.
    ///
    /// # Panics
    /// If there is no such voice.
    pub fn reset_voice(&mut self, voice: usize) {
        assert!(voice < N, "there is no such voice");
        if !self.linked {
            self.level[voice] = 0.0;
        }
    }
}
