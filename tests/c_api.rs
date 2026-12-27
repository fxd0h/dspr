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

        let voices: Vec<[f32; N]> = Random(4).block(0, 300);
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
fn wrong_calls_do_nothing() {
    unsafe {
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
