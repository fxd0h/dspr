// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 fxd0h <weimaraner@gmail.com>

use crate::design::limited;
use crate::kernel::Kernel;
use crate::lanes::{fused, run, Lanes, Voices, Width, Work, F4};
use crate::math::{acos, cos};
use crate::ramp::Ramp;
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
/// assert_eq!((loudest(0), loudest(1)), (3, 34)); // the right ear hears it 0.65 ms later
/// ```
///
/// A ball sounds the same from the front, from behind and from above, so this tells left from right and nothing else. For that it needs no measured heads and little
/// time. All voices come 3 samples late.
///
/// For each voice and ear the settings are a delay of `whole + part` samples and two numbers `b0` and `b1`. With R the table of weights for `2^s` places, `row` and `t` from
/// `part` as in [`Resampler`](crate::Resampler), `fused(p, q, r)` = p q + r rounded once, and all other steps rounded one by one:
///
/// ```text
/// r[k] = fused(R[row+1][k] - R[row][k], t, R[row][k])                k = 0 ... 7;  r[-1] = r[8] = 0
/// w[k] = fused(b0, r[k], b1 r[k-1])                                  k = 0 ... 8
/// u = fused(w[k], x[n - whole - k], u)                               from 0, for k = 8, 7, ... 0
/// add up u of all voices as in Mixer
/// y[n] = fused(pole, y[n-1], u);  sum[n] = sum[n] + y[n]
/// ```
///
/// The delay and the filter are those of C. P. Brown and R. O. Duda, "A Structural Model for Binaural Sound Synthesis", IEEE Transactions on Speech and Audio Processing,
/// 1998, without their model of the outer ear. The pole of their filter is the same for every direction, so one for each ear serves all voices.
#[derive(Clone, Debug)]
pub struct Head<const N: usize> {
    kernel: Arc<Kernel>,
    /// One ring for each voice, one after another, each written twice in a row, so that every piece of `length` samples lies in one part.
    rings: Vec<f32>,
    length: usize,
    at: usize,
    /// Samples that a sound needs over the radius of the head, and the longest delay.
    radius: f64,
    longest: usize,
    /// `2 / radius` in the units of the bilinear transform.
    corner: f64,
    pole: f32,
    last: [f32; 2],
    /// Delay, b0 and b1 for the left ear, then for the right one.
    set: Ramp<N, 6>,
}

/// Samples that are done in one go.
const PART: usize = 64;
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
        let length = (longest + TAPS + PART).next_power_of_two();
        // s = 2 (1 - 1/z) / (1 + 1/z) with the time in samples, and the corner of the shadow at 2 / radius.
        let corner = 2.0 / radius;
        let pole = ((2.0 - corner) / (2.0 + corner)) as f32;
        let kernel = Arc::new(Kernel::new(8, 7, 0.9, 4.0));
        let mut new = Head { kernel, rings: vec![0.0; 2 * N * length], length, at: 0, radius, longest, corner, pole, last: [0.0; 2], set: Ramp::new([0.0; 6]) };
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

    /// The whole samples of a delay, and the nine weights. The steps of a move are rounded, so the range is kept here once more.
    #[inline(always)]
    fn weights(kernel: &Kernel, longest: usize, [delay, b0, b1]: [f32; 3], fused: impl Fn(f32, f32, f32) -> f32) -> (usize, [f32; TAPS]) {
        let delay = if delay > 0.0 { delay } else { 0.0 };
        let whole = delay as usize;
        let (whole, part) = if whole >= longest { (longest, 0.0) } else { (whole, delay - whole as f32) };
        let (rows, t) = kernel.at((part * 4_294_967_296.0) as u32);
        // One place free on each side.
        let mut r = [0.0; TAPS + 1];
        let (low, high) = (&rows[..8], &rows[8..16]);
        for k in 0..8 {
            r[1 + k] = fused(high[k] - low[k], t, low[k]);
        }
        (whole, core::array::from_fn(|k| fused(b0, r[k + 1], b1 * r[k])))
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
        let last = self.length - 1;
        for (frame, sum) in voices.iter().zip(sum) {
            let mut u = [[0.0; N]; 2];
            for v in 0..N {
                let ring = &mut self.rings[2 * v * self.length..][..2 * self.length];
                ring[self.at] = frame[v];
                ring[self.at + self.length] = frame[v];
                let s = self.set.next(v);
                for (ear, set) in [[s[0], s[1], s[2]], [s[3], s[4], s[5]]].into_iter().enumerate() {
                    let (whole, w) = Self::weights(&self.kernel, self.longest, set, fused);
                    for k in (0..TAPS).rev() {
                        u[ear][v] = fused(w[k], ring[self.at.wrapping_sub(whole + k) & last], u[ear][v]);
                    }
                }
            }
            for (ear, mut u) in u.into_iter().enumerate() {
                let mut half = N / 2;
                while half > 0 {
                    for v in 0..half {
                        u[v] += u[v + half];
                    }
                    half /= 2;
                }
                self.last[ear] = fused(self.pole, self.last[ear], u[0]);
                sum[ear] += self.last[ear];
            }
            self.at = (self.at + 1) & last;
        }
    }

    /// Forgets the sound so far, as if new. Moves end at their targets.
    pub fn reset(&mut self) {
        self.rings.fill(0.0);
        (self.at, self.last) = (0, [0.0; 2]);
        self.set.finish();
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
        let (length, last) = (head.length, head.length - 1);
        let mut u = [[[0.0f32; PART]; N]; 2];
        while !from.is_empty() {
            let (count, moving) = head.set.stretch(from.len().min(PART));
            let (now, sum);
            (now, from) = from.split_at(count);
            (sum, to) = to.split_at_mut(count);
            for v in 0..N {
                let ring = &mut head.rings[2 * v * length..][..2 * length];
                for (n, frame) in now.iter().enumerate() {
                    let at = (head.at + n) & last;
                    ring[at] = frame[v];
                    ring[at + length] = frame[v];
                }
                for (ear, u) in u.iter_mut().enumerate() {
                    let u = &mut u[v][..count];
                    let mut set: [f32; 3] = core::array::from_fn(|k| head.set.now[3 * ear + k][v]);
                    let step: [f32; 3] = core::array::from_fn(|k| head.set.step[3 * ear + k][v]);
                    let weights = |set| Head::<N>::weights(&head.kernel, head.longest, set, f32::mul_add);
                    if moving {
                        for (n, u) in u.iter_mut().enumerate() {
                            (0..3).for_each(|k| set[k] += step[k]);
                            let (whole, w) = weights(set);
                            let x = &ring[(head.at + n).wrapping_sub(whole + TAPS - 1) & last..][..TAPS];
                            *u = (0..TAPS).fold(0.0, |sum, k| w[TAPS - 1 - k].mul_add(x[k], sum));
                        }
                        (0..3).for_each(|k| head.set.now[3 * ear + k][v] = set[k]);
                        continue;
                    }
                    let (whole, w) = weights(set);
                    // Oldest first, and long enough for the whole part, since a ring holds more than `longest + TAPS + PART`.
                    let x = &ring[head.at.wrapping_sub(whole + TAPS - 1) & last..][..count + TAPS - 1];
                    let (fours, rest) = u.as_chunks_mut::<4>();
                    let done = 4 * fours.len();
                    for (n, four) in fours.iter_mut().enumerate() {
                        let x = &x[4 * n..][..TAPS + 3];
                        (0..TAPS).fold(F4::splat(0.0), |sum, k| F4::splat(w[TAPS - 1 - k]).fused(F4::load(&x[k..][..4]), sum)).store(four);
                    }
                    for (n, u) in rest.iter_mut().enumerate() {
                        *u = (0..TAPS).fold(0.0, |sum, k| w[TAPS - 1 - k].mul_add(x[done + n + k], sum));
                    }
                }
            }
            for (ear, u) in u.iter_mut().enumerate() {
                let mut half = N / 2;
                while half > 0 {
                    let (one, two) = u.split_at_mut(half);
                    for (one, two) in one.iter_mut().zip(two) {
                        one[..count].iter_mut().zip(&two[..count]).for_each(|(one, two)| *one += two);
                    }
                    half /= 2;
                }
                for (sum, u) in sum.iter_mut().zip(&u[0]) {
                    head.last[ear] = head.pole.mul_add(head.last[ear], *u);
                    sum[ear] += head.last[ear];
                }
            }
            head.at = (head.at + count) & last;
        }
    }

    fn plain(self) {
        self.0.add_plain(self.1, self.2);
    }
}
