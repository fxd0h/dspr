// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 fxd0h <weimaraner@gmail.com>

use crate::delay_line::{weights, Doubled};
use crate::design::limited;
use crate::ears_table::{Table, KEMAR, KU100};
use crate::kernel::{windowed, Kernel};
use crate::lanes::{fused, run, Lanes, Voices, Width, Work, F4};
use crate::math::acos;
use crate::ramp::Ramp;
use core::f64::consts::PI;
use std::sync::Arc;

/// The measured head that [`Ears`] uses. Both are heads for measuring; people differ, so let the listener choose.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(C)]
pub enum Model {
    /// Neumann KU 100: a head alone.
    Ku100,
    /// KEMAR: a head with shoulders and chest.
    Kemar,
}

/// Puts N voices around a listener with headphones, with height and with front and back, and adds them to a stereo sum. [`Head`](crate::Head) is a simpler one,
/// for left and right only.
///
/// ```
/// use dspr::{space, Ears, Model};
///
/// let mut ears = Ears::<4>::new(48000.0, Model::Ku100);
/// // A bird above and behind a listener who looks along y; z is up.
/// let (looks, up) = ([0.0, 1.0, 0.0], [0.0, 0.0, 1.0]);
/// let toward = space::direction([0.0; 3], looks, up, [0.0, -5.0, 5.0]);
/// ears.move_to(0, toward, 0.5, 0);
/// let mut sum = [[0.0f32; 2]; 256];
/// ears.add(&[[1.0, 0.0, 0.0, 0.0]; 256], &mut sum);
/// assert!(sum[255][0] > 0.2);
/// ```
///
/// # What to expect
///
/// The numbers come from two measured heads. No head fits every listener: which of front and back, above and below a sound comes from is the weakest of what
/// headphones can tell, more so with the ears of somebody else. It gets better when the sound or the listener moves, so if the turn of the head is known, give it to
/// [`space::direction`](crate::space::direction) for every block. How well it works for listeners has not been tested.
///
/// Compared with the measured responses, by hearing band from 200 Hz to 16 kHz and over all directions, the level is off by 1.3 dB for `Ku100` and 1.5 dB for `Kemar` (root of
/// the mean square); the left and the right ear of the same measured head differ by 1.6 and 1.5 dB. The delay is off by less than 20 microseconds in 95 of 100
/// directions. The levels are those relative to the mean over all directions, as headphones made for a diffuse field expect it. Distance changes only what `gain` says.
///
/// All voices come 3 samples late, at other rates than 48 kHz 0.08 ms more, and up to 0.7 ms more for the ear that is farther away.
///
/// # How it works
///
/// Each response is taken apart into a delay and a weighted sum of eight filters, which are the same for all directions (principal components of the responses with the
/// shortest delay; D. J. Kistler and F. L. Wightman, 1992). So a voice costs two delays and sixteen gains, and the sixteen filters run once for all voices. A sound that moves
/// glides from one delay and gain to the next.
///
/// For each ear, with the delay `whole + part` as in [`Head`](crate::Head), `r` from `part` as there, `fused(p, q, r)` = p q + r rounded once, F the eight filters of T
/// taps, and all other steps rounded one by one:
///
/// ```text
/// u[v] = fused(r[k], x[v][n - whole - k], u[v])                     from 0, for k = 7, 6, ... 0
/// bus[n][i] = fused(gain[v][i], u[v], bus[n][i])                    from 0, for v = 0 ... N-1 and i = 0 ... 7
/// s[i] = fused(F[t][i], bus[n - t][i], s[i])                        from 0, for t = 0 ... T-1
/// sum[n] = sum[n] + (((s0 + s4) + (s2 + s6)) + ((s1 + s5) + (s3 + s7)))
/// ```
#[derive(Clone, Debug)]
pub struct Ears<const N: usize> {
    table: &'static Table,
    kernel: Arc<Kernel>,
    /// One number for each of the eight filters, tap after tap.
    filters: Arc<[[f32; 8]]>,
    lines: Doubled<N>,
    longest: usize,
    /// Samples for one step of the table's delays.
    stretch: f64,
    /// For each ear the last `T - 1` frames of the eight sums, and room for a part.
    buses: [Vec<[f32; 8]>; 2],
    /// Delay and eight gains for the left ear, then for the right one.
    set: Ramp<N, 18>,
}

const PART: usize = 64;
const TAPS: usize = 48;
/// Places on a ring of the table, and degrees between two of them.
const AROUND: usize = 24;
const STEP: f64 = 15.0;

impl<const N: usize> Ears<N>
where
    Voices: Width<N>,
{
    /// All voices in front, at full level. The rate is limited to the range from 8,000 to 192,000 Hz. This allocates the delay lines and the filters.
    pub fn new(rate: f64, model: Model) -> Self {
        let table = match model {
            Model::Ku100 => &KU100,
            Model::Kemar => &KEMAR,
        };
        let stretch = limited(rate, 8000.0, 192_000.0) / 48000.0;
        let longest = (f64::from(table.delays.iter().copied().max().unwrap_or(0)) / 256.0 * stretch) as usize + 1;
        let new = Ears {
            table,
            kernel: Arc::new(Kernel::new(8, 7, 0.9, 4.0)),
            filters: Self::filters(table, stretch).into(),
            lines: Doubled::new(longest + 8 + PART),
            longest,
            stretch,
            buses: [(); 2].map(|()| Vec::new()),
            set: Ramp::new([0.0; 18]),
        };
        let mut new = Ears { buses: [(); 2].map(|()| vec![[0.0; 8]; new.filters.len() - 1 + PART]), ..new };
        (0..N).for_each(|voice| new.move_to(voice, [0.0, 0.0, 1.0], 1.0, 0));
        new
    }

    /// The filters at another sample rate: read between their samples, with all that has no place at a lower rate taken away.
    fn filters(table: &Table, stretch: f64) -> Vec<[f32; 8]> {
        let one = |t: usize, i: usize| f64::from(table.filters[8 * t + i]) / 32767.0;
        if stretch == 1.0 {
            return (0..TAPS).map(|t| core::array::from_fn(|i| one(t, i) as f32)).collect();
        }
        // Four samples more on both sides keep what the reading spreads; they make all voices later by the same time.
        let narrow = if stretch < 1.0 { stretch } else { 1.0 };
        let count = ((TAPS + 8) as f64 * stretch) as usize + 1;
        let tap = |n: usize, i: usize| {
            let place = n as f64 / stretch - 4.0;
            (0..TAPS).map(|t| one(t, i) * windowed(t as f64 - place, 4.0 / narrow, narrow)).sum::<f64>() * narrow / stretch
        };
        (0..count).map(|n| core::array::from_fn(|i| tap(n, i) as f32)).collect()
    }

    /// Moves one voice over the next `samples` samples; 0 sets it at once, which can be heard as a click. `toward` points from the listener to the sound: how far to the
    /// right, how far up, how far to the front; its length does not matter, and without one the sound is in front. [`space::direction`](crate::space::direction) gives it.
    /// `gain` is the level, for instance from [`space::Distance`](crate::space::Distance).
    ///
    /// A move takes the straight way from the old settings to the new ones, so give a new direction for each block and not only the end of a long way.
    ///
    /// # Panics
    /// If there is no such voice.
    pub fn move_to(&mut self, voice: usize, toward: [f64; 3], gain: f32, samples: u32) {
        let [right, up, front] = toward;
        let level = (right * right + front * front).sqrt();
        let length = (level * level + up * up).sqrt();
        let sound = length > 0.0 && length.is_finite();
        let degrees = |cosine: f64| acos(limited(cosine, -1.0, 1.0)) * (180.0 / PI);
        let height = if sound { 90.0 - degrees(up / length) } else { 0.0 };
        let turn = if sound && level > 0.0 { degrees(front / level) } else { 0.0 };
        let mut to = [0.0; 18];
        for (ear, to) in to.as_chunks_mut::<9>().0.iter_mut().enumerate() {
            // The table is that of the right ear. For the left one the world is mirrored.
            let turn = if (right >= 0.0) == (ear == 1) { turn } else { 360.0 - turn };
            let (ring, place) = ((height + 90.0) / STEP, turn / STEP);
            let first = (ring as usize).min(11);
            let (up, on) = (ring - first as f64, place - (place as usize) as f64);
            let mut sums = [0.0; 9];
            for (ring, up) in [(first, 1.0 - up), (first + 1, up)] {
                for (place, on) in [(place as usize, 1.0 - on), (place as usize + 1, on)] {
                    let at = ring * AROUND + place % AROUND;
                    sums[0] += up * on * f64::from(self.table.delays[at]) * (self.stretch / 256.0);
                    for i in 0..8 {
                        sums[1 + i] += up * on * f64::from(self.table.gains[8 * at + i]) * (1.0 / 8192.0);
                    }
                }
            }
            to[0] = sums[0] as f32;
            for i in 1..9 {
                to[i] = sums[i] as f32 * gain;
            }
        }
        self.set.go(voice, to, samples);
    }

    /// Adds a block of voices to the sum.
    ///
    /// # Panics
    /// If the two are not of the same length.
    pub fn add(&mut self, voices: &[[f32; N]], sum: &mut [[f32; 2]]) {
        assert_eq!(voices.len(), sum.len(), "the voices and the sum are not of the same length");
        run(Add(self, voices, sum));
    }

    /// The same bits as [`add`](Ears::add), from the formulas line by line.
    ///
    /// # Panics
    /// If the two are not of the same length.
    pub fn add_plain(&mut self, voices: &[[f32; N]], sum: &mut [[f32; 2]]) {
        assert_eq!(voices.len(), sum.len(), "the voices and the sum are not of the same length");
        let past = self.filters.len() - 1;
        for (frame, sum) in voices.iter().zip(sum) {
            let sets: [[f32; 18]; N] = core::array::from_fn(|v| self.set.next(v));
            (0..N).for_each(|v| self.lines.put(v, 0, frame[v]));
            for ear in 0..2 {
                let mut bus = [0.0; 8];
                for (v, set) in sets.iter().enumerate() {
                    let set = &set[9 * ear..][..9];
                    let (whole, r) = weights(&self.kernel, self.longest, set[0], fused);
                    let x = self.lines.last::<8>(v, 0, whole);
                    let u = (0..8).fold(0.0, |u, k| fused(r[7 - k], x[k], u));
                    for i in 0..8 {
                        bus[i] = fused(set[1 + i], u, bus[i]);
                    }
                }
                let buses = &mut self.buses[ear];
                buses[past] = bus;
                let mut s = [0.0; 8];
                for (t, f) in self.filters.iter().enumerate() {
                    for i in 0..8 {
                        s[i] = fused(f[i], buses[past - t][i], s[i]);
                    }
                }
                sum[ear] += ((s[0] + s[4]) + (s[2] + s[6])) + ((s[1] + s[5]) + (s[3] + s[7]));
                buses.copy_within(1..=past, 0);
            }
            self.lines.go_on(1);
        }
    }

    /// Forgets the sound so far, as if new. Moves end at their targets.
    pub fn reset(&mut self) {
        self.lines.clear();
        self.buses.iter_mut().for_each(|bus| bus.fill([0.0; 8]));
        self.set.finish();
    }
}

struct Add<'a, const N: usize>(&'a mut Ears<N>, &'a [[f32; N]], &'a mut [[f32; 2]]);

type Eight = [F4; 2];

/// The sum of the eight filters for `K` outputs side by side, so that none waits for its own sum. `buses` begins with the oldest frame that the first one needs.
#[inline(always)]
fn filtered<const K: usize>(filters: &[[f32; 8]], buses: &[[f32; 8]]) -> [f32; K] {
    let mut s = [Eight::splat(0.0); K];
    // From the newest frame back: the window for all K outputs goes one frame down for each tap.
    for (f, frames) in filters.iter().zip(buses[..filters.len() - 1 + K].windows(K).rev()) {
        let f = Eight::load(f);
        for k in 0..K {
            s[k] = f.fused(Eight::load(&frames[k]), s[k]);
        }
    }
    s.map(|s| s.sum())
}

impl<const N: usize> Work for Add<'_, N>
where
    Voices: Width<N>,
{
    #[inline(always)]
    fn fast(self) {
        let Add(Ears { kernel, filters, lines, longest, buses, set, .. }, mut from, mut to) = self;
        let past = filters.len() - 1;
        while !from.is_empty() {
            let (count, moving) = set.stretch(from.len().min(PART));
            let (now, sum);
            (now, from) = from.split_at(count);
            (sum, to) = to.split_at_mut(count);
            for v in 0..N {
                now.iter().enumerate().for_each(|(n, frame)| lines.put(v, n, frame[v]));
            }
            for (ear, buses) in buses.iter_mut().enumerate() {
                let bus = &mut buses[past..][..count];
                bus.fill([0.0; 8]);
                for v in 0..N {
                    let mut delay = set.now[9 * ear][v];
                    let row = |from: &[[f32; N]; 18]| Eight::load(&core::array::from_fn::<f32, 8, _>(|i| from[9 * ear + 1 + i][v]));
                    let mut gains = row(&set.now);
                    if moving {
                        let (step, steps) = (set.step[9 * ear][v], row(&set.step));
                        for (n, bus) in bus.iter_mut().enumerate() {
                            delay += step;
                            gains = gains.add(steps);
                            let (whole, r) = weights(kernel, *longest, delay, f32::mul_add);
                            let x = lines.last::<8>(v, n, whole);
                            let u = (0..8).fold(0.0, |u, k| r[7 - k].mul_add(x[k], u));
                            gains.fused(Eight::splat(u), Eight::load(bus)).store(bus);
                        }
                        set.now[9 * ear][v] = delay;
                        let mut end = [0.0; 8];
                        gains.store(&mut end);
                        (0..8).for_each(|i| set.now[9 * ear + 1 + i][v] = end[i]);
                        continue;
                    }
                    let (whole, r) = weights(kernel, *longest, delay, f32::mul_add);
                    let x = lines.row::<8>(v, count, whole);
                    for (n, four) in bus.chunks_mut(4).enumerate() {
                        // Up to three places behind the end are read and not used.
                        let x = &x[4 * n..][..11];
                        let u = (0..8).fold(F4::splat(0.0), |u, k| F4::splat(r[7 - k]).fused(F4::load(&x[k..][..4]), u));
                        let mut each = [0.0; 4];
                        u.store(&mut each);
                        for (bus, u) in four.iter_mut().zip(each) {
                            gains.fused(Eight::splat(u), Eight::load(bus)).store(bus);
                        }
                    }
                }
                let (fours, rest) = sum.as_chunks_mut::<4>();
                let done = 4 * fours.len();
                for (n, four) in fours.iter_mut().enumerate() {
                    let y = filtered::<4>(filters, &buses[4 * n..]);
                    four.iter_mut().zip(y).for_each(|(sum, y)| sum[ear] += y);
                }
                for (n, sum) in rest.iter_mut().enumerate() {
                    sum[ear] += filtered::<1>(filters, &buses[done + n..])[0];
                }
                buses.copy_within(count..count + past, 0);
            }
            lines.go_on(count);
        }
    }

    fn plain(self) {
        self.0.add_plain(self.1, self.2);
    }
}
