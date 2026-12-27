// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 fxd0h <weimaraner@gmail.com>

use crate::design::OnePoleCoefficients;
use crate::lanes::{fused, run, Lanes, Voices, Width, Work, V};
use crate::Effect;

/// The simplest filter: each output is a part of the input and a part of the output before it. As a low-pass its settings come from
/// [`design::one_pole_low_pass`](crate::design::one_pole_low_pass). It is also the usual way to smooth a control value.
///
/// ```
/// use dspr::{design, Effect, OnePole};
///
/// // A volume that jumps from 0 to 1 becomes a smooth rise.
/// let mut volume = [[1.0f32]; 480];
/// OnePole::new(design::one_pole_low_pass(48000.0, 100.0)).process(&mut volume);
/// assert!(volume[0][0] < 0.02 && volume[479][0] > 0.99);
/// ```
///
/// For each voice, with `fused(p, q, r)` = p q + r rounded once:
///
/// ```text
/// y[n] = fused(-b, y[n-1], round(a x[n]))
/// ```
#[derive(Clone, Debug)]
pub struct OnePole<const N: usize> {
    a: [f32; N],
    minus_b: [f32; N],
    last: [f32; N],
}

impl<const N: usize> OnePole<N>
where
    Voices: Width<N>,
{
    /// All voices with the same settings.
    pub fn new(settings: OnePoleCoefficients) -> Self {
        OnePole { a: [settings.a; N], minus_b: [-settings.b; N], last: [0.0; N] }
    }

    /// New settings for one voice, from the next sample on.
    ///
    /// # Panics
    /// If there is no such voice.
    pub fn set(&mut self, voice: usize, settings: OnePoleCoefficients) {
        (self.a[voice], self.minus_b[voice]) = (settings.a, -settings.b);
    }
}

struct Run<'a, const N: usize>(&'a mut OnePole<N>, &'a mut [[f32; N]]);

impl<const N: usize> Work for Run<'_, N>
where
    Voices: Width<N>,
{
    #[inline(always)]
    fn fast(self) {
        let Run(OnePole { a, minus_b, last }, block) = self;
        let (a, minus_b, mut y) = (V::<N>::load(a), V::<N>::load(minus_b), V::<N>::load(last));
        for frame in block {
            y = minus_b.fused(y, a.mul(V::<N>::load(frame)));
            y.store(frame);
        }
        y.store(last);
    }

    fn plain(self) {
        self.0.process_plain(self.1);
    }
}

impl<const N: usize> Effect<N> for OnePole<N>
where
    Voices: Width<N>,
{
    fn process(&mut self, block: &mut [[f32; N]]) {
        run(Run(self, block));
    }

    fn process_plain(&mut self, block: &mut [[f32; N]]) {
        for v in 0..N {
            for frame in block.iter_mut() {
                let y = fused(self.minus_b[v], self.last[v], self.a[v] * frame[v]);
                self.last[v] = y;
                frame[v] = y;
            }
        }
    }

    fn reset(&mut self) {
        self.last = [0.0; N];
    }
}

impl<const N: usize> OnePole<N> {
    /// Makes one voice as new and leaves the others as they are, bit for bit: for a voice that gets another sound.
    /// Its settings stay. No memory is asked for, so it may be called from the thread of the sound.
    /// If the voice was loud its output falls away at once, which is heard as a click: fade it out first.
    ///
    /// # Panics
    /// If there is no such voice.
    pub fn reset_voice(&mut self, voice: usize) {
        self.last[voice] = 0.0;
    }
}
