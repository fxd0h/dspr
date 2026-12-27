// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 fxd0h <weimaraner@gmail.com>

use crate::design::Coefficients;
use crate::lanes::{fused, run, Lanes, Voices, Width, Work, V};
use crate::Effect;

/// Second-order filter, "direct form I": it remembers two inputs and two outputs. The settings come from [`design`](crate::design).
///
/// For each voice, with `fused(p, q, r)` = p q + r rounded once:
///
/// ```text
/// w    = fused(b0, x[n], fused(b1, x[n-1], round(b2 x[n-2])))
/// y[n] = fused(-a1, y[n-1], fused(-a2, y[n-2], w))
/// ```
///
/// Of all orders to add the five parts this one has the shortest way from one output to the next: one multiply-add. For a filter with
/// several sections use several of these, one after another on the same block.
///
/// Settings may change between blocks. A large step can be heard as a click.
///
/// ```
/// use dspr::{design, Biquad, Effect};
///
/// // Two equalizer bands on stereo sound: 3 dB more at 100 Hz, and 6 dB less above 8 kHz.
/// let mut bands = [
///     Biquad::<2>::new(design::peak(48000.0, 100.0, 1.0, 3.0)),
///     Biquad::<2>::new(design::high_shelf(48000.0, 8000.0, design::FLAT, -6.0)),
/// ];
/// let mut block = [[1.0f32, -1.0]; 512];
/// for band in &mut bands {
///     band.process(&mut block);
/// }
/// assert_eq!(block[511][0], -block[511][1]);
/// ```
#[derive(Clone, Debug)]
pub struct Biquad<const N: usize> {
    /// b0, b1, b2, -a1, -a2; in each a value for every voice.
    k: [[f32; N]; 5],
    /// x[n-1], x[n-2], y[n-1], y[n-2].
    past: [[f32; N]; 4],
}

impl<const N: usize> Biquad<N>
where
    Voices: Width<N>,
{
    /// All voices with the same settings.
    pub fn new(settings: Coefficients) -> Self {
        let mut new = Biquad { k: [[0.0; N]; 5], past: [[0.0; N]; 4] };
        (0..N).for_each(|voice| new.set(voice, settings));
        new
    }

    /// New settings for one voice, from the next sample on.
    ///
    /// # Panics
    /// If there is no such voice.
    pub fn set(&mut self, voice: usize, settings: Coefficients) {
        let Coefficients { b0, b1, b2, a1, a2 } = settings;
        for (row, value) in self.k.iter_mut().zip([b0, b1, b2, -a1, -a2]) {
            row[voice] = value;
        }
    }
}

struct Run<'a, const N: usize>(&'a mut Biquad<N>, &'a mut [[f32; N]]);

impl<const N: usize> Work for Run<'_, N>
where
    Voices: Width<N>,
{
    #[inline(always)]
    fn fast(self) {
        let Run(Biquad { k, past }, block) = self;
        let [b0, b1, b2, m1, m2] = k.each_ref().map(|v| V::<N>::load(v));
        let [mut x1, mut x2, mut y1, mut y2] = past.each_ref().map(|v| V::<N>::load(v));
        for frame in block {
            let x = V::<N>::load(frame);
            let w = b0.fused(x, b1.fused(x1, b2.mul(x2)));
            let y = m1.fused(y1, m2.fused(y2, w));
            y.store(frame);
            (x2, x1, y2, y1) = (x1, x, y1, y);
        }
        for (to, v) in past.iter_mut().zip([x1, x2, y1, y2]) {
            v.store(to);
        }
    }

    fn plain(self) {
        self.0.process_plain(self.1);
    }
}

impl<const N: usize> Effect<N> for Biquad<N>
where
    Voices: Width<N>,
{
    fn process(&mut self, block: &mut [[f32; N]]) {
        run(Run(self, block));
    }

    fn process_plain(&mut self, block: &mut [[f32; N]]) {
        for v in 0..N {
            let [b0, b1, b2, minus_a1, minus_a2] = self.k.map(|k| k[v]);
            let [mut x1, mut x2, mut y1, mut y2] = self.past.map(|past| past[v]);
            for frame in block.iter_mut() {
                let x = frame[v];
                let w = fused(b0, x, fused(b1, x1, b2 * x2));
                let y = fused(minus_a1, y1, fused(minus_a2, y2, w));
                (x2, x1, y2, y1) = (x1, x, y1, y);
                frame[v] = y;
            }
            for (past, value) in self.past.iter_mut().zip([x1, x2, y1, y2]) {
                past[v] = value;
            }
        }
    }

    fn reset(&mut self) {
        self.past = [[0.0; N]; 4];
    }
}

impl<const N: usize> Biquad<N> {
    /// Makes one voice as new and leaves the others as they are, bit for bit: for a voice that gets another sound.
    /// Its settings stay. No memory is asked for, so it may be called from the thread of the sound.
    /// If the voice was loud its output falls away at once, which is heard as a click: fade it out first.
    ///
    /// # Panics
    /// If there is no such voice.
    pub fn reset_voice(&mut self, voice: usize) {
        self.past.iter_mut().for_each(|past| past[voice] = 0.0);
    }
}
