// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 fxd0h <weimaraner@gmail.com>

use crate::delay_line::{read, read_moving, read_moving_plain, read_still, weights, Lines, Reading, Way, PART, SLOW};
use crate::design::limited;
use crate::ears_table::{Table, KEMAR, KU100};
use crate::kernel::{windowed, Kernel};
use crate::lanes::{fused, run, sums, Lanes, Voices, Width, Work, F4};
use crate::math::acos;
use crate::ramp::{Glide, REST};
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

impl Model {
    /// The table, and samples for one of its own.
    fn at(self, rate: f64) -> (&'static Table, f64) {
        let table = match self {
            Model::Ku100 => &KU100,
            Model::Kemar => &KEMAR,
        };
        (table, limited(rate, 8000.0, 192_000.0) / 48000.0)
    }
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
/// bus[n][i] = fused(step[v][i], m u[v], bus[n][i])                  right behind it, while the voice moves
/// s[i] = fused(F[t][i], bus[n - t][i], s[i])                        from 0, for t = 0 ... T-1
/// sum[n] = sum[n] + (((s0 + s4) + (s1 + s5)) + ((s2 + s6) + (s3 + s7)))
/// ```
///
/// Here m counts the samples of the move from 1, `gain` stays that of its beginning, and the delay moves as in [`Head`](crate::Head).
///
/// # More than 16 voices
///
/// The filters cost the same for any number of voices. [`add_to_buses`](Ears::add_to_buses) stops in front of them, so many `Ears` can share one [`EarFilters`]:
///
/// ```
/// use dspr::{EarFilters, Ears, Model};
///
/// let mut crowd = vec![Ears::<16>::new(48000.0, Model::Ku100); 8];
/// let mut filters = EarFilters::new(48000.0, Model::Ku100);
/// let (voices, mut sum) = ([[0.1f32; 16]; 256], [[0.0f32; 2]; 256]);
/// let mut buses = [[0.0f32; 16]; 256];
/// crowd.iter_mut().for_each(|ears| ears.add_to_buses(&voices, &mut buses));
/// filters.add(&buses, &mut sum);
/// assert!(sum[255][0] > 1.0);
/// ```
#[derive(Clone, Debug)]
pub struct Ears<const N: usize> {
    table: &'static Table,
    kernel: Arc<Kernel>,
    lines: Lines<N>,
    longest: usize,
    /// Samples for one step of the table's delays.
    stretch: f64,
    /// Delay and eight gains for the left ear, then for the right one.
    set: Glide<N, 18>,
    filters: EarFilters,
}

/// The sixteen filters of [`Ears`], for more voices than one `Ears` has: see there. The buses are eight sums for the left ear, then eight for the right one.
#[derive(Clone, Debug)]
pub struct EarFilters {
    /// One number for each of the eight filters, tap after tap.
    taps: Arc<[[f32; 8]]>,
    /// The past of the buses, and room for some parts.
    past: Vec<[f32; 16]>,
    /// Where the next frame goes.
    at: usize,
}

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
        let (table, stretch) = model.at(rate);
        let longest = (f64::from(table.delays.iter().copied().max().unwrap_or(0)) / 256.0 * stretch) as usize + 1;
        let mut new = Ears {
            table,
            kernel: Arc::new(Kernel::new(8, 6, 0.9, 4.0)),
            lines: Lines::new(longest + 8),
            longest,
            stretch,
            set: Glide::new([0.0; 18]),
            filters: EarFilters::new(rate, model),
        };
        (0..N).for_each(|voice| new.move_to(voice, [0.0, 0.0, 1.0], 1.0, 0));
        new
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
        for (frame, sum) in voices.iter().zip(sum) {
            let mut bus = [[0.0; 16]];
            self.add_to_buses_plain(&[*frame], &mut bus);
            self.filters.add_plain(&bus, core::slice::from_mut(sum));
        }
    }

    /// Adds a block of voices to the sixteen buses in front of the filters, for an [`EarFilters`] of the same rate and model. [`add`](Ears::add) gives the same bits as this
    /// with buses of 0 and then the filters. Do not mix the two ways for one `Ears`.
    ///
    /// # Panics
    /// If the two are not of the same length.
    pub fn add_to_buses(&mut self, voices: &[[f32; N]], buses: &mut [[f32; 16]]) {
        assert_eq!(voices.len(), buses.len(), "the voices and the buses are not of the same length");
        run(ToBuses(self, voices, buses));
    }

    /// The same bits as [`add_to_buses`](Ears::add_to_buses), from the formulas line by line.
    ///
    /// # Panics
    /// If the two are not of the same length.
    pub fn add_to_buses_plain(&mut self, voices: &[[f32; N]], buses: &mut [[f32; 16]]) {
        assert_eq!(voices.len(), buses.len(), "the voices and the buses are not of the same length");
        for (frame, bus) in voices.iter().zip(buses) {
            self.lines.put(&[*frame]);
            self.set.stretch(1);
            for (ear, bus) in bus.as_chunks_mut::<8>().0.iter_mut().enumerate() {
                for v in 0..N {
                    let (row, n) = self.lines.row(v);
                    let (from, step) = (self.set.from[9 * ear][v], self.set.step[9 * ear][v]);
                    let eight = |delay| weights(&self.kernel, self.longest, delay, fused);
                    let (moves, now) = (self.set.moves(v), self.set.done[v] + 1);
                    let u = if moves {
                        read_moving_plain(row, n, now, step.abs() <= SLOW, |m| eight(fused(m, step, from)))
                    } else {
                        read(row, n, eight(from), 0.0)
                    };
                    #[allow(clippy::needless_range_loop)] // one index into several arrays, as in the formula
                    for i in 0..8 {
                        bus[i] = fused(self.set.from[9 * ear + 1 + i][v], u, bus[i]);
                        if moves {
                            bus[i] = fused(self.set.step[9 * ear + 1 + i][v], now as f32 * u, bus[i]);
                        }
                    }
                }
            }
            self.set.go_on(1);
            self.lines.go_on(1);
        }
    }

    /// Forgets the sound so far, as if new. Moves end at their targets.
    pub fn reset(&mut self) {
        self.lines.clear();
        self.filters.reset();
        self.set.finish();
    }

    /// At most [`PART`] frames go onto the buses. All of them are used if no move ends; the number is returned.
    #[inline(always)]
    fn part(&mut self, voices: &[[f32; N]], buses: &mut [[f32; 16]]) {
        let Ears { kernel, lines, longest, set, .. } = self;
        let count = buses.len();
        lines.put(&voices[..count]);
        let (mut u, mut later) = ([[0.0f32; PART]; 4], [[0.0f32; PART]; 4]);
        // Four voices at a time.
        let side = N.min(4);
        for first in (0..N).step_by(4) {
            let moving = (first..first + side).any(|v| set.moves(v));
            for ear in 0..2 {
                let (mut from, mut step) = ([Eight::splat(0.0); 4], [Eight::splat(REST); 4]);
                for k in 0..side {
                    let v = first + k;
                    let (row, n) = lines.row(v);
                    let (delay, pace) = (set.from[9 * ear][v], set.step[9 * ear][v]);
                    let gains = |all: &[[f32; N]; 18]| {
                        let mut row = [0.0; 8];
                        for i in 0..8 {
                            row[i] = all[9 * ear + 1 + i][v];
                        }
                        Eight::load(&row)
                    };
                    from[k] = gains(&set.from);
                    let u = &mut u[k][..count];
                    u.fill(0.0);
                    if set.moves(v) {
                        let done = set.done[v];
                        read_moving(row, n, done, pace.abs() <= SLOW, Moving { kernel, longest: *longest, delay, pace }, u);
                        for (n, (later, u)) in later[k].iter_mut().zip(u).enumerate() {
                            *later = (done + n as u32 + 1) as f32 * *u;
                        }
                        step[k] = gains(&set.step);
                    } else {
                        read_still(row, n, weights(kernel, *longest, delay, f32::mul_add), u);
                        if moving {
                            // With a step of -0 this changes nothing.
                            later[k].fill(0.0);
                        }
                    }
                }
                let on = |k: usize, n: usize, sum: Eight| {
                    let sum = from[k].fused(Eight::splat(u[k][n]), sum);
                    if moving {
                        step[k].fused(Eight::splat(later[k][n]), sum)
                    } else {
                        sum
                    }
                };
                for (n, bus) in buses.iter_mut().enumerate() {
                    let bus = &mut bus[8 * ear..][..8];
                    let mut sum = Eight::load(bus);
                    for k in 0..side {
                        sum = on(k, n, sum);
                    }
                    sum.store(bus);
                }
            }
        }
        set.go_on(count);
        lines.go_on(count);
    }
}

impl EarFilters {
    /// The rate and the model must be those of the [`Ears`]. This allocates the filters and their past.
    pub fn new(rate: f64, model: Model) -> Self {
        let (table, stretch) = model.at(rate);
        let taps: Arc<[[f32; 8]]> = Self::filters(table, stretch).into();
        let past = vec![[0.0; 16]; taps.len() - 1 + 4 * PART];
        EarFilters { at: taps.len() - 1, taps, past }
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

    /// Adds what the listener hears to the sum.
    ///
    /// # Panics
    /// If the two are not of the same length.
    pub fn add(&mut self, buses: &[[f32; 16]], sum: &mut [[f32; 2]]) {
        assert_eq!(buses.len(), sum.len(), "the buses and the sum are not of the same length");
        run(Filter(self, buses, sum));
    }

    /// The same bits as [`add`](EarFilters::add), from the formulas line by line.
    ///
    /// # Panics
    /// If the two are not of the same length.
    pub fn add_plain(&mut self, buses: &[[f32; 16]], sum: &mut [[f32; 2]]) {
        assert_eq!(buses.len(), sum.len(), "the buses and the sum are not of the same length");
        for (bus, sum) in buses.iter().zip(sum) {
            self.room(1)[0] = *bus;
            for (ear, sum) in sum.iter_mut().enumerate() {
                let mut s = [0.0; 8];
                for (t, f) in self.taps.iter().enumerate() {
                    for i in 0..8 {
                        s[i] = fused(f[i], self.past[self.at - t][8 * ear + i], s[i]);
                    }
                }
                *sum += ((s[0] + s[4]) + (s[1] + s[5])) + ((s[2] + s[6]) + (s[3] + s[7]));
            }
            self.at += 1;
        }
    }

    /// Forgets the sound so far, as if new.
    pub fn reset(&mut self) {
        self.past.fill([0.0; 16]);
        self.at = self.taps.len() - 1;
    }

    /// The places of the next `count` frames, at most [`PART`].
    #[inline(always)]
    fn room(&mut self, count: usize) -> &mut [[f32; 16]] {
        if self.at + count > self.past.len() {
            let keep = self.taps.len() - 1;
            self.past.copy_within(self.at - keep..self.at, 0);
            self.at = keep;
        }
        &mut self.past[self.at..][..count]
    }

    /// The frames that lie in the room go through the filters.
    #[inline(always)]
    fn part(&mut self, sum: &mut [[f32; 2]]) {
        let frames = &self.past[self.at + 1 - self.taps.len()..];
        let (fours, rest) = sum.as_chunks_mut::<4>();
        let done = 4 * fours.len();
        for (n, four) in fours.iter_mut().enumerate() {
            filtered::<4>(&self.taps, &frames[4 * n..], four);
        }
        for (n, sum) in rest.iter_mut().enumerate() {
            filtered::<1>(&self.taps, &frames[done + n..], core::array::from_mut(sum));
        }
        self.at += sum.len();
    }
}

type Eight = [F4; 2];

/// `K` outputs side by side for both ears, so that none waits for its own sum. `frames` begins with the oldest one that the first output needs.
#[inline(always)]
fn filtered<const K: usize>(taps: &[[f32; 8]], frames: &[[f32; 16]], out: &mut [[f32; 2]; K]) {
    let mut s = [[Eight::splat(0.0); 2]; K];
    let frames = &frames[..taps.len() - 1 + K];
    let (fours, rest) = taps.as_chunks::<4>();
    // Four taps at a time, from the newest frame back. Most frames serve four pairs of a tap and an output, and are loaded once for them.
    let mut end = frames.len();
    for four in fours {
        let mut f = [Eight::splat(0.0); 4];
        for (f, tap) in f.iter_mut().zip(four) {
            *f = Eight::load(tap);
        }
        let window = &frames[end - (K + 3)..end];
        for back in 0..K + 3 {
            let frame = &window[K + 2 - back];
            let frame = [Eight::load(&frame[..8]), Eight::load(&frame[8..])];
            for (t, f) in f.into_iter().enumerate() {
                // Output k reads tap t from the frame that lies K - 1 - k + t behind the newest one.
                if back >= t && back - t < K {
                    let k = K - 1 - (back - t);
                    for ear in 0..2 {
                        s[k][ear] = f.fused(frame[ear], s[k][ear]);
                    }
                }
            }
        }
        end -= 4;
    }
    for f in rest {
        let f = Eight::load(f);
        for k in 0..K {
            let frame = &frames[end - K + k];
            for ear in 0..2 {
                s[k][ear] = f.fused(Eight::load(&frame[8 * ear..][..8]), s[k][ear]);
            }
        }
        end -= 1;
    }
    for (s, out) in s.as_chunks::<2>().0.iter().zip(out.as_chunks_mut::<2>().0) {
        let mut y = [0.0; 4];
        sums([s[0][0][0].add(s[0][0][1]), s[0][1][0].add(s[0][1][1]), s[1][0][0].add(s[1][0][1]), s[1][1][0].add(s[1][1][1])]).store(&mut y);
        for (out, y) in out.as_flattened_mut().iter_mut().zip(y) {
            *out += y;
        }
    }
    if K == 1 {
        for ear in 0..2 {
            let mut r = [0.0; 4];
            s[0][ear][0].add(s[0][ear][1]).store(&mut r);
            out[0][ear] += (r[0] + r[1]) + (r[2] + r[3]);
        }
    }
}

/// The delay of one ear of a moving voice.
#[derive(Clone, Copy)]
struct Moving<'a> {
    kernel: &'a Kernel,
    longest: usize,
    delay: f32,
    pace: f32,
}

impl Way<8> for Moving<'_> {
    #[inline(always)]
    fn at(self, sample: f32) -> Reading<8> {
        weights(self.kernel, self.longest, sample.mul_add(self.pace, self.delay), f32::mul_add)
    }
}

struct Add<'a, const N: usize>(&'a mut Ears<N>, &'a [[f32; N]], &'a mut [[f32; 2]]);
struct ToBuses<'a, const N: usize>(&'a mut Ears<N>, &'a [[f32; N]], &'a mut [[f32; 16]]);
struct Filter<'a>(&'a mut EarFilters, &'a [[f32; 16]], &'a mut [[f32; 2]]);

impl<const N: usize> Work for Add<'_, N>
where
    Voices: Width<N>,
{
    #[inline(always)]
    fn fast(self) {
        let Add(ears, mut from, mut to) = self;
        while !from.is_empty() {
            let (count, _) = ears.set.stretch(from.len().min(PART));
            let mut buses = [[0.0; 16]; PART];
            ears.part(from, &mut buses[..count]);
            ears.filters.room(count).copy_from_slice(&buses[..count]);
            let sum;
            (sum, to) = to.split_at_mut(count);
            ears.filters.part(sum);
            from = &from[count..];
        }
    }

    fn plain(self) {
        self.0.add_plain(self.1, self.2);
    }
}

impl<const N: usize> Work for ToBuses<'_, N>
where
    Voices: Width<N>,
{
    #[inline(always)]
    fn fast(self) {
        let ToBuses(ears, mut from, mut to) = self;
        while !from.is_empty() {
            let (count, _) = ears.set.stretch(from.len().min(PART));
            ears.part(from, &mut to[..count]);
            (from, to) = (&from[count..], &mut to[count..]);
        }
    }

    fn plain(self) {
        self.0.add_to_buses_plain(self.1, self.2);
    }
}

impl Work for Filter<'_> {
    #[inline(always)]
    fn fast(self) {
        let Filter(filters, buses, sum) = self;
        for (buses, sum) in buses.chunks(PART).zip(sum.chunks_mut(PART)) {
            filters.room(buses.len()).copy_from_slice(buses);
            filters.part(sum);
        }
    }

    fn plain(self) {
        self.0.add_plain(self.1, self.2);
    }
}

impl<const N: usize> Ears<N> {
    /// Makes one voice as new and leaves the others as they are, bit for bit: for a voice that gets another sound.
    /// Its settings stay, and a move of them ends at its target. No memory is asked for, so it may be called from the thread of the sound.
    /// If the voice was loud its output falls away at once, which is heard as a click: fade it out first.
    /// What the voice has already sent into the filters, which all voices share, cannot be taken out for one voice: it is over after the length of the
    /// filters, 48 samples.
    ///
    /// # Panics
    /// If there is no such voice.
    pub fn reset_voice(&mut self, voice: usize) {
        self.lines.clear_voice(voice);
        self.set.finish_voice(voice);
    }
}
