// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 fxd0h <weimaraner@gmail.com>

//! Times on one core: `cargo bench --bench times`. Blocks of 256 frames of noise. Every number is the time of one sample of one voice in
//! nanoseconds: the median of 31 rounds, with the smallest and the largest. All cases take turns in each round. The effects of dspr work in place, so
//! their times hold a copy of the input too. On a Mac the biquads of Apple's Accelerate stand beside them, and the crate `biquad`
//! everywhere. Close other programs first.
//!
//! With `--features block` on ARM64 the functions of the module `block` are measured too. `-- --block` leaves out all that has no counterpart there,
//! and `-- --only NAME` all cases whose name does not begin so.

use dspr::design::{self, SvfCoefficients};
use dspr::*;
use std::hint::black_box;
use std::time::Instant;

const FRAMES: usize = 256;
const ROUNDS: usize = 31;
const RATE: f64 = 48000.0;

struct Case {
    name: String,
    voices: usize,
    call: Box<dyn FnMut()>,
    calls: usize,
    times: Vec<f64>,
}

/// The clock of this core in GHz, from a chain of steps that take one cycle each.
fn clock() -> Option<f64> {
    #[cfg(target_arch = "aarch64")]
    {
        let (mut x, start) = (1u64, Instant::now());
        for _ in 0..20_000 {
            // SAFETY: changes one register.
            unsafe { std::arch::asm!(".rept 1000", "eor {x}, {x}, {y}", ".endr", x = inout(reg) x, y = in(reg) 3u64, options(nomem, nostack)) };
        }
        black_box(x);
        Some(2e7 / start.elapsed().as_nanos() as f64)
    }
    #[cfg(not(target_arch = "aarch64"))]
    None
}

/// The speeds of the voices of a resampler.
#[derive(Clone, Copy)]
enum Paces {
    One,
    Own,
    Moving,
}

#[derive(Default)]
struct Cases(Vec<Case>);

impl Cases {
    fn add(&mut self, name: impl Into<String>, voices: usize, mut call: impl FnMut() + 'static) {
        let name = name.into();
        // `-- --only NAME` keeps the cases whose name begins so.
        if std::env::args().skip_while(|word| word != "--only").nth(1).is_some_and(|only| !name.starts_with(&only)) {
            return;
        }
        // So many calls that one round takes about 5 ms.
        let start = Instant::now();
        (0..200).for_each(|_| call());
        let calls = (200.0 * 5e-3 / start.elapsed().as_secs_f64()).ceil() as usize;
        self.0.push(Case { name, voices, call: Box::new(call), calls, times: vec![] });
    }

    fn run(&mut self) {
        let before = clock();
        for round in 0..ROUNDS + 2 {
            for case in &mut self.0 {
                let start = Instant::now();
                (0..case.calls).for_each(|_| (case.call)());
                let ns = start.elapsed().as_nanos() as f64 / (case.calls * case.voices * FRAMES) as f64;
                // The first two rounds warm up.
                if round >= 2 {
                    case.times.push(ns);
                }
            }
        }
        if let (Some(before), Some(after)) = (before, clock()) {
            println!("clock of the core: {before:.2} GHz before, {after:.2} GHz after");
        }
        println!("{:<34} {:>6} {:>8} {:>8} {:>8}", "ns for a sample of one voice", "voices", "median", "least", "most");
        for case in &mut self.0 {
            case.times.sort_by(f64::total_cmp);
            println!("{:<34} {:>6} {:>8.3} {:>8.3} {:>8.3}", case.name, case.voices, case.times[ROUNDS / 2], case.times[0], case.times[ROUNDS - 1]);
        }
    }
}

fn noise<const N: usize>(seed: u32) -> Vec<[f32; N]> {
    let mut s = seed;
    let mut next = || {
        s = s.wrapping_mul(1664525).wrapping_add(1013904223);
        s as i32 as f32 / 2147483648.0
    };
    (0..FRAMES).map(|_| [0; N].map(|_| next())).collect()
}

fn effects<const N: usize>(cases: &mut Cases)
where
    Voices: Width<N>,
{
    let settings = CompressorSettings::default();
    let all: Vec<(&str, Box<dyn Effect<N>>)> = vec![
        ("Biquad", Box::new(Biquad::new(design::low_pass(RATE, 3000.0, 1.0)))),
        ("OnePole", Box::new(OnePole::new(design::one_pole_low_pass(RATE, 300.0)))),
        ("Svf", Box::new(Svf::new(SvfCoefficients::low_pass(RATE, 3000.0, 1.0)))),
        ("Svf, moving", {
            let mut svf = Svf::new(SvfCoefficients::low_pass(RATE, 3000.0, 1.0));
            (0..N).for_each(|v| svf.move_to(v, SvfCoefficients::low_pass(RATE, 5000.0, 1.0), u32::MAX));
            Box::new(svf)
        }),
        ("Envelope", Box::new(Envelope::new(RATE, 0.01, 0.1))),
        ("Comb, 1000.5 samples", Box::new(Comb::new(2000, 1000.5, 0.5))),
        ("Comb, 2.5 samples", Box::new(Comb::new(2000, 2.5, 0.5))),
        ("Delay, 1000.5 samples", Box::new(Delay::new(2000, 1000.5))),
        ("Delay, moving", {
            let mut delay = Delay::new(2000, 1000.5);
            (0..N).for_each(|v| delay.move_to(v, 1500.0, u32::MAX));
            Box::new(delay)
        }),
        ("AllPass, 1000 samples", Box::new(AllPass::new(2000, 1000, 0.7))),
        ("Reverb", Box::new(Reverb::new(RATE, 1.0, 0.01, ReverbSettings::default()))),
        ("Gain", Box::new(Gain::new(0.5))),
        ("Compressor", Box::new(Compressor::new(RATE, settings))),
        ("Limiter, 1.5 ms ahead", Box::new(Limiter::new(RATE, -6.0, 0.0015, 0.1))),
    ];
    for (name, mut effect) in all {
        let (input, mut block) = (noise::<N>(1), noise::<N>(1));
        cases.add(name, N, move || {
            block.copy_from_slice(black_box(&input));
            effect.process(black_box(&mut block));
        });
    }
    let (input, mut meter) = (noise::<N>(1), Loudness::<N>::new(LoudnessSettings::BS1770_48000, [1.0; N]));
    cases.add("Loudness", N, move || meter.measure(black_box(&input)));
    let input: Vec<Vec<f32>> = (0..N).map(|v| noise::<1>(v as u32 + 1).into_iter().flatten().collect()).collect();
    let mut planes: [Vec<f32>; N] = std::array::from_fn(|v| input[v].clone());
    let mut biquad = Biquad::<N>::new(design::low_pass(RATE, 3000.0, 1.0));
    cases.add("Biquad, process_planar", N, move || {
        planes.iter_mut().zip(black_box(&input)).for_each(|(to, from)| to.copy_from_slice(from));
        biquad.process_planar(planes.each_mut().map(|p| p.as_mut_slice()));
    });
    let (input, mut block) = (noise::<N>(1), noise::<N>(1));
    let mut four = [500.0, 1000.0, 3000.0, 9000.0].map(|freq| Biquad::<N>::new(design::peak(RATE, freq, 1.0, 3.0)));
    cases.add("Biquad, four in turn", N, move || {
        block.copy_from_slice(black_box(&input));
        four.iter_mut().for_each(|biquad| biquad.process(black_box(&mut block)));
    });
    let sound: Vec<f32> = (0..8).flat_map(|n| noise::<1>(n + 9)).flatten().collect();
    let slow = 0.91875;
    for (name, quality, speed, paces) in [
        ("Resampler, Linear", Quality::Linear, slow, Paces::Own),
        ("Resampler, Cubic", Quality::Cubic, slow, Paces::Own),
        ("Resampler, Quick", Quality::Quick, slow, Paces::Own),
        ("Resampler, Good", Quality::Good, slow, Paces::Own),
        ("Resampler, Fine", Quality::Fine, slow, Paces::Own),
        ("Resampler, Good, twice as fast", Quality::Good, 2.0, Paces::Own),
        ("Resampler, Quick, moving", Quality::Quick, slow, Paces::Moving),
        ("Resampler, Good, moving", Quality::Good, slow, Paces::Moving),
        ("Resampler, Quick, one pace", Quality::Quick, slow, Paces::One),
        ("Resampler, Good, one pace", Quality::Good, slow, Paces::One),
        ("Resampler, Fine, one pace", Quality::Fine, slow, Paces::One),
        ("Resampler, Quick, speed 1", Quality::Quick, 1.0, Paces::One),
        ("Resampler, Good, speed 1", Quality::Good, 1.0, Paces::One),
    ] {
        let (sound, mut at, mut block) = (sound.clone(), [0; N], noise::<N>(1));
        let mut resampler = Resampler::<N>::new(quality, speed);
        for v in 0..N {
            let own = speed * (1.0 - 0.01 * v as f64);
            match paces {
                Paces::One => {}
                Paces::Own => resampler.move_to(v, own, 0),
                Paces::Moving => resampler.move_to(v, own * 0.9, u32::MAX),
            }
        }
        cases.add(name, N, move || {
            let sounds = [Looped { sound: black_box(&sound), start: 0, end: 2048 }; N];
            resampler.process_loops(&sounds, &mut at, black_box(&mut block));
        });
    }
    // The filter that follows the speed, and recordings with copies. The speeds move by next to nothing, so that they stay what the name says, or stand still, or are the same for all.
    for quality in [Quality::Quick, Quality::Good, Quality::Fine].into_iter().filter(|_| N == 1 || N == 16) {
        let (following, player) = (Resampler::<N>::following(quality, 1.0, 8.0), Player::<N>::new(quality, 1.0));
        let recording = std::rc::Rc::new(Recording::new(&sound, 0, 2048, 8.0));
        for speed in [0.919, 1.5, 1.95, 3.3, 4.7, 8.0] {
            for way in ["", ", standing", ", one pace"] {
                let (mut resampler, mut player) = (following.sharing::<N>(speed), player.sharing::<N>(speed));
                for v in (0..N).filter(|_| way != ", one pace") {
                    let own = speed * (1.0 - 0.01 * v as f64);
                    resampler.move_to(v, own, 0);
                    player.move_to(v, own, 0);
                    if way.is_empty() {
                        resampler.move_to(v, own * 0.99, u32::MAX);
                        player.move_to(v, own * 0.99, u32::MAX);
                    }
                }
                let (sound, mut at, mut block) = (sound.clone(), [0; N], noise::<N>(1));
                cases.add(format!("Following, {quality:?}, {speed}{way}"), N, move || {
                    let sounds = [Looped { sound: black_box(&sound), start: 0, end: 2048 }; N];
                    resampler.process_loops(&sounds, &mut at, black_box(&mut block));
                });
                let (recording, mut block) = (recording.clone(), noise::<N>(1));
                cases.add(format!("Player, {quality:?}, {speed}{way}"), N, move || player.process(&[black_box(&recording); N], black_box(&mut block)));
            }
        }
    }
    for moving in [false, true] {
        let (mut head, input, mut sum) = (Head::<N>::new(RATE, 0.0875), noise::<N>(1), vec![[0.0f32; 2]; FRAMES]);
        (0..N).for_each(|v| head.move_to(v, 1.0, 1.0, if moving { u32::MAX } else { 0 }));
        cases.add(if moving { "Head, moving" } else { "Head" }, N, move || {
            sum.fill([0.0; 2]);
            head.add(black_box(&input), black_box(&mut sum));
        });
    }
    for moving in [false, true] {
        let (mut ears, input, mut sum) = (Ears::<N>::new(RATE, Model::Ku100), noise::<N>(1), vec![[0.0f32; 2]; FRAMES]);
        (0..N).for_each(|v| ears.move_to(v, [1.0, 0.0, 0.0], 1.0, if moving { u32::MAX } else { 0 }));
        cases.add(if moving { "Ears, moving" } else { "Ears" }, N, move || {
            sum.fill([0.0; 2]);
            ears.add(black_box(&input), black_box(&mut sum));
        });
    }
    let (mut matrix, input, mut sum) = (Matrix::<N, 1>::new([0.5]), noise::<N>(1), vec![[0.0f32; 1]; FRAMES]);
    cases.add("Matrix, to 1", N, move || {
        sum.fill([0.0]);
        matrix.add(black_box(&input), black_box(&mut sum));
    });
    let (mut matrix, input, mut sum) = (Matrix::<N, 6>::new([0.5; 6]), noise::<N>(1), vec![[0.0f32; 6]; FRAMES]);
    cases.add("Matrix, to 6", N, move || {
        sum.fill([0.0; 6]);
        matrix.add(black_box(&input), black_box(&mut sum));
    });
    let (mut mixer, input, mut sum) = (Mixer::<N>::new([0.5, 0.5]), noise::<N>(1), vec![[0.0f32; 2]; FRAMES]);
    cases.add("Mixer", N, move || {
        sum.fill([0.0; 2]);
        mixer.add(black_box(&input), black_box(&mut sum));
    });
}

/// The module `block`, and beside it what the types of the crate root need for the same work.
#[cfg(all(feature = "block", target_arch = "aarch64"))]
mod blocks {
    use super::*;
    use dspr::block::{biquad, cascade, comb, curve, envelope, one_pole, Block};
    use std::array::from_fn;

    fn input<const N: usize>(level: bool) -> [Block; N] {
        let voice = |v| noise::<1>(v as u32 + 1).as_flattened().try_into().unwrap();
        let sound: [Block; N] = from_fn(voice);
        // An envelope gets levels.
        sound.map(|x| if level { x.map(f32::abs) } else { x })
    }

    fn case<const N: usize, S: 'static>(
        cases: &mut Cases,
        name: &str,
        level: bool,
        mut state: [S; N],
        mut call: impl FnMut([&mut Block; N], [&mut S; N]) + 'static,
    ) {
        let (input, mut sound) = (input::<N>(level), input::<N>(level));
        cases.add(name, N, move || {
            sound.copy_from_slice(black_box(&input));
            call(black_box(&mut sound).each_mut(), state.each_mut());
        });
    }

    fn many<const N: usize>(cases: &mut Cases) {
        let c = [design::low_pass(RATE, 3000.0, 1.0); N];
        case(cases, "block::biquad, voices", false, [[0.0; 4]; N], move |x, s| biquad::voices(x, black_box(&c), s));
        case(cases, "block::cascade, voices", false, [[0.0; 4]; N], move |x, s| cascade::voices(x, black_box(&c), s));
        let (a, b) = ([0.04; N], [-0.96; N]);
        case(cases, "block::one_pole, voices", false, [[0.0; 4]; N], move |x, s| one_pole::voices(x, black_box(&a), black_box(&b), s));
        let settings = [SETTINGS; N];
        case(cases, "block::envelope, voices", true, [[0.0; 4]; N], move |x, s| envelope::voices(x, black_box(&settings), s));
        let (taps, gains) = ([5.5; N], [0.5; N]);
        case(cases, "block::comb, voices, one place", false, [[0; 8]; N], move |x, s| _ = black_box(comb::voices(x, black_box(&taps), &gains, s)));
        let taps: [f32; N] = from_fn(|v| v as f32 % 8.0 + 0.5);
        case(cases, "block::comb, voices, many places", false, [[0; 8]; N], move |x, s| _ = black_box(comb::voices(x, black_box(&taps), &gains, s)));
    }

    /// 10 ms up and 100 ms down at 48 kHz.
    const SETTINGS: envelope::Settings = envelope::Settings { attack: 0.990_451_7, release: 0.999_041, floor: 1e-17 };

    pub fn add(cases: &mut Cases) {
        let c = design::low_pass(RATE, 3000.0, 1.0);
        case(cases, "block::biquad, plain", false, [[0.0; 4]], move |[x], [s]| biquad::plain(x, black_box(&c), s));
        case(cases, "block::biquad, fast", false, [[0.0; 4]], move |[x], [s]| biquad::fast(x, black_box(&c), s));
        case(cases, "block::cascade, plain", false, [[0.0; 4]], move |[x], [s]| cascade::plain(x, black_box(&c), s));
        case(cases, "block::cascade, fast", false, [[0.0; 4]], move |[x], [s]| cascade::fast(x, black_box(&c), s));
        case(cases, "block::one_pole, plain", false, [[0.0; 4]], |[x], [s]| one_pole::plain(x, black_box(0.04), black_box(-0.96), s));
        case(cases, "block::one_pole, fast", false, [[0.0; 4]], |[x], [s]| one_pole::fast(x, black_box(0.04), black_box(-0.96), s));
        case(cases, "block::envelope, plain", true, [[0.0; 4]], |[x], [s]| envelope::plain(x, black_box(&SETTINGS), s));
        case(cases, "block::envelope, fast", true, [[0.0; 4]], |[x], [s]| envelope::fast(x, black_box(&SETTINGS), s));
        case(cases, "block::comb, plain", false, [[0; 8]], |[x], [s]| _ = black_box(comb::plain(x, black_box(5.5), 0.5, s)));
        case(cases, "block::comb, fast", false, [[0; 8]], |[x], [s]| _ = black_box(comb::fast(x, black_box(5.5), 0.5, s)));
        for (name, read) in [("block::curve, plain", curve::plain as fn(&curve::Curve, f32) -> f32), ("block::curve, fast", curve::fast)] {
            case(cases, name, true, [()], move |[x], _| {
                let curve = curve::Curve::new(black_box(&[[0.0, 1.0], [0.3, 0.5], [1.0, 0.0]]), black_box(&[[0.1, 0.4], [0.5, 0.05]])).unwrap();
                x.iter_mut().for_each(|x| *x = read(&curve, *x));
            });
        }
        many::<4>(cases);
        many::<8>(cases);
        two_in_turn::<1>(cases);
        two_in_turn::<4>(cases);
        two_in_turn::<8>(cases);
    }

    /// The nearest thing to the cascade among the types of the crate root.
    fn two_in_turn<const N: usize>(cases: &mut Cases)
    where
        Voices: Width<N>,
    {
        let (input, mut planes) = (input::<N>(false), input::<N>(false));
        let mut two = [0; 2].map(|_| Biquad::<N>::new(design::low_pass(RATE, 3000.0, 1.0)));
        cases.add("Biquad, two in turn, planar", N, move || {
            planes.copy_from_slice(black_box(&input));
            two.iter_mut().for_each(|biquad| biquad.process_planar(black_box(&mut planes).each_mut().map(|p| p.as_mut_slice())));
        });
    }
}

#[cfg(target_os = "macos")]
mod accelerate {
    use super::*;
    use std::ffi::c_void;
    #[link(name = "Accelerate", kind = "framework")]
    unsafe extern "C" {
        fn vDSP_biquad_CreateSetup(settings: *const f64, sections: usize) -> *mut c_void;
        fn vDSP_biquad(setup: *const c_void, delay: *mut f32, x: *const f32, ix: isize, y: *mut f32, iy: isize, n: usize);
        fn vDSP_biquadm_CreateSetup(settings: *const f64, sections: usize, channels: usize) -> *mut c_void;
        fn vDSP_biquadm(setup: *mut c_void, x: *const *const f32, ix: isize, y: *const *mut f32, iy: isize, n: usize);
    }

    fn settings(times: usize) -> Vec<f64> {
        let c = design::low_pass(RATE, 3000.0, 1.0);
        [c.b0, c.b1, c.b2, c.a1, c.a2].map(f64::from).repeat(times)
    }

    fn mono() -> Vec<f32> {
        noise::<1>(1).into_iter().flatten().collect()
    }

    pub fn add(cases: &mut Cases) {
        // SAFETY, for this function: buffers of the lengths that the documentation of vDSP asks for, which live in the closures.
        let setup = unsafe { vDSP_biquad_CreateSetup(settings(1).as_ptr(), 1) };
        let (x, mut y, mut delay) = (mono(), mono(), [0f32; 4]);
        cases.add("Accelerate vDSP_biquad", 1, move || unsafe {
            vDSP_biquad(setup, delay.as_mut_ptr(), black_box(x.as_ptr()), 1, y.as_mut_ptr(), 1, FRAMES);
        });
        for channels in [1, 2, 4, 8, 16] {
            let setup = unsafe { vDSP_biquadm_CreateSetup(settings(channels).as_ptr(), 1, channels) };
            let (x, mut y) = (vec![mono(); channels], vec![mono(); channels]);
            cases.add("Accelerate vDSP_biquadm", channels, move || unsafe {
                let from: [*const f32; 16] = std::array::from_fn(|c| x[c % channels].as_ptr());
                let to: [*mut f32; 16] = std::array::from_fn(|c| y[c % channels].as_mut_ptr());
                vDSP_biquadm(setup, black_box(from.as_ptr()), 1, to.as_ptr(), 1, FRAMES);
            });
        }
        // Four sections in one call, as an equalizer needs them.
        let sections = |channels: usize| -> Vec<f64> {
            let four = [500.0, 1000.0, 3000.0, 9000.0].map(|freq| design::peak(RATE, freq, 1.0, 3.0));
            four.iter().flat_map(|c| [c.b0, c.b1, c.b2, c.a1, c.a2].map(f64::from).repeat(channels)).collect()
        };
        let setup = unsafe { vDSP_biquad_CreateSetup(sections(1).as_ptr(), 4) };
        let (x, mut y, mut delay) = (mono(), mono(), [0f32; 10]);
        cases.add("Accelerate vDSP_biquad, 4 sections", 1, move || unsafe {
            vDSP_biquad(setup, delay.as_mut_ptr(), black_box(x.as_ptr()), 1, y.as_mut_ptr(), 1, FRAMES);
        });
        for channels in [1, 2, 4, 8, 16] {
            let setup = unsafe { vDSP_biquadm_CreateSetup(sections(channels).as_ptr(), 4, channels) };
            let (x, mut y) = (vec![mono(); channels], vec![mono(); channels]);
            cases.add("Accelerate vDSP_biquadm, 4 sect.", channels, move || unsafe {
                let from: [*const f32; 16] = std::array::from_fn(|c| x[c % channels].as_ptr());
                let to: [*mut f32; 16] = std::array::from_fn(|c| y[c % channels].as_mut_ptr());
                vDSP_biquadm(setup, black_box(from.as_ptr()), 1, to.as_ptr(), 1, FRAMES);
            });
        }
        // Do the bits of vDSP depend on how a sound is cut? 4,096 samples in one call and in pieces.
        let x: Vec<f32> = (0..16).flat_map(|n| noise::<1>(n + 1)).flatten().collect();
        let whole = |cut: usize, multi: bool| {
            let (mut y, mut at, mut delay) = (vec![0f32; x.len()], 0, [0f32; 4]);
            let one = unsafe { vDSP_biquad_CreateSetup(settings(1).as_ptr(), 1) };
            let many = unsafe { vDSP_biquadm_CreateSetup(settings(1).as_ptr(), 1, 1) };
            while at < x.len() {
                let n = cut.min(x.len() - at);
                let (from, to) = (x[at..].as_ptr(), y[at..].as_mut_ptr());
                unsafe {
                    if multi {
                        vDSP_biquadm(many, &from, 1, &to, 1, n);
                    } else {
                        vDSP_biquad(one, delay.as_mut_ptr(), from, 1, to, 1, n);
                    }
                }
                at += n;
            }
            y
        };
        let differ = |a: Vec<f32>, b: Vec<f32>| a.iter().zip(&b).filter(|(a, b)| a.to_bits() != b.to_bits()).count();
        for cut in [1, 7, 64, 100, 256] {
            println!(
                "Accelerate, {cut} samples a call against 4096: vDSP_biquad {} and vDSP_biquadm {} of 4096 results differ",
                differ(whole(4096, false), whole(cut, false)),
                differ(whole(4096, true), whole(cut, true))
            );
        }
        println!("Accelerate, vDSP_biquad against vDSP_biquadm: {} of 4096 results differ", differ(whole(4096, false), whole(4096, true)));
    }
}

/// Many voices through one bank of filters, 16 in each `Ears`.
fn crowds(cases: &mut Cases) {
    for (moving, name) in [(false, "Ears, one bank"), (true, "Ears, one bank, moving")] {
        for voices in [32, 64, 128] {
            let mut crowd = vec![Ears::<16>::new(RATE, Model::Ku100); voices / 16];
            for ears in &mut crowd {
                (0..16).for_each(|v| ears.move_to(v, [1.0, 0.0, 0.0], 1.0, if moving { u32::MAX } else { 0 }));
            }
            let mut filters = EarFilters::new(RATE, Model::Ku100);
            let (input, mut buses, mut sum) = (noise::<16>(1), vec![[0.0f32; 16]; FRAMES], vec![[0.0f32; 2]; FRAMES]);
            cases.add(name, voices, move || {
                sum.fill([0.0; 2]);
                buses.fill([0.0; 16]);
                crowd.iter_mut().for_each(|ears| ears.add_to_buses(black_box(&input), &mut buses));
                filters.add(&buses, black_box(&mut sum));
            });
        }
    }
}

fn conversions(cases: &mut Cases) {
    let sound: Vec<f32> = noise::<1>(1).into_iter().flatten().collect();
    macro_rules! both {
        ($to:ident $from:ident $zero:expr) => {
            let (from, mut to) = (sound.clone(), vec![$zero; FRAMES]);
            cases.add(concat!("samples::", stringify!($to)), 1, move || samples::$to(black_box(&from), black_box(&mut to)));
            let (from, mut to) = (vec![$zero; FRAMES], sound.clone());
            cases.add(concat!("samples::", stringify!($from)), 1, move || samples::$from(black_box(&from), black_box(&mut to)));
        };
    }
    both!(to_i16 from_i16 0i16);
    both!(to_i24 from_i24 [0u8; 3]);
    both!(to_i24_in_32 from_i24_in_32 0i32);
}

fn main() {
    let mut cases = Cases::default();
    // `-- --new` leaves out all but what 0.4 brought.
    if std::env::args().any(|arg| arg == "--new") {
        conversions(&mut cases);
        crowds(&mut cases);
        effects::<1>(&mut cases);
        effects::<2>(&mut cases);
        effects::<4>(&mut cases);
        effects::<8>(&mut cases);
        effects::<16>(&mut cases);
        cases.0.retain(|case| {
            ["samples", "Resampler", "Following", "Player", "AllPass", "Reverb", "Head", "Ears", "Matrix", "Mixer"]
                .iter()
                .any(|name| case.name.starts_with(name))
        });
        return cases.run();
    }
    #[cfg(all(feature = "block", target_arch = "aarch64"))]
    {
        blocks::add(&mut cases);
        if std::env::args().any(|arg| arg == "--block") {
            effects::<1>(&mut cases);
            effects::<4>(&mut cases);
            effects::<8>(&mut cases);
            cases.0.retain(|case| ["block", "Biquad", "OnePole", "Envelope", "Comb, 2.5"].iter().any(|name| case.name.starts_with(name)));
            return cases.run();
        }
    }
    #[cfg(target_os = "macos")]
    accelerate::add(&mut cases);
    {
        use biquad::Biquad as _;
        let c = design::low_pass(RATE, 3000.0, 1.0);
        let c = biquad::Coefficients { a1: c.a1, a2: c.a2, b0: c.b0, b1: c.b1, b2: c.b2 };
        let (x, mut y) = (noise::<1>(1), noise::<1>(1));
        let mut filter = biquad::DirectForm1::<f32>::new(c);
        cases.add("crate biquad, DirectForm1", 1, move || y.iter_mut().zip(black_box(&x)).for_each(|(y, x)| *y = [filter.run(x[0])]));
        let (x, mut y) = (noise::<1>(1), noise::<1>(1));
        let mut filter = biquad::DirectForm2Transposed::<f32>::new(c);
        cases.add("crate biquad, DirectForm2Transposed", 1, move || y.iter_mut().zip(black_box(&x)).for_each(|(y, x)| *y = [filter.run(x[0])]));
    }
    conversions(&mut cases);
    crowds(&mut cases);
    effects::<1>(&mut cases);
    effects::<2>(&mut cases);
    effects::<4>(&mut cases);
    effects::<8>(&mut cases);
    effects::<16>(&mut cases);
    cases.run();
}
