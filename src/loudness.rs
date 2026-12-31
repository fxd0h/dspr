// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 fxd0h <weimaraner@gmail.com>

use crate::design::Coefficients;
use crate::lanes::{fused, run, Lanes, Voices, Width, Work, V};
use crate::math::{exp10, log2};
use core::f64::consts::LOG10_2;

/// The two filters of Recommendation ITU-R BS.1770, tables 1 and 2, for 48,000 samples in a second: the shelf that stands for the head,
/// then the high-pass. The Recommendation gives no numbers for other rates; a program that works at one passes its own.
#[allow(clippy::excessive_precision)]
pub const K_WEIGHTING_48000: [Coefficients; 2] = [
    Coefficients { b0: 1.53512485958697, b1: -2.69169618940638, b2: 1.19839281085285, a1: -1.69065929318241, a2: 0.73248077421585 },
    Coefficients { b0: 1.0, b1: -2.0, b2: 1.0, a1: -1.99004745483398, a2: 0.99007225036621 },
];

/// What a [`Loudness`] meter filters with, and how long its windows are.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LoudnessSettings {
    /// Two filters that every channel goes through, one after the other. [`Coefficients::THROUGH`] leaves one out.
    pub filters: [Coefficients; 2],
    /// Frames in a step. The readings move once a step, and a step is the distance between two blocks of the gates.
    pub step: usize,
    /// Steps in the window of [`momentary`](Loudness::momentary), which is also the block of [`integrated`](Loudness::integrated).
    pub momentary: usize,
    /// Steps in the window of [`short_term`](Loudness::short_term), which is also the block of [`range`](Loudness::range).
    pub short: usize,
}

impl LoudnessSettings {
    /// BS.1770 and EBU R 128 at 48,000: steps of 100 ms, windows of 400 ms and of 3 s.
    pub const BS1770_48000: LoudnessSettings = LoudnessSettings { filters: K_WEIGHTING_48000, step: 4800, momentary: 4, short: 30 };
}

/// Bins of a tenth of a LU from -70 LUFS up; the last one takes all that is louder.
const BINS: usize = 1000;

#[derive(Clone, Copy, Debug, Default)]
struct Bin {
    count: u64,
    energy: f64,
}

/// How often blocks of each loudness came, above the absolute gate of -70 LUFS.
#[derive(Clone, Debug)]
struct Blocks(Vec<Bin>);

impl Blocks {
    fn new() -> Self {
        Blocks(vec![Bin::default(); BINS])
    }

    fn add(&mut self, energy: f64) {
        if energy > exp10((-70.0 + 0.691) / 10.0) && energy.is_finite() {
            let bin = &mut self.0[(((lufs(energy) + 70.0) * 10.0) as usize).min(BINS - 1)];
            bin.count += 1;
            bin.energy += energy;
        }
    }

    /// Count and energy of the bins whose mean is above `gate`, added from the quietest up.
    fn above(&self, gate: f64) -> Bin {
        self.0
            .iter()
            .filter(|b| b.count > 0 && b.energy / b.count as f64 > gate)
            .fold(Bin::default(), |all, b| Bin { count: all.count + b.count, energy: all.energy + b.energy })
    }

    /// The relative gate, `part` of the mean energy of all blocks; and the blocks above it.
    fn gated(&self, part: f64) -> Option<(f64, Bin)> {
        let all = self.above(0.0);
        (all.count > 0).then(|| {
            let gate = all.energy / all.count as f64 * part;
            (gate, self.above(gate))
        })
    }

    /// The loudness of the block number `at`, counted from the quietest of those above `gate`.
    fn level(&self, gate: f64, at: u64) -> f64 {
        let mut before = 0;
        for b in self.0.iter().filter(|b| b.count > 0 && b.energy / b.count as f64 > gate) {
            before += b.count;
            if before > at {
                return lufs(b.energy / b.count as f64);
            }
        }
        f64::NEG_INFINITY
    }
}

/// Loudness in LUFS of a weighted mean square.
fn lufs(energy: f64) -> f64 {
    if energy.is_nan() || energy == f64::INFINITY {
        energy
    } else if energy < f64::MIN_POSITIVE {
        f64::NEG_INFINITY
    } else {
        -0.691 + 10.0 * LOG10_2 * log2(energy)
    }
}

/// Loudness meter after ITU-R BS.1770 and EBU R 128 for a programme of `N` channels side by side: momentary, short-term, integrated with
/// its two gates, and loudness range (EBU Tech 3342). It only reads the sound.
///
/// Each channel goes through the two filters of the settings (in the form of [`Biquad`](crate::Biquad)), and its squares are added up over a
/// step. At the end of a step the sums of the channels become one energy, each with its weight. BS.1770 gives 1 to left, right and centre,
/// 1.41 to the surround channels and 0 to the channel of low effects; a channel that is not there gets 0.
///
/// ```
/// use dspr::{Loudness, LoudnessSettings};
///
/// // A tone of 1000 Hz at -23 dB of full scale on both sides of stereo sound is at -23 LUFS.
/// let tone: Vec<[f32; 2]> = (0..48000).map(|n| [0.070795 * (n as f32 * std::f32::consts::TAU / 48.0).sin(); 2]).collect();
/// let mut meter = Loudness::new(LoudnessSettings::BS1770_48000, [1.0, 1.0]);
/// meter.measure(&tone);
/// assert!((meter.momentary() + 23.0).abs() < 0.1 && (meter.integrated() + 23.0).abs() < 0.1);
/// ```
///
/// # The order of the sums
///
/// The order is part of the result, so it is fixed. For each channel, frame after frame, with `y` what the two filters give:
///
/// ```text
/// sum = fused(y, y, sum)                                        in f32, from 0 at the start of each step
/// ```
///
/// At the end of a step, in `f64`:
///
/// ```text
/// e = 0 + weight[0] sum[0] + weight[1] sum[1] + ...             channel after channel
/// z = (e of the oldest step + ... + e of the newest) / frames   over the steps of the window
/// loudness = -0.691 + 10 log10(z)
/// ```
///
/// The channels never share a sum before the end of the step, so the same bits come from the fast and the plain form, and from any way
/// to cut the sound into blocks.
///
/// # Windows and gates
///
/// Before a window has filled, the steps that are missing count as silence. A block of the gates is a window that has filled; one more
/// comes with every step. Blocks at -70 LUFS or below are left out. For the integrated loudness, so are those 10 LU or more below the
/// mean energy of the rest; for the range 20 LU, and the range goes from the 10th to the 95th of a hundred parts of what is left.
///
/// The blocks are kept as counts and energies in bins of 0.1 LU, so a programme of any length takes the same memory. The relative gate
/// takes or leaves a bin as a whole, by its mean, and the range is read from the means of two bins: both can differ by less than 0.1 LU
/// from a meter that keeps every block.
///
/// A NaN or an infinity in the input stays in the filters until [`reset`](Loudness::reset); blocks that are not finite are not counted.
#[derive(Clone, Debug)]
pub struct Loudness<const N: usize> {
    settings: LoudnessSettings,
    weights: [f32; N],
    /// x[n-1], x[n-2] of the input, the same of what the first filter gives, and of what the second gives.
    past: [[f32; N]; 6],
    sum: [f32; N],
    /// Frames in the step that runs.
    filled: usize,
    /// The energies of the last steps, round and round.
    steps: Vec<f64>,
    next: usize,
    done: u64,
    integrated: Blocks,
    range: Blocks,
}

impl<const N: usize> Loudness<N>
where
    Voices: Width<N>,
{
    /// A meter that has heard nothing. It asks for its memory here, about 32 KB, and never later.
    ///
    /// # Panics
    /// If the step or one of the windows is 0.
    pub fn new(settings: LoudnessSettings, weights: [f32; N]) -> Self {
        assert!(settings.step > 0 && settings.momentary > 0 && settings.short > 0, "a step or a window is empty");
        let steps = vec![0.0; settings.momentary.max(settings.short)];
        Loudness { settings, weights, past: [[0.0; N]; 6], sum: [0.0; N], filled: 0, steps, next: 0, done: 0, integrated: Blocks::new(), range: Blocks::new() }
    }

    /// The weight of one channel, from the end of the step that runs.
    ///
    /// # Panics
    /// If there is no such channel.
    pub fn set_weight(&mut self, channel: usize, weight: f32) {
        self.weights[channel] = weight;
    }

    /// Hears a block of any length, also none.
    pub fn measure(&mut self, mut block: &[[f32; N]]) {
        while !block.is_empty() {
            let (now, later) = block.split_at(block.len().min(self.settings.step - self.filled));
            run(Run(self, now));
            self.count(now.len());
            block = later;
        }
    }

    /// The same bits as [`measure`](Loudness::measure), from the formulas line by line, one channel after another and with no vector.
    pub fn measure_plain(&mut self, mut block: &[[f32; N]]) {
        while !block.is_empty() {
            let (now, later) = block.split_at(block.len().min(self.settings.step - self.filled));
            self.plain(now);
            self.count(now.len());
            block = later;
        }
    }

    /// [`measure`](Loudness::measure) for one buffer for each channel.
    ///
    /// # Panics
    /// If the buffers are not all of the same length.
    pub fn measure_planar(&mut self, channels: [&[f32]; N]) {
        const PART: usize = 64;
        let length = channels[0].len();
        assert!(channels.iter().all(|channel| channel.len() == length), "the channels are not of the same length");
        let mut part = [[0.0; N]; PART];
        for at in (0..length).step_by(PART) {
            let part = &mut part[..PART.min(length - at)];
            crate::frames::gather_from(&channels, at, part);
            self.measure(part);
        }
    }

    fn plain(&mut self, block: &[[f32; N]]) {
        let [f, g] = self.settings.filters;
        for v in 0..N {
            let [mut x1, mut x2, mut y1, mut y2, mut z1, mut z2] = self.past.map(|past| past[v]);
            let mut sum = self.sum[v];
            for frame in block {
                let x = frame[v];
                let y = fused(-f.a1, y1, fused(-f.a2, y2, fused(f.b0, x, fused(f.b1, x1, f.b2 * x2))));
                let z = fused(-g.a1, z1, fused(-g.a2, z2, fused(g.b0, y, fused(g.b1, y1, g.b2 * y2))));
                sum = fused(z, z, sum);
                (x2, x1, y2, y1, z2, z1) = (x1, x, y1, y, z1, z);
            }
            for (past, value) in self.past.iter_mut().zip([x1, x2, y1, y2, z1, z2]) {
                past[v] = value;
            }
            self.sum[v] = sum;
        }
    }

    /// Takes `frames` more into the step, and closes it when it is full.
    fn count(&mut self, frames: usize) {
        self.filled += frames;
        if self.filled < self.settings.step {
            return;
        }
        let energy = self.weights.iter().zip(&self.sum).fold(0.0, |e, (w, s)| e + f64::from(*w) * f64::from(*s));
        (self.sum, self.filled) = ([0.0; N], 0);
        self.steps[self.next] = energy;
        self.next = (self.next + 1) % self.steps.len();
        self.done += 1;
        if self.done >= self.settings.momentary as u64 {
            let z = self.mean(self.settings.momentary);
            self.integrated.add(z);
        }
        if self.done >= self.settings.short as u64 {
            let z = self.mean(self.settings.short);
            self.range.add(z);
        }
    }

    /// The mean square over the last `steps` steps, added from the oldest to the newest.
    fn mean(&self, steps: usize) -> f64 {
        let length = self.steps.len();
        let sum = (0..steps).fold(0.0, |sum, k| sum + self.steps[(self.next + length - steps + k) % length]);
        sum / (steps * self.settings.step) as f64
    }

    /// Loudness of the last [`momentary`](LoudnessSettings::momentary) steps, in LUFS. Silence is minus infinity.
    pub fn momentary(&self) -> f64 {
        lufs(self.mean(self.settings.momentary))
    }

    /// Loudness of the last [`short`](LoudnessSettings::short) steps, in LUFS.
    pub fn short_term(&self) -> f64 {
        lufs(self.mean(self.settings.short))
    }

    /// Loudness of all that was heard, with the two gates, in LUFS; minus infinity while no block has passed them. Looks at every bin,
    /// so it costs a few microseconds.
    pub fn integrated(&self) -> f64 {
        match self.integrated.gated(0.1) {
            Some((_, kept)) => lufs(kept.energy / kept.count as f64),
            None => f64::NEG_INFINITY,
        }
    }

    /// Loudness range in LU; 0 while there is nothing to tell. Costs as much as [`integrated`](Loudness::integrated).
    pub fn range(&self) -> f64 {
        let Some((gate, kept)) = self.range.gated(0.01) else { return 0.0 };
        // The nearest block to 10 and to 95 hundredths of the way through, as Tech 3342 takes them.
        let at = |hundredths: u64| self.range.level(gate, ((kept.count - 1) * hundredths + 50) / 100);
        at(95) - at(10)
    }

    /// Makes one channel as new and leaves the rest of the meter as it is: for a channel that gets another sound. What it had in the step
    /// that runs is dropped. No memory is asked for.
    ///
    /// # Panics
    /// If there is no such channel.
    pub fn reset_voice(&mut self, channel: usize) {
        self.past.iter_mut().for_each(|past| past[channel] = 0.0);
        self.sum[channel] = 0.0;
    }

    /// Forgets all that was heard. The settings and the weights stay. No memory is asked for.
    pub fn reset(&mut self) {
        (self.past, self.sum) = ([[0.0; N]; 6], [0.0; N]);
        (self.filled, self.next, self.done) = (0, 0, 0);
        self.steps.fill(0.0);
        self.integrated.0.fill(Bin::default());
        self.range.0.fill(Bin::default());
    }
}

struct Run<'a, const N: usize>(&'a mut Loudness<N>, &'a [[f32; N]]);

impl<const N: usize> Work for Run<'_, N>
where
    Voices: Width<N>,
{
    #[inline(always)]
    fn fast(self) {
        let Run(meter, block) = self;
        let [f, g] = meter.settings.filters;
        let [b0, b1, b2, m1, m2] = [f.b0, f.b1, f.b2, -f.a1, -f.a2].map(V::<N>::splat);
        let [c0, c1, c2, n1, n2] = [g.b0, g.b1, g.b2, -g.a1, -g.a2].map(V::<N>::splat);
        let [mut x1, mut x2, mut y1, mut y2, mut z1, mut z2] = meter.past.each_ref().map(|v| V::<N>::load(v));
        let mut sum = V::<N>::load(&meter.sum);
        for frame in block {
            let x = V::<N>::load(frame);
            let y = m1.fused(y1, m2.fused(y2, b0.fused(x, b1.fused(x1, b2.mul(x2)))));
            let z = n1.fused(z1, n2.fused(z2, c0.fused(y, c1.fused(y1, c2.mul(y2)))));
            sum = z.fused(z, sum);
            (x2, x1, y2, y1, z2, z1) = (x1, x, y1, y, z1, z);
        }
        for (to, v) in meter.past.iter_mut().zip([x1, x2, y1, y2, z1, z2]) {
            v.store(to);
        }
        sum.store(&mut meter.sum);
    }

    fn plain(self) {
        self.0.plain(self.1);
    }
}
