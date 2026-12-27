// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 fxd0h <weimaraner@gmail.com>

//! The fast form against the plain one, whole blocks against cut ones, many voices against one, frames against planes: always by bits.

mod common;
use common::*;
use dspr::design::{Coefficients, OnePoleCoefficients, SvfCoefficients};
use dspr::*;
use std::sync::OnceLock;

/// An effect with any settings: five numbers for each voice.
trait Case {
    /// False if the voices listen to each other.
    const APART: bool;
    type E<const N: usize>: Effect<N> + Clone
    where
        Voices: Width<N>;
    fn new<const N: usize>() -> Self::E<N>
    where
        Voices: Width<N>;
    fn set<const N: usize>(effect: &mut Self::E<N>, voice: usize, s: [f32; 5])
    where
        Voices: Width<N>;
}

macro_rules! case {
    ($name:ident, $effect:ident, apart $apart:literal, $new:expr, |$e:ident, $voice:ident, $s:pat_param| $set:expr) => {
        struct $name;
        impl Case for $name {
            const APART: bool = $apart;
            type E<const N: usize>
                = $effect<N>
            where
                Voices: Width<N>;
            fn new<const N: usize>() -> $effect<N>
            where
                Voices: Width<N>,
            {
                $new
            }
            fn set<const N: usize>($e: &mut $effect<N>, $voice: usize, $s: [f32; 5])
            where
                Voices: Width<N>,
            {
                $set
            }
        }
    };
}

/// The length of a move, none for half of the values.
fn samples(x: f32) -> u32 {
    (x * 900.0) as u32
}

case!(Biquads, Biquad, apart true, Biquad::new(Coefficients::THROUGH), |e, voice, [b0, b1, b2, a1, a2]| {
    e.set(voice, Coefficients { b0, b1, b2, a1, a2: a2 * 0.7 });
});
case!(OnePoles, OnePole, apart true, OnePole::new(OnePoleCoefficients { a: 1.0, b: 0.0 }), |e, voice, [a, b, ..]| {
    e.set(voice, OnePoleCoefficients { a, b });
});
case!(Envelopes, Envelope, apart true, Envelope::new(48000.0, 0.0, 0.0), |e, voice, [attack, release, ..]| {
    e.set(voice, 48000.0, attack as f64 * 0.01, release as f64 * 0.01);
});
// Half of the delays are short, where the next output needs a sample of the same group.
case!(Combs, Comb, apart true, Comb::new(700, 1.0, 0.0), |e, voice, [delay, feedback, short, ..]| {
    e.set(voice, if short > 0.0 { delay.abs() * 8.0 } else { delay.abs() * 1100.0 }, feedback);
});
case!(Svfs, Svf, apart true, Svf::new(SvfCoefficients::low_pass(48000.0, 100.0, 1.0)), |e, voice, [g, k, m0, m1, time]| {
    e.move_to(voice, SvfCoefficients { g: g.abs() * 2.0, k: k.abs() * 2.0, mix: [m0, m1, m0 - m1] }, samples(time));
});
case!(Gains, Gain, apart true, Gain::new(-0.0), |e, voice, [gain, time, ..]| e.move_to(voice, gain, samples(time)));
case!(Delays, Delay, apart true, Delay::new(700, 5.0), |e, voice, [delay, short, time, ..]| {
    e.move_to(voice, if short > 0.0 { delay.abs() * 8.0 } else { delay.abs() * 1100.0 }, samples(time));
});
case!(AllPasses, AllPass, apart true, AllPass::new(700, 1, 0.0), |e, voice, [delay, gain, short, ..]| {
    e.set(voice, if short > 0.0 { delay.abs() * 8.0 } else { delay.abs() * 1100.0 } as usize, gain * 1.1);
});
case!(Reverbs, Reverb, apart true, Reverb::new(8000.0, 0.3, 0.001, ReverbSettings::default()), |e, voice, [time, high, diffusion, side, move_for]| {
    let [time, high, diffusion] = [time, high, diffusion].map(f64::from);
    let settings = ReverbSettings { time, high_time: time * high, high: high * 9000.0, diffusion, other_side: side > 0.0 };
    e.move_to(voice, settings, samples(move_for));
});
case!(Compressors, Compressor, apart false, Compressor::new(48000.0, CompressorSettings::default()), |e, voice, [a, b, c, d, f]| {
    e.link(a > 0.5);
    let [a, b, c, d, f] = [a, b, c, d, f].map(f64::from);
    let settings = CompressorSettings { threshold: a * 40.0 - 20.0, ratio: b * 10.0, knee: c * 20.0, attack: d * 0.01, release: f * 0.1, makeup: d * 6.0 };
    e.set(voice, 48000.0, settings);
});
case!(Limiters, Limiter, apart false, Limiter::new(48000.0, 0.0, 0.0006, 0.01), |e, voice, [ceiling, release, link, ..]| {
    e.link(link > 0.5);
    e.set(voice, 48000.0, ceiling as f64 * 12.0 - 6.0, release as f64 * 0.02);
});

fn length(r: &mut Random) -> usize {
    match r.below(4) {
        0 => r.below(18),
        1 => 64 + r.below(3),
        2 => 1 + r.below(300),
        _ => 1 + r.below(4096),
    }
}

fn check<C: Case, const N: usize>()
where
    Voices: Width<N>,
{
    for round in 0..120 {
        let kind = round % KINDS;
        let mut r = Random(1000 + round as u64);
        let (mut fast, mut alone): (C::E<N>, Vec<C::E<1>>) = (C::new(), (0..N).map(|_| C::new::<1>()).collect());
        let (mut plain, mut cut, mut planar) = (fast.clone(), fast.clone(), fast.clone());
        for part in 0..4 {
            if part == 3 {
                // Reset must leave nothing of the sound: from here on it is compared with a new one that has the same settings.
                let s: Vec<[f32; 5]> = (0..N).map(|_| std::array::from_fn(|_| r.value(0))).collect();
                (plain, cut) = (C::new(), C::new());
                for (v, alone) in alone.iter_mut().enumerate() {
                    for e in [&mut fast, &mut plain, &mut cut, &mut planar] {
                        C::set(e, v, s[v]);
                    }
                    C::set::<1>(alone, 0, s[v]);
                }
                for e in [&mut fast, &mut plain, &mut cut, &mut planar] {
                    e.reset();
                }
                alone.iter_mut().for_each(Effect::<1>::reset);
            }
            for (v, alone) in alone.iter_mut().enumerate() {
                let s = std::array::from_fn(|_| {
                    let kind = if r.below(2) == 0 { 0 } else { kind };
                    r.value(kind)
                });
                for e in [&mut fast, &mut plain, &mut cut, &mut planar] {
                    C::set(e, v, s);
                }
                C::set::<1>(alone, 0, s);
            }
            let length = length(&mut r);
            let input: Vec<[f32; N]> = r.block(kind, length);

            let mut a = input.clone();
            fast.process(&mut a);
            let mut b = input.clone();
            plain.process_plain(&mut b);
            assert_same("fast and plain", &a, &b);

            let (mut b, mut at) = (input.clone(), 0);
            while at < length {
                let end = length.min(at + r.below(40));
                cut.process(&mut b[at..end]);
                at = end;
            }
            assert_same("whole and cut", &a, &b);

            let mut planes: [Vec<f32>; N] = std::array::from_fn(|v| input.iter().map(|frame| frame[v]).collect());
            planar.process_planar(planes.each_mut().map(|p| p.as_mut_slice()));
            let b: Vec<[f32; N]> = (0..length).map(|n| std::array::from_fn(|v| planes[v][n])).collect();
            assert_same("frames and planes", &a, &b);

            for v in (0..N).filter(|_| C::APART) {
                let mut b: Vec<[f32; 1]> = input.iter().map(|frame| [frame[v]]).collect();
                Effect::<1>::process(&mut alone[v], &mut b);
                let a: Vec<[f32; 1]> = a.iter().map(|frame| [frame[v]]).collect();
                assert_same("beside others and alone", &a, &b);
            }
        }
    }
}

fn check_all<C: Case>() {
    check::<C, 1>();
    check::<C, 2>();
    check::<C, 4>();
    check::<C, 8>();
    check::<C, 16>();
}

#[test]
fn biquad() {
    check_all::<Biquads>();
}
#[test]
fn one_pole() {
    check_all::<OnePoles>();
}
#[test]
fn envelope() {
    check_all::<Envelopes>();
}
#[test]
fn comb() {
    check_all::<Combs>();
}
#[test]
fn svf() {
    check_all::<Svfs>();
}
#[test]
fn gain() {
    check_all::<Gains>();
}
#[test]
fn delay() {
    check_all::<Delays>();
}
#[test]
fn all_pass() {
    check_all::<AllPasses>();
}
#[test]
fn reverb() {
    check_all::<Reverbs>();
    // A small room at a low rate has delays of 2 samples, the shortest there are: the form that takes four samples at once must not be used then.
    let mut fast = Reverb::<1>::new(1000.0, 0.1, 0.0, ReverbSettings::default());
    let mut plain = fast.clone();
    let mut heard: [[f32; 1]; 256] = core::array::from_fn(|n| [f32::from(n == 0)]);
    let mut wanted = heard;
    fast.process(&mut heard);
    plain.process_plain(&mut wanted);
    assert_eq!(heard.map(|x| x[0].to_bits()), wanted.map(|x| x[0].to_bits()));
}
#[test]
fn compressor() {
    check_all::<Compressors>();
}
#[test]
fn limiter() {
    check_all::<Limiters>();
}

fn mix<const N: usize, const M: usize>()
where
    Voices: Width<N>,
{
    for round in 0..200 {
        let kind = round % KINDS;
        let mut r = Random(500 + round as u64);
        let mut fast = Matrix::<N, M>::new([0.5; M]);
        let (mut plain, mut cut) = (fast.clone(), fast.clone());
        for _ in 0..4 {
            for v in 0..N {
                let (gains, time) = ([0; M].map(|m| r.value(if m == 0 { kind } else { 0 })), samples(r.unit()));
                for mixer in [&mut fast, &mut plain, &mut cut] {
                    mixer.move_to(v, gains, time);
                }
            }
            let length = length(&mut r);
            let (voices, before): (Vec<[f32; N]>, Vec<[f32; M]>) = (r.block(kind, length), r.block(kind, length));
            let mut a = before.clone();
            fast.add(&voices, &mut a);
            let mut b = before.clone();
            plain.add_plain(&voices, &mut b);
            assert_same("fast and plain", &a, &b);
            let (mut b, mut at) = (before, 0);
            while at < length {
                let end = length.min(at + r.below(40));
                cut.add(&voices[at..end], &mut b[at..end]);
                at = end;
            }
            assert_same("whole and cut", &a, &b);
        }
    }
}

#[test]
fn mixer() {
    mix::<1, 1>();
    mix::<1, 2>();
    mix::<1, 6>();
    mix::<2, 1>();
    mix::<2, 2>();
    mix::<2, 6>();
    mix::<4, 1>();
    mix::<4, 2>();
    mix::<4, 6>();
    mix::<8, 1>();
    mix::<8, 2>();
    mix::<8, 6>();
    mix::<16, 1>();
    mix::<16, 2>();
    mix::<16, 6>();
}

const QUALITIES: [Quality; 5] = [Quality::Linear, Quality::Cubic, Quality::Quick, Quality::Good, Quality::Fine];

/// With one filter, or with one that follows the speed to one of several limits.
fn made<const N: usize>(round: usize, quality: Quality, speed: f64) -> Resampler<N>
where
    Voices: Width<N>,
{
    // The tables are computed once.
    static MADE: OnceLock<Vec<Resampler<1>>> = OnceLock::new();
    let made =
        MADE.get_or_init(|| QUALITIES.iter().flat_map(|quality| [1.7, 4.7, 8.0].map(|highest| Resampler::<1>::following(*quality, 1.0, highest))).collect());
    match round / KINDS % 4 {
        0 => Resampler::new(quality, speed),
        k => made[3 * quality as usize + k - 1].sharing(speed),
    }
}

fn resample<const N: usize>()
where
    Voices: Width<N>,
{
    for round in 0..160 {
        let kind = round % KINDS;
        let mut r = Random(700 + round as u64);
        let quality = QUALITIES[r.below(5)];
        let speed = r.unit() as f64 * 3.0;
        let mut fast = made::<N>(round, quality, speed);
        let (mut plain, mut cut) = (fast.clone(), fast.clone());
        let mut alone: Vec<Resampler<1>> = (0..N).map(|_| fast.sharing::<1>(speed)).collect();
        for part in 0..4 {
            if part == 3 {
                for resampler in [&mut fast, &mut plain, &mut cut] {
                    resampler.reset();
                }
                alone.iter_mut().for_each(|alone| alone.reset());
            }
            // Sometimes all voices get one speed, or one from their beginning on: then they share their weights. Whole speeds have weights that stay.
            let together = r.below(3) == 0;
            let common = ([1.0, 2.0, 0.0, 0.7, 1.3][r.below(5)], samples(r.unit()) * r.below(2) as u32);
            if together && r.below(2) == 0 {
                for resampler in [&mut fast, &mut plain, &mut cut] {
                    resampler.reset();
                }
                alone.iter_mut().for_each(|alone| alone.reset());
                for (v, alone) in alone.iter_mut().enumerate() {
                    for resampler in [&mut fast, &mut plain, &mut cut] {
                        resampler.move_to(v, 1.1, 0);
                    }
                    alone.move_to(0, 1.1, 0);
                }
            }
            for (v, alone) in alone.iter_mut().enumerate() {
                let own = (if r.below(9) == 0 { r.value(5) } else { r.unit() * 4.0 } as f64, samples(r.unit()));
                let own = if r.below(6) == 0 { (common.0, 0) } else { own };
                let (speed, time) = if together { common } else { own };
                for resampler in [&mut fast, &mut plain, &mut cut] {
                    resampler.move_to(v, speed, time);
                }
                alone.move_to(0, speed, time);
            }
            let outputs = r.below(500);
            // Some buffers end too early.
            let input: Vec<Vec<f32>> = (0..N)
                .map(|v| {
                    let needs = fast.needs(v, outputs);
                    let length = if r.below(3) == 0 { needs.min(r.below(300)) } else { needs + r.below(3) };
                    (0..length.min(200_000)).map(|_| r.value(kind)).collect()
                })
                .collect();
            let input: [&[f32]; N] = std::array::from_fn(|v| input[v].as_slice());
            let (mut a, mut b) = (vec![[0.0; N]; outputs], vec![[0.0; N]; outputs]);
            let needs: [usize; N] = std::array::from_fn(|v| fast.needs(v, outputs));
            let taken = fast.process(&input, &mut a);
            assert_eq!(taken, std::array::from_fn(|v| needs[v].min(input[v].len())));
            assert_eq!(taken, plain.process_plain(&input, &mut b));
            assert_same("fast and plain", &a, &b);
            let (mut from, mut at) = ([0; N], 0);
            while at < outputs {
                let end = outputs.min(at + r.below(90));
                // Exactly what it needs, so that the ends of buffers fall everywhere.
                let part = std::array::from_fn(|v| &input[v][from[v]..(from[v] + cut.needs(v, end - at)).min(input[v].len())]);
                let taken = cut.process(&part, &mut b[at..end]);
                (0..N).for_each(|v| from[v] += taken[v]);
                at = end;
            }
            assert_same("whole and cut", &a, &b);
            for (v, alone) in alone.iter_mut().enumerate() {
                let mut b = vec![[0.0]; outputs];
                alone.process(&[input[v]], &mut b);
                let a: Vec<[f32; 1]> = a.iter().map(|frame| [frame[v]]).collect();
                assert_same("beside others and alone", &a, &b);
            }
        }
    }
}

/// Loops of all lengths, against the plain form, cut, and against the loop written out.
fn loops<const N: usize>()
where
    Voices: Width<N>,
{
    for round in 0..200 {
        let mut r = Random(1100 + round as u64);
        let mut fast = made::<N>(round, QUALITIES[r.below(5)], r.unit().abs() as f64 * 3.0);
        let (mut plain, mut cut, mut written) = (fast.clone(), fast.clone(), fast.clone());
        let sounds: Vec<Vec<f32>> = (0..N).map(|_| (0..r.below(400)).map(|_| r.value(round % KINDS)).collect()).collect();
        let mut looped: [Looped; N] = std::array::from_fn(|v| {
            let (start, most) = (r.below(300), [4, 40, 400][r.below(3)]);
            Looped { sound: &sounds[v], start, end: start + r.below(most) }
        });
        // Also places behind the loop and behind the end.
        let first: [usize; N] = std::array::from_fn(|_| if r.below(3) == 0 { r.below(450) } else { 0 });
        let mut ats = [first; 3];
        for part in 0..3 {
            for v in 0..N {
                let (speed, time) = (r.unit().abs() as f64 * [1.0, 4.0, 250.0][r.below(3)], samples(r.unit()));
                for resampler in [&mut fast, &mut plain, &mut cut, &mut written] {
                    resampler.move_to(v, speed, time);
                }
            }
            if part == 2 {
                looped[0].end = 0;
            }
            let outputs = r.below(300);
            let (mut a, mut b, mut c) = (vec![[0.0; N]; outputs], vec![[0.0; N]; outputs], vec![[0.0; N]; outputs]);
            let straight: [Vec<f32>; N] = std::array::from_fn(|v| {
                let sound = looped[v];
                let mut at = ats[0][v].min(sound.sound.len());
                let end = sound.end.min(sound.sound.len());
                let next = |_| {
                    at = if at == end && sound.start < end { sound.start } else { at };
                    at += 1;
                    let x = sound.sound.get(at - 1).copied();
                    at = at.min(sound.sound.len());
                    x.unwrap_or(0.0)
                };
                (0..fast.needs(v, outputs)).map(next).collect()
            });
            fast.process_loops(&looped, &mut ats[0], &mut a);
            plain.process_loops_plain(&looped, &mut ats[1], &mut b);
            assert_same("fast and plain", &a, &b);
            let mut at = 0;
            while at < outputs {
                let end = outputs.min(at + r.below(50));
                cut.process_loops(&looped, &mut ats[2], &mut c[at..end]);
                at = end;
            }
            assert_same("whole and cut", &a, &c);
            if outputs > 0 {
                assert_eq!(ats[0], ats[1]);
                assert_eq!(ats[0], ats[2]);
            }
            written.process(&straight.each_ref().map(|s| s.as_slice()), &mut c);
            assert_same("looped and written out", &a, &c);
        }
    }
}

/// Recordings with loops of all lengths, in all ways: fast, line by line, cut, beside others and alone; up to the speed 1 also against a resampler.
fn recordings<const N: usize>()
where
    Voices: Width<N>,
{
    let made = [Quality::Quick, Quality::Good, Quality::Fine].map(|quality| (quality, Player::<1>::new(quality, 1.0)));
    for round in 0..160 {
        let mut r = Random(2100 + round as u64);
        let (quality, first) = &made[r.below(3)];
        let mut fast = first.sharing::<N>(r.unit().abs() as f64 * 9.0);
        let slow = round % 4 == 0;
        let sounds: Vec<Vec<f32>> = (0..N).map(|_| (0..r.below(900)).map(|_| r.value(round % KINDS)).collect()).collect();
        let ends: Vec<(usize, usize)> = (0..N)
            .map(|_| {
                let most = [5, 60, 900][r.below(3)];
                (r.below(500), r.below(2) * r.below(most))
            })
            .collect();
        // One number of copies for all, or each its own.
        let highest = [1.0, 2.5, 4.7, 8.0];
        let limit = r.below(5);
        let made: Vec<Recording> =
            (0..N).map(|v| Recording::new(&sounds[v], ends[v].0, ends[v].1, highest[if limit < 4 { limit } else { r.below(4) }])).collect();
        let made: [&Recording; N] = std::array::from_fn(|v| &made[v]);
        let (mut plain, mut cut) = (fast.clone(), fast.clone());
        let mut alone: Vec<Player<1>> = (0..N).map(|_| fast.sharing::<1>(1.0)).collect();
        let mut resampler = Resampler::<N>::new(*quality, 1.0);
        let mut ats = [0; N];
        for part in 0..4 {
            let together = r.below(3) == 0;
            let most = if slow { 1.0 } else { [1.0, 2.1, 9.0, 250.0][r.below(4)] };
            let common = (r.unit().abs() as f64 * most, samples(r.unit()) * r.below(2) as u32, r.below(1200));
            for (v, alone) in alone.iter_mut().enumerate() {
                let own = (r.unit().abs() as f64 * most, samples(r.unit()) * r.below(2) as u32, r.below(1200));
                let (speed, time, to) = if together { common } else { own };
                let again = !slow && (together || r.below(5) == 0);
                for player in [&mut fast, &mut plain, &mut cut] {
                    if together || part == 0 {
                        player.move_to(v, 1.0, 0);
                    }
                    player.move_to(v, speed, time);
                    if again {
                        player.go_to(v, to);
                    }
                }
                if together || part == 0 {
                    alone.move_to(0, 1.0, 0);
                    resampler.move_to(v, 1.0, 0);
                }
                alone.move_to(0, speed, time);
                resampler.move_to(v, speed, time);
                if again {
                    alone.go_to(0, to);
                }
            }
            let outputs = r.below(700);
            let (mut a, mut b, mut c) = (vec![[0.0; N]; outputs], vec![[0.0; N]; outputs], vec![[0.0; N]; outputs]);
            fast.process(&made, &mut a);
            plain.process_plain(&made, &mut b);
            assert_same("recordings, fast and plain", &a, &b);
            let mut at = 0;
            while at < outputs {
                let end = outputs.min(at + r.below(90));
                cut.process(&made, &mut c[at..end]);
                at = end;
            }
            assert_same("recordings, whole and cut", &a, &c);
            for (v, alone) in alone.iter_mut().enumerate() {
                let mut b = vec![[0.0]; outputs];
                alone.process(&[made[v]], &mut b);
                let a: Vec<[f32; 1]> = a.iter().map(|frame| [frame[v]]).collect();
                assert_same("recordings, beside others and alone", &a, &b);
            }
            if slow {
                let looped = std::array::from_fn(|v| Looped { sound: &sounds[v], start: ends[v].0, end: ends[v].1 });
                resampler.process_loops(&looped, &mut ats, &mut c);
                assert_same("a recording and a resampler", &a, &c);
            }
        }
    }
}

/// A loop in a recording against a long recording with the loop written out: no copy may know where the loop begins or ends. Loops whose length is a multiple of 8, or that are kept 8
/// times over, or that are played no faster than they were made, give the same bits. The samples of the copies of others lie elsewhere after each time around; see
/// `a_loop_of_any_length_is_as_clean`.
#[test]
fn a_loop_in_a_recording_is_that_loop_written_out() {
    let players = [Quality::Quick, Quality::Good, Quality::Fine].map(|quality| Player::<1>::new(quality, 1.0));
    for round in 0..60 {
        let mut r = Random(3300 + round as u64);
        let length = 1 + r.below([20, 300, 3000][round % 3]);
        let start = r.below(length);
        // Far louder before the loop than in it, so that the least of it that a copy keeps for the next time around is seen.
        let sound: Vec<f32> = (0..length).map(|n| r.unit() * if n < start { 1000.0 } else { 1.0 }).collect();
        let speed = r.unit().abs() as f64 * if round % 2 == 0 { 8.0 } else { 1.0 };
        let around = 1 + r.below(length - start);
        let end = start + if speed > 1.0 && around > 127 { around & !7 } else { around };
        let long: Vec<f32> = (0..40000).map(|n| if n < end { sound[n] } else { sound[start + (n - start) % (end - start)] }).collect();
        let (looped, written) = (Recording::new(&sound, start, end, 8.0), Recording::new(&long, 0, 0, 8.0));
        let (mut a, mut b) = (vec![[0.0f32]; 4000], vec![[0.0f32]; 4000]);
        players[round / 3 % 3].sharing::<1>(speed).process(&[&looped], &mut a);
        players[round / 3 % 3].sharing::<1>(speed).process(&[&written], &mut b);
        assert_same("a loop and the same written out", &a, &b);
    }
}

/// A second voice that takes the place of a first one goes on with the same bits, beside it, in another player, and line by line; at a speed that stands still and in a move.
#[test]
fn a_second_voice_starts_in_step() {
    let players = [Quality::Quick, Quality::Good].map(|quality| Player::<1>::new(quality, 1.0));
    for round in 0..80 {
        let mut r = Random(4100 + round as u64);
        let sound: Vec<f32> = (0..2000).map(|_| r.unit()).collect();
        let start = r.below(900);
        // A third of them end.
        let end = start + r.below(3).min(1) * (1 + r.below(1000));
        let recording = Recording::new(&sound, start, end, 8.0);
        let speed = r.unit().abs() as f64 * [1.0, 2.0, 8.0][round % 3];
        let mut first = players[round % 2].sharing::<2>(speed);
        first.move_to(1, 0.77, 0);
        if round % 4 == 0 {
            first.move_to(0, speed / 2.0, 100_000);
        }
        let outputs = r.below(4000);
        first.process(&[&recording; 2], &mut vec![[0.0; 2]; outputs]);
        let mut other = players[round % 2].sharing::<1>(1.0);
        // A move tells the speed that it has reached.
        let reached = if round % 4 == 0 { speed * (1.0 - outputs as f64 / 200_000.0) } else { speed };
        assert!((first.speed(0) - reached).abs() < 1e-5, "{} in place of {reached}", first.speed(0));
        let (now, place) = (first.speed(0), first.place(0));
        other.go_to_place(0, place);
        first.go_to_place(1, place);
        assert_eq!((other.place(0), first.place(1)), (place, place));
        first.move_to(0, now, 0);
        first.move_to(1, now, 0);
        other.move_to(0, now, 0);
        let (mut a, mut b) = (vec![[0.0f32; 2]; 700], vec![[0.0f32; 1]; 700]);
        first.process(&[&recording; 2], &mut a);
        other.process_plain(&[&recording], &mut b);
        let sides = [0, 1].map(|v| a.iter().map(|frame| [frame[v]]).collect::<Vec<[f32; 1]>>());
        assert_same("two voices in step", &sides[0], &sides[1]);
        assert_same("a voice in step in another player", &sides[0], &b);
    }
}

#[test]
fn player() {
    recordings::<1>();
    recordings::<2>();
    recordings::<4>();
    recordings::<8>();
    recordings::<16>();
}

#[test]
fn resampler_loops() {
    loops::<1>();
    loops::<2>();
    loops::<4>();
    loops::<8>();
    loops::<16>();
}

#[test]
fn resampler() {
    resample::<1>();
    resample::<2>();
    resample::<4>();
    resample::<8>();
    resample::<16>();
}

/// For the two heads: a new one, and settings for one voice from three numbers from -1 to 1, a gain and a time.
macro_rules! around {
    ($test:ident, $all:ident, $new:expr, |$head:ident, $voice:ident, $way:ident, $gain:ident, $time:ident| $set:expr) => {
        fn $all<const N: usize>()
        where
            Voices: Width<N>,
        {
            for round in 0..160 {
                let kind = round % KINDS;
                let mut r = Random(900 + round as u64);
                let mut fast = $new(&mut r);
                let new = fast.clone();
                let (mut plain, mut cut) = (fast.clone(), fast.clone());
                for part in 0..4 {
                    if part == 3 {
                        fast.reset();
                        (plain, cut) = (new.clone(), new.clone());
                    }
                    for $voice in 0..N {
                        let $way = [0; 3].map(|_| r.unit() as f64 * 1.1);
                        let ($gain, $time) = (r.value(kind), samples(r.unit()));
                        // After the reset a new one must do the same, so nothing may move from an old place.
                        let $time = if part == 3 { 0 } else { $time };
                        for $head in [&mut fast, &mut plain, &mut cut] {
                            $set;
                        }
                    }
                    let length = length(&mut r) / 2;
                    let (voices, before): (Vec<[f32; N]>, Vec<[f32; 2]>) = (r.block(kind, length), r.block(kind, length));
                    let mut a = before.clone();
                    fast.add(&voices, &mut a);
                    let mut b = before.clone();
                    plain.add_plain(&voices, &mut b);
                    assert_same("fast and plain", &a, &b);
                    let (mut b, mut at) = (before, 0);
                    while at < length {
                        let end = length.min(at + r.below(150));
                        cut.add(&voices[at..end], &mut b[at..end]);
                        at = end;
                    }
                    assert_same("whole and cut", &a, &b);
                }
            }
        }

        #[test]
        fn $test() {
            $all::<1>();
            $all::<2>();
            $all::<4>();
            $all::<8>();
            $all::<16>();
        }
    };
}
around!(
    head,
    all_heads,
    |r: &mut Random| Head::<N>::new([8000.0, 48000.0, 192000.0][r.below(3)], 0.05 + r.unit().abs() as f64 * 0.1),
    |head, voice, way, gain, time| head.move_to(voice, way[0], gain, time)
);
around!(
    ears,
    all_ears,
    |r: &mut Random| Ears::<N>::new([8000.0, 44100.0, 48000.0, 96000.0][r.below(4)], [Model::Ku100, Model::Kemar][r.below(2)]),
    |ears, voice, way, gain, time| ears.move_to(voice, way, gain, time)
);

/// Two `Ears` in front of one bank of filters, fast and line by line, with slow moves too; and one `Ears` this way against its own `add`.
fn crowd<const N: usize>()
where
    Voices: Width<N>,
{
    for round in 0..40 {
        let mut r = Random(1300 + round as u64);
        let (rate, model) = ([44100.0, 48000.0][r.below(2)], [Model::Ku100, Model::Kemar][r.below(2)]);
        let mut ears = [(); 2].map(|()| Ears::<N>::new(rate, model));
        let mut plain = ears.clone();
        let (mut one, mut filters) = (ears[0].clone(), [(); 3].map(|()| EarFilters::new(rate, model)));
        for _ in 0..4 {
            for v in 0..N {
                let (way, gain) = ([0; 3].map(|_| r.unit() as f64), r.unit());
                let time = if r.below(4) == 0 { 0 } else { 1 + r.below(9000) as u32 };
                for k in 0..2 {
                    ears[k].move_to(v, way, gain, time);
                    plain[k].move_to(v, way, gain, time);
                }
                one.move_to(v, way, gain, time);
            }
            let length = length(&mut r) / 2;
            let voices: [Vec<[f32; N]>; 2] = [r.block(0, length), r.block(0, length)];
            let mut buses = [vec![[0.0f32; 16]; length], vec![[0.0f32; 16]; length]];
            let mut sums = [(); 4].map(|()| vec![[0.0f32; 2]; length]);
            ears[0].add_to_buses(&voices[0], &mut buses[0]);
            filters[0].add(&buses[0], &mut sums[0]);
            one.add(&voices[0], &mut sums[1]);
            assert_same("one bank and its own", &sums[0], &sums[1]);
            ears[1].add_to_buses(&voices[1], &mut buses[0]);
            plain[0].add_to_buses_plain(&voices[0], &mut buses[1]);
            plain[1].add_to_buses_plain(&voices[1], &mut buses[1]);
            assert_same("buses, fast and plain", &buses[0], &buses[1]);
            filters[1].add(&buses[0], &mut sums[2]);
            filters[2].add_plain(&buses[1], &mut sums[3]);
            assert_same("filters, fast and plain", &sums[2], &sums[3]);
        }
    }
}

#[test]
fn ears_share_filters() {
    crowd::<1>();
    crowd::<2>();
    crowd::<4>();
    crowd::<16>();
}

/// Every length once, so that no ending of a block is missed.
#[test]
fn every_length_to_4096() {
    let mut r = Random(77);
    let input: Vec<[f32; 4]> = r.block(0, 4096);
    let low = dspr::design::low_pass(48000.0, 700.0, 2.0);
    let (biquad, comb) = (Biquad::<4>::new(low), Comb::<4>::new(100, 6.5, 0.5));
    let mut whole = (input.clone(), input.clone());
    biquad.clone().process_plain(&mut whole.0);
    comb.clone().process_plain(&mut whole.1);
    for length in 0..=4096 {
        let mut part = (input[..length].to_vec(), input[..length].to_vec());
        biquad.clone().process(&mut part.0);
        comb.clone().process(&mut part.1);
        assert_same("biquad", &part.0, &whole.0[..length]);
        assert_same("comb", &part.1, &whole.1[..length]);
    }
}

#[test]
fn curve() {
    let mut r = Random(5);
    for round in 0..600 {
        // Up to 20 points; steps between them from tiny to large; control points anywhere.
        let points = 1 + r.below(20);
        let mut x = r.unit() * 100.0;
        let points: Vec<[f32; 2]> = (0..points)
            .map(|_| {
                x += x.abs() * 1e-6 + r.unit().abs() * [1e-7, 1e-3, 1.0, 50.0][r.below(4)] + 1e-9;
                [x, r.value(round % 2 * 2)]
            })
            .collect();
        let controls: Vec<[f32; 2]> = points
            .windows(2)
            .map(|two| {
                let at = if r.below(4) == 0 { r.unit() * 3.0 } else { r.unit().abs() };
                [two[0][0] + at * (two[1][0] - two[0][0]), r.value(round % 2 * 2)]
            })
            .collect();
        let curve = Curve::new(&points, &controls).unwrap();
        let (left, right) = (points[0][0], points[points.len() - 1][0]);
        let xs: Vec<f32> = (0..r.below(500))
            .map(|_| match r.below(8) {
                0 => r.value(5),
                1 => points[r.below(points.len())][0],
                2 => f32::from_bits(points[r.below(points.len())][0].to_bits().wrapping_add(r.below(3) as u32).wrapping_sub(1)),
                _ => left + r.unit().abs() * 1.1 * (right - left),
            })
            .collect();
        let mut fast = xs.clone();
        curve.read(&mut fast);
        for (x, y) in xs.iter().zip(fast) {
            assert!(same(y, curve.read_plain(*x)), "round {round}, x = {x:e}: {y:e} and {:e}", curve.read_plain(*x));
        }
    }
}
