// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 fxd0h <weimaraner@gmail.com>

//! Nothing on the way of the sound asks for memory or gives it back.

use dspr::{design, frames, Biquad, Comb, Curve, Effect, Envelope, OnePole, Voices, Width};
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
    let curve = Curve::lines(&[[0.0, 0.0], [1.0, 1.0]]).unwrap();
    let count = calls(|| {
        let block = frames::of::<N>(&mut sound);
        biquad.set(0, design::peak(48000.0, 500.0, 1.0, 3.0));
        one_pole.set(0, design::one_pole_low_pass(48000.0, 200.0));
        envelope.set(0, 48000.0, 0.2, 0.3);
        comb.set(0, 4999.0, 0.4);
        let effects: [&mut dyn Effect<N>; 4] = [&mut biquad, &mut one_pole, &mut envelope, &mut comb];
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
