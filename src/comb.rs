// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 fxd0h <weimaraner@gmail.com>

use crate::lanes::{fused, run, transpose, Lanes, Voices, Width, Work, F4};
use crate::Effect;

/// Feedback comb: the output is the sound from `delay` samples ago, and a part of the output goes back into the delay line. It gives evenly
/// spaced peaks, and is a building block of flangers, echoes and reverbs. The output holds only the delayed sound; add the input to it if
/// you want both.
///
/// The delay is counted in samples and may lie between two of them; then the value is taken from the straight line between the two. With
/// `whole` and `part` for the two parts of the delay, `line[n]` for what went into the line at sample n, and `fused(p, q, r)` = p q + r
/// rounded once:
///
/// ```text
/// newer = line[n - whole];  older = line[n - whole - 1]
/// output[n] = fused(part, round(older - newer), newer)
/// line[n] = fused(output[n], feedback, input[n])
/// ```
///
/// ```
/// use dspr::{Comb, Effect};
///
/// let mut comb = Comb::<1>::new(100, 3.0, 0.5);
/// let mut block = [[0.0f32]; 10];
/// block[0] = [1.0];
/// comb.process(&mut block);
/// assert_eq!(block.as_flattened(), [0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.5, 0.0, 0.0, 0.25]);
/// ```
///
/// With a `feedback` of 1 or more, or -1 or less, the sound does not die away.
#[derive(Clone, Debug)]
pub struct Comb<const N: usize> {
    /// One ring of `length` samples for each voice, one after another. The length is a power of two.
    rings: Vec<f32>,
    length: usize,
    /// Where the next sample goes.
    at: usize,
    whole: [usize; N],
    part: [f32; N],
    feedback: [f32; N],
}

impl<const N: usize> Comb<N>
where
    Voices: Width<N>,
{
    /// All voices with the same delay in samples and the same feedback. `longest` is the longest delay that [`set`](Comb::set) will be able to give, at least 1.
    /// This allocates the delay lines.
    pub fn new(longest: usize, delay: f32, feedback: f32) -> Self {
        let length = (longest.max(1) + 2).next_power_of_two().max(256);
        let mut new = Comb { rings: vec![0.0; N * length], length, at: 0, whole: [1; N], part: [0.0; N], feedback: [0.0; N] };
        (0..N).for_each(|voice| new.set(voice, delay, feedback));
        new
    }

    /// The longest delay in samples. It can be more than was asked for.
    pub fn longest(&self) -> usize {
        self.length - 2
    }

    /// New settings for one voice, from the next sample on. The delay is limited to the range from 1 to [`longest`](Comb::longest).
    ///
    /// # Panics
    /// If there is no such voice.
    pub fn set(&mut self, voice: usize, delay: f32, feedback: f32) {
        // Written so that a NaN gives 1.
        let delay = if delay > 1.0 { delay } else { 1.0 };
        let longest = self.longest();
        // Compared as whole numbers, since a large `longest` may not fit in an f32.
        let whole = delay as usize;
        (self.whole[voice], self.part[voice]) = if whole < longest { (whole, delay - whole as f32) } else { (longest, 0.0) };
        self.feedback[voice] = feedback;
    }

    /// The formulas for one voice and a few samples, `at` being where the first goes. `FMA` says that the processor surely has the instruction.
    #[inline(always)]
    fn plain<const FMA: bool>(&mut self, v: usize, mut at: usize, block: &mut [[f32; N]]) {
        let fused = |p: f32, q: f32, r: f32| if FMA { p.mul_add(q, r) } else { fused(p, q, r) };
        let ring = &mut self.rings[v * self.length..][..self.length];
        let last = self.length - 1;
        for frame in block {
            let newer = ring[at.wrapping_sub(self.whole[v]) & last];
            let older = ring[at.wrapping_sub(self.whole[v] + 1) & last];
            let y = fused(self.part[v], older - newer, newer);
            ring[at] = fused(y, self.feedback[v], frame[v]);
            frame[v] = y;
            at = (at + 1) & last;
        }
    }

    /// Four samples of voice `v`, if the delay is 4 or more and no part of the ring in use goes over its end.
    #[inline(always)]
    fn four(&mut self, v: usize, x: F4) -> Option<F4> {
        let from = self.at.wrapping_sub(self.whole[v] + 1) & (self.length - 1);
        if self.whole[v] < 4 || from + 5 > self.length || self.at + 4 > self.length {
            return None;
        }
        let ring = &mut self.rings[v * self.length..][..self.length];
        let (older, newer) = (F4::load(&ring[from..][..4]), F4::load(&ring[from + 1..][..4]));
        let y = F4::splat(self.part[v]).fused(older.sub(newer), newer);
        y.fused(F4::splat(self.feedback[v]), x).store(&mut ring[self.at..][..4]);
        Some(y)
    }
}

struct Run<'a, const N: usize>(&'a mut Comb<N>, &'a mut [[f32; N]]);

impl<const N: usize> Work for Run<'_, N>
where
    Voices: Width<N>,
{
    /// Four samples in time at once for each voice. That works because an output needs only what went into the line at least `whole` samples ago.
    #[inline(always)]
    fn fast(self) {
        let Run(comb, block) = self;
        let (fours, rest) = block.as_chunks_mut::<4>();
        for four in fours {
            if N.is_multiple_of(4) {
                for first in (0..N).step_by(4) {
                    let mut y = transpose(four.each_ref().map(|frame| F4::load(&frame[first..][..4])));
                    let mut left = [false; 4];
                    for v in 0..4 {
                        match comb.four(first + v, y[v]) {
                            Some(out) => y[v] = out,
                            None => left[v] = true,
                        }
                    }
                    for (frame, y) in four.iter_mut().zip(transpose(y)) {
                        y.store(&mut frame[first..][..4]);
                    }
                    for v in (0..4).filter(|v| left[*v]) {
                        comb.plain::<true>(first + v, comb.at, four);
                    }
                }
            } else {
                for v in 0..N {
                    let mut x = four.each_ref().map(|frame| frame[v]);
                    match comb.four(v, F4::load(&x)) {
                        Some(y) => {
                            y.store(&mut x);
                            four.iter_mut().zip(x).for_each(|(frame, y)| frame[v] = y);
                        }
                        None => comb.plain::<true>(v, comb.at, four),
                    }
                }
            }
            comb.at = (comb.at + 4) & (comb.length - 1);
        }
        comb.process_plain(rest);
    }

    fn plain(self) {
        self.0.process_plain(self.1);
    }
}

impl<const N: usize> Effect<N> for Comb<N>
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

impl<const N: usize> Comb<N> {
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
