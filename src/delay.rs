// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 fxd0h <weimaraner@gmail.com>

use crate::lanes::{fused, run, transpose, Lanes, Voices, Width, Work, F4};
use crate::ramp::Ramp;
use crate::Effect;

/// Delay whose length may lie between two samples and may move while it runs: for vibrato, chorus, flangers and the pitch of a passing car.
///
/// The value between two samples comes from the cubic curve through its four neighbours (Catmull and Rom), which keeps more of the high
/// tones than a straight line. For a delay with feedback see [`Comb`](crate::Comb).
///
/// ```
/// use dspr::{Delay, Effect};
///
/// let mut delay = Delay::<1>::new(1000, 100.0);
/// delay.move_to(0, 200.0, 48000);             // in one second from 100 to 200 samples
/// let mut block = [[0.5f32]; 480];
/// delay.process(&mut block);
/// assert_eq!((block[0], block[479]), ([0.0], [0.5]));
/// ```
///
/// The delay is an `f32`, so its place between two samples gets coarser as it gets longer: at 1,000 samples it is good to 1/16,384 of a sample, at 100,000 to
/// 1/128.
///
/// With `whole` and `t` for the two parts of the delay, `fused(p, q, r)` = p q + r rounded once, and all other steps rounded one by one:
///
/// ```text
/// a, b, c, d = x[n - whole + 1], x[n - whole], x[n - whole - 1], x[n - whole - 2]
/// c1 = 0.5 (c - a)
/// c3 = fused(1.5, b - c, 0.5 (d - a))
/// c2 = (a - b) + (c1 - c3)
/// y[n] = fused(fused(fused(c3, t, c2), t, c1), t, b)
/// ```
#[derive(Clone, Debug)]
pub struct Delay<const N: usize> {
    /// One ring for each voice, one after another: `length` samples, a power of two, and the first `GUARD` of them once more, so that four in a
    /// row can be read from every place.
    rings: Vec<f32>,
    length: usize,
    /// Where the next sample goes.
    at: usize,
    set: Ramp<N, 1>,
}

const GUARD: usize = 8;

/// The curve through a, b, c and d (newest first) at the place t from b to c.
#[inline(always)]
pub(crate) fn between<L: Lanes>([d, c, b, a]: [L; 4], t: L) -> L {
    let c1 = L::splat(0.5).mul(c.sub(a));
    let c3 = L::splat(1.5).fused(b.sub(c), L::splat(0.5).mul(d.sub(a)));
    let c2 = a.sub(b).add(c1.sub(c3));
    c3.fused(t, c2).fused(t, c1).fused(t, b)
}

impl<const N: usize> Delay<N>
where
    Voices: Width<N>,
{
    /// All voices with the same delay in samples. `longest` is the longest delay that [`move_to`](Delay::move_to) will be able to give.
    /// This allocates the delay lines.
    pub fn new(longest: usize, delay: f32) -> Self {
        let length = (longest.max(1) + 6).next_power_of_two().max(256);
        let mut new = Delay { rings: vec![0.0; N * (length + GUARD)], length, at: 0, set: Ramp::new([1.0]) };
        (0..N).for_each(|voice| new.move_to(voice, delay, 0));
        new
    }

    /// The longest delay in samples. It can be more than was asked for.
    pub fn longest(&self) -> usize {
        self.length - 6
    }

    /// Moves the delay of one voice over the next `samples` samples; 0 sets it at once, which can be heard as a click. The delay is limited to the
    /// range from 1 to [`longest`](Delay::longest).
    ///
    /// # Panics
    /// If there is no such voice.
    pub fn move_to(&mut self, voice: usize, delay: f32, samples: u32) {
        // Written so that a NaN gives 1. An f32 near `longest` may be rounded up, hence the step down.
        let most = self.longest() as f32;
        let most = if most as usize > self.longest() { most.next_down() } else { most };
        let delay = if delay > 1.0 { delay } else { 1.0 };
        self.set.go(voice, [if delay < most { delay } else { most }], samples);
    }

    /// Whole part and rest of a delay. The steps of a move are rounded, so the end of the range is kept here once more.
    #[inline(always)]
    fn split(&self, delay: f32) -> (usize, f32) {
        let whole = delay as usize;
        if whole < 1 {
            (1, 0.0)
        } else if whole >= self.longest() {
            (self.longest(), 0.0)
        } else {
            (whole, delay - whole as f32)
        }
    }

    #[inline(always)]
    fn put(&mut self, v: usize, at: usize, x: f32) {
        let ring = &mut self.rings[v * (self.length + GUARD)..][..self.length + GUARD];
        ring[at] = x;
        if at < GUARD {
            ring[at + self.length] = x;
        }
    }

    /// The oldest of the four samples in use for voice `v`, when the newest input stands at `at`.
    #[inline(always)]
    fn oldest(&self, v: usize, at: usize, whole: usize) -> &[f32] {
        let from = at.wrapping_sub(whole + 2) & (self.length - 1);
        &self.rings[v * (self.length + GUARD)..][..self.length + GUARD][from..]
    }
}

struct Run<'a, const N: usize>(&'a mut Delay<N>, &'a mut [[f32; N]]);

impl<const N: usize> Work for Run<'_, N>
where
    Voices: Width<N>,
{
    #[inline(always)]
    fn fast(self) {
        let Run(delay, mut block) = self;
        while !block.is_empty() {
            let (count, moving) = delay.set.stretch(block.len());
            let (now, rest) = block.split_at_mut(count);
            block = rest;
            if moving {
                // Another place for each sample: all voices of one frame at once.
                for frame in now {
                    for (v, x) in frame.iter().enumerate() {
                        delay.put(v, delay.at, *x);
                        delay.set.now[0][v] += delay.set.step[0][v];
                    }
                    for (first, four) in frame.chunks_mut(4).enumerate() {
                        let mut t = [0.0; 4];
                        let from = core::array::from_fn(|k| {
                            let v = 4 * first + k;
                            if v >= N {
                                return F4::splat(0.0);
                            }
                            let (whole, part) = delay.split(delay.set.now[0][v]);
                            t[k] = part;
                            F4::load(&delay.oldest(v, delay.at, whole)[..4])
                        });
                        let mut y = [0.0; 4];
                        between(transpose(from), F4::load(&t)).store(&mut y);
                        four.iter_mut().zip(y).for_each(|(to, y)| *to = y);
                    }
                    delay.at = (delay.at + 1) & (delay.length - 1);
                }
                continue;
            }
            // The place stays: four samples in time at once for each voice.
            let split = delay.set.now[0].map(|d| delay.split(d));
            let (fours, rest) = now.as_chunks_mut::<4>();
            for four in fours {
                for (v, (whole, t)) in split.into_iter().enumerate() {
                    for (k, frame) in four.iter().enumerate() {
                        delay.put(v, (delay.at + k) & (delay.length - 1), frame[v]);
                    }
                    let from = delay.oldest(v, delay.at, whole);
                    let from = &from[..7];
                    let mut y = [0.0; 4];
                    between([0, 1, 2, 3].map(|k| F4::load(&from[k..][..4])), F4::splat(t)).store(&mut y);
                    four.iter_mut().zip(y).for_each(|(frame, y)| frame[v] = y);
                }
                delay.at = (delay.at + 4) & (delay.length - 1);
            }
            delay.process_plain(rest);
        }
    }

    fn plain(self) {
        self.0.process_plain(self.1);
    }
}

impl<const N: usize> Effect<N> for Delay<N>
where
    Voices: Width<N>,
{
    fn process(&mut self, block: &mut [[f32; N]]) {
        run(Run(self, block));
    }

    fn process_plain(&mut self, block: &mut [[f32; N]]) {
        for v in 0..N {
            let mut at = self.at;
            for frame in block.iter_mut() {
                self.put(v, at, frame[v]);
                let [delay] = self.set.next(v);
                let (whole, t) = self.split(delay);
                let from = self.oldest(v, at, whole);
                let (d, c, b, a) = (from[0], from[1], from[2], from[3]);
                let c1 = 0.5 * (c - a);
                let c3 = fused(1.5, b - c, 0.5 * (d - a));
                let c2 = (a - b) + (c1 - c3);
                frame[v] = fused(fused(fused(c3, t, c2), t, c1), t, b);
                at = (at + 1) & (self.length - 1);
            }
        }
        self.at = (self.at + block.len()) & (self.length - 1);
    }

    /// Also ends all moves at their targets.
    fn reset(&mut self) {
        self.rings.fill(0.0);
        self.at = 0;
        self.set.finish();
    }
}

impl<const N: usize> Delay<N> {
    /// Makes one voice as new and leaves the others as they are, bit for bit: for a voice that gets another sound.
    /// Its settings stay, and a move of them ends at its target. No memory is asked for, so it may be called from the thread of the sound.
    /// If the voice was loud its output falls away at once, which is heard as a click: fade it out first.
    ///
    /// # Panics
    /// If there is no such voice.
    pub fn reset_voice(&mut self, voice: usize) {
        let length = self.length + GUARD;
        self.rings[voice * length..][..length].fill(0.0);
        self.set.finish_voice(voice);
    }
}
