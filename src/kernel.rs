// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 fxd0h <weimaraner@gmail.com>

//! The table for reading a sound between its samples: a sine cardinal under a Kaiser window, as rows of weights for places from one sample to the next.

use crate::lanes::{Lanes, F4};
use crate::math::{bessel, sin};
use core::f64::consts::PI;

/// Eight weights, so placed that no cache line cuts them.
#[derive(Clone, Copy, Debug)]
#[repr(C, align(32))]
pub struct Weights(pub [f32; 8]);

/// `(1 << steps) + 1` rows of `taps` weights, a multiple of 8. Weight k of row r belongs to the sample `k - (taps / 2 - 1)` when the place is `r / 2^steps`.
#[derive(Clone, Debug)]
pub struct Kernel {
    /// Eights in a row.
    eights: usize,
    steps: u32,
    rows: Vec<Weights>,
}

impl Kernel {
    /// `half` is the frequency where half of the level is left, as a part of half the sample rate, and `beta` the shape of the window.
    pub fn new(taps: usize, steps: u32, half: f64, beta: f64) -> Self {
        let count = (1 << steps) + 1;
        let mut rows = Vec::with_capacity(taps / 8 * count);
        let mut row = vec![0.0; taps];
        for r in 0..count {
            fill(&mut row, r as f64 / f64::from(1u32 << steps), half, beta);
            rows.extend(row.as_chunks::<8>().0.iter().map(|eight| Weights(eight.map(|w| w as f32))));
        }
        Kernel { eights: taps / 8, steps, rows }
    }

    /// The two rows around a place in 1 / 2^32 of a sample, one after the other, and how far it is from the first to the second.
    #[inline(always)]
    pub fn at(&self, place: u32) -> (&[Weights], f32) {
        let row = (place >> (32 - self.steps)) as usize;
        (&self.rows[row * self.eights..][..2 * self.eights], crate::resampler::part(place << self.steps))
    }
}

/// One row, as long as its window.
fn fill(row: &mut [f64], place: f64, half: f64, beta: f64) {
    let taps = row.len();
    for (k, w) in row.iter_mut().enumerate() {
        let x = k as f64 - (taps / 2 - 1) as f64 - place;
        let edge = 2.0 * x / taps as f64;
        *w = cardinal(half * x) * bessel(beta * (1.0 - edge * edge).max(0.0).sqrt());
    }
    // A steady sound must come out at its level from every row.
    let sum: f64 = row.iter().sum();
    row.iter_mut().for_each(|w| *w /= sum);
}

/// Parts of an octave of speed, as a power of two.
const PARTS: u32 = 4;
/// One sample, in the steps of a speed.
pub const ONE: u64 = 1 << 32;

/// Speeds above `above` and up to `to`, in 1 / 2^32 of a sample: the filter lies between those made for these two.
#[derive(Clone, Copy, Debug)]
pub struct Span {
    pub above: u64,
    pub to: u64,
    /// Weights in a row, a multiple of 8.
    pub taps: usize,
    steps: u32,
    /// Where the rows for the slower and for the faster end begin, and how long a row of the latter is.
    slow: usize,
    fast: usize,
    fast_taps: usize,
}

/// The filters for speeds above 1: each octave in 16 equal parts, with a table at each end of a part. A slower filter needs fewer places between two samples,
/// so the tables of each octave have half the rows of those before.
#[derive(Debug)]
pub struct Family {
    /// Speeds up to 1.
    pub first: Kernel,
    pub first_taps: usize,
    spans: Vec<Span>,
    /// Begins with some empty ones, so that the rows lie well in the cache.
    rows: Vec<f32>,
}

impl Family {
    /// As [`Kernel::new`], for speeds to `highest`.
    pub fn new(taps: usize, steps: u32, half: f64, beta: f64, highest: f64) -> Self {
        let length = |speed: f64| (taps as f64 * speed / 8.0).ceil() as usize * 8;
        let parts = 1usize << PARTS;
        let mut spans = Vec::new();
        let mut tables = Vec::new();
        let mut size = 0;
        for octave in 0..3 {
            let speed = |part: usize| f64::from(1u32 << octave) * (1.0 + part as f64 / parts as f64);
            let count = (0..parts).take_while(|part| speed(*part) < highest).count();
            if count == 0 {
                break;
            }
            let steps = steps - octave;
            // A table is as wide as the span above it wants, with nothing at both ends.
            let wide = |part: usize| length(speed((part + 1).min(count)));
            for part in 0..=count {
                tables.push((size, speed(part), wide(part), steps));
                let next = size + wide(part) * ((1 << steps) + 1);
                if part < count {
                    let at = |part: usize| (speed(part) * ONE as f64) as u64;
                    spans.push(Span { above: at(part), to: at(part + 1), taps: wide(part), steps, slow: size, fast: next, fast_taps: wide(part + 1) });
                }
                size = next;
            }
        }
        let mut rows = vec![0.0f32; size + 16];
        let skip = rows.as_ptr().align_offset(64).min(16);
        for span in &mut spans {
            span.slow += skip;
            span.fast += skip;
        }
        for (from, speed, wide, steps) in tables {
            let mut row = vec![0.0; length(speed)];
            for (r, to) in rows[skip + from..].chunks_exact_mut(wide).take((1 << steps) + 1).enumerate() {
                fill(&mut row, r as f64 / f64::from(1u32 << steps), half / speed, beta);
                let edge = (wide - row.len()) / 2;
                to[edge..][..row.len()].iter_mut().zip(&row).for_each(|(to, w)| *to = *w as f32);
            }
        }
        Family { first: Kernel::new(taps, steps, half, beta), first_taps: taps, spans, rows }
    }

    pub fn spans(&self) -> &[Span] {
        &self.spans
    }

    /// Room for the tables between those of a span, one for each voice.
    pub fn blends(&self, voices: usize) -> Vec<Blend> {
        let most = self.spans.iter().map(|span| span.taps / 8 * ((1 << span.steps) + 1)).max().unwrap_or(0);
        let one = |_| Blend {
            kernel: Kernel { eights: 0, steps: 0, rows: vec![Weights([0.0; 8]); most] },
            made: [0; 9],
            missing: 0,
            next: 0,
            above: u64::MAX,
            part: 0.0,
        };
        (0..voices).map(one).collect()
    }

    /// Weights in the longest row.
    pub fn taps(&self) -> usize {
        self.spans.last().map_or(self.first_taps, |span| span.taps)
    }

    /// The filters around a speed; none up to 1. Above the highest speed it is the last pair.
    #[inline(always)]
    pub fn span(&self, speed: u64) -> Option<&Span> {
        let below = speed.max(1) - 1;
        if below < ONE {
            return None;
        }
        let octave = 31 - below.leading_zeros();
        let part = (below >> (32 + octave - PARTS)) as usize - (1 << PARTS);
        self.spans.get(((octave as usize) << PARTS) + part).or(self.spans.last())
    }

    /// How many outputs of a move stay in the span of the first one, whose speed is `speed`; at least 1.
    #[inline(always)]
    pub fn stay(&self, span: Option<&Span>, speed: u64, add: i64) -> usize {
        let (above, to) = match span {
            None => (0, if self.spans.is_empty() { u64::MAX } else { ONE }),
            Some(span) => (span.above, if self.spans.last().is_some_and(|last| last.to == span.to) { u64::MAX } else { span.to }),
        };
        stay(above, to, speed, add)
    }

    /// The two tables of a span.
    #[inline(always)]
    pub fn tables<'a>(&'a self, span: &'a Span) -> Tables<'a> {
        let edge = (span.fast_taps - span.taps) / 2;
        let rows = |from: usize, taps: usize| self.rows[from..][..((1 << span.steps) + 1) * taps - (taps - span.taps) / 2].as_chunks::<8>().0;
        Tables { span, eights: span.taps / 8, fast_eights: span.fast_taps / 8, slow: rows(span.slow, span.taps), fast: rows(span.fast + edge, span.fast_taps) }
    }
}

/// Rows that a [`Blend`] makes at each go though nobody has asked for them.
const MORE: usize = 8;

/// The table between the two of a span, for a voice whose speed stands still. Its rows are made when they are first needed, with room asked for before.
#[derive(Clone, Debug)]
pub struct Blend {
    kernel: Kernel,
    /// Which rows are made, and how many are not.
    made: [u64; 9],
    missing: usize,
    /// All rows before this one are made.
    next: usize,
    /// What it is for: the span and the part of the way through it.
    above: u64,
    part: f32,
}

impl Blend {
    /// Whether the voice had this speed the last time too. If not, it is taken note of: a speed that changes all the time shall make no rows.
    #[inline(always)]
    pub fn again(&mut self, span: &Span, part: f32) -> bool {
        let again = (self.above, self.part) == (span.above, part);
        if !again {
            (self.above, self.part, self.made, self.missing, self.next) = (span.above, part, [0; 9], (1 << span.steps) + 1, 0);
            (self.kernel.eights, self.kernel.steps) = (span.taps / 8, span.steps);
        }
        again
    }

    /// The table, with the rows for these places.
    #[inline(always)]
    pub fn with(&mut self, tables: &Tables, places: impl Iterator<Item = u32>) -> &Kernel {
        if self.missing > 0 {
            for place in places {
                let row = (place >> (32 - self.kernel.steps)) as usize;
                self.make(tables, row);
                self.make(tables, row + 1);
            }
            // Some speeds never need some of the rows. A few more each time, and soon nobody has to look which are there.
            for _ in 0..MORE.min(self.missing) {
                while self.made[self.next / 64] >> (self.next % 64) & 1 == 1 {
                    self.next += 1;
                }
                self.make(tables, self.next);
            }
        }
        &self.kernel
    }

    #[inline(always)]
    fn make(&mut self, tables: &Tables, row: usize) {
        let (word, bit) = (row / 64, 1 << (row % 64));
        if self.made[word] & bit == 0 {
            self.made[word] |= bit;
            self.missing -= 1;
            let eights = tables.eights;
            let (slow, fast) = (&tables.slow[row * eights..][..eights], &tables.fast[row * tables.fast_eights..][..eights]);
            let part = <[F4; 2]>::splat(self.part);
            for ((to, a), b) in self.kernel.rows[row * eights..][..eights].iter_mut().zip(slow).zip(fast) {
                let a = <[F4; 2]>::load(a);
                <[F4; 2]>::load(b).sub(a).fused(part, a).store(&mut to.0);
            }
        }
    }
}

/// The two tables of one span, for the slower and for the faster end.
pub struct Tables<'a> {
    pub span: &'a Span,
    pub eights: usize,
    fast_eights: usize,
    slow: &'a [[f32; 8]],
    /// Begins at the first weight that the span needs.
    fast: &'a [[f32; 8]],
}

impl<'a> Tables<'a> {
    /// For a place in 1 / 2^32 of a sample the rows around it, first for the slower end of the span and then for the faster one, and how far it is from the first row to
    /// the second.
    #[inline(always)]
    pub fn at(&self, place: u32) -> ([&'a [[f32; 8]]; 4], f32) {
        let row = (place >> (32 - self.span.steps)) as usize;
        let (a, a1) = self.slow[row * self.eights..][..2 * self.eights].split_at(self.eights);
        let fast = &self.fast[row * self.fast_eights..][..self.fast_eights + self.eights];
        ([a, a1, &fast[..self.eights], &fast[self.fast_eights..]], crate::resampler::part(place << self.span.steps))
    }
}

impl Span {
    /// How far a speed is from the slower end to the faster one, in 24 bits.
    #[inline(always)]
    pub fn part(&self, speed: u64) -> f32 {
        // The length of a span is a power of two.
        let shift = 32 - (self.to - self.above).trailing_zeros();
        crate::resampler::part((((speed.min(self.to) - self.above).max(1) - 1) << shift) as u32)
    }
}

/// How many outputs of a move have speeds above `above` and up to `to`, if the first one has `speed`; at least 1.
#[inline(always)]
pub fn stay(above: u64, to: u64, speed: u64, add: i64) -> usize {
    let room = if add > 0 { to - speed } else { speed.saturating_sub(above + 1) };
    room.checked_div(add.unsigned_abs()).unwrap_or(u64::MAX).min(1 << 30) as usize + 1
}

/// The weights of a half-band filter at the places 1, 3, 5 ... 127 to each side. That in the middle is 0.5, those at even places are 0.
pub fn half_band() -> [f64; 64] {
    let weight = |k: usize| {
        let x = (2 * k + 1) as f64;
        0.5 * cardinal(0.5 * x) * bessel(11.0 * (1.0 - (x / 128.0).powi(2)).sqrt())
    };
    let weights: [f64; 64] = core::array::from_fn(weight);
    // A steady sound keeps its level.
    let sum: f64 = 2.0 * weights.iter().sum::<f64>();
    weights.map(|w| 0.5 * w / sum)
}

/// The kernel for one place, not as a table: `reach` samples to each side, and `half` as in [`Kernel::new`].
pub fn windowed(x: f64, reach: f64, half: f64) -> f64 {
    let edge = x / reach;
    if edge * edge < 1.0 {
        cardinal(half * x) * bessel(4.0 * (1.0 - edge * edge).sqrt()) / bessel(4.0)
    } else {
        0.0
    }
}

/// sin(pi x) / (pi x).
fn cardinal(x: f64) -> f64 {
    let x = x.abs();
    let part = x % 2.0;
    let sine = if part > 1.0 { -sin(PI * (part - 1.0)) } else { sin(PI * part) };
    if x == 0.0 {
        1.0
    } else {
        sine / (PI * x)
    }
}
