// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 fxd0h <weimaraner@gmail.com>

//! Nothing on the way of the sound asks for memory or gives it back.

use dspr::design::{self, SvfCoefficients};
use dspr::*;
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

thread_local!(static CALLS: Cell<usize> = const { Cell::new(0) });

struct Counting;
// SAFETY: hands everything to the system's allocator.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        CALLS.with(|calls| calls.set(calls.get() + 1));
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
        CALLS.with(|calls| calls.set(calls.get() + 1));
        unsafe { System.dealloc(at, layout) }
    }
}
#[global_allocator]
static ALLOCATOR: Counting = Counting;

fn calls(work: impl FnOnce()) -> usize {
    let before = CALLS.get();
    work();
    CALLS.get() - before
}

fn all<const N: usize>()
where
    Voices: Width<N>,
{
    let mut sound = vec![0.5f32; N * 1000];
    let mut planes = vec![0.5f32; N * 777];
    let mut biquad = Biquad::<N>::new(design::low_pass(48000.0, 100.0, 1.0));
    let mut one_pole = OnePole::<N>::new(design::one_pole_low_pass(48000.0, 100.0));
    let mut envelope = Envelope::<N>::new(48000.0, 0.1, 0.1);
    let mut comb = Comb::<N>::new(5000, 300.5, 0.5);
    let mut svf = Svf::<N>::new(SvfCoefficients::low_pass(48000.0, 100.0, 1.0));
    let mut gain = Gain::<N>::new(1.0);
    let mut delay = Delay::<N>::new(5000, 300.5);
    let mut compressor = Compressor::<N>::new(48000.0, CompressorSettings::default());
    let mut limiter = Limiter::<N>::new(48000.0, -1.0, 0.001, 0.1);
    let mut mixer = Mixer::<N>::new([1.0, 0.5]);
    let mut all_pass = AllPass::<N>::new(5000, 300, 0.5);
    let mut reverb = Reverb::<N>::new(48000.0, 1.0, 0.01, ReverbSettings::default());
    let mut resampler = Resampler::<N>::new(Quality::Good, 1.0);
    let (mut following, mut player) = (Resampler::<N>::following(Quality::Good, 1.0, 4.7), Player::<N>::new(Quality::Good, 1.0));
    let recording = Recording::new(&[0.5; 777], 100, 700, 4.7);
    let mut head = Head::<N>::new(48000.0, 0.0875);
    let mut ears = Ears::<N>::new(48000.0, Model::Kemar);
    let (mut filters, mut buses) = (EarFilters::new(48000.0, Model::Kemar), vec![[0.0f32; 16]; 1000]);
    let input = vec![0.5f32; 3000];
    let mut sum = vec![[0.0f32; 2]; 1000];
    let mut loudness = Loudness::<N>::new(LoudnessSettings { step: 100, ..LoudnessSettings::BS1770_48000 }, [1.0; N]);
    let curve = Curve::lines(&[[0.0, 0.0], [1.0, 1.0]]).unwrap();
    let count = calls(|| {
        let block = frames::of::<N>(&mut sound);
        biquad.set(0, design::peak(48000.0, 500.0, 1.0, 3.0));
        one_pole.set(0, design::one_pole_low_pass(48000.0, 200.0));
        envelope.set(0, 48000.0, 0.2, 0.3);
        comb.set(0, 4999.0, 0.4);
        svf.move_to(0, SvfCoefficients::high_pass(48000.0, 500.0, 1.0), 300);
        gain.move_to(0, 0.5, 300);
        delay.move_to(0, 4999.0, 300);
        compressor.link(true);
        compressor.set(0, 48000.0, CompressorSettings { ratio: 9.0, ..Default::default() });
        limiter.link(true);
        limiter.set(0, 48000.0, -2.0, 0.3);
        mixer.move_to(0, [0.0, 1.0], 300);
        all_pass.set(0, 4999, 0.4);
        reverb.move_to(0, ReverbSettings { time: 3.0, ..Default::default() }, 300);
        resampler.move_to(0, 2.0, 300);
        resampler.process(&[&input; N], block);
        resampler.process_plain(&[&input[..100]; N], block);
        resampler.reset_voice(0);
        following.reset_voice(0);
        player.reset_voice(0);
        resampler.reset();
        following.move_to(0, 4.7, 300);
        following.process(&[&input; N], block);
        following.process_plain(&[&input; N], block);
        player.move_to(0, 4.7, 300);
        player.process(&[&recording; N], block);
        player.process_plain(&[&recording; N], block);
        player.go_to(0, 9);
        head.move_to(0, 1.0, 0.5, 300);
        head.add(block, &mut sum);
        head.add_plain(block, &mut sum);
        head.reset_voice(0);
        head.reset();
        ears.move_to(0, space::direction([0.0; 3], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [1.0; 3]), 0.5, 300);
        ears.add(block, &mut sum);
        ears.add_plain(block, &mut sum);
        ears.add_to_buses(&block[..1000], &mut buses);
        ears.add_to_buses_plain(&block[..1000], &mut buses);
        filters.add(&buses, &mut sum);
        filters.add_plain(&buses, &mut sum);
        filters.reset();
        ears.reset_voice(0);
        ears.reset();
        mixer.add(block, &mut sum);
        mixer.add_plain(block, &mut sum);
        mixer.reset_voice(0);
        biquad.reset_voice(0);
        one_pole.reset_voice(0);
        envelope.reset_voice(0);
        comb.reset_voice(0);
        svf.reset_voice(0);
        gain.reset_voice(0);
        delay.reset_voice(0);
        compressor.reset_voice(0);
        limiter.reset_voice(0);
        all_pass.reset_voice(0);
        reverb.reset_voice(0);
        let effects: [&mut dyn Effect<N>; 11] =
            [&mut biquad, &mut one_pole, &mut envelope, &mut comb, &mut svf, &mut gain, &mut delay, &mut compressor, &mut limiter, &mut all_pass, &mut reverb];
        for effect in effects {
            effect.process(block);
            effect.process_plain(block);
            let mut rest = planes.as_mut_slice();
            effect.process_planar(std::array::from_fn(|_| rest.split_off_mut(..777).unwrap()));
            effect.reset();
        }
        curve.read(block.as_flattened_mut());
        loudness.set_weight(0, 0.5);
        loudness.measure(block);
        loudness.measure_plain(block);
        let mut channels = planes.chunks(777);
        loudness.measure_planar(std::array::from_fn(|_| channels.next().unwrap()));
        std::hint::black_box((loudness.momentary(), loudness.short_term(), loudness.integrated(), loudness.range()));
        loudness.reset_voice(0);
        loudness.reset();
    });
    assert_eq!(count, 0, "{N} voices");
}

#[test]
fn processing_does_not_allocate() {
    assert!(calls(|| drop(std::hint::black_box(vec![1u8]))) == 2, "the counter does not count");
    all::<1>();
    all::<2>();
    all::<4>();
    all::<8>();
    all::<16>();
}

#[cfg(all(feature = "block", target_arch = "aarch64"))]
#[test]
fn block_functions_do_not_allocate() {
    use dspr::block::{biquad, cascade, comb, curve, envelope, one_pole};
    let c = design::low_pass(48000.0, 100.0, 1.0);
    let level = envelope::Settings { attack: 0.9, release: 0.99, floor: 0.0 };
    let (points, controls) = ([[0.0, 0.0], [0.5, 0.2], [1.0, 1.0]], [[0.2, 0.1], [0.8, 0.2]]);
    let (mut x, mut s, mut rings) = ([[0.5f32; 256]; 8], [[0.0f32; 4]; 8], [[0u16; 8]; 8]);
    let count = calls(|| {
        biquad::plain(&mut x[0], &c, &mut s[0]);
        biquad::fast(&mut x[0], &c, &mut s[0]);
        biquad::voices(x.each_mut(), &[c; 8], s.each_mut());
        cascade::plain(&mut x[0], &c, &mut s[0]);
        cascade::fast(&mut x[0], &c, &mut s[0]);
        cascade::voices(x.each_mut(), &[c; 8], s.each_mut());
        one_pole::plain(&mut x[0], 0.1, -0.9, &mut s[0]);
        one_pole::fast(&mut x[0], 0.1, -0.9, &mut s[0]);
        one_pole::voices(x.each_mut(), &[0.1; 8], &[-0.9; 8], s.each_mut());
        envelope::plain(&mut x[0], &level, &mut s[0]);
        envelope::fast(&mut x[0], &level, &mut s[0]);
        envelope::voices(x.each_mut(), &[level; 8], s.each_mut());
        comb::plain(&mut x[0], 2.5, 0.5, &mut rings[0]);
        comb::fast(&mut x[0], 2.5, 0.5, &mut rings[0]);
        comb::voices(x.each_mut(), &[2.5; 8], &[0.5; 8], rings.each_mut());
        comb::voices(x.each_mut(), &std::array::from_fn(|v| v as f32), &[0.5; 8], rings.each_mut());
        let curve = curve::Curve::new(&points, &controls).unwrap();
        x[0][0] = curve::plain(&curve, 0.3) + curve::fast(&curve, 0.3) + curve::arc(points[0], controls[0], points[1], 0.3);
    });
    assert_eq!(count, 0);
}
