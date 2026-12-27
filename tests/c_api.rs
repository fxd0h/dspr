// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 fxd0h <weimaraner@gmail.com>

//! The C interface against the Rust one, by bits, and what it does with wrong calls.
#![cfg(feature = "c-api")]

mod common;
use common::*;
use dspr::c_api::*;
use dspr::design::{self, SvfCoefficients};
use dspr::*;
use std::ptr::{null, null_mut};

fn check<const N: usize>(handle: *mut dspr_effect, mut rust: impl Effect<N>) {
    let input: Vec<[f32; N]> = Random(8).block(0, 1000);
    let mut want = input.clone();
    rust.process(&mut want);
    unsafe {
        assert_eq!(dspr_voices(handle), N);
        let mut got = input.clone();
        dspr_process(handle, got.as_mut_ptr().cast(), 1000);
        assert_same("process", &got, &want);
        rust.reset();
        dspr_reset(handle);
        want = input.clone();
        rust.process(&mut want);
        got = input.clone();
        dspr_process_plain(handle, got.as_mut_ptr().cast(), 1000);
        assert_same("plain", &got, &want);
        rust.reset();
        dspr_reset(handle);
        want = input.clone();
        rust.process(&mut want);
        let mut planes: Vec<Vec<f32>> = (0..N).map(|v| input.iter().map(|frame| frame[v]).collect()).collect();
        let pointers: Vec<*mut f32> = planes.iter_mut().map(|p| p.as_mut_ptr()).collect();
        dspr_process_planar(handle, pointers.as_ptr(), 1000);
        got = (0..1000).map(|n| std::array::from_fn(|v| planes[v][n])).collect();
        assert_same("planar", &got, &want);
        dspr_free(handle);
    }
}

fn all<const N: usize>()
where
    Voices: Width<N>,
{
    unsafe {
        let last = N - 1;
        let (one, two) = (design::low_pass(48000.0, 500.0, 1.0), design::peak(48000.0, 900.0, 1.0, 5.0));
        let handle = dspr_biquad_new(N, one);
        assert!(dspr_biquad_set(handle, last, two) && !dspr_biquad_set(handle, N, two) && !dspr_link(handle, true));
        let mut rust = Biquad::<N>::new(one);
        rust.set(last, two);
        check(handle, rust);

        let (one, two) = (design::one_pole_low_pass(48000.0, 500.0), design::one_pole_low_pass(48000.0, 50.0));
        let handle = dspr_one_pole_new(N, one);
        assert!(dspr_one_pole_set(handle, last, two));
        let mut rust = OnePole::<N>::new(one);
        rust.set(last, two);
        check(handle, rust);

        let handle = dspr_envelope_new(N, 48000.0, 0.01, 0.1);
        assert!(dspr_envelope_set(handle, last, 44100.0, 0.02, 0.2));
        let mut rust = Envelope::<N>::new(48000.0, 0.01, 0.1);
        rust.set(last, 44100.0, 0.02, 0.2);
        check(handle, rust);

        let handle = dspr_comb_new(N, 500, 20.5, 0.5);
        assert!(dspr_comb_set(handle, last, 499.0, -0.5));
        let mut rust = Comb::<N>::new(500, 20.5, 0.5);
        rust.set(last, 499.0, -0.5);
        check(handle, rust);

        let (one, two) = (SvfCoefficients::notch(48000.0, 500.0, 1.0), SvfCoefficients::low_shelf(48000.0, 900.0, 1.0, 5.0));
        let handle = dspr_svf_new(N, one);
        assert!(dspr_svf_move_to(handle, last, two, 700));
        let mut rust = Svf::<N>::new(one);
        rust.move_to(last, two, 700);
        check(handle, rust);

        let handle = dspr_gain_new(N, 0.5);
        assert!(dspr_gain_move_to(handle, last, 2.0, 700));
        let mut rust = Gain::<N>::new(0.5);
        rust.move_to(last, 2.0, 700);
        check(handle, rust);

        let handle = dspr_delay_new(N, 500, 20.5);
        assert!(dspr_delay_move_to(handle, last, 400.0, 700));
        let mut rust = Delay::<N>::new(500, 20.5);
        rust.move_to(last, 400.0, 700);
        check(handle, rust);

        let (one, two) = (CompressorSettings::default(), CompressorSettings { ratio: 20.0, ..Default::default() });
        let handle = dspr_compressor_new(N, 48000.0, one);
        assert!(dspr_compressor_set(handle, last, 48000.0, two) && dspr_link(handle, true));
        let mut rust = Compressor::<N>::new(48000.0, one);
        rust.set(last, 48000.0, two);
        rust.link(true);
        check(handle, rust);

        let handle = dspr_limiter_new(N, 48000.0, -6.0, 0.001, 0.1);
        assert!(dspr_limiter_set(handle, last, 48000.0, -9.0, 0.2) && dspr_link(handle, true));
        let mut rust = Limiter::<N>::new(48000.0, -6.0, 0.001, 0.1);
        rust.set(last, 48000.0, -9.0, 0.2);
        rust.link(true);
        assert_eq!(dspr_latency(handle), rust.latency());
        check(handle, rust);

        let handle = dspr_all_pass_new(N, 500, 20, 0.5);
        assert!(dspr_all_pass_set(handle, last, 499, -0.5) && !dspr_all_pass_set(handle, N, 5, 0.0));
        let mut rust = AllPass::<N>::new(500, 20, 0.5);
        rust.set(last, 499, -0.5);
        check(handle, rust);

        let (one, two) = (ReverbSettings::default(), ReverbSettings { time: 0.2, other_side: true, ..Default::default() });
        let handle = dspr_reverb_new(N, 8000.0, 0.2, 0.001, one);
        assert!(dspr_reverb_move_to(handle, last, two, 700));
        let mut rust = Reverb::<N>::new(8000.0, 0.2, 0.001, one);
        rust.move_to(last, two, 700);
        check(handle, rust);

        let voices: Vec<[f32; N]> = Random(4).block(0, 300);

        let mut sums = [vec![[0.5f32; 6]; 300], vec![[0.5f32; 6]; 300]];
        let gains = [0.1, 0.2, 0.3, 0.4, 0.5, 0.6];
        let matrix = dspr_matrix_new(N, 6, [0.5; 6].as_ptr());
        assert!(dspr_matrix_move_to(matrix, last, gains.as_ptr(), 100) && !dspr_matrix_move_to(matrix, N, gains.as_ptr(), 0));
        dspr_matrix_add(matrix, voices.as_ptr().cast(), sums[0].as_mut_ptr().cast(), 300);
        dspr_matrix_free(matrix);
        let mut rust = Matrix::<N, 6>::new([0.5; 6]);
        rust.move_to(last, gains, 100);
        rust.add(&voices, &mut sums[1]);
        assert_same("matrix", &sums[0], &sums[1]);

        let mut sums = [vec![[0.5f32; 2]; 300], vec![[0.5f32; 2]; 300]];
        let head = dspr_head_new(N, 48000.0, 0.09);
        let mut rust = Head::<N>::new(48000.0, 0.09);
        for _ in 0..2 {
            assert!(dspr_head_move_to(head, last, 0.7, 0.5, 100) && !dspr_head_move_to(head, N, 0.0, 1.0, 0));
            dspr_head_add(head, voices.as_ptr().cast(), sums[0].as_mut_ptr().cast(), 300);
            rust.move_to(last, 0.7, 0.5, 100);
            rust.add(&voices, &mut sums[1]);
            assert_same("head", &sums[0], &sums[1]);
            dspr_head_reset(head);
            rust.reset();
        }
        dspr_head_free(head);

        let ears = dspr_ears_new(N, 48000.0, 1);
        let mut rust = Ears::<N>::new(48000.0, Model::Kemar);
        let (mut toward, x, y, z) = ([0.0; 3], [1.0, 0.0, 0.2], [0.0, 1.0, 0.0], [2.0, 3.0, 4.0]);
        dspr_direction(&x, &y, &x, &z, &mut toward);
        assert_eq!(toward, space::direction(x, y, x, z));
        for _ in 0..2 {
            assert!(dspr_ears_move_to(ears, last, &toward, 0.5, 100) && !dspr_ears_move_to(ears, N, &toward, 1.0, 0));
            dspr_ears_add(ears, voices.as_ptr().cast(), sums[0].as_mut_ptr().cast(), 300);
            rust.move_to(last, toward, 0.5, 100);
            rust.add(&voices, &mut sums[1]);
            assert_same("ears", &sums[0], &sums[1]);
            dspr_ears_reset(ears);
            rust.reset();
        }
        let (filters, mut rust_filters) = (dspr_ear_filters_new(48000.0, 1), EarFilters::new(48000.0, Model::Kemar));
        for _ in 0..2 {
            let mut buses = [vec![[0.0f32; 16]; 300], vec![[0.0f32; 16]; 300]];
            dspr_ears_add_to_buses(ears, voices.as_ptr().cast(), buses[0].as_mut_ptr().cast(), 300);
            rust.add_to_buses(&voices, &mut buses[1]);
            assert_same("buses", &buses[0], &buses[1]);
            dspr_ear_filters_add(filters, buses[0].as_ptr().cast(), sums[0].as_mut_ptr().cast(), 300);
            rust_filters.add(&buses[1], &mut sums[1]);
            assert_same("filters", &sums[0], &sums[1]);
            dspr_ear_filters_reset(filters);
            rust_filters.reset();
        }
        dspr_ear_filters_free(filters);
        dspr_ears_free(ears);

        let sound: Vec<f32> = Random(5).block::<1>(0, 200).into_iter().flatten().collect();
        for (number, quality) in [Quality::Linear, Quality::Cubic, Quality::Quick, Quality::Good, Quality::Fine].into_iter().enumerate() {
            for (c, mut rust) in [
                (dspr_resampler_new(N, number as u32, 0.9), Resampler::<N>::new(quality, 0.9)),
                (dspr_resampler_new_following(N, number as u32, 0.9, 4.7), Resampler::following(quality, 0.9, 4.7)),
            ] {
                assert!(dspr_resampler_move_to(c, last, 1.5, 50) && !dspr_resampler_move_to(c, N, 1.0, 0));
                rust.move_to(last, 1.5, 50);
                assert_eq!((dspr_resampler_needs(c, last, 77), dspr_resampler_needs(c, N, 77)), (rust.needs(last, 77), 0));
                assert_eq!(dspr_resampler_ahead(c), rust.ahead());
                let mut sounds = [dspr_sound { samples: sound.as_ptr(), length: 200, loop_start: 0, loop_end: 0 }; N];
                let mut looped = [Looped::once(&sound); N];
                (sounds[last].loop_start, sounds[last].loop_end) = (30, 99);
                (looped[last].start, looped[last].end) = (30, 99);
                for _ in 0..2 {
                    let (mut at, mut a, mut b) = ([[0; N]; 2], vec![[0.0f32; N]; 300], vec![[0.0f32; N]; 300]);
                    dspr_resampler_process(c, sounds.as_ptr(), at[0].as_mut_ptr(), a.as_mut_ptr().cast(), 300);
                    rust.process_loops(&looped, &mut at[1], &mut b);
                    assert_same("resampler", &a, &b);
                    assert_eq!(at[0], at[1]);
                    dspr_resampler_reset(c);
                    rust.reset();
                }
                let other = dspr_resampler_sharing(c, 2, 3.0);
                dspr_resampler_free(c);
                let (mut at, mut a, mut b) = ([[0; 2]; 2], vec![[0.0f32; 2]; 300], vec![[0.0f32; 2]; 300]);
                dspr_resampler_process(other, [sounds[last]; 2].as_ptr(), at[0].as_mut_ptr(), a.as_mut_ptr().cast(), 300);
                rust.sharing::<2>(3.0).process_loops(&[looped[last]; 2], &mut at[1], &mut b);
                assert_same("sharing", &a, &b);
                dspr_resampler_free(other);
            }
            let sounds = [(0, 0), (30, 99)].map(|(start, end)| dspr_sound { samples: sound.as_ptr(), length: 200, loop_start: start, loop_end: end });
            let c_recordings = sounds.map(|sound| dspr_recording_new(&sound, 4.7));
            let recordings = [Recording::new(&sound, 0, 0, 4.7), Recording::new(&sound, 30, 99, 4.7)];
            let c = dspr_player_new(N, number as u32, 0.9);
            let mut rust = Player::<N>::new(quality, 0.9);
            assert!(dspr_player_move_to(c, last, 4.5, 50) && !dspr_player_move_to(c, N, 1.0, 0));
            rust.move_to(last, 4.5, 50);
            assert!(dspr_player_go_to(c, 0, 17) && !dspr_player_go_to(c, N, 1));
            rust.go_to(0, 17);
            let chosen: [usize; N] = std::array::from_fn(|v| (v + 1) % 2);
            let list = chosen.map(|k| c_recordings[k].cast_const());
            for _ in 0..2 {
                let (mut a, mut b) = (vec![[0.0f32; N]; 900], vec![[0.0f32; N]; 900]);
                dspr_player_process(c, list.as_ptr(), a.as_mut_ptr().cast(), 900);
                rust.process(&chosen.map(|k| &recordings[k]), &mut b);
                assert_same("player", &a, &b);
                for v in 0..N {
                    let place = dspr_player_place(c, v);
                    assert_eq!((place, dspr_player_speed(c, v)), (rust.place(v), rust.speed(v)));
                    let recording = &recordings[chosen[v]];
                    assert_eq!(dspr_recording_sample_at(c_recordings[chosen[v]], place), recording.sample_at(place));
                    assert_eq!(dspr_recording_samples(c_recordings[chosen[v]]), recording.samples());
                }
                let place = rust.place(0) + 12345;
                assert!(dspr_player_go_to_place(c, last, place) && !dspr_player_go_to_place(c, N, 1));
                rust.go_to_place(last, place);
                assert_eq!((dspr_player_place(c, N), dspr_player_speed(c, N)), (0, 0.0));
                for (c_recording, recording) in c_recordings.iter().zip(&recordings) {
                    assert_eq!(dspr_player_ended(c, last, *c_recording), rust.ended(last, recording));
                }
            }
            let other = dspr_player_sharing(c, 1, 2.0);
            dspr_player_free(c);
            let (mut a, mut b) = ([[0.0f32; 1]; 90], [[0.0f32; 1]; 90]);
            dspr_player_process(other, &c_recordings[1].cast_const(), a.as_mut_ptr().cast(), 90);
            rust.sharing::<1>(2.0).process(&[&recordings[1]], &mut b);
            assert_same("sharing", &a, &b);
            dspr_player_free(other);
            c_recordings.into_iter().for_each(|recording| dspr_recording_free(recording));
        }

        let mut sums = [vec![[0.5f32; 2]; 300], vec![[0.5f32; 2]; 300]];
        let mixer = dspr_mixer_new(N, 0.5, 0.25);
        let mut gains = [0.0; 2];
        dspr_pan(0.3, &mut gains);
        assert_eq!(gains, pan(0.3));
        assert!(dspr_mixer_move_to(mixer, last, gains[0], gains[1], 100) && !dspr_mixer_move_to(mixer, N, 1.0, 1.0, 0));
        dspr_mixer_add(mixer, voices.as_ptr().cast(), sums[0].as_mut_ptr().cast(), 300);
        let mut rust = Mixer::<N>::new([0.5, 0.25]);
        rust.move_to(last, gains, 100);
        rust.add(&voices, &mut sums[1]);
        assert_same("mixer", &sums[0], &sums[1]);
        dspr_mixer_free(mixer);
    }
}

#[test]
fn c_gives_the_bits_of_rust() {
    all::<1>();
    all::<2>();
    all::<4>();
    all::<8>();
    all::<16>();
    let points = [[0.0, 1.0], [1.0, 0.0], [2.0, 5.0]];
    let controls = [[0.5, 0.1], [1.9, 0.2]];
    for (c, rust) in [(controls.as_ptr(), Curve::new(&points, &controls)), (null(), Curve::lines(&points))] {
        let mut blocks = [[0; 99]; 2].map(|_| std::array::from_fn::<f32, 99, _>(|n| n as f32 / 40.0));
        unsafe {
            let curve = dspr_curve_new(points.as_ptr(), 3, c);
            dspr_curve_read(curve, blocks[0].as_mut_ptr(), 99);
            dspr_curve_free(curve);
        }
        rust.unwrap().read(&mut blocks[1]);
        assert_eq!(blocks[0], blocks[1]);
    }
}

#[test]
fn c_converts_and_places_as_rust_does() {
    let from: Vec<f32> = Random(6).block::<1>(1, 100).into_iter().flatten().collect();
    macro_rules! same {
        ($to_c:ident $to:ident $from_c:ident $from:ident $zero:expr) => {
            let (mut a, mut b, mut c, mut d) = ([$zero; 100], [$zero; 100], [0f32; 100], [0f32; 100]);
            unsafe {
                $to_c(from.as_ptr(), a.as_mut_ptr(), 100);
                $from_c(a.as_ptr(), c.as_mut_ptr(), 100);
                $to_c(from.as_ptr(), null_mut(), 100);
                $from_c(null(), c.as_mut_ptr(), 100);
            }
            samples::$to(&from, &mut b);
            samples::$from(&b, &mut d);
            assert!(a == b && c == d);
        };
    }
    same!(dspr_to_i16 to_i16 dspr_from_i16 from_i16 0i16);
    same!(dspr_to_i24 to_i24 dspr_from_i24 from_i24 [0u8; 3]);
    same!(dspr_to_i24_in_32 to_i24_in_32 dspr_from_i24_in_32 from_i24_in_32 0i32);
    use space::{doppler, Distance, Fall};
    for (n, fall) in [Fall::Inverse, Fall::Linear, Fall::Power].into_iter().enumerate() {
        assert_eq!(dspr_distance_gain(n as u32, 2.0, 50.0, 0.7, 9.0), Distance { fall, nearest: 2.0, farthest: 50.0, rolloff: 0.7 }.gain(9.0));
    }
    assert_eq!(dspr_distance_gain(3, 2.0, 50.0, 0.7, 9.0), 1.0);
    let [a, b, c, d] = [[1.0, 2.0, 3.0], [4.0, 5.0, 6.0], [7.0, 8.0, 10.0], [-3.0, 2.0, 1.0]];
    assert_eq!(unsafe { dspr_doppler(343.0, &a, &b, &c, &d) }, doppler(343.0, a, b, c, d));
    assert_eq!(unsafe { dspr_doppler(343.0, null(), &b, &c, &d) }, 1.0);
}

#[test]
fn wrong_calls_do_nothing() {
    unsafe {
        let gains = [0.0f32; 8];
        for voices in [0, 3, 32] {
            assert!(dspr_matrix_new(voices, 2, gains.as_ptr()).is_null());
            assert!(dspr_head_new(voices, 48000.0, 0.1).is_null());
            assert!(dspr_resampler_new(voices, 0, 1.0).is_null());
        }
        assert!(dspr_matrix_new(1, 3, gains.as_ptr()).is_null() && dspr_matrix_new(1, 2, null()).is_null() && dspr_resampler_new(1, 5, 1.0).is_null());
        let (none, mut at, mut frames) = (null_mut(), [0; 1], [0.0; 4]);
        assert!(!dspr_matrix_move_to(none, 0, gains.as_ptr(), 0));
        dspr_matrix_add(none, gains.as_ptr(), frames.as_mut_ptr(), 1);
        dspr_matrix_free(none);
        assert!(!dspr_head_move_to(null_mut(), 0, 0.0, 0.0, 0));
        dspr_head_add(null_mut(), gains.as_ptr(), frames.as_mut_ptr(), 1);
        dspr_head_reset(null_mut());
        dspr_head_free(null_mut());
        assert!(dspr_ears_new(3, 48000.0, 0).is_null() && dspr_ears_new(1, 48000.0, 2).is_null());
        assert!(!dspr_ears_move_to(null_mut(), 0, &[0.0; 3], 0.0, 0));
        dspr_ears_add(null_mut(), gains.as_ptr(), frames.as_mut_ptr(), 1);
        dspr_ears_add_to_buses(null_mut(), gains.as_ptr(), frames.as_mut_ptr(), 1);
        assert!(dspr_ear_filters_new(48000.0, 2).is_null());
        dspr_ear_filters_add(null_mut(), gains.as_ptr(), frames.as_mut_ptr(), 1);
        dspr_ear_filters_reset(null_mut());
        dspr_ear_filters_free(null_mut());
        dspr_ears_reset(null_mut());
        dspr_ears_free(null_mut());
        dspr_direction(null(), &[0.0; 3], &[0.0; 3], &[0.0; 3], null_mut());
        assert!(!dspr_resampler_move_to(null_mut(), 0, 1.0, 0));
        assert_eq!((dspr_resampler_needs(null(), 0, 9), dspr_resampler_ahead(null())), (0, 0));
        dspr_resampler_process(null_mut(), null(), at.as_mut_ptr(), frames.as_mut_ptr(), 4);
        dspr_resampler_reset(null_mut());
        dspr_resampler_free(null_mut());
        assert!(dspr_resampler_new_following(3, 0, 1.0, 2.0).is_null() && dspr_resampler_new_following(1, 5, 1.0, 2.0).is_null());
        assert!(dspr_resampler_sharing(null(), 1, 1.0).is_null() && dspr_player_sharing(null(), 1, 1.0).is_null());
        assert!(dspr_player_new(3, 0, 1.0).is_null() && dspr_player_new(1, 5, 1.0).is_null() && dspr_recording_new(null(), 1.0).is_null());
        assert!(dspr_recording_new(&dspr_sound { samples: null(), length: 1 << 28, loop_start: 0, loop_end: 0 }, 1.0).is_null());
        assert!(!dspr_player_move_to(null_mut(), 0, 1.0, 0) && !dspr_player_go_to(null_mut(), 0, 0) && !dspr_player_ended(null(), 0, null()));
        assert!(!dspr_player_go_to_place(null_mut(), 0, 0) && dspr_player_place(null(), 0) == 0 && dspr_player_speed(null(), 0) == 0.0);
        assert!(dspr_recording_samples(null()) == 0 && dspr_recording_sample_at(null(), 1 << 32) == 0.0);
        dspr_player_process(null_mut(), null(), frames.as_mut_ptr(), 4);
        let player = dspr_player_new(1, 2, 1.0);
        dspr_player_process(player, null(), frames.as_mut_ptr(), 4);
        dspr_player_process(player, [null()].as_ptr(), frames.as_mut_ptr(), 4);
        assert!(!dspr_player_ended(player, 0, null()));
        dspr_player_free(player);
        dspr_player_free(null_mut());
        dspr_recording_free(null_mut());
        let resampler = dspr_resampler_new(1, 1, 1.0);
        dspr_resampler_process(resampler, null(), at.as_mut_ptr(), frames.as_mut_ptr(), 4);
        let empty = dspr_sound { samples: null(), length: 9, loop_start: 0, loop_end: 9 };
        dspr_resampler_process(resampler, &empty, at.as_mut_ptr(), frames.as_mut_ptr(), 4);
        dspr_resampler_free(resampler);
        assert_eq!((at, frames), ([0], [0.0; 4]));

        for voices in [0, 3, 5, 32, usize::MAX] {
            assert!(dspr_gain_new(voices, 1.0).is_null() && dspr_mixer_new(voices, 1.0, 1.0).is_null());
        }
        let mut block = [1.0f32; 8];
        dspr_process(null_mut(), block.as_mut_ptr(), 4);
        let gain = dspr_gain_new(2, 0.0);
        dspr_process(gain, null_mut(), 4);
        dspr_process_planar(gain, null(), 4);
        dspr_process_planar(gain, [block.as_mut_ptr(), null_mut()].as_ptr(), 4);
        assert_eq!(block, [1.0; 8]);
        assert!(!dspr_gain_move_to(null_mut(), 0, 1.0, 0) && !dspr_delay_move_to(gain, 0, 1.0, 0));
        assert_eq!((dspr_voices(null()), dspr_latency(null())), (0, 0));
        assert!(dspr_curve_new(null(), 3, null()).is_null() && dspr_curve_new([[1.0f32, 0.0], [0.0, 0.0]].as_ptr(), 2, null()).is_null());
        dspr_curve_read(null(), block.as_mut_ptr(), 8);
        dspr_mixer_add(null_mut(), block.as_ptr(), block.as_mut_ptr(), 1);
        dspr_free(gain);
        dspr_free(null_mut());
        dspr_reset(null_mut());
        dspr_mixer_free(null_mut());
        dspr_curve_free(null_mut());
    }
}

#[test]
fn c_makes_one_voice_new() {
    unsafe {
        let settings = design::low_pass(48000.0, 300.0, 2.0);
        let (handle, mut rust) = (dspr_biquad_new(4, settings), Biquad::<4>::new(settings));
        let mut c: [[f32; 4]; 64] = core::array::from_fn(|n| [(n % 7) as f32; 4]);
        let mut r = c;
        dspr_process(handle, c.as_mut_ptr().cast(), 64);
        rust.process(&mut r);
        assert!(dspr_reset_voice(handle, 1) && !dspr_reset_voice(handle, 4) && !dspr_reset_voice(null_mut(), 0));
        rust.reset_voice(1);
        dspr_process(handle, c.as_mut_ptr().cast(), 64);
        rust.process(&mut r);
        assert_eq!(c, r);
        dspr_free(handle);

        let mixer = dspr_mixer_new(2, 1.0, 1.0);
        let matrix = dspr_matrix_new(2, 2, [1.0f32; 2].as_ptr());
        let head = dspr_head_new(2, 48000.0, 0.09);
        let ears = dspr_ears_new(2, 48000.0, 0);
        let resampler = dspr_resampler_new(2, 3, 1.0);
        assert!(dspr_mixer_reset_voice(mixer, 1) && !dspr_mixer_reset_voice(mixer, 2) && !dspr_mixer_reset_voice(null_mut(), 0));
        assert!(dspr_matrix_reset_voice(matrix, 1) && !dspr_matrix_reset_voice(matrix, 2) && !dspr_matrix_reset_voice(null_mut(), 0));
        assert!(dspr_head_reset_voice(head, 1) && !dspr_head_reset_voice(head, 2) && !dspr_head_reset_voice(null_mut(), 0));
        assert!(dspr_ears_reset_voice(ears, 1) && !dspr_ears_reset_voice(ears, 2) && !dspr_ears_reset_voice(null_mut(), 0));
        assert!(dspr_resampler_reset_voice(resampler, 1) && !dspr_resampler_reset_voice(resampler, 2) && !dspr_resampler_reset_voice(null_mut(), 0));
        let sound = dspr_sound { samples: [0.5f32, -0.25, 0.125, 0.75].as_ptr(), length: 4, loop_start: 0, loop_end: 4 };
        let recording = dspr_recording_new(&sound, 2.0);
        let player = dspr_player_new(2, 2, 0.7);
        let (mut first, mut second) = ([[0.0f32; 2]; 33], [[0.0f32; 2]; 33]);
        dspr_player_process(player, [recording.cast_const(); 2].as_ptr(), first.as_mut_ptr().cast(), 33);
        assert!(dspr_player_reset_voice(player, 1) && !dspr_player_reset_voice(player, 2) && !dspr_player_reset_voice(null_mut(), 0));
        dspr_player_process(player, [recording.cast_const(); 2].as_ptr(), second.as_mut_ptr().cast(), 33);
        assert!(first.iter().zip(&second).all(|(a, b)| a[1] == b[1]) && first.iter().zip(&second).any(|(a, b)| a[0] != b[0]));
        dspr_player_free(player);
        dspr_recording_free(recording);
        dspr_mixer_free(mixer);
        dspr_matrix_free(matrix);
        dspr_head_free(head);
        dspr_ears_free(ears);
        dspr_resampler_free(resampler);
    }
}
