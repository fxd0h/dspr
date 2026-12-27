// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 fxd0h <weimaraner@gmail.com>

use crate::design::limited;
use crate::lanes::{fused, run, transpose, Lanes, Voices, Width, Work, F4};
use crate::math::{cos, exp10};
use crate::ramp::Ramp;
use crate::Effect;
use core::cell::Cell;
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
    /// A ring for each voice, or from four voices on one for every four, with frames of four. In it all delays lie one after another, and it moves by one frame for
    /// each sample.
    rings: Vec<f32>,
    /// Frames of a ring, a power of two.
    length: usize,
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
        let length = end.next_power_of_two();
        let mut new = Reverb { rings: vec![0.0; N * length], length, at: 0, places, rate, low: [[0.0; N]; LINES], set: Ramp::new([0.0; SETTINGS]) };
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
    const FIRST: [[usize; 4]; 3] = [[0, 1, 2, 3], [0, 1, 4, 5], [0, 2, 4, 6]];
    for (apart, first) in [4, 2, 1].into_iter().zip(FIRST) {
        for k in first {
            (s[k], s[k + apart]) = (s[k].add(s[k + apart]), s[k].sub(s[k + apart]));
        }
    }
    s
}

/// What a ring holds side by side: four voices, or four samples of one voice, or one sample.
type Place<const W: usize> = [Cell<f32>; W];

#[inline(always)]
fn get<L: Lanes, const W: usize>(place: &Place<W>) -> L {
    let mut values = [0.0; W];
    for k in 0..W {
        values[k] = place[k].get();
    }
    L::load(&values)
}

#[inline(always)]
fn put<L: Lanes, const W: usize>(value: L, place: &Place<W>) {
    let mut values = [0.0; W];
    value.store(&mut values);
    for k in 0..W {
        place[k].set(values[k]);
    }
}

/// A piece of the ring for each delay where it writes, and one where it reads, all `count` places long. They may lie over each other, hence the cells.
struct Tape<'a, const W: usize> {
    new: [&'a [Place<W>]; DELAYS],
    old: [&'a [Place<W>]; DELAYS],
    count: usize,
}

impl<'a, const W: usize> Tape<'a, W> {
    /// `wide` is the number of voices in the ring, and `starts` holds samples.
    #[inline(always)]
    fn new(ring: &'a [Cell<f32>], wide: usize, starts: &[[usize; 2]; DELAYS], skip: usize, count: usize) -> Self {
        let mut tape = Tape { new: [&[]; DELAYS], old: [&[]; DELAYS], count };
        for k in 0..DELAYS {
            tape.new[k] = &ring[wide * (starts[k][0] + skip)..][..W * count].as_chunks::<W>().0[..count];
            tape.old[k] = &ring[wide * (starts[k][1] + skip)..][..W * count].as_chunks::<W>().0[..count];
        }
        tape
    }

    /// From what goes in to the sound behind the four all-passes.
    #[inline(always)]
    fn spread<L: Lanes>(&self, n: usize, x: L, gains: [L; 2]) -> L {
        put(x, &self.new[0][n]);
        let mut z: L = get(&self.old[0][n]);
        for k in 0..4 {
            let gain = gains[k / 2];
            let old: L = get(&self.old[1 + k][n]);
            let new = gain.fused(old, z);
            put(new, &self.new[1 + k][n]);
            z = L::splat(-1.0).mul(gain).fused(new, old);
        }
        z
    }

    /// What comes out, and what goes back into the lines: `s` holds the eight damped sounds.
    #[inline(always)]
    fn feed<L: Lanes>(&self, n: usize, s: [L; LINES], z: L, values: &[L; SETTINGS]) -> L {
        let mut y = values[2 * LINES].mul(s[0]);
        for k in 1..LINES {
            y = values[2 * LINES + k].fused(s[k], y);
        }
        let h = mix(s);
        #[allow(clippy::needless_range_loop)] // one index into several arrays, as in the formula
        for k in 0..LINES {
            put(L::splat(ROOT_EIGHTH).fused(h[k], z), &self.new[5 + k][n]);
        }
        y
    }

    /// Sample after sample, `W` voices at once.
    #[inline(always)]
    fn play<L: Lanes, const N: usize, const MOVING: bool>(
        &self,
        s: &mut [L; LINES],
        values: &mut [L; SETTINGS],
        steps: &[L; SETTINGS],
        block: &mut [[f32; N]],
        first: usize,
    ) {
        for (n, frame) in block[..self.count].iter_mut().enumerate() {
            if MOVING {
                for k in 0..SETTINGS {
                    values[k] = values[k].add(steps[k]);
                }
            }
            let frame = &mut frame[first..][..W];
            let z = self.spread(n, L::load(frame), [values[3 * LINES], values[3 * LINES + 1]]);
            for k in 0..LINES {
                s[k] = values[LINES + k].fused(s[k], values[k].mul(get(&self.old[5 + k][n])));
            }
            self.feed(n, *s, z, values).store(frame);
        }
    }
}

impl Tape<'_, 4> {
    /// Four samples of one voice at once. Only the damping goes from one sample to the next, so it runs over the eight lines side by side.
    #[inline(always)]
    fn play_fours<const N: usize>(&self, state: &mut [f32; LINES], each: &[f32; SETTINGS], block: &mut [[f32; N]], voice: usize) {
        let mut values = [F4::splat(0.0); SETTINGS];
        for k in 0..SETTINGS {
            values[k] = F4::splat(each[k]);
        }
        let kept = [F4::load(&each[LINES..]), F4::load(&each[LINES + 4..])];
        let mut low = [F4::load(&state[..4]), F4::load(&state[4..])];
        for (n, four) in block.as_chunks_mut::<4>().0[..self.count].iter_mut().enumerate() {
            let mut x = [0.0; 4];
            for k in 0..4 {
                x[k] = four[k][voice];
            }
            let z = self.spread(n, F4::load(&x), [values[3 * LINES], values[3 * LINES + 1]]);
            let mut s = [F4::splat(0.0); LINES];
            for half in 0..2 {
                let mut rows = [F4::splat(0.0); 4];
                for (k, row) in rows.iter_mut().enumerate() {
                    let line = 4 * half + k;
                    *row = values[line].mul(get(&self.old[5 + line][n]));
                }
                let mut columns = transpose(rows);
                for column in &mut columns {
                    low[half] = kept[half].fused(low[half], *column);
                    *column = low[half];
                }
                let rows = transpose(columns);
                for k in 0..4 {
                    s[4 * half + k] = rows[k];
                }
            }
            let mut y = [0.0; 4];
            self.feed(n, s, z, &values).store(&mut y);
            for k in 0..4 {
                four[k][voice] = y[k];
            }
        }
        low[0].store(&mut state[..4]);
        low[1].store(&mut state[4..]);
    }
}

impl<const N: usize> Run<'_, N>
where
    Voices: Width<N>,
{
    /// `count` samples from `from` on for the `W` voices that share a ring.
    #[inline(always)]
    fn voices<L: Lanes, const W: usize>(&mut self, first: usize, from: usize, count: usize, moving: bool) {
        let Run(Reverb { rings, length, at, places, low, set, .. }, block) = self;
        let (length, last) = (*length, *length - 1);
        let ring = Cell::from_mut(&mut rings[first * length..][..W * length]).as_slice_of_cells();
        let (mut s, mut values, mut steps) = ([L::splat(0.0); LINES], [L::splat(0.0); SETTINGS], [L::splat(0.0); SETTINGS]);
        for k in 0..LINES {
            s[k] = L::load(&low[k][first..]);
        }
        for k in 0..SETTINGS {
            values[k] = L::load(&set.now[k][first..]);
            steps[k] = L::load(&set.step[k][first..]);
        }
        let block = &mut block[from..][..count];
        // Four samples at once, if no delay behind the first is shorter.
        let fours = W == 1 && !moving && places[1..].iter().all(|[from, end]| end - from >= 4);
        let mut done = 0;
        while done < count {
            // As far as no delay comes to the end of the ring.
            let mut now = count - done;
            let mut starts = [[0; 2]; DELAYS];
            for k in 0..DELAYS {
                for side in 0..2 {
                    starts[k][side] = (*at + from + done).wrapping_sub(places[k][side]) & last;
                    now = now.min(length - starts[k][side]);
                }
            }
            let block = &mut block[done..][..now];
            let mut skip = 0;
            if fours {
                let (mut state, mut each) = ([0.0; LINES], [0.0; SETTINGS]);
                (0..LINES).for_each(|k| s[k].store(&mut state[k..]));
                (0..SETTINGS).for_each(|k| values[k].store(&mut each[k..]));
                Tape::<4>::new(ring, 1, &starts, 0, now / 4).play_fours(&mut state, &each, block, first);
                (0..LINES).for_each(|k| s[k] = L::load(&state[k..]));
                skip = now / 4 * 4;
            }
            let tape = Tape::<W>::new(ring, W, &starts, skip, now - skip);
            if moving {
                tape.play::<L, N, true>(&mut s, &mut values, &steps, &mut block[skip..], first);
            } else {
                tape.play::<L, N, false>(&mut s, &mut values, &steps, &mut block[skip..], first);
            }
            done += now;
        }
        for k in 0..LINES {
            s[k].store(&mut low[k][first..]);
        }
        if moving {
            #[allow(clippy::needless_range_loop)] // one index into several arrays, as in the formula
            for k in 0..SETTINGS {
                values[k].store(&mut set.now[k][first..]);
            }
        }
    }
}

impl<const N: usize> Work for Run<'_, N>
where
    Voices: Width<N>,
{
    #[inline(always)]
    fn fast(mut self) {
        let mut from = 0;
        while from < self.1.len() {
            let left = self.1.len() - from;
            let (count, moving) = self.0.set.stretch(left);
            if N < 4 {
                for v in 0..N {
                    self.voices::<f32, 1>(v, from, count, moving);
                }
            } else {
                // No `for_each` here and above: on x86-64 its closure would not have the instructions that `run` has asked for.
                for v in (0..N).step_by(4) {
                    self.voices::<F4, 4>(v, from, count, moving);
                }
            }
            from += count;
        }
        self.0.at = (self.0.at + from) & (self.0.length - 1);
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
        let last = self.length - 1;
        let wide = if N < 4 { 1 } else { 4 };
        for v in 0..N {
            let ring = &mut self.rings[v / wide * wide * self.length..][..wide * self.length];
            let index = |at: usize| wide * at + v % wide;
            for (n, frame) in block.iter_mut().enumerate() {
                let now = self.at + n;
                let place = |[begin, end]: [usize; 2]| (now.wrapping_sub(begin) & last, now.wrapping_sub(end) & last);
                let set = self.set.next(v);
                let (new, old) = place(self.places[0]);
                ring[index(new)] = frame[v];
                let mut z = ring[index(old)];
                for k in 0..4 {
                    let gain = set[3 * LINES + k / 2];
                    let (new, old) = place(self.places[1 + k]);
                    let old = ring[index(old)];
                    let kept = fused(gain, old, z);
                    ring[index(new)] = kept;
                    z = fused(-gain, kept, old);
                }
                let mut s = [0.0; LINES];
                for k in 0..LINES {
                    let (_, old) = place(self.places[5 + k]);
                    s[k] = fused(set[LINES + k], self.low[k][v], set[k] * ring[index(old)]);
                    self.low[k][v] = s[k];
                }
                let mut y = set[2 * LINES] * s[0];
                for k in 1..LINES {
                    y = fused(set[2 * LINES + k], s[k], y);
                }
                frame[v] = y;
                for (k, h) in mix(s).into_iter().enumerate() {
                    let (new, _) = place(self.places[5 + k]);
                    ring[index(new)] = fused(ROOT_EIGHTH, h, z);
                }
            }
        }
        self.at = (self.at + block.len()) & last;
    }

    /// Also ends all moves at their targets.
    fn reset(&mut self) {
        self.rings.fill(0.0);
        self.low = [[0.0; N]; LINES];
        self.at = 0;
        self.set.finish();
    }
}

impl<const N: usize> Reverb<N> {
    /// Makes one voice as new and leaves the others as they are, bit for bit: for a voice that gets another sound.
    /// Its settings stay, and a move of them ends at its target. No memory is asked for, so it may be called from the thread of the sound.
    /// Its tail ends at once, which is heard if it was still loud.
    ///
    /// # Panics
    /// If there is no such voice.
    pub fn reset_voice(&mut self, voice: usize) {
        assert!(voice < N, "there is no such voice");
        // Four voices share a ring, sample by sample; with fewer each has its own.
        let wide = if N < 4 { 1 } else { 4 };
        let ring = &mut self.rings[voice / wide * wide * self.length..][..wide * self.length];
        ring.iter_mut().skip(voice % wide).step_by(wide).for_each(|sample| *sample = 0.0);
        self.low.iter_mut().for_each(|low| low[voice] = 0.0);
        self.set.finish_voice(voice);
    }
}
