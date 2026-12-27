// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 fxd0h <weimaraner@gmail.com>

//! Nothing on the way of the sound asks for memory or gives it back.

use dspr::design::{self, SvfCoefficients};
use dspr::{frames, Biquad, Comb, Compressor, CompressorSettings, Curve, Delay, Effect, Envelope, Gain, Limiter, Mixer, OnePole, Svf, Voices, Width};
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
    let mut sum = vec![[0.0f32; 2]; 1000];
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
        mixer.add(block, &mut sum);
        mixer.add_plain(block, &mut sum);
        let effects: [&mut dyn Effect<N>; 9] =
            [&mut biquad, &mut one_pole, &mut envelope, &mut comb, &mut svf, &mut gain, &mut delay, &mut compressor, &mut limiter];
        for effect in effects {
            effect.process(block);
            effect.process_plain(block);
            let mut rest = planes.as_mut_slice();
            effect.process_planar(std::array::from_fn(|_| rest.split_off_mut(..777).unwrap()));
            effect.reset();
        }
        curve.read(block.as_flattened_mut());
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
