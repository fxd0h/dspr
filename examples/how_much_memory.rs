// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 fxd0h <weimaraner@gmail.com>

//! Tells how many bytes the types of this library ask for when they are made, and how many more a second one that shares the tables of the first.
//!
//!     cargo run --release --example how_much_memory

use dspr::*;
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

/// Counts what is asked for and given back.
struct Counting;
static HELD: AtomicUsize = AtomicUsize::new(0);

// SAFETY: hands everything on to the allocator of the system.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        HELD.fetch_add(layout.size(), Relaxed);
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
        HELD.fetch_sub(layout.size(), Relaxed);
        unsafe { System.dealloc(at, layout) }
    }
}
#[global_allocator]
static COUNTING: Counting = Counting;

/// What `make` made, and its size in KB.
fn made<T>(make: impl FnOnce() -> T) -> (T, f64) {
    let before = HELD.load(Relaxed);
    let made = make();
    (made, (HELD.load(Relaxed) - before + size_of::<T>()) as f64 / 1000.0)
}

fn tell<T>(name: &str, make: impl FnOnce() -> T) {
    println!("{name:<44} {:>9.1} KB", made(make).1);
}

/// The first one, and what each further voice takes that shares its tables.
fn tell_two<T, U>(name: &str, make: impl FnOnce() -> T, share: impl FnOnce(&T) -> U) {
    let (first, size) = made(make);
    println!("{name:<44} {size:>9.1} KB, each further voice {:.1} KB", made(|| share(&first)).1);
}

fn main() {
    println!("one voice:");
    tell("Biquad", || Biquad::<1>::new(design::low_pass(48000.0, 1000.0, 1.0)));
    tell("Limiter, 1.5 ms ahead", || Limiter::<1>::new(48000.0, -1.0, 0.0015, 0.1));
    tell("Delay, up to 48,000 samples", || Delay::<1>::new(48000, 100.0));
    tell("Reverb, size 1", || Reverb::<1>::new(48000.0, 1.0, 0.01, ReverbSettings::default()));
    tell("Head", || Head::<1>::new(48000.0, 0.0875));
    tell("Ears", || Ears::<1>::new(48000.0, Model::Ku100));
    tell("Ears, 16 voices", || Ears::<16>::new(48000.0, Model::Ku100));
    for quality in [Quality::Linear, Quality::Quick, Quality::Good, Quality::Fine] {
        tell_two(&format!("Resampler::new, {quality:?}, speed 1"), || Resampler::<1>::new(quality, 1.0), |first| first.sharing::<1>(1.0));
        if quality == Quality::Linear {
            continue;
        }
        for highest in [2.0, 4.7, 8.0] {
            let name = format!("Resampler::following, {quality:?}, to {highest}");
            tell_two(&name, || Resampler::<1>::following(quality, 1.0, highest), |first| first.sharing::<1>(1.0));
        }
        tell_two(&format!("Player, {quality:?}, any speed"), || Player::<1>::new(quality, 1.0), |first| first.sharing::<1>(1.0));
    }
    let sound = vec![0.5f32; 480_000];
    println!("a recording of 480,000 samples, {} KB:", 4 * sound.len() / 1000);
    for highest in [1.9, 3.8, 7.7, 8.0] {
        tell(&format!("Recording, a loop of all of it, to {highest}"), || Recording::new(&sound, 0, sound.len(), highest));
    }
}
