// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 fxd0h <weimaraner@gmail.com>

use crate::design::limited;
use crate::kernel::{half_band, stay, Blend, Family, Kernel, Span, ONE};
use crate::lanes::{apart, fused, run, Lanes, Voices, Width, Work};
use crate::resampler::{filtered, follow, one_table, put, spanned, steady, steps, Stride, Walk, PART, SIDE};
use crate::Quality;
use std::sync::Arc;

/// Samples before the first one of a copy and behind its last one: more than the half-band filter and the longest window reach.
const GUARD: usize = 128;
/// So many samples behind the start of a loop, or behind the end of a sound, no copy knows anything of what was before: the half-band filters reach back 127 (1 + 2 + 4) samples and the
/// longest window 64 of the last copy, together 1,401.
const CALM: usize = 1408;
/// A loop shorter than this is kept 8 times over, so that a voice need not go around at every other output.
const SHORT: usize = 128;

/// A sound in memory for a [`Player`], with copies of a half, a quarter and an eighth of its samples, so that a fast voice reads no more samples than a slow one.
///
/// Sample m of copy l lies at the place `2^l m` of the sound, so no copy is late against another. Each is made from the one before it through a half-band filter of 255 weights, which keeps
/// 94 % of the band and takes 108 dB off what would fold back below that.
///
/// Memory, in samples: with e samples before the end of the loop, or in a sound without one, and L in the loop, copy l has about `(e + L + 1408) / 2^l`. A loop shorter than 128 samples
/// is kept 8 times over. [`samples`](Recording::samples) tells the sum.
///
/// The place of a voice goes around in samples of the sound, whatever L is. If `2^l` does not divide L, the samples of copy l lie elsewhere in the loop after each time around.
/// The voice reads between them in any case, so this moves nothing; it only changes the small error of reading between samples.
#[derive(Clone, Debug)]
pub struct Recording {
    copies: Vec<Vec<f32>>,
    /// From here on the sound repeats itself, or behind here it is silent.
    calm: u64,
    /// Samples after which it repeats itself; 0 without a loop.
    around: u64,
    /// The loop in the sound: its end and its length.
    end: u64,
    length: u64,
}

impl Recording {
    /// A sound and its loop, as in [`Looped`](crate::Looped), for speeds to `highest`, within 1 to 8: up to 1.9 there is one copy, up to 3.8 two, up to 7.7 three and then four. A faster voice folds high
    /// tones back. This allocates and computes: about 64 products for each sample.
    ///
    /// # Panics
    /// If the sound has 2^28 samples or more.
    pub fn new(sound: &[f32], start: usize, end: usize, highest: f64) -> Self {
        assert!(sound.len() < 1 << 28, "a recording of {} samples is too long", sound.len());
        let end = end.min(sound.len());
        let length = end.saturating_sub(start);
        let highest = limited(highest, 1.0, 8.0);
        let top = (0..3).find(|top| f64::from(1u32 << top) * 1.9375 >= highest).unwrap_or(3);
        let calm = ((if length > 0 { start } else { sound.len() }) + CALM).next_multiple_of(8);
        let around = if length < SHORT { 8 * length } else { length };
        let count = |level: u32| ((calm + around) >> level) + 2 * GUARD;
        // The half-band filters look ahead, so while they are made the copies are longer by what the next ones need.
        let more = |level: u32| if length > 0 { (GUARD + 127) * ((1 << (top - level)) - 1) } else { 0 };
        let first = (0..count(0) + more(0)).map(|n| match n.checked_sub(GUARD) {
            Some(n) if length > 0 && n >= end => sound[start + (n - start) % length],
            Some(n) => sound.get(n).copied().unwrap_or(0.0),
            None => 0.0,
        });
        let mut copies: Vec<Vec<f32>> = vec![first.collect()];
        let weights = half_band();
        for level in 1..=top {
            let from = &copies[level as usize - 1];
            let at = |m: i64| usize::try_from(m + GUARD as i64).ok().and_then(|m| from.get(m)).map_or(0.0, |x| f64::from(*x));
            let one = |n: usize| {
                let m = 2 * (n as i64 - GUARD as i64);
                let sides = weights.iter().enumerate().map(|(k, w)| (2 * k as i64 + 1, w));
                sides.fold(0.5 * at(m), |sum, (k, w)| sum + w * (at(m - k) + at(m + k))) as f32
            };
            let next = (0..count(level) + more(level)).map(one).collect();
            copies.push(next);
        }
        for (level, copy) in (0..).zip(&mut copies) {
            copy.truncate(count(level));
            copy.shrink_to_fit();
        }
        Recording { copies, calm: calm as u64, around: around as u64, end: end as u64, length: length as u64 }
    }

    /// Samples in all copies together.
    pub fn samples(&self) -> usize {
        self.copies.iter().map(Vec::len).sum()
    }

    /// Which sample of the sound a [`place`](Player::place) is, with its part: behind the end of a loop that is one in the loop.
    pub fn sample_at(&self, place: u64) -> f64 {
        let (end, length) = (self.end << 32, self.length << 32);
        let place = if length > 0 && place >= end { end - length + (place - end) % length } else { place };
        place as f64 / ONE as f64
    }

    /// Whether nothing comes from this place on.
    #[inline(always)]
    fn silent(&self, place: u64) -> bool {
        self.around == 0 && place >= self.calm << 32
    }

    /// The place after a step: once around, or no farther than the silence.
    #[inline(always)]
    fn within(&self, place: u64) -> u64 {
        let (calm, around) = (self.calm << 32, self.around << 32);
        if place < calm + around {
            place
        } else if around > 0 {
            calm + (place - calm) % around
        } else {
            calm
        }
    }

    /// The samples from the first one of the window for a place in the copy on.
    #[inline(always)]
    fn window(&self, place: u64, level: usize, taps: usize) -> &[f32] {
        &self.copies[level][(place >> (32 + level)) as usize + GUARD + 1 - taps / 2..]
    }
}

/// The filters for speeds from 1 to 2.
#[derive(Debug)]
struct Octave {
    family: Family,
    /// The last sixteenth lies between this filter and the first one in the next copy.
    last: Kernel,
    taps: usize,
}

/// What filters a voice, and in which copy.
#[derive(Clone, Copy)]
enum Stage<'a> {
    First,
    Between(&'a Span),
    /// Between two copies.
    Change,
}

/// Plays recordings, each voice at a speed of its own that may change at every sample. What comes out is that of [`Resampler::following`](crate::Resampler::following), up to the speed 1 bit for bit, but a fast voice
/// takes hardly more time than a slow one: at most twice the samples for each output, at any speed.
///
/// ```
/// use dspr::{Player, Quality, Recording};
///
/// // A loop of 4,800 samples, for speeds to 4.7.
/// let tone: Vec<f32> = (0..4800).map(|n| (n as f32 * std::f32::consts::TAU / 480.0).sin()).collect();
/// let recording = Recording::new(&tone, 0, 4800, 4.7);
/// let mut player = Player::<2>::new(Quality::Good, 1.0);
/// player.move_to(1, 4.7, 24000);
/// let mut block = [[0.0f32; 2]; 256];
/// player.process(&[&recording, &recording], &mut block);
/// assert!((block[120][0] - 1.0).abs() < 1e-3);
/// ```
///
/// With `2^l` the highest power of two below the speed, or 1, a voice reads copy l at the speed `r = speed / 2^l` with the formulas of [`Resampler::following`](crate::Resampler::following). From
/// `r` = 1 15/16 to 2 it does so with the filter for 1 15/16, reads copy l + 1 with that for the speed 1 too, and goes from the first to the second: `y = fused(second - first, u, first)`. So nothing jumps where the copy changes.
#[derive(Clone, Debug)]
pub struct Player<const N: usize> {
    octave: Arc<Octave>,
    walk: [Walk; N],
    /// For each voice.
    blends: Vec<Blend>,
}

impl Octave {
    /// The copy, the filter, and the speeds for which that holds: above the first and up to the second number.
    #[inline(always)]
    fn stage(&self, speed: u64, top: u32) -> (u32, Stage<'_>, u64, u64) {
        let below = speed.max(1) - 1;
        if below < ONE {
            return (0, Stage::First, 0, ONE);
        }
        let level = (31 - below.leading_zeros()).min(top);
        match self.family.spans().get(((below >> level).min(2 * ONE - 1) - ONE) as usize >> 28) {
            Some(span) if (below >> level) < 2 * ONE => {
                let to = if level == top && span.to == CHANGE { u64::MAX } else { span.to << level };
                (level, Stage::Between(span), span.above << level, to)
            }
            // Too fast for the last copy: its last filter.
            _ if level == top => (level, Stage::Between(&self.family.spans()[14]), CHANGE << level, u64::MAX),
            _ => (level, Stage::Change, CHANGE << level, (2 * ONE) << level),
        }
    }
}

/// The speed 1 15/16.
const CHANGE: u64 = ONE / 16 * 31;

/// How far a speed is on the way from one copy to the next.
#[inline(always)]
fn change(speed: u64, level: u32) -> f32 {
    crate::resampler::part(((((speed - 1) >> level) - CHANGE) << 4) as u32)
}

impl<const N: usize> Player<N>
where
    Voices: Width<N>,
{
    /// All voices at the start of their recordings and at the same speed. The tables take 0.07 MB for `Quick`, 0.4 MB for `Good` and 3.7 MB for `Fine`, and each voice 4 KB, 25 KB or 0.26 MB for one of its own while its speed stands still. `Linear` and `Cubic` count as `Quick`. This allocates and computes the tables; a clone, and what
    /// [`sharing`](Player::sharing) gives, have the same ones.
    pub fn new(quality: Quality, speed: f64) -> Self {
        let (taps, places, half, beta) = quality.filter().or(Quality::Quick.filter()).unwrap_or((8, 6, 0.9, 4.0));
        let family = Family::new(taps, places, half, beta, 1.9375);
        let long = (taps as f64 * 1.9375 / 8.0).ceil() as usize * 8;
        let last = Kernel::new(long, places, half / 1.9375, beta);
        Self::of(Arc::new(Octave { family, last, taps: long }), speed)
    }

    /// A new player, for any number of voices, with the tables of this one: nothing is computed again.
    pub fn sharing<const M: usize>(&self, speed: f64) -> Player<M>
    where
        Voices: Width<M>,
    {
        Player::<M>::of(self.octave.clone(), speed)
    }

    fn of(octave: Arc<Octave>, speed: f64) -> Self {
        let speed = steps(speed);
        let blends = octave.family.blends(N);
        Player { octave, blends, walk: [Walk { place: 0, speed, add: 0, target: speed, left: 0 }; N] }
    }

    /// Moves the speed of one voice, as [`Resampler::move_to`](crate::Resampler::move_to).
    ///
    /// # Panics
    /// If there is no such voice.
    pub fn move_to(&mut self, voice: usize, speed: f64, samples: u32) {
        self.walk[voice].move_to(speed, samples);
    }

    /// Lets one voice go on from this sample of its recording, 0 to begin again. That is a cut: it clicks where the sound is not silent.
    ///
    /// # Panics
    /// If there is no such voice.
    pub fn go_to(&mut self, voice: usize, sample: usize) {
        self.walk[voice].place = (sample.min(1 << 30) as u64) << 32;
    }

    /// Where a voice is in its recording: the place of its next output, in 1 / 2^32 of a sample. Give it to [`go_to_place`](Player::go_to_place) for another voice, here or in another
    /// player, and that one starts in step, to the last bit. In a loop the place may lie behind the end of the sound, by some times around;
    /// [`Recording::sample_at`] tells which sample that is.
    ///
    /// ```
    /// use dspr::{Player, Quality, Recording};
    ///
    /// let sound: Vec<f32> = (0..999).map(|n| (n as f32 * 0.05).sin()).collect();
    /// let recording = Recording::new(&sound, 0, 999, 2.0);
    /// let mut player = Player::<2>::new(Quality::Good, 1.3);
    /// let mut block = [[0.0f32; 2]; 256];
    /// player.process(&[&recording; 2], &mut block);
    /// // The second voice has played something else until now.
    /// player.go_to(1, 500);
    /// player.process(&[&recording; 2], &mut block);
    /// // Now it joins the first one.
    /// player.go_to_place(1, player.place(0));
    /// player.process(&[&recording; 2], &mut block);
    /// assert!(block.iter().all(|[first, second]| first == second));
    /// ```
    ///
    /// # Panics
    /// If there is no such voice.
    pub fn place(&self, voice: usize) -> u64 {
        self.walk[voice].place
    }

    /// As [`go_to`](Player::go_to), for a [`place`](Player::place) between two samples.
    ///
    /// # Panics
    /// If there is no such voice.
    pub fn go_to_place(&mut self, voice: usize, place: u64) {
        self.walk[voice].place = place.min(1 << 62);
    }

    /// How fast a voice is now. During a move that is the speed it has reached, so a voice that joins another one needs this too: `move_to(voice, player.speed(other), 0)`.
    ///
    /// # Panics
    /// If there is no such voice.
    pub fn speed(&self, voice: usize) -> f64 {
        self.walk[voice].speed as f64 / ONE as f64
    }

    /// Makes one voice as new and leaves the others as they are, bit for bit: for a voice that gets another recording. It begins at the start of that; for another place
    /// call [`go_to`](Player::go_to) after this. Its speed stays, and a move of it ends at its target. No memory is asked for, so it may be called from the thread of the
    /// sound. If the voice was loud this is heard as a click: fade it out first.
    ///
    /// # Panics
    /// If there is no such voice.
    pub fn reset_voice(&mut self, voice: usize) {
        let walk = &mut self.walk[voice];
        (walk.place, walk.speed, walk.left) = (0, walk.target, 0);
    }

    /// Whether nothing more comes from a recording without a loop.
    ///
    /// # Panics
    /// If there is no such voice.
    pub fn ended(&self, voice: usize, recording: &Recording) -> bool {
        recording.silent(self.walk[voice].place)
    }

    /// Fills the output. Each voice goes on in its recording by itself; with another recording it goes on at the same place in that one.
    pub fn process(&mut self, recordings: &[&Recording; N], output: &mut [[f32; N]]) {
        run(Run(self, recordings, output));
    }

    /// The same bits as [`process`](Player::process), from the formulas line by line.
    pub fn process_plain(&mut self, recordings: &[&Recording; N], output: &mut [[f32; N]]) {
        let octave = &*self.octave;
        for (v, (walk, recording)) in self.walk.iter_mut().zip(recordings).enumerate() {
            let top = recording.copies.len() as u32 - 1;
            walk.place = recording.within(walk.place);
            for frame in output.iter_mut() {
                walk.turn();
                if recording.silent(walk.place) {
                    frame[v] = 0.0;
                    continue;
                }
                let read = |level: u32, taps: usize| (&recording.window(walk.place, level as usize, taps)[..taps], (walk.place >> level) as u32);
                let (level, stage, ..) = octave.stage(walk.speed, top);
                let first = |level: u32| {
                    let (x, place) = read(level, octave.family.first_taps);
                    filtered(&octave.family.first, x, place)
                };
                frame[v] = match stage {
                    Stage::First => first(0),
                    Stage::Between(span) => {
                        let (x, place) = read(level, span.taps);
                        spanned(&octave.family, span, x, place, ((walk.speed - 1) >> level) + 1)
                    }
                    Stage::Change => {
                        let (x, place) = read(level, octave.taps);
                        let low = filtered(&octave.last, x, place);
                        fused(first(level + 1) - low, change(walk.speed, level), low)
                    }
                };
                walk.place = recording.within(walk.place + walk.speed);
            }
        }
    }
}

/// Some outputs of `V` voices at one pace, or of one: as many as one filter does. Tells how many.
#[inline(always)]
fn go<const V: usize>(octave: &Octave, recordings: &[&Recording; V], walk: &mut [Walk; V], blend: &mut Blend, out: &mut [f32]) -> usize {
    let mut now = out.len() / V;
    let lead = &mut walk[0];
    if lead.left == 1 {
        (lead.speed, lead.left) = (lead.target, 0);
    }
    let moving = lead.left > 0;
    let first = if moving { lead.speed.wrapping_add_signed(lead.add) } else { lead.speed };
    let (level, stage, above, to) = octave.stage(first, recordings[0].copies.len() as u32 - 1);
    let mut fastest = lead.speed;
    if moving {
        now = now.min(lead.left as usize - 1).min(stay(above, to, first, lead.add));
        fastest = fastest.max(lead.speed.wrapping_add_signed(lead.add * now as i64));
    }
    for v in 0..V {
        let room = ((recordings[v].calm + recordings[v].around) << 32) - walk[v].place - 1;
        if (now as u64 - 1).saturating_mul(fastest) > room {
            now = (room / fastest) as usize + 1;
        }
    }
    let lead = walk[0];
    let out = &mut out[..V * now];
    // The place within a sample of the copy is the same for all voices.
    let begin = |level: u32, taps: usize| {
        let mut windows = [&[][..]; V];
        for v in 0..V {
            windows[v] = recordings[v].window(walk[v].place, level as usize, taps);
        }
        (windows, Stride { place: lead.place & ((1 << (32 + level)) - 1), speed: lead.speed, add: lead.add, shift: level })
    };
    let (low_bits, mut end);
    match stage {
        Stage::Between(span) => {
            let (x, mut stride) = begin(level, span.taps);
            low_bits = stride.place;
            if moving {
                follow::<V, true>(&octave.family, span, x, &mut stride, out);
            } else {
                steady::<V>(&octave.family, span, blend, x, &mut stride, out);
            }
            end = stride;
        }
        Stage::First => {
            let (x, mut stride) = begin(level, octave.family.first_taps);
            low_bits = stride.place;
            one_table::<V>(&octave.family.first, octave.family.first_taps, x, &mut stride, moving, out);
            end = stride;
        }
        Stage::Change => {
            let mut second = [0.0f32; SIDE * PART];
            let second = &mut second[..out.len()];
            let (x, mut stride) = begin(level + 1, octave.family.first_taps);
            one_table::<V>(&octave.family.first, octave.family.first_taps, x, &mut stride, moving, second);
            let (x, mut stride) = begin(level, octave.taps);
            low_bits = stride.place;
            one_table::<V>(&octave.last, octave.taps, x, &mut stride, moving, out);
            end = stride;
            let mut speed = lead.speed;
            for (frame, second) in out.as_chunks_mut::<V>().0.iter_mut().zip(second.as_chunks::<V>().0) {
                speed = if moving { speed.wrapping_add_signed(lead.add) } else { speed };
                let u = change(speed, level);
                for (y, second) in frame.iter_mut().zip(second) {
                    *y = Lanes::fused(*second - *y, u, *y);
                }
            }
        }
    }
    end.place -= low_bits;
    for (walk, recording) in walk.iter_mut().zip(recordings) {
        walk.place = recording.within(walk.place + end.place);
        (walk.speed, walk.left) = (end.speed, if moving { lead.left - now as u32 } else { 0 });
    }
    now
}

macro_rules! goes {
    ($($name:ident $v:literal)*) => {$(
        apart! {
            fn $name(octave: &Octave, recordings: &[&Recording], walk: &mut [Walk], blend: &mut Blend, out: &mut [f32]) -> usize {
                go::<$v>(octave, &recordings.as_chunks().0[0], &mut walk.as_chunks_mut().0[0], blend, out)
            }
        }
    )*};
}
goes! { go_1 1 go_2 2 go_4 4 }

struct Run<'a, const N: usize>(&'a mut Player<N>, &'a [&'a Recording; N], &'a mut [[f32; N]]);

impl<const N: usize> Run<'_, N>
where
    Voices: Width<N>,
{
    #[inline(always)]
    fn voices<const V: usize>(&mut self, first: usize) {
        let Run(Player { octave, walk, blends }, recordings, output) = self;
        let blends = &mut blends[first..][..V];
        let recordings: [&Recording; V] = core::array::from_fn(|v| recordings[first + v]);
        let mut now: [Walk; V] = core::array::from_fn(|v| walk[first + v]);
        for v in 0..V {
            now[v].place = recordings[v].within(now[v].place);
        }
        let mut frames = [0.0f32; SIDE * PART];
        let mut out = [[0.0f32; PART]; SIDE];
        for part in output.chunks_mut(PART) {
            let mut done = 0;
            // As long as all have the same weights.
            while V > 1 && done < part.len() {
                let same = |walk: &Walk| Walk { place: walk.place & ((1 << 35) - 1), ..*walk };
                let one = same(&now[0]);
                if !(0..V).all(|v| same(&now[v]) == one && !recordings[v].silent(now[v].place) && recordings[v].copies.len() == recordings[0].copies.len()) {
                    break;
                }
                let (blend, out) = (&mut blends[0], &mut frames[V * done..V * part.len()]);
                done += match V {
                    2 => go_2(octave, &recordings, &mut now, blend, out),
                    _ => go_4(octave, &recordings, &mut now, blend, out),
                };
            }
            for (frame, from) in part[..done].iter_mut().zip(frames.as_chunks::<V>().0) {
                frame[first..][..V].copy_from_slice(from);
            }
            if done == part.len() {
                continue;
            }
            let rest = part.len() - done;
            for v in 0..V {
                let mut alone = 0;
                while alone < rest {
                    if recordings[v].silent(now[v].place) {
                        out[v][alone..rest].fill(0.0);
                        (alone..rest).for_each(|_| now[v].turn());
                        break;
                    }
                    alone += go_1(octave, &recordings[v..=v], &mut now[v..=v], &mut blends[v], &mut out[v][alone..rest]);
                }
            }
            put::<V, N>(&out, &mut part[done..], first);
        }
        walk[first..][..V].copy_from_slice(&now);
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
            // A loop and not `for_each`: its closure would be a function of its own, which on x86-64 does not have the instructions that `run` has asked for.
            _ => {
                for first in (0..N).step_by(SIDE) {
                    self.voices::<SIDE>(first);
                }
            }
        }
    }

    fn plain(self) {
        self.0.process_plain(self.1, self.2);
    }
}
