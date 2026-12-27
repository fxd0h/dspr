// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 fxd0h <weimaraner@gmail.com>

use crate::delay_line::{read, read_moving, read_moving_plain, read_still, weights, Lines, Reading, Way, PART, SLOW};
use crate::design::limited;
use crate::kernel::Kernel;
use crate::lanes::{fused, run, Voices, Width, Work};
use crate::math::{acos, cos};
use crate::ramp::Glide;
use core::f64::consts::{FRAC_PI_2, PI};
use std::sync::Arc;

/// Puts N voices around a listener with headphones and adds them to a stereo sum. The head is a ball: a sound from the left reaches the right ear later, and with
/// weaker high tones.
///
/// ```
/// use dspr::Head;
///
/// let mut head = Head::<1>::new(48000.0, Head::<1>::RADIUS);
/// head.move_to(0, -1.0, 1.0, 0);              // straight left, full level
/// let mut click = [[0.0f32]; 64];
/// click[0] = [1.0];
/// let mut sum = [[0.0f32; 2]; 64];
/// head.add(&click, &mut sum);
/// let loudest = |side: usize| (0..64).max_by(|a, b| sum[*a][side].abs().total_cmp(&sum[*b][side].abs())).unwrap();
/// assert_eq!((loudest(0), loudest(1)), (3, 35)); // the right ear hears it 0.66 ms later
/// ```
///
/// A ball sounds the same from the front, from behind and from above, so this tells left from right and nothing else; for height, front and back see [`Ears`](crate::Ears). For that it needs no measured heads and little
/// time. All voices come 3 samples late.
///
/// For each voice and ear the settings are a delay of `whole + part` samples and two numbers `b0` and `b1`. With R the table of weights for `2^s` places, `row` and `t` from
/// `part` as in [`Resampler`](crate::Resampler), `fused(p, q, r)` = p q + r rounded once, and all other steps rounded one by one:
///
/// ```text
/// r[k] = fused(R[row+1][k] - R[row][k], t, R[row][k])                k = 0 ... 7;  r[-1] = r[8] = 0
/// w[k] = fused(b0, r[k], b1 r[k-1])                                  k = 0 ... 8
/// u = fused(w[k], x[n - whole - k], u)                               for k = 8, 7, ... 0, from 0 or the u of the voice before
/// y[n] = fused(pole, y[n-1], u);  sum[n] = sum[n] + y[n]
/// ```
///
/// While a voice moves, its settings at sample m of the move, counted from 1, are `fused(m, step, from)`. With a delay that moves by at most 1/128 for each sample, `u0` and
/// `u1` are read with the settings for `m0` and `m0 + 8`, where `m0` is the largest multiple of 8 below m, and `u = u + fused((m - m0) / 8, u1 - u0, u0)`. A sound that goes
/// around the head once in a second stays below that. A faster one has settings for each sample.
///
/// The delay and the filter are those of C. P. Brown and R. O. Duda, "A Structural Model for Binaural Sound Synthesis", IEEE Transactions on Speech and Audio Processing,
/// 1998, without their model of the outer ear. The pole of their filter is the same for every direction, so one for each ear serves all voices.
#[derive(Clone, Debug)]
pub struct Head<const N: usize> {
    kernel: Arc<Kernel>,
    lines: Lines<N>,
    /// Samples that a sound needs over the radius of the head, and the longest delay.
    radius: f64,
    longest: usize,
    /// `2 / radius` in the units of the bilinear transform.
    corner: f64,
    pole: f32,
    last: [f32; 2],
    /// Delay, b0 and b1 for the left ear, then for the right one.
    set: Glide<N, 6>,
}

/// Weights for one output.
const TAPS: usize = 9;

impl<const N: usize> Head<N>
where
    Voices: Width<N>,
{
    /// The radius of a usual head in metres.
    pub const RADIUS: f64 = 0.0875;

    /// All voices in front, at full level. `radius` in metres is limited to the range from 0.01 to 1. This allocates the delay lines and a table.
    pub fn new(rate: f64, radius: f64) -> Self {
        let rate = limited(rate, 1000.0, 768_000.0);
        let radius = limited(radius, 0.01, 1.0) / crate::space::SOUND * rate;
        let longest = (radius * (1.0 + FRAC_PI_2)) as usize + 1;
        // s = 2 (1 - 1/z) / (1 + 1/z) with the time in samples, and the corner of the shadow at 2 / radius.
        let corner = 2.0 / radius;
        let pole = ((2.0 - corner) / (2.0 + corner)) as f32;
        let kernel = Arc::new(Kernel::new(8, 6, 0.9, 4.0));
        let mut new = Head { kernel, lines: Lines::new(longest + TAPS), radius, longest, corner, pole, last: [0.0; 2], set: Glide::new([0.0; 6]) };
        (0..N).for_each(|voice| new.move_to(voice, 0.0, 1.0, 0));
        new
    }

    /// Moves one voice over the next `samples` samples; 0 sets it at once, which can be heard as a click. `side` goes from -1, straight left, over 0 to 1, straight
    /// right: the sine of the angle from the front. [`space::seen_from`](crate::space::seen_from) gives it. `gain` is the level, for instance from
    /// [`space::Distance`](crate::space::Distance).
    ///
    /// # Panics
    /// If there is no such voice.
    pub fn move_to(&mut self, voice: usize, side: f64, gain: f32, samples: u32) {
        let side = if side.is_nan() { 0.0 } else { side.clamp(-1.0, 1.0) };
        let [left, right] = [-side, side].map(|toward| {
            // The angle between the sound and the axis out of this ear.
            let angle = acos(toward);
            let way = if toward > 0.0 { 1.0 - toward } else { 1.0 + angle - FRAC_PI_2 };
            // The gain for high tones: 2 toward the ear, 0.1 at 150 degrees, and a little more behind that.
            let turn = 1.2 * angle;
            let high = 1.05 + 0.95 * cos(if turn > PI { 2.0 * PI - turn } else { turn });
            let below = 2.0 + self.corner;
            let b = [(self.corner + 2.0 * high) / below, (self.corner - 2.0 * high) / below];
            [(way * self.radius) as f32, b[0] as f32 * gain, b[1] as f32 * gain]
        });
        self.set.go(voice, [left[0], left[1], left[2], right[0], right[1], right[2]], samples);
    }

    /// The whole samples of a delay, and the nine weights.
    #[inline(always)]
    fn nine(kernel: &Kernel, longest: usize, [delay, b0, b1]: [f32; 3], fused: impl Fn(f32, f32, f32) -> f32) -> (usize, [f32; TAPS]) {
        let (whole, r) = weights(kernel, longest, delay, &fused);
        let (mut near, mut far) = ([0.0; TAPS], [0.0; TAPS]);
        near[..8].copy_from_slice(&r);
        far[1..].copy_from_slice(&r);
        let mut w = [0.0; TAPS];
        for k in 0..TAPS {
            w[k] = fused(b0, near[k], b1 * far[k]);
        }
        (whole, w)
    }

    /// Delay, b0 and b1 of one ear for one voice, and their steps.
    #[inline(always)]
    fn settings(&self, ear: usize, v: usize) -> ([f32; 3], [f32; 3]) {
        let of = |all: &[[f32; N]; 6]| [all[3 * ear][v], all[3 * ear + 1][v], all[3 * ear + 2][v]];
        (of(&self.set.from), of(&self.set.step))
    }

    /// Adds a block of voices to the sum.
    ///
    /// # Panics
    /// If the two are not of the same length.
    pub fn add(&mut self, voices: &[[f32; N]], sum: &mut [[f32; 2]]) {
        assert_eq!(voices.len(), sum.len(), "the voices and the sum are not of the same length");
        run(Add(self, voices, sum));
    }

    /// The same bits as [`add`](Head::add), from the formulas line by line.
    ///
    /// # Panics
    /// If the two are not of the same length.
    pub fn add_plain(&mut self, voices: &[[f32; N]], sum: &mut [[f32; 2]]) {
        assert_eq!(voices.len(), sum.len(), "the voices and the sum are not of the same length");
        for (frame, sum) in voices.iter().zip(sum) {
            let mut u = [0.0; 2];
            self.lines.put(&[*frame]);
            self.set.stretch(1);
            for v in 0..N {
                let (row, n) = self.lines.row(v);
                for (ear, u) in u.iter_mut().enumerate() {
                    let (from, step) = self.settings(ear, v);
                    let nine = |set| Self::nine(&self.kernel, self.longest, set, fused);
                    *u = if self.set.moves(v) {
                        let at = |m: f32| nine(core::array::from_fn(|k| fused(m, step[k], from[k])));
                        *u + read_moving_plain(row, n, self.set.done[v] + 1, step[0].abs() <= SLOW, at)
                    } else {
                        read(row, n, nine(from), *u)
                    };
                }
            }
            self.set.go_on(1);
            for (ear, u) in u.into_iter().enumerate() {
                self.last[ear] = fused(self.pole, self.last[ear], u);
                sum[ear] += self.last[ear];
            }
            self.lines.go_on(1);
        }
    }

    /// Forgets the sound so far, as if new. Moves end at their targets.
    pub fn reset(&mut self) {
        self.lines.clear();
        self.last = [0.0; 2];
        self.set.finish();
    }
}

/// The settings of one ear of a moving voice.
#[derive(Clone, Copy)]
struct Moving<'a, const N: usize> {
    kernel: &'a Kernel,
    longest: usize,
    from: [f32; 3],
    step: [f32; 3],
}

impl<const N: usize> Way<TAPS> for Moving<'_, N>
where
    Voices: Width<N>,
{
    #[inline(always)]
    fn at(self, sample: f32) -> Reading<TAPS> {
        let mut set = [0.0; 3];
        #[allow(clippy::needless_range_loop)] // one index into several arrays, as in the formula
        for k in 0..3 {
            set[k] = sample.mul_add(self.step[k], self.from[k]);
        }
        Head::<N>::nine(self.kernel, self.longest, set, f32::mul_add)
    }
}

struct Add<'a, const N: usize>(&'a mut Head<N>, &'a [[f32; N]], &'a mut [[f32; 2]]);

impl<const N: usize> Work for Add<'_, N>
where
    Voices: Width<N>,
{
    #[inline(always)]
    fn fast(self) {
        let Add(head, mut from, mut to) = self;
        while !from.is_empty() {
            let mut u = [[0.0f32; PART]; 2];
            let (count, _) = head.set.stretch(from.len().min(PART));
            let (now, sum);
            (now, from) = from.split_at(count);
            (sum, to) = to.split_at_mut(count);
            head.lines.put(now);
            for v in 0..N {
                let (row, n) = head.lines.row(v);
                for (ear, u) in u.iter_mut().enumerate() {
                    let (u, (from, step)) = (&mut u[..count], head.settings(ear, v));
                    if head.set.moves(v) {
                        let way = Moving::<N> { kernel: &head.kernel, longest: head.longest, from, step };
                        read_moving(row, n, head.set.done[v], step[0].abs() <= SLOW, way, u);
                    } else {
                        read_still(row, n, Head::<N>::nine(&head.kernel, head.longest, from, f32::mul_add), u);
                    }
                }
            }
            head.set.go_on(count);
            for (ear, u) in u.iter_mut().enumerate() {
                for (sum, u) in sum.iter_mut().zip(u) {
                    head.last[ear] = head.pole.mul_add(head.last[ear], *u);
                    sum[ear] += head.last[ear];
                }
            }
            head.lines.go_on(count);
        }
    }

    fn plain(self) {
        self.0.add_plain(self.1, self.2);
    }
}

impl<const N: usize> Head<N> {
    /// Makes one voice as new and leaves the others as they are, bit for bit: for a voice that gets another sound.
    /// Its settings stay, and a move of them ends at its target. No memory is asked for, so it may be called from the thread of the sound.
    /// If the voice was loud its output falls away at once, which is heard as a click: fade it out first.
    /// What the voice has already sent into the filter that the two ears' sums go through cannot be taken out for one voice: it dies away within a few
    /// milliseconds.
    ///
    /// # Panics
    /// If there is no such voice.
    pub fn reset_voice(&mut self, voice: usize) {
        self.lines.clear_voice(voice);
        self.set.finish_voice(voice);
    }
}
