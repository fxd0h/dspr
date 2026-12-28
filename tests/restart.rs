// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 fxd0h <weimaraner@gmail.com>

//! One voice made new in the middle of the sound: it goes on as a new one does, and the others as if nothing had been done. Always by bits, 16 voices with
//! voice 5 first of all, and the other numbers of voices too.

mod common;
use common::*;
use dspr::design::{self, SvfCoefficients};
use dspr::*;

/// Frames in all, the frame at which the voice is made new, and the length of the moves, which are then still under way.
const FRAMES: usize = 4000;
const AT: usize = 1877;
const MOVE: u32 = 3000;

/// The lengths of the pieces the sound comes in.
const PIECES: [usize; 6] = [1, 7, 256, 3, 100, 61];

fn pieces(length: usize) -> impl Iterator<Item = (usize, usize)> {
    let mut at = 0;
    PIECES.iter().cycle().map_while(move |piece| {
        let from = at;
        at = length.min(at + piece);
        (from < length).then_some((from, at))
    })
}

fn noise<const N: usize>() -> Vec<[f32; N]> {
    Random(7).block(0, FRAMES)
}

fn run<const N: usize>(effect: &mut impl Effect<N>, block: &mut [[f32; N]], plain: bool) {
    for (from, to) in pieces(block.len()) {
        if plain {
            effect.process_plain(&mut block[from..to]);
        } else {
            effect.process(&mut block[from..to]);
        }
    }
}

fn voice<const N: usize>(block: &[[f32; N]], v: usize) -> Vec<u32> {
    block.iter().map(|frame| frame[v].to_bits()).collect()
}

/// `set` gives a voice its settings; those that move, move over [`MOVE`] samples.
fn effect<const N: usize, E: Effect<N> + Clone>(name: &str, new: impl Fn() -> E, set: impl Fn(&mut E, usize), restart: impl Fn(&mut E, usize)) {
    let v = 5 % N;
    let mut start = new();
    (0..N).for_each(|voice| set(&mut start, voice));
    for plain in [false, true] {
        let (mut with, mut without) = (noise::<N>(), noise::<N>());
        let mut one = start.clone();
        run(&mut one, &mut with[..AT], plain);
        restart(&mut one, v);
        run(&mut one, &mut with[AT..], plain);
        run(&mut start.clone(), &mut without, plain);
        // A new one with the same settings, the moves at their ends, that hears the sound from here on.
        let mut fresh = start.clone();
        fresh.reset();
        let mut after = noise::<N>()[AT..].to_vec();
        run(&mut fresh, &mut after, !plain);
        for other in (0..N).filter(|other| *other != v) {
            assert_eq!(voice(&with, other), voice(&without, other), "{name}, {N} voices: voice {other} was touched");
        }
        assert_eq!(voice(&with[..AT], v), voice(&without[..AT], v), "{name}");
        assert_eq!(voice(&with[AT..], v), voice(&after, v), "{name}, {N} voices: voice {v} is not as new");
        assert_ne!(voice(&with[AT..], v), voice(&without[AT..], v), "{name}: making it new changes nothing, so this shows nothing");
    }
}

macro_rules! for_all_voices {
    ($check:ident) => {
        $check::<16>();
        $check::<1>();
        $check::<2>();
        $check::<4>();
        $check::<8>();
    };
}

macro_rules! restart {
    ($test:ident, $effect:ident, $new:expr, |$e:ident, $v:ident| $set:expr) => {
        #[test]
        fn $test() {
            fn check<const N: usize>()
            where
                Voices: Width<N>,
            {
                effect(stringify!($effect), || $new, |$e: &mut $effect<N>, $v| $set, |e, v| e.reset_voice(v));
            }
            for_all_voices!(check);
        }
    };
}

restart!(restart_biquad, Biquad, Biquad::new(design::Coefficients::THROUGH), |e, v| e.set(v, design::low_pass(48000.0, 200.0 + 100.0 * v as f64, 2.0)));
restart!(restart_one_pole, OnePole, OnePole::new(design::OnePoleCoefficients { a: 1.0, b: 0.0 }), |e, v| {
    e.set(v, design::one_pole_low_pass(48000.0, 100.0 + 50.0 * v as f64))
});
restart!(restart_envelope, Envelope, Envelope::new(48000.0, 0.0, 0.0), |e, v| e.set(v, 48000.0, 0.01, 0.05 + 0.01 * v as f64));
restart!(restart_comb, Comb, Comb::new(700, 1.0, 0.0), |e, v| e.set(v, 2.5 + 37.0 * v as f32, 0.7));
restart!(restart_all_pass, AllPass, AllPass::new(700, 1, 0.0), |e, v| e.set(v, 3 + 37 * v, 0.6));
restart!(restart_svf, Svf, Svf::new(SvfCoefficients::low_pass(48000.0, 100.0, 1.0)), |e, v| {
    e.move_to(v, SvfCoefficients::low_pass(48000.0, 1000.0 + 300.0 * v as f64, 2.0), MOVE)
});
restart!(restart_gain, Gain, Gain::new(1.0), |e, v| e.move_to(v, 0.1 * v as f32, MOVE));
restart!(restart_delay, Delay, Delay::new(700, 5.0), |e, v| e.move_to(v, 3.5 + 40.0 * v as f32, MOVE));
restart!(restart_compressor, Compressor, Compressor::new(48000.0, CompressorSettings::default()), |e, v| {
    e.set(v, 48000.0, CompressorSettings { threshold: -30.0 - v as f64, attack: 0.001, release: 0.2, ..Default::default() })
});
restart!(restart_reverb, Reverb, Reverb::new(8000.0, 0.3, 0.001, ReverbSettings::default()), |e, v| {
    e.move_to(v, ReverbSettings { time: 0.5 + 0.1 * v as f64, ..Default::default() }, MOVE)
});

/// The running mean of the limiter works in blocks that all voices share. So the voice is, to the bit, one that has heard silence until now, and a new one to
/// within the rounding of the mean.
#[test]
fn restart_limiter() {
    fn check<const N: usize>()
    where
        Voices: Width<N>,
    {
        let v = 5 % N;
        let mut start = Limiter::<N>::new(48000.0, -12.0, 0.001, 0.05);
        (0..N).for_each(|voice| start.set(voice, 48000.0, -12.0 - voice as f64, 0.05));
        for plain in [false, true] {
            let (mut with, mut without) = (noise::<N>(), noise::<N>());
            let mut one = start.clone();
            run(&mut one, &mut with[..AT], plain);
            one.reset_voice(v);
            run(&mut one, &mut with[AT..], plain);
            run(&mut start.clone(), &mut without, plain);
            let mut silent = noise::<N>();
            silent[..AT].iter_mut().for_each(|frame| frame[v] = 0.0);
            run(&mut start.clone(), &mut silent, !plain);
            let mut after = noise::<N>()[AT..].to_vec();
            run(&mut start.clone(), &mut after, plain);
            for other in (0..N).filter(|other| *other != v) {
                assert_eq!(voice(&with, other), voice(&without, other), "{N} voices: voice {other} was touched");
            }
            assert_eq!(voice(&with[AT..], v), voice(&silent[AT..], v), "{N} voices: voice {v} is not as one that heard silence");
            assert!(with[AT..].iter().zip(&after).all(|(a, b)| (a[v] - b[v]).abs() < 1e-5), "{N} voices: voice {v} is not as new");
        }
    }
    for_all_voices!(check);
}

/// With a linked gain only the waiting sound of the voice goes; the gain, which belongs to all, stays.
#[test]
fn restart_linked() {
    let mut limiter = Limiter::<16>::new(48000.0, -12.0, 0.001, 0.05);
    limiter.link(true);
    let mut compressor = Compressor::<16>::new(48000.0, CompressorSettings { threshold: -30.0, ..Default::default() });
    compressor.link(true);
    let (mut with, mut without) = (noise::<16>(), noise::<16>());
    let mut one = limiter.clone();
    run(&mut one, &mut with[..AT], false);
    one.reset_voice(5);
    run(&mut one, &mut with[AT..], false);
    run(&mut limiter.clone(), &mut without, false);
    let late = limiter.latency();
    for other in (0..16).filter(|other| *other != 5) {
        assert_eq!(voice(&with, other), voice(&without, other), "limiter: voice {other} was touched");
    }
    assert!(with[AT..AT + late].iter().all(|frame| frame[5] == 0.0));
    assert_eq!(voice(&with[AT + late..], 5), voice(&without[AT + late..], 5));

    let (mut with, mut without) = (noise::<16>(), noise::<16>());
    let mut one = compressor.clone();
    run(&mut one, &mut with[..AT], false);
    one.reset_voice(5);
    run(&mut one, &mut with[AT..], false);
    run(&mut compressor, &mut without, false);
    assert!((0..16).all(|v| voice(&with, v) == voice(&without, v)), "compressor: a linked level is of all voices");
}

/// A matrix keeps no sound: making a voice new is the end of its move.
#[test]
fn restart_matrix() {
    fn check<const N: usize>()
    where
        Voices: Width<N>,
    {
        let v = 5 % N;
        let input = noise::<N>();
        let gains = |voice: usize| [0.1 * voice as f32, -0.5, 0.3];
        let sum = |restart: bool| {
            let mut matrix = Matrix::<N, 3>::new([1.0; 3]);
            (0..N).for_each(|voice| matrix.move_to(voice, gains(voice), MOVE));
            let mut sum = vec![[0.0f32; 3]; FRAMES];
            matrix.add(&input[..AT], &mut sum[..AT]);
            if restart {
                matrix.reset_voice(v);
            } else {
                matrix.move_to(v, gains(v), 0);
            }
            matrix.add(&input[AT..], &mut sum[AT..]);
            sum.iter().flatten().map(|y| y.to_bits()).collect::<Vec<_>>()
        };
        assert_eq!(sum(true), sum(false), "{N} voices");
    }
    for_all_voices!(check);
}

#[test]
fn restart_resampler() {
    fn check<const N: usize>()
    where
        Voices: Width<N>,
    {
        let v = 5 % N;
        let mut random = Random(3);
        let sounds: Vec<Vec<f32>> = (0..N).map(|_| (0..3 * FRAMES).map(|_| random.unit()).collect()).collect();
        let sounds: [&[f32]; N] = std::array::from_fn(|v| &sounds[v][..]);
        // Makes the next outputs, from the places `at`.
        let play = |resampler: &mut Resampler<N>, at: &mut [usize; N], out: &mut [[f32; N]], plain: bool| {
            for (from, to) in pieces(out.len()) {
                let rest = std::array::from_fn(|v| &sounds[v][at[v]..]);
                let taken = if plain { resampler.process_plain(&rest, &mut out[from..to]) } else { resampler.process(&rest, &mut out[from..to]) };
                at.iter_mut().zip(taken).for_each(|(at, taken)| *at += taken);
            }
        };
        let (one, follows) =
            (|quality| (quality, 0.11, Resampler::<N>::new(quality, 1.0)), |quality| (quality, 0.3, Resampler::<N>::following(quality, 1.0, 4.7)));
        for (quality, more, new) in [one(Quality::Linear), one(Quality::Cubic), one(Quality::Good), follows(Quality::Quick), follows(Quality::Good)] {
            // Of the 16 voices that follow, 14 end above the speed 1.
            let speed = |voice: usize| 0.5 + more * voice as f64;
            for plain in [false, true] {
                let mut start = new.clone();
                (0..N).for_each(|voice| start.move_to(voice, speed(voice), MOVE));
                let (mut with, mut without, mut after) = (vec![[0.0; N]; FRAMES], vec![[0.0; N]; FRAMES], vec![[0.0; N]; FRAMES - AT]);
                let (mut one, mut at) = (start.clone(), [0; N]);
                play(&mut one, &mut at, &mut with[..AT], plain);
                one.reset_voice(v);
                at[v] = 0;
                play(&mut one, &mut at, &mut with[AT..], plain);
                play(&mut start.clone(), &mut [0; N], &mut without, plain);
                let mut fresh = new.clone();
                (0..N).for_each(|voice| fresh.move_to(voice, speed(voice), 0));
                play(&mut fresh, &mut [0; N], &mut after, !plain);
                for other in (0..N).filter(|other| *other != v) {
                    assert_eq!(voice(&with, other), voice(&without, other), "{quality:?}, {N} voices: voice {other} was touched");
                }
                assert_eq!(voice(&with[AT..], v), voice(&after, v), "{quality:?}, {N} voices: voice {v} is not as new");
            }
        }
    }
    for_all_voices!(check);
}

/// A player begins again at the start of another recording, or at any place in it.
#[test]
fn restart_player() {
    fn check<const N: usize>()
    where
        Voices: Width<N>,
    {
        let v = 5 % N;
        let mut random = Random(4);
        let mut made = |length: usize, start: usize| Recording::new(&(0..length).map(|_| random.unit()).collect::<Vec<f32>>(), start, length, 8.0);
        let (first, second) = (made(3001, 700), made(2500, 9));
        let before = [&first; N];
        let mut behind = before;
        behind[v] = &second;
        let speed = |voice: usize| 0.5 + 0.45 * voice as f64;
        let play = |player: &mut Player<N>, recordings: &[&Recording; N], out: &mut [[f32; N]], plain: bool| {
            for (from, to) in pieces(out.len()) {
                if plain {
                    player.process_plain(recordings, &mut out[from..to]);
                } else {
                    player.process(recordings, &mut out[from..to]);
                }
            }
        };
        for quality in [Quality::Quick, Quality::Good] {
            let new = Player::<N>::new(quality, 1.0);
            for (plain, place) in [(false, 0), (true, 0), (false, 1234), (true, 1234)] {
                let mut start = new.clone();
                (0..N).for_each(|voice| start.move_to(voice, speed(voice), MOVE));
                let (mut with, mut without, mut after) = (vec![[0.0; N]; FRAMES], vec![[0.0; N]; FRAMES], vec![[0.0; N]; FRAMES - AT]);
                let mut one = start.clone();
                play(&mut one, &before, &mut with[..AT], plain);
                one.reset_voice(v);
                if place > 0 {
                    one.go_to(v, place);
                }
                play(&mut one, &behind, &mut with[AT..], plain);
                play(&mut start.clone(), &before, &mut without, plain);
                let mut fresh = new.clone();
                (0..N).for_each(|voice| fresh.move_to(voice, speed(voice), 0));
                fresh.go_to(v, place);
                play(&mut fresh, &behind, &mut after, !plain);
                for other in (0..N).filter(|other| *other != v) {
                    assert_eq!(voice(&with, other), voice(&without, other), "{quality:?}, {N} voices: voice {other} was touched");
                }
                assert_eq!(voice(&with[AT..], v), voice(&after, v), "{quality:?}, {N} voices, from {place}: voice {v} is not as new");
            }
        }
    }
    for_all_voices!(check);
}

/// `Head` and `Ears` give only a sum, and what a voice has sent into the filters behind the sum stays there. So the voice sounds with gain 0 until it is made
/// new: then nothing of it is in those filters, and only its own past could be heard. It must give the sum of a voice that has heard silence until now.
macro_rules! around {
    ($test:ident, $type:ident, $new:expr, $place:expr) => {
        #[test]
        fn $test() {
            fn check<const N: usize>()
            where
                Voices: Width<N>,
            {
                let v = 5 % N;
                let place = $place;
                for plain in [false, true] {
                    let sum = |heard: bool, restart: bool| {
                        let mut around: $type<N> = $new;
                        for voice in 0..N {
                            let gain = if voice == v { 0.0 } else { 0.5 };
                            around.move_to(voice, place(voice), gain, 0);
                            around.move_to(voice, place(voice + 3), gain, MOVE);
                        }
                        let mut input = noise::<N>();
                        if !heard {
                            input[..AT].iter_mut().for_each(|frame| frame[v] = 0.0);
                        }
                        let mut sum = vec![[0.0f32; 2]; FRAMES];
                        let mut add = |around: &mut $type<N>, from: usize, to: usize| {
                            for (a, b) in pieces(to - from) {
                                if plain {
                                    around.add_plain(&input[from + a..from + b], &mut sum[from + a..from + b]);
                                } else {
                                    around.add(&input[from + a..from + b], &mut sum[from + a..from + b]);
                                }
                            }
                        };
                        add(&mut around, 0, AT);
                        if restart {
                            around.reset_voice(v);
                        }
                        around.move_to(v, place(v + 3), 0.5, 0);
                        add(&mut around, AT, FRAMES);
                        sum.iter().flatten().map(|y| y.to_bits()).collect::<Vec<_>>()
                    };
                    let silent = sum(false, false);
                    assert_eq!(sum(true, true), silent, "{N} voices");
                    assert_ne!(sum(true, false), silent, "making it new changes nothing, so this shows nothing");
                }
            }
            for_all_voices!(check);
        }
    };
}

around!(restart_head, Head, Head::new(48000.0, 0.0875), |voice: usize| (voice as f64 * 0.7).sin());
around!(restart_ears, Ears, Ears::new(48000.0, Model::Ku100), |voice: usize| [(voice as f64 * 0.7).sin(), (voice as f64 * 0.7).cos(), 0.3]);

#[test]
#[should_panic]
fn restart_of_a_voice_that_is_not_there() {
    // Linked, where nothing else would notice the number.
    let mut compressor = Compressor::<4>::new(48000.0, CompressorSettings::default());
    compressor.link(true);
    compressor.reset_voice(4);
}
