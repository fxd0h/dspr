// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 fxd0h <weimaraner@gmail.com>

use crate::design::SvfCoefficients;
use crate::lanes::{fused, run, Lanes, Voices, Width, Work, V};
use crate::ramp::Ramp;
use crate::Effect;

/// State-variable filter: a second-order filter whose settings may move while it runs, without clicks and without growing loud. It also keeps
/// its precision at low frequencies. It costs more time than a [`Biquad`](crate::Biquad).
///
/// ```
/// use dspr::{design::SvfCoefficients, Effect, Svf};
///
/// let at = |freq| SvfCoefficients::low_pass(48000.0, freq, 4.0);
/// let mut filter = Svf::<1>::new(at(200.0));
/// filter.move_to(0, at(5000.0), 24000);      // a sweep of half a second
/// let mut block = [[0.1f32]; 512];
/// for _ in 0..50 {
///     filter.process(&mut block);
/// }
/// assert!(block[511][0].is_finite());
/// ```
///
/// For each voice, with `fused(p, q, r)` = p q + r rounded once; all other steps are rounded one by one:
///
/// ```text
/// a1 = 1 / fused(g, g + k, 1);  a2 = g a1;  a3 = g a2
/// v3 = x - s2
/// v1 = fused(a1, s1, a2 v3)                    the band output
/// v2 = fused(a3, v3, fused(a2, s1, s2))        the low output
/// s1 = fused(2, v1, -s1);  s2 = fused(2, v2, -s2)
/// y = fused(mix2, v2, fused(mix1, v1, mix0 x))
/// ```
#[derive(Clone, Debug)]
pub struct Svf<const N: usize> {
    /// g, k and the three parts of the mix.
    set: Ramp<N, 5>,
    past: [[f32; N]; 2],
}

fn row(SvfCoefficients { g, k, mix: [m0, m1, m2] }: SvfCoefficients) -> [f32; 5] {
    [g, k, m0, m1, m2]
}

impl<const N: usize> Svf<N>
where
    Voices: Width<N>,
{
    /// All voices with the same settings.
    pub fn new(settings: SvfCoefficients) -> Self {
        Svf { set: Ramp::new(row(settings)), past: [[0.0; N]; 2] }
    }

    /// New settings for one voice, from the next sample on.
    ///
    /// # Panics
    /// If there is no such voice.
    pub fn set(&mut self, voice: usize, settings: SvfCoefficients) {
        self.move_to(voice, settings, 0);
    }

    /// Moves one voice to new settings in a straight line over the next `samples` samples. A move that is under way ends where it is.
    ///
    /// # Panics
    /// If there is no such voice.
    pub fn move_to(&mut self, voice: usize, settings: SvfCoefficients, samples: u32) {
        self.set.go(voice, row(settings), samples);
    }
}

struct Run<'a, const N: usize>(&'a mut Svf<N>, &'a mut [[f32; N]]);

#[inline(always)]
fn inner<L: Lanes>(g: L, k: L) -> [L; 3] {
    let one = L::splat(1.0);
    let a1 = one.div(g.fused(g.add(k), one));
    let a2 = g.mul(a1);
    [a1, a2, g.mul(a2)]
}

#[inline(always)]
fn step<L: Lanes>(x: L, [a1, a2, a3]: [L; 3], [m0, m1, m2]: [L; 3], [s1, s2]: &mut [L; 2]) -> L {
    let (two, zero) = (L::splat(2.0), L::splat(-0.0));
    let v3 = x.sub(*s2);
    let v1 = a1.fused(*s1, a2.mul(v3));
    let v2 = a3.fused(v3, a2.fused(*s1, *s2));
    // -0 - s is -s for every s, also for a zero.
    *s1 = two.fused(v1, zero.sub(*s1));
    *s2 = two.fused(v2, zero.sub(*s2));
    m2.fused(v2, m1.fused(v1, m0.mul(x)))
}

impl<const N: usize> Work for Run<'_, N>
where
    Voices: Width<N>,
{
    #[inline(always)]
    fn fast(self) {
        let Run(Svf { set, past }, mut block) = self;
        let mut s = past.each_ref().map(|v| V::<N>::load(v));
        while !block.is_empty() {
            let (count, moving) = set.stretch(block.len());
            let (now, rest) = block.split_at_mut(count);
            block = rest;
            let [mut g, mut k, mut m0, mut m1, mut m2] = set.now.each_ref().map(|v| V::<N>::load(v));
            if moving {
                let [dg, dk, d0, d1, d2] = set.step.each_ref().map(|v| V::<N>::load(v));
                for frame in now {
                    (g, k, m0, m1, m2) = (g.add(dg), k.add(dk), m0.add(d0), m1.add(d1), m2.add(d2));
                    step(V::<N>::load(frame), inner(g, k), [m0, m1, m2], &mut s).store(frame);
                }
                set.now.iter_mut().zip([g, k, m0, m1, m2]).for_each(|(to, v)| v.store(to));
            } else {
                let a = inner(g, k);
                for frame in now {
                    step(V::<N>::load(frame), a, [m0, m1, m2], &mut s).store(frame);
                }
            }
        }
        past.iter_mut().zip(s).for_each(|(to, v)| v.store(to));
    }

    fn plain(self) {
        self.0.process_plain(self.1);
    }
}

impl<const N: usize> Effect<N> for Svf<N>
where
    Voices: Width<N>,
{
    fn process(&mut self, block: &mut [[f32; N]]) {
        run(Run(self, block));
    }

    fn process_plain(&mut self, block: &mut [[f32; N]]) {
        for v in 0..N {
            let [mut s1, mut s2] = self.past.map(|past| past[v]);
            for frame in block.iter_mut() {
                let [g, k, m0, m1, m2] = self.set.next(v);
                let a1 = 1.0 / fused(g, g + k, 1.0);
                let a2 = g * a1;
                let a3 = g * a2;
                let x = frame[v];
                let v3 = x - s2;
                let v1 = fused(a1, s1, a2 * v3);
                let v2 = fused(a3, v3, fused(a2, s1, s2));
                s1 = fused(2.0, v1, -s1);
                s2 = fused(2.0, v2, -s2);
                frame[v] = fused(m2, v2, fused(m1, v1, m0 * x));
            }
            (self.past[0][v], self.past[1][v]) = (s1, s2);
        }
    }

    /// Also ends all moves at their targets.
    fn reset(&mut self) {
        self.past = [[0.0; N]; 2];
        self.set.finish();
    }
}

impl<const N: usize> Svf<N> {
    /// Makes one voice as new and leaves the others as they are, bit for bit: for a voice that gets another sound.
    /// Its settings stay, and a move of them ends at its target. No memory is asked for, so it may be called from the thread of the sound.
    /// If the voice was loud its output falls away at once, which is heard as a click: fade it out first.
    ///
    /// # Panics
    /// If there is no such voice.
    pub fn reset_voice(&mut self, voice: usize) {
        self.past.iter_mut().for_each(|past| past[voice] = 0.0);
        self.set.finish_voice(voice);
    }
}
