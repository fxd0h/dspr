// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 fxd0h <weimaraner@gmail.com>

use crate::delay::between;
use crate::design::limited;
use crate::kernel::{Kernel, Weights};
use crate::lanes::{fused, run, sums, transpose, unzip, Lanes, Voices, Width, Work, F2, F4};
use std::sync::Arc;

/// How much a [`Resampler`] looks at for each output. The levels hold for speeds up to the one given to [`Resampler::new`], and the frequencies for an
/// input at 48 kHz.
///
/// `Linear` and `Cubic` draw a line or a curve (Catmull and Rom, as in [`Delay`](crate::Delay)) through the samples and have no filter against high tones that fold back.
///
/// | | samples | level at 10, 15, 18 and 20 kHz | what does not belong there, for tones at full level up to 15 kHz |
/// |---|---|---|---|
/// | `Linear` | 2 | -1.3, -2.9, -4.2, -5.3 dB | 16 dB |
/// | `Cubic` | 4 | -0.3, -1.2, -2.3, -3.3 dB | 17 dB |
/// | `Quick` | 8 | 0.0, -0.3, -1.7, -3.7 dB | 46 dB below full level |
/// | `Good` | 24 | 0.0, 0.0, 0.0, -0.5 dB | 77 dB |
/// | `Fine` | 64 | 0.0, 0.0, 0.0, 0.0 dB | 100 dB |
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(C)]
pub enum Quality {
    /// The cheapest. For sounds without high tones.
    Linear,
    /// Between `Linear` and `Quick`.
    Cubic,
    /// For many voices of a game.
    Quick,
    /// For music.
    Good,
    /// For files.
    Fine,
}

/// Plays each voice at a speed of its own: another sample rate, another pitch, a passing car. The speed may move while it runs.
///
/// Each voice reads its own buffer, since voices of different speeds need different numbers of samples. [`needs`](Resampler::needs) tells how many, and
/// [`process`](Resampler::process) how many it took.
///
/// ```
/// use dspr::{Quality, Resampler};
///
/// // From 44.1 to 48 kHz.
/// let speed = 44100.0 / 48000.0;
/// let mut resampler = Resampler::<1>::new(Quality::Good, speed);
/// let sound = [0.5f32; 1000];
/// let (mut at, mut block) = (0, [[0.0f32]; 256]);
/// for _ in 0..4 {
///     let [taken] = resampler.process(&[&sound[at..]], &mut block);
///     at += taken;                               // the next call goes on here
/// }
/// assert_eq!(at, 952);                           // 1,024 samples became of 940, and it has looked 12 ahead
/// assert!((block[0][0] - 0.5).abs() < 1e-3);
/// ```
///
/// The first output belongs to the first input, so nothing is late; instead the voice reads [`ahead`](Resampler::ahead) samples more than it has played. Where a
/// buffer ends too early, silence follows: that is how a sound ends. To go on without a gap, give at least what `needs` says.
///
/// Voices of one `Resampler` that began together and always had the same speed share their weights, so the two sides of a stereo sound, or the layers of one engine, cost
/// less in one `Resampler` than each in its own. A whole speed, such as 1, costs less too. For a whole file and two fixed rates, a converter made for just these rates
/// gets more quality out of the same time; this one can change its speed at every sample.
///
/// The filter is made for one speed, the fastest one at which no high tones fold back into the sound. A higher speed is allowed, but then they do. The place is
/// kept in whole steps of 1 / 2^32 sample, so it does not drift with rounding, and the speed is rounded to the same steps.
///
/// `Quick`, `Good` and `Fine`, with R the table of weights for `2^s` places, T its samples for each output, `place` in 1 / 2^32 of a sample, `fused(p, q, r)` = p q + r rounded once, and x the last
/// T samples taken, oldest first:
///
/// ```text
/// take the next (place >> 32) samples; place = place mod 2^32
/// row = place >> (32 - s);  t = ((place << s) mod 2^32 >> 8) / 2^24
/// w[k] = fused(R[row+1][k] - R[row][k], t, R[row][k])
/// sum[k mod 8] = fused(w[k], x[k], sum[k mod 8])        from 0, for k = 0, 1, ... T-1
/// y = ((sum0 + sum4) + (sum1 + sum5)) + ((sum2 + sum6) + (sum3 + sum7))
/// place = place + speed
/// ```
///
/// `Linear` and `Cubic` have T = 2 and 4 and `t = place / 2^32`, cut to 24 bits:
///
/// ```text
/// y = fused(t, x[1] - x[0], x[0])
///
/// c1 = 0.5 (x[2] - x[0]);  c3 = fused(1.5, x[1] - x[2], 0.5 (x[3] - x[0]));  c2 = (x[0] - x[1]) + (c1 - c3)
/// y = fused(fused(fused(c3, t, c2), t, c1), t, x[1])
/// ```
///
/// The method of the other three is that of J. O. Smith and P. Gossett, "A Flexible Sampling-Rate Conversion Method", ICASSP 1984.
#[derive(Clone, Debug)]
pub struct Resampler<const N: usize> {
    kind: Kind,
    taps: usize,
    /// For each voice the last samples taken, oldest first. Behind them is room for the windows that begin in there and end in the new sound.
    past: Vec<f32>,
    walk: [Walk; N],
}

#[derive(Clone, Debug)]
enum Kind {
    Linear,
    Cubic,
    /// Clones share it.
    Table(Arc<Kernel>),
}

/// A sound in memory for [`Resampler::process_loops`], with a part that repeats. After sample `end - 1` comes sample `start`, again and again. Without a loop, that is
/// if `start` is not below `end`, silence follows the last sample.
#[derive(Clone, Copy, Debug)]
pub struct Looped<'a> {
    /// All samples.
    pub sound: &'a [f32],
    /// First sample of the loop.
    pub start: usize,
    /// The sample behind the last one of the loop. Where the sound ends earlier, that is the end.
    pub end: usize,
}

impl<'a> Looped<'a> {
    /// A sound that ends.
    pub fn once(sound: &'a [f32]) -> Self {
        Looped { sound, start: 0, end: 0 }
    }

    /// The samples in one piece from `at` on, where they begin in the sound, and whether the loop follows them.
    #[inline(always)]
    fn piece(&self, at: usize) -> (&'a [f32], usize, bool) {
        let (at, end) = (at.min(self.sound.len()), self.end.min(self.sound.len()));
        if self.start < end && at <= end {
            let at = if at == end { self.start } else { at };
            (&self.sound[at..end], at, true)
        } else {
            (&self.sound[at..], at, false)
        }
    }
}

/// Longest filter: that of `Fine` for the speed 8.
const MOST: usize = 512;
/// One sample, in the steps of a place.
const ONE: f64 = 4_294_967_296.0;

/// Where a voice is and how fast it goes, in 1 / 2^32 of a sample.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Walk {
    /// From the last sample taken to the place of the next output, less half of the filter.
    place: u64,
    speed: u64,
    add: i64,
    target: u64,
    /// Outputs to the end of the move.
    left: u32,
}

impl Walk {
    /// Goes on by one output.
    #[inline(always)]
    fn step(&mut self) {
        match self.left {
            0 => {}
            1 => (self.speed, self.left) = (self.target, 0),
            _ => (self.speed, self.left) = (self.speed.wrapping_add_signed(self.add), self.left - 1),
        }
        self.place += self.speed;
    }

    /// Samples to take before the next output.
    #[inline(always)]
    fn due(&mut self) -> usize {
        let due = self.place >> 32;
        self.place &= 0xFFFF_FFFF;
        due as usize
    }
}

fn steps(speed: f64) -> u64 {
    (limited(speed, 0.0, 256.0) * ONE + 0.5) as u64
}

impl<const N: usize> Resampler<N>
where
    Voices: Width<N>,
{
    /// All voices at the same speed: samples of the input for each sample of the output, so `input rate / output rate`, or 2 for an octave up. It is also
    /// the speed that the filter is made for, within 1 to 8; above 1 the filter grows with it. If the voices will move, give the fastest speed here.
    /// `Linear` and `Cubic` take no notice of it. This allocates and computes the table, which takes a few milliseconds for `Fine`. A clone shares the table.
    pub fn new(quality: Quality, speed: f64) -> Self {
        let made_for = limited(speed, 1.0, 8.0);
        let table = |taps: usize, places: u32, half: f64, beta: f64| {
            let taps = ((taps as f64 * made_for / 8.0).ceil() as usize * 8).min(MOST);
            (Kind::Table(Arc::new(Kernel::new(taps, places, half / made_for, beta))), taps)
        };
        let (kind, taps) = match quality {
            Quality::Linear => (Kind::Linear, 2),
            Quality::Cubic => (Kind::Cubic, 4),
            Quality::Quick => table(8, 6, 0.9, 4.0),
            Quality::Good => table(24, 7, 0.94, 7.0),
            Quality::Fine => table(64, 9, 0.95, 9.0),
        };
        let speed = steps(speed);
        let walk = Walk { place: Self::start(taps), speed, add: 0, target: speed, left: 0 };
        Resampler { kind, taps, past: vec![0.0; (N + 2 * SIDE) * taps], walk: [walk; N] }
    }

    fn start(taps: usize) -> u64 {
        (taps as u64 / 2 + 1) << 32
    }

    /// Moves the speed of one voice over the next `samples` outputs; 0 sets it at once. Neither clicks: a sound that changes its speed has no step. The
    /// speed is limited to the range from 0 to 256.
    ///
    /// # Panics
    /// If there is no such voice.
    pub fn move_to(&mut self, voice: usize, speed: f64, samples: u32) {
        let walk = &mut self.walk[voice];
        walk.target = steps(speed);
        walk.left = samples;
        if samples == 0 {
            walk.speed = walk.target;
        } else {
            walk.add = (walk.target as i64 - walk.speed as i64) / i64::from(samples);
        }
    }

    /// How many samples a voice reads beyond the one that it plays.
    pub fn ahead(&self) -> usize {
        self.taps / 2
    }

    /// How many samples one voice will take for the next `outputs` outputs.
    ///
    /// # Panics
    /// If there is no such voice.
    pub fn needs(&self, voice: usize, outputs: usize) -> usize {
        let walk = self.walk[voice];
        let Some(steps) = outputs.checked_sub(1) else { return 0 };
        let moving = steps.min((walk.left as usize).saturating_sub(1)) as i128;
        let speeds = moving * i128::from(walk.speed) + moving * (moving + 1) / 2 * i128::from(walk.add);
        let rest = (steps as i128 - moving) * i128::from(walk.target);
        ((i128::from(walk.place) + speeds + rest) >> 32) as usize
    }

    /// Fills the output, and tells for each voice how many samples of its buffer are done. The next call wants the buffer from there on.
    pub fn process(&mut self, input: &[&[f32]; N], output: &mut [[f32; N]]) -> [usize; N] {
        let mut taken = [0; N];
        self.process_loops(&input.map(Looped::once), &mut taken, output);
        taken
    }

    /// The same bits as [`process`](Resampler::process), from the formulas line by line.
    pub fn process_plain(&mut self, input: &[&[f32]; N], output: &mut [[f32; N]]) -> [usize; N] {
        let mut taken = [0; N];
        self.process_loops_plain(&input.map(Looped::once), &mut taken, output);
        taken
    }

    /// The same for whole sounds in memory, which may loop. `at` holds for each voice the next sample to take, 0 at the beginning; it goes on by itself. A place
    /// behind the end counts as the end. The filter
    /// reads over the seam of a loop as over any other place, so the seam is as smooth as the samples on both sides of it.
    ///
    /// ```
    /// use dspr::{Looped, Quality, Resampler};
    ///
    /// // 48 samples of a tone, played forever, at 0.7 of its pitch.
    /// let tone: Vec<f32> = (0..48).map(|n| (n as f32 * std::f32::consts::TAU / 48.0).sin()).collect();
    /// let mut resampler = Resampler::<1>::new(Quality::Cubic, 0.7);
    /// let (mut at, mut block) = ([0], [[0.0f32]; 1000]);
    /// resampler.process_loops(&[Looped { sound: &tone, start: 0, end: 48 }], &mut at, &mut block);
    /// assert!((block[960][0] - block[0][0]).abs() < 1e-3); // 14 rounds
    /// ```
    ///
    /// To let a loop end, give the sound without one from the next call on: it plays to its last sample.
    pub fn process_loops(&mut self, sounds: &[Looped; N], at: &mut [usize; N], output: &mut [[f32; N]]) {
        run(Run(self, sounds, at, output));
    }

    /// The same bits as [`process_loops`](Resampler::process_loops), from the formulas line by line.
    pub fn process_loops_plain(&mut self, sounds: &[Looped; N], at: &mut [usize; N], output: &mut [[f32; N]]) {
        let taps = self.taps;
        for v in 0..N {
            let (x, sound) = (&mut self.past[v * taps..][..taps], &sounds[v]);
            let end = sound.end.min(sound.sound.len());
            at[v] = at[v].min(sound.sound.len());
            for frame in output.iter_mut() {
                for _ in 0..self.walk[v].due() {
                    if at[v] == end && sound.start < end {
                        at[v] = sound.start;
                    }
                    x.copy_within(1.., 0);
                    x[taps - 1] = sound.sound.get(at[v]).copied().unwrap_or(0.0);
                    at[v] = (at[v] + 1).min(sound.sound.len());
                }
                let place = self.walk[v].place as u32;
                let t = part(place);
                frame[v] = match &self.kind {
                    Kind::Linear => fused(t, x[1] - x[0], x[0]),
                    Kind::Cubic => {
                        let c1 = 0.5 * (x[2] - x[0]);
                        let c3 = fused(1.5, x[1] - x[2], 0.5 * (x[3] - x[0]));
                        let c2 = (x[0] - x[1]) + (c1 - c3);
                        fused(fused(fused(c3, t, c2), t, c1), t, x[1])
                    }
                    Kind::Table(kernel) => {
                        let (rows, t) = kernel.at(place);
                        let mut sum = [0.0; 8];
                        for k in 0..taps {
                            let (low, high) = (rows[k / 8].0[k % 8], rows[(taps + k) / 8].0[k % 8]);
                            sum[k % 8] = fused(fused(high - low, t, low), x[k], sum[k % 8]);
                        }
                        ((sum[0] + sum[4]) + (sum[1] + sum[5])) + ((sum[2] + sum[6]) + (sum[3] + sum[7]))
                    }
                };
                self.walk[v].step();
            }
        }
    }

    /// Forgets the sound so far, as if new: the next input is the first. Moves end at their targets.
    pub fn reset(&mut self) {
        self.past.fill(0.0);
        for walk in &mut self.walk {
            (walk.place, walk.speed, walk.left) = (Self::start(self.taps), walk.target, 0);
        }
    }
}

/// Of a place in 1 / 2^32 the first 24 bits, which fit in an f32, so this is exact.
#[inline(always)]
pub(crate) fn part(place: u32) -> f32 {
    (place >> 8) as f32 * (1.0 / 16_777_216.0)
}

struct Run<'a, const N: usize>(&'a mut Resampler<N>, &'a [Looped<'a>; N], &'a mut [usize; N], &'a mut [[f32; N]]);

/// Voices that are done side by side, and the outputs of one go.
const SIDE: usize = 4;
const PART: usize = 128;

/// What follows a sound that ends, again and again.
static SILENCE: [f32; 1024] = [0.0; 1024];

/// The samples of one voice in the order in which they are taken, cut into pieces that lie in one row in memory.
struct Reader<'a> {
    sound: &'a Looped<'a>,
    piece: &'a [f32],
    /// Where the piece begins in the sound, and whether the loop follows it.
    from: usize,
    again: bool,
    /// Samples taken of this piece.
    taken: usize,
    /// The last samples before the piece and then the first ones of it, for the windows that begin before it.
    early: &'a mut [f32],
}

impl<'a> Reader<'a> {
    #[inline(always)]
    fn new(sound: &'a Looped<'a>, at: usize, past: &[f32], early: &'a mut [f32]) -> Self {
        let (piece, from, again) = sound.piece(at);
        early[..past.len()].copy_from_slice(past);
        let mut new = Reader { sound, piece, from, again, taken: 0, early };
        new.begin(past.len());
        new
    }

    #[inline(always)]
    fn begin(&mut self, taps: usize) {
        let there = self.piece.len().min(taps);
        self.early[taps..][..there].copy_from_slice(&self.piece[..there]);
    }

    /// The next piece: the loop from its start, or silence.
    #[inline(never)]
    fn next(&mut self, taps: usize) {
        let length = self.piece.len();
        if length <= taps {
            self.early.copy_within(length..length + taps, 0);
        } else {
            self.early[..taps].copy_from_slice(&self.piece[length - taps..]);
        }
        self.taken -= length;
        (self.piece, self.from, self.again) = if self.again { self.sound.piece(self.sound.start) } else { (&SILENCE[..], self.sound.sound.len(), false) };
        self.begin(taps);
    }

    /// Takes `due` samples.
    #[inline(always)]
    fn take(&mut self, due: usize, taps: usize) {
        self.taken += due;
        while self.taken > self.piece.len() {
            self.next(taps);
        }
    }

    /// The last samples taken, oldest first, and as many of those that come as lie in one row with them; the second value tells how many.
    #[inline(always)]
    fn window(&self, taps: usize) -> (&[f32], usize) {
        if self.taken < taps {
            let more = self.piece.len().min(taps) - self.taken;
            (&self.early[self.taken..][..taps + more], more)
        } else {
            (&self.piece[self.taken - taps..], self.piece.len() - self.taken)
        }
    }

    /// Where the next call goes on.
    #[inline(always)]
    fn at(&self, before: usize) -> usize {
        let end = self.sound.sound.len();
        if self.taken == 0 {
            before.min(end)
        } else {
            (self.from + self.taken).min(end)
        }
    }
}

/// Some outputs for which every voice finds all samples in one row.
#[derive(Clone, Copy)]
struct Stride {
    place: u64,
    speed: u64,
    add: i64,
}

impl Stride {
    /// The first sample of the window, and the place behind the point. Goes on by one output.
    #[inline(always)]
    fn next<const MOVING: bool>(&mut self) -> (usize, u32) {
        let place = self.place;
        if MOVING {
            self.speed = self.speed.wrapping_add_signed(self.add);
        }
        self.place += self.speed;
        ((place >> 32) as usize, place as u32)
    }
}

#[inline(always)]
fn window(x: &[f32], first: usize, taps: usize) -> &[[f32; 8]] {
    x[first..][..taps].as_chunks::<8>().0
}

type Eight = [F4; 2];

/// Weights `8 g ... 8 g + 7` for a place between two rows.
#[inline(always)]
fn weights(rows: &[Weights], taps: usize, g: usize, t: Eight) -> Eight {
    let (low, high) = (Eight::load(&rows[g].0), Eight::load(&rows[taps / 8 + g].0));
    high.sub(low).fused(t, low)
}

/// Four outputs of one voice at once, or one: the filters of `K` outputs run side by side.
#[allow(clippy::needless_range_loop)] // One count for two or three rows is what the compiler turns into the shortest loop.
#[inline(always)]
fn outputs<const K: usize, const MOVING: bool, const SAME: bool>(kernel: &Kernel, taps: usize, x: &[f32], stride: &mut Stride) -> [F4; K] {
    // Loops and not `map`, whose closures the compiler does not always put in line.
    let (mut windows, mut rows) = ([&[][..]; K], [(&[][..], Eight::splat(0.0)); K]);
    for k in 0..K {
        let (first, place) = stride.next::<MOVING>();
        windows[k] = window(x, first, taps);
        if k == 0 || !SAME {
            let (row, t) = kernel.at(place);
            rows[k] = (&row[..taps / 4], Eight::splat(t));
        }
    }
    let mut sum = [Eight::splat(0.0); K];
    for g in 0..taps / 8 {
        for k in 0..K {
            // With a whole speed all outputs have the weights of the first one.
            let (row, t) = rows[if SAME { 0 } else { k }];
            sum[k] = weights(row, taps, g, t).fused(Eight::load(&windows[k][g]), sum[k]);
        }
    }
    let mut halves = [F4::splat(0.0); K];
    for k in 0..K {
        halves[k] = sum[k][0].add(sum[k][1]);
    }
    halves
}

/// One voice through the table.
#[inline(always)]
fn alone<const MOVING: bool, const SAME: bool>(kernel: &Kernel, taps: usize, x: &[f32], stride: &mut Stride, out: &mut [f32]) {
    let (fours, rest) = out.as_chunks_mut::<4>();
    for four in fours {
        sums(outputs::<4, MOVING, SAME>(kernel, taps, x, stride)).store(four);
    }
    for y in rest {
        *y = one(outputs::<1, MOVING, false>(kernel, taps, x, stride)[0]);
    }
}

/// `(r[0] + r[1]) + (r[2] + r[3])`.
#[inline(always)]
fn one(row: F4) -> f32 {
    let mut r = [0.0; 4];
    row.store(&mut r);
    (r[0] + r[1]) + (r[2] + r[3])
}

/// `V` voices at the same place and speed share the weights, and come out as frames.
#[allow(clippy::needless_range_loop)] // One count for two or three rows is what the compiler turns into the shortest loop.
#[inline(always)]
fn together<const V: usize, const MOVING: bool>(kernel: &Kernel, taps: usize, x: [&[f32]; V], stride: &mut Stride, out: &mut [f32]) {
    for frame in out.as_chunks_mut::<V>().0 {
        let (first, place) = stride.next::<MOVING>();
        let mut windows = [&[][..]; V];
        for v in 0..V {
            windows[v] = window(x[v], first, taps);
        }
        let (rows, t) = kernel.at(place);
        let (rows, t) = (&rows[..taps / 4], Eight::splat(t));
        let mut sum = [Eight::splat(0.0); V];
        for g in 0..taps / 8 {
            let w = weights(rows, taps, g, t);
            for v in 0..V {
                sum[v] = w.fused(Eight::load(&windows[v][g]), sum[v]);
            }
        }
        // At most four voices; the rest of the rows is left empty.
        let mut halves = [F4::splat(0.0); 4];
        for v in 0..V {
            halves[v] = sum[v][0].add(sum[v][1]);
        }
        let mut y = [0.0; 4];
        sums(halves).store(&mut y);
        frame.copy_from_slice(&y[..V]);
    }
}

/// One voice in a straight line or a curve through its last two or four samples.
#[inline(always)]
fn drawn<const MOVING: bool>(cubic: bool, x: &[f32], stride: &mut Stride, out: &mut [f32]) {
    for out in out.chunks_mut(4) {
        let (mut first, mut t) = ([0; 4], [0.0; 4]);
        for k in 0..out.len() {
            let place;
            (first[k], place) = stride.next::<MOVING>();
            t[k] = part(place);
        }
        let t = F4::load(&t);
        let y = if cubic {
            let mut rows = [F4::splat(0.0); 4];
            for k in 0..4 {
                rows[k] = F4::load(&x[first[k]..][..4]);
            }
            let [a, b, c, d] = transpose(rows);
            between([d, c, b, a], t)
        } else {
            let mut pairs = [F2::splat(0.0); 4];
            for k in 0..4 {
                pairs[k] = F2::load(&x[first[k]..][..2]);
            }
            let [a, b] = unzip(pairs);
            t.fused(b.sub(a), a)
        };
        if let [a, b, c, d] = out {
            let mut four = [0.0; 4];
            y.store(&mut four);
            [*a, *b, *c, *d] = four;
        } else {
            let mut four = [0.0; 4];
            y.store(&mut four);
            out.copy_from_slice(&four[..out.len()]);
        }
    }
}

/// One voice, or `V` voices with the same place and speed as frames.
#[inline(always)]
fn play<const V: usize>(kind: &Kind, taps: usize, readers: &mut [Reader; V], walk: &mut Walk, out: &mut [f32]) {
    let (mut done, count) = (0, out.len() / V);
    while done < count {
        let due = walk.due();
        readers.iter_mut().for_each(|reader| reader.take(due, taps));
        if walk.left == 1 {
            (walk.speed, walk.left) = (walk.target, 0);
        }
        // How many outputs find their samples in one row, if all went as fast as the fastest.
        let windows = readers.each_ref().map(|reader| reader.window(taps));
        let room = windows.iter().fold(usize::MAX, |room, (_, more)| room.min(*more)).min(1 << 30) as u64;
        let mut stride = Stride { place: walk.place, speed: walk.speed, add: walk.add };
        let mut now = count - done;
        let mut fastest = walk.speed;
        if walk.left > 0 {
            now = now.min(walk.left as usize - 1);
            fastest = fastest.max(walk.speed.wrapping_add_signed(walk.add * now as i64));
        }
        let ahead = ((room + 1) << 32) - 1 - walk.place;
        if (now as u64 - 1).saturating_mul(fastest) > ahead {
            now = (ahead / fastest) as usize + 1;
        }
        let x = windows.map(|(x, _)| x);
        let out = &mut out[V * done..][..V * now];
        match (kind, walk.left > 0) {
            (Kind::Table(kernel), moving) if V > 1 => {
                if moving {
                    together::<V, true>(kernel, taps, x, &mut stride, out);
                } else {
                    together::<V, false>(kernel, taps, x, &mut stride, out);
                }
            }
            (Kind::Table(kernel), moving) => {
                let same = walk.speed as u32 == 0;
                match (taps, moving, same) {
                    (8, true, _) => alone::<true, false>(kernel, 8, x[0], &mut stride, out),
                    (8, false, false) => alone::<false, false>(kernel, 8, x[0], &mut stride, out),
                    (24, false, false) => alone::<false, false>(kernel, 24, x[0], &mut stride, out),
                    (_, true, _) => alone::<true, false>(kernel, taps, x[0], &mut stride, out),
                    (_, false, false) => alone::<false, false>(kernel, taps, x[0], &mut stride, out),
                    (_, false, true) => alone::<false, true>(kernel, taps, x[0], &mut stride, out),
                }
            }
            (kind, moving) => {
                let cubic = matches!(kind, Kind::Cubic);
                match (cubic, moving) {
                    (true, true) => drawn::<true>(true, x[0], &mut stride, out),
                    (true, false) => drawn::<false>(true, x[0], &mut stride, out),
                    (false, true) => drawn::<true>(false, x[0], &mut stride, out),
                    (false, false) => drawn::<false>(false, x[0], &mut stride, out),
                }
            }
        }
        if walk.left > 0 {
            walk.left -= now as u32;
        }
        // The samples up to the last output are taken, those for the next one are due.
        let taken = (stride.place - stride.speed) >> 32;
        readers.iter_mut().for_each(|reader| reader.taken += taken as usize);
        (walk.place, walk.speed) = (stride.place - (taken << 32), stride.speed);
        done += now;
    }
}

impl<const N: usize> Run<'_, N>
where
    Voices: Width<N>,
{
    /// The voices from `first` on, `V` of them.
    #[inline(always)]
    fn voices<const V: usize>(&mut self, first: usize) {
        let Run(Resampler { kind, taps, past, walk }, sounds, at, output) = self;
        let taps = *taps;
        let (past, room) = past.split_at_mut(N * taps);
        let mut room = room.chunks_exact_mut(2 * taps);
        let mut readers: [Reader; V] = core::array::from_fn(|k| {
            let v = first + k;
            Reader::new(&sounds[v], at[v], &past[v * taps..][..taps], room.next().unwrap_or_default())
        });
        let walk = &mut walk[first..][..V];
        let mut out = [[0.0f32; PART]; SIDE];
        for frames in output.chunks_mut(PART) {
            if V > 1 && matches!(kind, Kind::Table(_)) && walk.iter().all(|other| *other == walk[0]) {
                let out = &mut out.as_flattened_mut()[..V * frames.len()];
                play::<V>(kind, taps, &mut readers, &mut walk[0], out);
                (1..V).for_each(|k| walk[k] = walk[0]);
                for (frame, out) in frames.iter_mut().zip(out.as_chunks::<V>().0) {
                    frame[first..][..V].copy_from_slice(out);
                }
            } else {
                for ((reader, walk), out) in readers.iter_mut().zip(walk.iter_mut()).zip(&mut out) {
                    play::<1>(kind, taps, core::array::from_mut(reader), walk, &mut out[..frames.len()]);
                }
                put::<V, N>(&out, frames, first);
            }
        }
        for (k, reader) in readers.iter().enumerate() {
            let v = first + k;
            past[v * taps..][..taps].copy_from_slice(&reader.window(taps).0[..taps]);
            at[v] = reader.at(at[v]);
        }
    }
}

/// Rows of voices into frames.
#[inline(always)]
fn put<const V: usize, const N: usize>(rows: &[[f32; PART]; SIDE], frames: &mut [[f32; N]], first: usize) {
    let count = frames.len();
    let mut done = 0;
    if V == 4 {
        let (fours, _) = frames.as_chunks_mut::<4>();
        done = 4 * fours.len();
        for (n, four) in fours.iter_mut().enumerate() {
            let columns = transpose(core::array::from_fn(|v| F4::load(&rows[v][4 * n..])));
            for (frame, column) in four.iter_mut().zip(columns) {
                column.store(&mut frame[first..]);
            }
        }
    }
    for n in done..count {
        for v in 0..V {
            frames[n][first + v] = rows[v][n];
        }
    }
}

impl<const N: usize> Work for Run<'_, N>
where
    Voices: Width<N>,
{
    #[inline(always)]
    fn fast(mut self) {
        match N {
            1 => self.voices::<1>(0),
            2 => self.voices::<2>(0),
            _ => (0..N).step_by(SIDE).for_each(|first| self.voices::<SIDE>(first)),
        }
    }

    fn plain(self) {
        self.0.process_loops_plain(self.1, self.2, self.3);
    }
}

impl<const N: usize> Resampler<N>
where
    Voices: Width<N>,
{
    /// Makes one voice as new and leaves the others as they are, bit for bit: for a voice that gets another sound.
    /// The voice forgets the samples it has taken, and its place: the next output lies exactly on the next sample that is given, never between two. A voice
    /// cannot begin between two samples. Set `at` of the voice to where the new sound begins, such as 0, and its speed with `move_to` if it differs.
    /// Its settings stay, and a move of them ends at its target. No memory is asked for, so it may be called from the thread of the sound.
    /// If the voice was loud its output falls away at once, which is heard as a click: fade it out first.
    ///
    /// # Panics
    /// If there is no such voice.
    pub fn reset_voice(&mut self, voice: usize) {
        let walk = &mut self.walk[voice];
        (walk.place, walk.speed, walk.left) = (Self::start(self.taps), walk.target, 0);
        self.past[voice * self.taps..][..self.taps].fill(0.0);
    }
}
