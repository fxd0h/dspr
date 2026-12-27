// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 fxd0h <weimaraner@gmail.com>

use crate::design::limited;
use crate::lanes::{fused, run, Lanes, Voices, Width, Work, V};
use crate::math::{cos, exp10};
use crate::ramp::Ramp;
use crate::Effect;
use core::f64::consts::PI;

/// The settings of a [`Reverb`].
#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(C)]
pub struct ReverbSettings {
    /// Seconds until low tones have fallen by 60 dB, from 0.01 to 1000.
    pub time: f64,
    /// The same for the frequency `high`; at most `time`. Curtains and people make it short, tiles long.
    pub high_time: f64,
    /// The frequency in Hz that `high_time` is about.
    pub high: f64,
    /// How soon single echoes run together, from 0 to 1.
    pub diffusion: f64,
    /// The other of two ways to listen to the same room. Give a stereo pair one voice with `false` and one with `true`: the same sound in both then comes out
    /// wide.
    pub other_side: bool,
}

impl Default for ReverbSettings {
    /// A hall of medium size.
    fn default() -> Self {
        ReverbSettings { time: 1.8, high_time: 0.9, high: 5000.0, diffusion: 1.0, other_side: false }
    }
}

/// Reverb: a room for each voice, made of eight delay lines that feed each other. The output is the reverb alone, without the sound that came in.
///
/// ```
/// use dspr::{Effect, Reverb, ReverbSettings};
///
/// // A stereo room that begins 20 ms after the sound.
/// let settings = ReverbSettings::default();
/// let mut room = Reverb::<2>::new(48000.0, 1.0, 0.020, settings);
/// room.move_to(1, ReverbSettings { other_side: true, ..settings }, 0);
/// let mut block = [[0.0f32; 2]; 4800];
/// block[0] = [1.0, 1.0];
/// room.process(&mut block);
/// assert!(block[..960].iter().all(|frame| *frame == [0.0; 2]));
/// assert!(block[960..].iter().any(|[left, right]| left != right));
/// ```
///
/// The size of the room and the time before the reverb belong to all voices; time, damping and the rest to each one, and they can move without a click. Noise with a
/// level of 1 comes out near a level of 1 whatever the time, if high and low tones last equally long.
///
/// The sound goes through a delay, then through four all-passes in a row ([`AllPass`](crate::AllPass) has their formula), and as `z` into eight lines whose lengths
/// are prime numbers. For each voice, with `fused(p, q, r)` = p q + r rounded once and all other steps rounded one by one:
///
/// ```text
/// s[k] = fused(b[k], s[k] of the last sample, a[k] line[k][n - length[k]])          k = 0 ... 7
/// y = out[0] s[0];  y = fused(out[k], s[k], y)                                      k = 1 ... 7
/// s -> h: (s[k] + s[k+4], s[k] - s[k+4]), the same at a distance of 2, then of 1
/// line[k][n] = fused(1/sqrt(8), h[k], z)
/// ```
///
/// `a` and `b` give each line the loss that the two times ask for (J.-M. Jot and A. Chaigne, "Digital delay networks for designing artificial reverberators", 1991). The
/// four all-passes have the delays and gains of J. Dattorro, "Effect Design, Part 1", 1997.
#[derive(Clone, Debug)]
pub struct Reverb<const N: usize> {
    /// All delays lie one after another in one ring that moves by one frame for each sample. Its length is a power of two.
    ring: Vec<[f32; N]>,
    at: usize,
    /// Where each delay begins and ends, in frames before `at`: the one at the beginning, four all-passes, eight lines.
    places: [[usize; 2]; DELAYS],
    rate: f64,
    low: [[f32; N]; LINES],
    set: Ramp<N, SETTINGS>,
}

const LINES: usize = 8;
const DELAYS: usize = 5 + LINES;
/// a and b of each line, its part in the output, and the gains of the all-passes.
const SETTINGS: usize = 3 * LINES + 2;
/// Seconds for a room of size 1.
const LENGTHS: [f64; LINES] = [0.0230, 0.0269, 0.0308, 0.0353, 0.0409, 0.0467, 0.0536, 0.0613];
/// From samples at 29,761 Hz.
const SPREAD: [f64; 4] = [142.0 / 29761.0, 107.0 / 29761.0, 379.0 / 29761.0, 277.0 / 29761.0];
const SIDES: [[f32; LINES]; 2] = [[1.0, 1.0, -1.0, -1.0, 1.0, 1.0, -1.0, -1.0], [1.0, -1.0, -1.0, 1.0, 1.0, -1.0, -1.0, 1.0]];
const ROOT_EIGHTH: f32 = core::f32::consts::FRAC_1_SQRT_2 * 0.5;

fn prime_from(from: usize) -> usize {
    (from.max(2)..).find(|n| (2..).take_while(|d| d * d <= *n).all(|d| !n.is_multiple_of(d))).unwrap_or(from)
}

impl<const N: usize> Reverb<N>
where
    Voices: Width<N>,
{
    /// All voices with the same settings. `size` stretches the room, from 0.1 to 4; 1 is a hall. `before` is the time in seconds until the first echo leaves,
    /// at most 1. This allocates the delay lines.
    pub fn new(rate: f64, size: f64, before: f64, settings: ReverbSettings) -> Self {
        let rate = limited(rate, 1000.0, 768_000.0);
        let size = limited(size, 0.1, 4.0);
        let mut end = 0;
        let mut place = |length: usize| {
            let from = end;
            end += length + 1;
            [from, from + length]
        };
        let mut places = [[0; 2]; DELAYS];
        places[0] = place((limited(before, 0.0, 1.0) * rate + 0.5) as usize);
        for (to, seconds) in places[1..].iter_mut().zip(SPREAD.iter().chain(&LENGTHS)) {
            *to = place(prime_from((seconds * size * rate) as usize));
        }
        let mut new = Reverb { ring: vec![[0.0; N]; end.next_power_of_two()], at: 0, places, rate, low: [[0.0; N]; LINES], set: Ramp::new([0.0; SETTINGS]) };
        (0..N).for_each(|voice| new.move_to(voice, settings, 0));
        new
    }

    /// Moves one voice to other settings over the next `samples` samples; 0 sets them at once, which can be heard as a click. Settings out of their range are
    /// limited.
    ///
    /// # Panics
    /// If there is no such voice.
    pub fn move_to(&mut self, voice: usize, settings: ReverbSettings, samples: u32) {
        let time = limited(settings.time, 0.01, 1000.0);
        let high_time = limited(settings.high_time, 0.01, time);
        let turn = cos(2.0 * PI * limited(settings.high / self.rate, 1e-3, 0.5));
        let mut to = [0.0; SETTINGS];
        let mut kept = 0.0;
        for k in 0..LINES {
            let [from, end] = self.places[5 + k];
            let seconds = (end - from) as f64 / self.rate;
            let low = exp10(-3.0 * seconds / time);
            // The pole b for which (1 - b) / |1 - b e^(-iw)| is r, squared here.
            let r = exp10(-6.0 * seconds * (1.0 / high_time - 1.0 / time));
            let (p, q) = (1.0 - r * turn, 1.0 - r);
            let b = if q > 1e-9 { (p - (p * p - q * q).max(0.0).sqrt()) / q } else { 0.0 };
            to[k] = (low * (1.0 - b)) as f32;
            to[LINES + k] = b as f32;
            kept += low * low / LINES as f64;
        }
        let level = ((1.0 - kept) / LINES as f64).sqrt() as f32;
        for (to, side) in to[2 * LINES..].iter_mut().zip(SIDES[usize::from(settings.other_side)]) {
            *to = level * side;
        }
        let diffusion = limited(settings.diffusion, 0.0, 1.0);
        to[3 * LINES] = (0.75 * diffusion) as f32;
        to[3 * LINES + 1] = (0.625 * diffusion) as f32;
        self.set.go(voice, to, samples);
    }
}

struct Run<'a, const N: usize>(&'a mut Reverb<N>, &'a mut [[f32; N]]);

/// The four sums and the four differences at each distance.
#[inline(always)]
fn mix<L: Lanes>(mut s: [L; LINES]) -> [L; LINES] {
    for apart in [4, 2, 1] {
        for k in (0..LINES).filter(|k| k & apart == 0) {
            (s[k], s[k + apart]) = (s[k].add(s[k + apart]), s[k].sub(s[k + apart]));
        }
    }
    s
}

impl<const N: usize> Work for Run<'_, N>
where
    Voices: Width<N>,
{
    /// The voices beside each other. All of them have the same lengths, so each delay is read at one place.
    #[inline(always)]
    fn fast(self) {
        let Run(Reverb { ring, at, places, low, set, .. }, mut block) = self;
        let last = ring.len() - 1;
        let mut s: [V<N>; LINES] = core::array::from_fn(|k| V::<N>::load(&low[k]));
        while !block.is_empty() {
            let (count, moving) = set.stretch(block.len());
            let (now, rest) = block.split_at_mut(count);
            block = rest;
            let mut values: [V<N>; SETTINGS] = core::array::from_fn(|k| V::<N>::load(&set.now[k]));
            let steps: [V<N>; SETTINGS] = core::array::from_fn(|k| V::<N>::load(&set.step[k]));
            for frame in now {
                if moving {
                    for (value, step) in values.iter_mut().zip(steps) {
                        *value = value.add(step);
                    }
                }
                let place = |k: usize, end: usize| at.wrapping_sub(places[k][end]) & last;
                V::<N>::load(frame).store(&mut ring[place(0, 0)]);
                let mut z = V::<N>::load(&ring[place(0, 1)]);
                for k in 0..4 {
                    let gain = values[3 * LINES + k / 2];
                    let old = V::<N>::load(&ring[place(1 + k, 1)]);
                    let new = gain.fused(old, z);
                    new.store(&mut ring[place(1 + k, 0)]);
                    z = V::<N>::splat(-1.0).mul(gain).fused(new, old);
                }
                for k in 0..LINES {
                    s[k] = values[LINES + k].fused(s[k], values[k].mul(V::<N>::load(&ring[place(5 + k, 1)])));
                }
                let mut y = values[2 * LINES].mul(s[0]);
                for k in 1..LINES {
                    y = values[2 * LINES + k].fused(s[k], y);
                }
                y.store(frame);
                for (k, h) in mix(s).into_iter().enumerate() {
                    V::<N>::splat(ROOT_EIGHTH).fused(h, z).store(&mut ring[place(5 + k, 0)]);
                }
                *at = (*at + 1) & last;
            }
            if moving {
                set.now.iter_mut().zip(values).for_each(|(to, value)| value.store(to));
            }
        }
        low.iter_mut().zip(s).for_each(|(to, s)| s.store(to));
    }

    fn plain(self) {
        self.0.process_plain(self.1);
    }
}

impl<const N: usize> Effect<N> for Reverb<N>
where
    Voices: Width<N>,
{
    fn process(&mut self, block: &mut [[f32; N]]) {
        run(Run(self, block));
    }

    fn process_plain(&mut self, block: &mut [[f32; N]]) {
        let last = self.ring.len() - 1;
        for v in 0..N {
            for (n, frame) in block.iter_mut().enumerate() {
                let now = self.at + n;
                let place = |[begin, end]: [usize; 2]| (now.wrapping_sub(begin) & last, now.wrapping_sub(end) & last);
                let set = self.set.next(v);
                let (new, old) = place(self.places[0]);
                self.ring[new][v] = frame[v];
                let mut z = self.ring[old][v];
                for k in 0..4 {
                    let gain = set[3 * LINES + k / 2];
                    let (new, old) = place(self.places[1 + k]);
                    let old = self.ring[old][v];
                    let kept = fused(gain, old, z);
                    self.ring[new][v] = kept;
                    z = fused(-gain, kept, old);
                }
                let mut s = [0.0; LINES];
                for k in 0..LINES {
                    let (_, old) = place(self.places[5 + k]);
                    s[k] = fused(set[LINES + k], self.low[k][v], set[k] * self.ring[old][v]);
                    self.low[k][v] = s[k];
                }
                let mut y = set[2 * LINES] * s[0];
                for k in 1..LINES {
                    y = fused(set[2 * LINES + k], s[k], y);
                }
                frame[v] = y;
                for (k, h) in mix(s).into_iter().enumerate() {
                    let (new, _) = place(self.places[5 + k]);
                    self.ring[new][v] = fused(ROOT_EIGHTH, h, z);
                }
            }
        }
        self.at = (self.at + block.len()) & last;
    }

    /// Also ends all moves at their targets.
    fn reset(&mut self) {
        self.ring.fill([0.0; N]);
        self.low = [[0.0; N]; LINES];
        self.at = 0;
        self.set.finish();
    }
}
