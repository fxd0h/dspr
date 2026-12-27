// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 fxd0h <weimaraner@gmail.com>

use crate::delay::between;
use crate::design::limited;
use crate::kernel::Kernel;
use crate::lanes::{fused, run, transpose, Lanes, Voices, Width, Work, F4};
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
/// assert_eq!(at, 953);                           // 1,024 samples became of 941, and it has looked 12 ahead
/// assert!((block[0][0] - 0.5).abs() < 1e-3);
/// ```
///
/// The first output belongs to the first input, so nothing is late; instead the voice reads [`ahead`](Resampler::ahead) samples more than it has played. Where a
/// buffer ends too early, silence follows: that is how a sound ends. To go on without a gap, give at least what `needs` says.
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
/// y = ((sum0 + sum4) + (sum2 + sum6)) + ((sum1 + sum5) + (sum3 + sum7))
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
    /// For each voice the last samples taken, oldest first.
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
#[derive(Clone, Copy, Debug)]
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
            Quality::Quick => table(8, 7, 0.9, 4.0),
            Quality::Good => table(24, 8, 0.94, 7.0),
            Quality::Fine => table(64, 10, 0.95, 9.0),
        };
        let speed = steps(speed);
        let walk = Walk { place: Self::start(taps), speed, add: 0, target: speed, left: 0 };
        Resampler { kind, taps, past: vec![0.0; N * taps], walk: [walk; N] }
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
                            let w = fused(rows[taps + k] - rows[k], t, rows[k]);
                            sum[k % 8] = fused(w, x[k], sum[k % 8]);
                        }
                        ((sum[0] + sum[4]) + (sum[2] + sum[6])) + ((sum[1] + sum[5]) + (sum[3] + sum[7]))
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

/// The samples of one voice in the order in which they are taken, cut into pieces that lie in one row in memory.
struct Reader<'a> {
    sound: &'a Looped<'a>,
    taps: usize,
    piece: &'a [f32],
    /// Where the piece begins in the sound.
    from: usize,
    again: bool,
    /// Samples taken of this piece.
    taken: usize,
    /// The last samples before the piece and the first ones of it, for the windows that begin before it.
    early: [f32; 2 * MOST],
    late: [f32; MOST],
}

impl<'a> Reader<'a> {
    #[inline(always)]
    fn new(sound: &'a Looped<'a>, at: usize, past: &[f32]) -> Self {
        let (piece, from, again) = sound.piece(at);
        let mut new = Reader { sound, taps: past.len(), piece, from, again, taken: 0, early: [0.0; 2 * MOST], late: [0.0; MOST] };
        new.early[..past.len()].copy_from_slice(past);
        new.begin();
        new
    }

    #[inline(always)]
    fn begin(&mut self) {
        let early = &mut self.early[self.taps..][..self.taps];
        let there = self.piece.len().min(early.len());
        early[..there].copy_from_slice(&self.piece[..there]);
        early[there..].fill(0.0);
    }

    /// The next piece, which is the loop from its start.
    #[inline(never)]
    fn next(&mut self) {
        let (taps, length) = (self.taps, self.piece.len());
        if length <= taps {
            self.early.copy_within(length..length + taps, 0);
        } else {
            self.early[..taps].copy_from_slice(&self.piece[length - taps..]);
        }
        self.taken -= length;
        (self.piece, self.from, self.again) = self.sound.piece(self.sound.start);
        self.begin();
    }

    /// Silence behind the end.
    #[inline(never)]
    fn end(&mut self) -> &[f32] {
        let late = &mut self.late[..self.taps];
        let from = self.piece.get(self.taken - late.len()..).unwrap_or(&[]);
        late[..from.len()].copy_from_slice(from);
        late[from.len()..].fill(0.0);
        late
    }

    /// Takes `due` samples and gives the last ones, oldest first.
    #[inline(always)]
    fn take(&mut self, due: usize) -> &[f32] {
        self.taken += due;
        while self.again && self.taken > self.piece.len() {
            self.next();
        }
        if self.taken <= self.taps {
            &self.early[self.taken..][..self.taps]
        } else if self.taken <= self.piece.len() {
            &self.piece[self.taken - self.taps..][..self.taps]
        } else {
            self.end()
        }
    }

    /// Where the next call goes on.
    #[inline(always)]
    fn at(&self, before: usize) -> usize {
        if self.taken == 0 {
            before.min(self.sound.sound.len())
        } else {
            (self.from + self.taken).min(self.sound.sound.len())
        }
    }
}

impl<const N: usize> Work for Run<'_, N>
where
    Voices: Width<N>,
{
    #[inline(always)]
    fn fast(self) {
        let Run(Resampler { kind, taps, past, walk }, sounds, at, output) = self;
        let taps = *taps;
        for v in 0..N {
            let past = &mut past[v * taps..][..taps];
            let (mut reader, mut now) = (Reader::new(&sounds[v], at[v], past), walk[v]);
            match kind {
                Kind::Linear => {
                    for frame in output.iter_mut() {
                        let x = reader.take(now.due());
                        frame[v] = part(now.place as u32).mul_add(x[1] - x[0], x[0]);
                        now.step();
                    }
                }
                Kind::Cubic => {
                    // Four outputs at once.
                    for four in output.chunks_mut(4) {
                        let (mut x, mut t) = ([F4::splat(0.0); 4], [0.0; 4]);
                        for k in 0..four.len() {
                            x[k] = F4::load(reader.take(now.due()));
                            t[k] = part(now.place as u32);
                            now.step();
                        }
                        let ([a, b, c, d], mut y) = (transpose(x), [0.0; 4]);
                        between([d, c, b, a], F4::load(&t)).store(&mut y);
                        four.iter_mut().zip(y).for_each(|(frame, y)| frame[v] = y);
                    }
                }
                Kind::Table(kernel) => {
                    for frame in output.iter_mut() {
                        let x = reader.take(now.due());
                        let (rows, t) = kernel.at(now.place as u32);
                        let (low, high) = rows.split_at(taps);
                        let (t, mut sum) = (<[F4; 2]>::splat(t), <[F4; 2]>::splat(0.0));
                        for ((x, low), high) in x.as_chunks::<8>().0.iter().zip(low.as_chunks::<8>().0).zip(high.as_chunks::<8>().0) {
                            let (low, high) = (<[F4; 2]>::load(low), <[F4; 2]>::load(high));
                            sum = high.sub(low).fused(t, low).fused(<[F4; 2]>::load(x), sum);
                        }
                        frame[v] = sum.sum();
                        now.step();
                    }
                }
            }
            past.copy_from_slice(reader.take(0));
            at[v] = reader.at(at[v]);
            walk[v] = now;
        }
    }

    fn plain(self) {
        self.0.process_loops_plain(self.1, self.2, self.3);
    }
}
