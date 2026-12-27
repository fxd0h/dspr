// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 fxd0h <weimaraner@gmail.com>

use crate::lanes::{fused, run, transpose, Lanes, Voices, Width, Work, F4};
use crate::Effect;

/// All-pass with a delay: every tone keeps its level, but a click becomes a row of clicks. Several in a row, with delays that have no common divisor, make the
/// dense beginning of a reverb. For a turn of the phase around one frequency see [`design::all_pass`](crate::design::all_pass).
///
/// ```
/// use dspr::{AllPass, Effect};
///
/// let mut click = [[0.0f32]; 9];
/// click[0] = [1.0];
/// AllPass::<1>::new(4, 4, 0.5).process(&mut click);
/// assert_eq!((click[0], click[4], click[8]), ([-0.5], [0.75], [0.375]));
/// ```
///
/// With `fused(p, q, r)` = p q + r rounded once:
///
/// ```text
/// v[n] = fused(gain, v[n - delay], x[n])
/// y[n] = fused(-gain, v[n], v[n - delay])
/// ```
///
/// M. R. Schroeder, "Natural Sounding Artificial Reverberation", Journal of the Audio Engineering Society, 1962.
#[derive(Clone, Debug)]
pub struct AllPass<const N: usize> {
    /// One ring for each voice, one after another; `length` is a power of two.
    rings: Vec<f32>,
    length: usize,
    /// Where the next sample goes.
    at: usize,
    delay: [usize; N],
    gain: [f32; N],
}

impl<const N: usize> AllPass<N>
where
    Voices: Width<N>,
{
    /// All voices with the same delay in samples and the same gain. `longest` is the longest delay that [`set`](AllPass::set) will be able to give.
    /// This allocates the delay lines.
    pub fn new(longest: usize, delay: usize, gain: f32) -> Self {
        let length = (longest.max(1) + 1).next_power_of_two().max(256);
        let mut new = AllPass { rings: vec![0.0; N * length], length, at: 0, delay: [1; N], gain: [0.0; N] };
        (0..N).for_each(|voice| new.set(voice, delay, gain));
        new
    }

    /// The longest delay in samples. It can be more than was asked for.
    pub fn longest(&self) -> usize {
        self.length - 1
    }

    /// New settings for one voice, from the next sample on. The delay is limited to the range from 1 to [`longest`](AllPass::longest), and the gain to that from
    /// -0.999 to 0.999, so that the sound always dies away.
    ///
    /// # Panics
    /// If there is no such voice.
    pub fn set(&mut self, voice: usize, delay: usize, gain: f32) {
        self.delay[voice] = delay.clamp(1, self.longest());
        self.gain[voice] = if gain.is_nan() { 0.0 } else { gain.clamp(-0.999, 0.999) };
    }

    #[inline(always)]
    fn plain<const FMA: bool>(&mut self, v: usize, mut at: usize, block: &mut [[f32; N]]) {
        let fused = |p: f32, q: f32, r: f32| if FMA { p.mul_add(q, r) } else { fused(p, q, r) };
        let ring = &mut self.rings[v * self.length..][..self.length];
        let last = self.length - 1;
        for frame in block {
            let old = ring[at.wrapping_sub(self.delay[v]) & last];
            let new = fused(self.gain[v], old, frame[v]);
            ring[at] = new;
            frame[v] = fused(-self.gain[v], new, old);
            at = (at + 1) & last;
        }
    }

    /// Four samples of voice `v`, if the delay is 4 or more and no part of the ring in use goes over its end.
    #[inline(always)]
    fn four(&mut self, v: usize, x: F4) -> Option<F4> {
        let from = self.at.wrapping_sub(self.delay[v]) & (self.length - 1);
        if self.delay[v] < 4 || from + 4 > self.length || self.at + 4 > self.length {
            return None;
        }
        let ring = &mut self.rings[v * self.length..][..self.length];
        let old = F4::load(&ring[from..][..4]);
        let new = F4::splat(self.gain[v]).fused(old, x);
        new.store(&mut ring[self.at..][..4]);
        Some(F4::splat(-self.gain[v]).fused(new, old))
    }
}

struct Run<'a, const N: usize>(&'a mut AllPass<N>, &'a mut [[f32; N]]);

impl<const N: usize> Work for Run<'_, N>
where
    Voices: Width<N>,
{
    /// Four samples in time at once for each voice, as in the comb.
    #[inline(always)]
    fn fast(self) {
        let Run(all, block) = self;
        let (fours, rest) = block.as_chunks_mut::<4>();
        for four in fours {
            if N.is_multiple_of(4) {
                for first in (0..N).step_by(4) {
                    let mut y = transpose(four.each_ref().map(|frame| F4::load(&frame[first..][..4])));
                    let mut left = [false; 4];
                    for v in 0..4 {
                        match all.four(first + v, y[v]) {
                            Some(out) => y[v] = out,
                            None => left[v] = true,
                        }
                    }
                    for (frame, y) in four.iter_mut().zip(transpose(y)) {
                        y.store(&mut frame[first..][..4]);
                    }
                    for v in (0..4).filter(|v| left[*v]) {
                        all.plain::<true>(first + v, all.at, four);
                    }
                }
            } else {
                for v in 0..N {
                    let mut x = four.each_ref().map(|frame| frame[v]);
                    match all.four(v, F4::load(&x)) {
                        Some(y) => {
                            y.store(&mut x);
                            four.iter_mut().zip(x).for_each(|(frame, y)| frame[v] = y);
                        }
                        None => all.plain::<true>(v, all.at, four),
                    }
                }
            }
            all.at = (all.at + 4) & (all.length - 1);
        }
        all.process_plain(rest);
    }

    fn plain(self) {
        self.0.process_plain(self.1);
    }
}

impl<const N: usize> Effect<N> for AllPass<N>
where
    Voices: Width<N>,
{
    fn process(&mut self, block: &mut [[f32; N]]) {
        run(Run(self, block));
    }

    #[inline]
    fn process_plain(&mut self, block: &mut [[f32; N]]) {
        for v in 0..N {
            self.plain::<false>(v, self.at, block);
        }
        self.at = (self.at + block.len()) & (self.length - 1);
    }

    fn reset(&mut self) {
        self.rings.fill(0.0);
        self.at = 0;
    }
}

impl<const N: usize> AllPass<N> {
    /// Makes one voice as new and leaves the others as they are, bit for bit: for a voice that gets another sound.
    /// Its settings stay. No memory is asked for, so it may be called from the thread of the sound.
    /// Its echoes end at once. If the voice was loud its output falls away at once, which is heard as a click: fade it out first.
    ///
    /// # Panics
    /// If there is no such voice.
    pub fn reset_voice(&mut self, voice: usize) {
        self.rings[voice * self.length..][..self.length].fill(0.0);
    }
}
