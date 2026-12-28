// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 fxd0h <weimaraner@gmail.com>

//! What a resampler does whose filter follows the speed, compared with tones and with its kernel computed for each output.

mod common;
use common::Random;
use dspr::*;
use std::f64::consts::PI;

const RATE: f64 = 48000.0;
const SPEEDS: [f64; 9] = [0.25, 0.5, 0.919, 1.0, 1.5, 2.0, 3.3, 4.7, 8.0];
/// Quality, taps, edge and window of its kernel, the highest rest beside a tone, and the largest loss in the pass band up to 10 and 15 kHz of output, in dB.
const ALL: [(Quality, f64, f64, f64, f64, [f64; 2]); 3] = [
    (Quality::Quick, 8.0, 0.9, 4.0, -46.0, [0.13, 0.4]),
    (Quality::Good, 24.0, 0.94, 7.0, -77.0, [0.02, 0.02]),
    (Quality::Fine, 64.0, 0.95, 9.0, -100.0, [0.01, 0.01]),
];

/// The real speed: a whole number of steps of 1 / 2^32.
fn steps(speed: f64) -> f64 {
    (speed * 2f64.powi(32)).round() / 2f64.powi(32)
}

/// Level of a tone, whose phase goes on by `turn` parts of a circle, and of all beside it, in dB.
fn tone_and_rest(sound: &[f32], turn: impl Fn(usize) -> f64) -> (f64, f64) {
    let n = sound.len() as f64;
    let window = |k: usize| {
        let x = 2.0 * PI * k as f64 / n;
        0.35875 - 0.48829 * x.cos() + 0.14128 * (2.0 * x).cos() - 0.01168 * (3.0 * x).cos()
    };
    let at = |k: usize| (2.0 * PI * turn(k).fract()).sin_cos();
    let mut s = [0.0; 6];
    for (k, y) in sound.iter().enumerate() {
        let ((sin, cos), w, y) = (at(k), window(k), *y as f64);
        let add = [w * cos * cos, w * cos * sin, w * sin * sin, w * y * cos, w * y * sin, w];
        s.iter_mut().zip(add).for_each(|(s, add)| *s += add);
    }
    let [cc, cs, ss, yc, ys, all] = s;
    let low = cc * ss - cs * cs;
    let (c, s) = ((yc * ss - ys * cs) / low, (ys * cc - yc * cs) / low);
    let rest: f64 = sound.iter().enumerate().map(|(k, y)| (k, *y as f64)).map(|(k, y)| window(k) * (y - c * at(k).1 - s * at(k).0).powi(2)).sum();
    (20.0 * c.hypot(s).log10(), 10.0 * (2.0 * rest / all + 1e-30).log10())
}

/// A sound at a speed: what comes out after the beginning.
fn play(resampler: &mut Resampler<1>, input: impl Fn(f64) -> f64, count: usize) -> Vec<f32> {
    let input: Vec<f32> = (0..resampler.needs(0, count)).map(|n| input(n as f64) as f32).collect();
    let mut out = vec![[0.0f32]; count];
    resampler.process(&[&input], &mut out);
    out.into_iter().map(|[y]| y).collect()
}

fn sine(freq: f64) -> impl Fn(f64) -> f64 {
    move |n| (2.0 * PI * (freq * n).fract()).sin()
}

/// Tones of 1, 5, 10 and 15 kHz in the output at each speed: their level, and what is there beside them.
#[test]
fn every_speed_has_its_whole_band() {
    let mut wrong = Vec::new();
    for (quality, _, _, _, below, loss) in ALL {
        let all = Resampler::<1>::following(quality, 1.0, 8.0);
        for speed in SPEEDS {
            for (n, out) in [1000.0, 5000.0, 10000.0, 15000.0].into_iter().enumerate() {
                let freq = out / RATE / steps(speed);
                // Slower than the output rate there are no tones above half of the input rate.
                if freq > 15000.0 / RATE {
                    continue;
                }
                let sound = play(&mut all.sharing(speed), sine(freq), 9000);
                let (level, rest) = tone_and_rest(&sound[800..], |k| out / RATE * k as f64);
                println!("{quality:?} speed {speed} {out} Hz: level {level:.3} dB, rest {rest:.1} dB");
                if level.abs() > loss[n / 3] || rest > below {
                    wrong.push(format!("{quality:?} {speed} {out}: {level} {rest}"));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Tones that have no place in the output leave nothing below 18 kHz worth hearing: they fold to 24 kHz less the excess.
#[test]
fn no_speed_folds_tones_back() {
    for (quality, _, _, _, below, _) in ALL {
        let all = Resampler::<1>::following(quality, 1.0, 8.0);
        let mut most = f64::MIN;
        for speed in (0..60).map(|n| 1.03 + 0.113 * n as f64) {
            for excess in [1.5, 1.7, 1.95] {
                let freq = 0.5 * excess / steps(speed);
                if freq < 0.5 {
                    let sound = play(&mut all.sharing(speed), sine(freq), 4000);
                    let power = sound[800..].iter().map(|y| (*y as f64).powi(2)).sum::<f64>() / 3200.0;
                    most = most.max(10.0 * (2.0 * power).log10());
                }
            }
        }
        println!("{quality:?}: {most:.1} dB");
        assert!(most < below + 1.0, "{quality:?}: {most}");
    }
}

/// The kernel for each output, at its own place and speed, in f64: the best that this filter could be.
fn exact(input: impl Fn(f64) -> f64, places: &[(f64, f64)], (taps, half, beta): (f64, f64, f64)) -> Vec<f64> {
    let bessel = |x: f64| (1..40).rev().fold(1.0, |sum, k| 1.0 + sum * x * x / 4.0 / (k * k) as f64);
    let one = |(place, speed): &(f64, f64)| {
        let s = speed.max(1.0);
        let reach = taps * s / 2.0;
        let (mut sum, mut all) = (0.0, 0.0);
        for k in (place - reach).ceil() as i64..=(place + reach).floor() as i64 {
            let x = k as f64 - place;
            let c = PI * half * x / s;
            let w = if x == 0.0 { 1.0 } else { c.sin() / c } * bessel(beta * (1.0 - (x / reach).powi(2)).max(0.0).sqrt());
            (sum, all) = (sum + w * if k < 0 { 0.0 } else { input(k as f64) }, all + w);
        }
        sum / all
    };
    places.iter().map(one).collect()
}

/// Places and speeds of all outputs of a sweep 1 -> 4.7 -> 1, and the sweep.
fn sweep(all: &Resampler<1>, half: usize, input: impl Fn(f64) -> f64) -> (Vec<f32>, Vec<(f64, f64)>) {
    let mut resampler = all.sharing(1.0);
    resampler.move_to(0, 4.7, half as u32);
    let one = 2f64.powi(32);
    let add = ((steps(4.7) - 1.0) * one / half as f64).trunc();
    let (mut place, mut speed, mut places) = (0.0, one, Vec::new());
    for n in 0..2 * half {
        speed = match n {
            _ if n == half - 1 => steps(4.7) * one,
            _ if n == 2 * half - 1 => one,
            _ if n < half => speed + add,
            _ => speed + ((one - steps(4.7) * one) / half as f64).trunc(),
        };
        places.push((place / one, speed / one));
        place += speed;
    }
    let first = resampler.needs(0, half + 1);
    let whole: Vec<f32> = (0..place as usize / (1 << 30) / 4 + 200).map(|n| input(n as f64) as f32).collect();
    let mut out = vec![[0.0f32]; 2 * half];
    let [taken] = resampler.process(&[&whole], &mut out[..half]);
    assert!(taken <= first);
    resampler.move_to(0, 1.0, half as u32);
    resampler.process(&[&whole[taken..]], &mut out[half..]);
    (out.into_iter().map(|[y]| y).collect(), places)
}

fn ratio(error: impl Iterator<Item = f64>, of: impl Iterator<Item = f64>) -> f64 {
    10.0 * (error.map(|x| x * x).sum::<f64>() / of.map(|x| x * x).sum::<f64>()).log10()
}

/// The speed glides from 1 to 4.7 and back in 0.5 s and in 3 s.
#[test]
fn a_glide_of_speed_adds_nothing() {
    for (quality, taps, edge, beta, below, _) in ALL {
        let all = Resampler::<1>::following(quality, 1.0, 4.7);
        for half in [12000, 72000] {
            // A tone that stays below 15 kHz, against itself.
            let freq = 3000.0 / RATE;
            let (out, places) = sweep(&all, half, sine(freq));
            let (level, rest) = tone_and_rest(&out[200..], |k| places[k + 200].0 * freq);
            println!("{quality:?} {half}: tone {level:.3} dB, rest {rest:.1} dB");
            assert!(level.abs() < 0.12 && rest < below + 12.0, "{quality:?} {half}: {level} {rest}");
            // Many tones up to 20 kHz: those too high for a speed must go and come back, against the kernel itself.
            let tones = |n: f64| (0..12).map(|k| sine((700.0 + 1754.0 * k as f64) / RATE)(n) / 12.0).sum::<f64>();
            let (out, places) = sweep(&all, half, tones);
            let some = 2 * half / 6000;
            let chosen: Vec<usize> = (200..2 * half).step_by(some).collect();
            let want = exact(tones, &chosen.iter().map(|n| places[*n]).collect::<Vec<_>>(), (taps, edge, beta));
            let error = ratio(chosen.iter().zip(&want).map(|(n, want)| out[*n] as f64 - want), want.iter().copied());
            println!("{quality:?} {half}: sum of tones against the kernel {error:.1} dB");
            assert!(error < -26.0, "{quality:?} {half}: {error}");
            // One tone that has no place above the speed 2.2: from 3 on nothing may be left of it. Not 12 kHz, whose every second sample is 0, so that a copy would have nothing in it.
            let (out, places) = sweep(&all, half, sine(11000.0 / RATE));
            let gone = out.iter().zip(&places).filter(|(_, (_, speed))| *speed > 3.0).map(|(y, _)| *y as f64);
            let count = gone.clone().count() as f64;
            let left = 10.0 * (2.0 * gone.map(|y| y * y).sum::<f64>() / count).log10();
            println!("{quality:?} {half}: a tone too high {left:.1} dB");
            assert!(left < below, "{quality:?} {half}: {left}");
        }
    }
}

/// A new speed at every sample.
#[test]
fn the_speed_may_change_at_every_sample() {
    for (quality, _, _, _, below, _) in ALL {
        let mut resampler = Resampler::<1>::following(quality, 1.0, 8.0);
        let mut r = Random(5);
        let freq = 1500.0 / RATE;
        let input: Vec<f32> = (0..90000).map(|n| sine(freq)(n as f64) as f32).collect();
        let (mut out, mut places, mut place, mut at) = (Vec::new(), Vec::new(), 0.0, 0);
        for _ in 0..9000 {
            let speed = 4.5 + 3.5 * r.unit() as f64;
            resampler.move_to(0, speed, 0);
            let mut y = [[0.0f32]];
            at += resampler.process(&[&input[at..]], &mut y)[0];
            out.push(y[0][0]);
            places.push(place);
            place += steps(speed);
        }
        let (level, rest) = tone_and_rest(&out[200..], |k| places[k + 200] * freq);
        println!("{quality:?}: {level:.3} dB, rest {rest:.1} dB");
        assert!(level.abs() < 0.12 && rest < below + 12.0, "{quality:?}: {level} {rest}");
    }
}

/// Up to the speed 1 it is the resampler made for the speed 1, bit for bit, and one made for 4.7 is not.
#[test]
fn a_high_limit_costs_nothing_at_normal_speed() {
    for (quality, ..) in ALL {
        let mut r = Random(8);
        let noise: Vec<f32> = (0..9000).map(|_| r.unit()).collect();
        for speed in [0.25, 0.919, 1.0] {
            let all = |mut resampler: Resampler<1>| {
                let mut out = vec![[0.0f32]; 6000];
                resampler.move_to(0, speed, 0);
                resampler.process(&[&noise], &mut out);
                out
            };
            let (new, plain) = (all(Resampler::following(quality, speed, 4.7)), all(Resampler::new(quality, 1.0)));
            assert!(new.iter().flatten().zip(plain.iter().flatten()).all(|(a, b)| a.to_bits() == b.to_bits()), "{quality:?} {speed}");
        }
        for freq in [5000.0, 10000.0, 15000.0] {
            let level = |mut resampler: Resampler<1>| tone_and_rest(&play(&mut resampler, sine(freq / RATE), 9000)[800..], |k| freq / RATE * k as f64).0;
            let before = level(Resampler::<1>::new(quality, 4.7).sharing(1.0));
            let now = level(Resampler::following(quality, 1.0, 4.7));
            println!("{quality:?} {freq} Hz at the speed 1: made for 4.7 {before:.1} dB, following {now:.2} dB");
            assert!(before < -2.0 && now > -0.4);
        }
    }
}

/// A player of one recording, at a speed from the start.
fn from_memory(players: &Player<1>, recording: &Recording, speed: f64, count: usize) -> Vec<f32> {
    let mut out = vec![[0.0f32]; count];
    players.sharing(speed).process(&[recording], &mut out);
    out.into_iter().map(|[y]| y).collect()
}

/// The same limits from a recording with copies. The tone is a loop, so the test also goes over its seam. The copies hold no whole number of samples of the loops of 4,801 and 1,021
/// samples, which are primes.
#[test]
fn a_recording_has_its_whole_band_at_every_speed() {
    let mut wrong = Vec::new();
    for (quality, _, _, _, below, loss) in ALL {
        let players = Player::<1>::new(quality, 1.0);
        for speed in SPEEDS {
            for (n, out) in [1000.0, 5000.0, 10000.0, 15000.0].into_iter().enumerate() {
                for around in [4800, 4801, 1021] {
                    let freq = (out / RATE / speed * around as f64).round().max(1.0) / around as f64;
                    if freq > 15000.0 / RATE {
                        continue;
                    }
                    let sound: Vec<f32> = (0..around).map(|n| sine(freq)(n as f64) as f32).collect();
                    let out_sound = from_memory(&players, &Recording::new(&sound, 0, around, 8.0), speed, 9000);
                    let (level, rest) = tone_and_rest(&out_sound[800..], |k| freq * steps(speed) * k as f64);
                    // Against the tone itself: also a copy that is late would show.
                    let off = |k: usize| out_sound[k] as f64 - sine(freq * steps(speed))(k as f64);
                    let late = 10.0 * ((800..9000).map(|k| off(k).powi(2)).sum::<f64>() / 4100.0).log10();
                    println!("Player {quality:?} speed {speed} {out} Hz, loop of {around}: level {level:.3} dB, rest {rest:.1} dB, from the tone itself {late:.1} dB");
                    // At a whole speed the output stays at one place between the samples of a copy, until the seam of such a loop brings it to another one. The shortest filter
                    // tells the two apart by more than the mean of all places, which is what `below` holds for.
                    let below = if around != 4800 && quality == Quality::Quick { below + 4.0 } else { below };
                    if level.abs() > loss[n / 3] || rest > below || late > if quality == Quality::Quick { -26.0 } else { below + 25.0 } {
                        wrong.push(format!("{quality:?} {speed} {out} {around}: {level} {rest} {late}"));
                    }
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Noise in loops of any length, against the same loops written out. They part by the error of reading between samples only, and what parts them must be where hardly
/// anything is heard: the louder limit is for all of it, the other for what of it lies below 16 kHz of output at 48 kHz.
#[test]
fn a_loop_of_any_length_is_as_clean() {
    for (n, (quality, ..)) in ALL.into_iter().enumerate() {
        let players = Player::<1>::new(quality, 1.0);
        let (mut most, mut most_low) = (f64::MIN, f64::MIN);
        for round in 0..24 {
            let mut r = Random(6000 + round as u64);
            let start = r.below(500);
            let around = 129 + 2 * r.below([200, 3000][round % 2]);
            let sound: Vec<f32> = (0..start + around).map(|_| r.unit()).collect();
            let long: Vec<f32> = (0..70000).map(|n| if n < start { sound[n] } else { sound[start + (n - start) % around] }).collect();
            let speed = 1.0 + 7.0 * r.unit().abs() as f64;
            let [a, b] = [Recording::new(&sound, start, start + around, 8.0), Recording::new(&long, 0, 0, 8.0)]
                .map(|recording| from_memory(&players, &recording, speed, 8000));
            let part: Vec<f64> = a.iter().zip(&b).map(|(a, b)| (a - b) as f64).collect();
            let all = ratio(part.iter().copied(), b.iter().map(|b| *b as f64));
            // A low-pass of 63 weights, half at 18 kHz.
            let low = |x: &[f64]| -> Vec<f64> {
                let w = |k: usize| {
                    let t = k as f64 - 31.0;
                    let s = if t == 0.0 { 0.75 } else { (0.75 * PI * t).sin() / (PI * t) };
                    s * (0.42 + 0.5 * (PI * t / 32.0).cos() + 0.08 * (2.0 * PI * t / 32.0).cos())
                };
                x.windows(63).map(|x| x.iter().enumerate().map(|(k, x)| x * w(k)).sum()).collect()
            };
            let below = ratio(low(&part).into_iter(), low(&b.iter().map(|b| *b as f64).collect::<Vec<_>>()).into_iter());
            println!("{quality:?} loop of {around} at {speed:.3}: from the loop written out {all:.1} dB, below 16 kHz {below:.1} dB");
            (most, most_low) = (most.max(all), most_low.max(below));
        }
        println!("{quality:?}: {most:.1} dB, below 16 kHz {most_low:.1} dB");
        assert!(most < [-20.0, -28.0, -42.0][n] && most_low < [-39.0, -56.0, -66.0][n], "{quality:?}: {most} {most_low}");
    }
}

/// The copies take less than the sound again, whatever the length of the loop.
#[test]
fn the_memory_of_a_recording_does_not_jump() {
    let sound = vec![0.25f32; 80003];
    for around in [1, 127, 128, 1000, 1001, 30001, 76928, 76931, 80003] {
        let samples = Recording::new(&sound, 80003 - around, 80003, 8.0).samples();
        println!("{around}: {samples}");
        assert!(samples < 2 * (80003 + 1024 + 1416) + 1024, "a loop of {around} takes {samples} samples");
    }
}

/// The place that a player tells: it goes on by the speed, and `sample_at` finds the sample in the loop.
#[test]
fn a_place_is_a_sample_of_the_sound() {
    let sound = vec![0.5f32; 5000];
    let recording = Recording::new(&sound, 1000, 4001, 4.0);
    let mut player = Player::<2>::new(Quality::Quick, 1.5);
    player.move_to(1, 3.25, 0);
    player.go_to(1, 7);
    for n in 1..100 {
        player.process(&[&recording; 2], &mut [[0.0; 2]; 100]);
        for (v, at) in [(0, 150.0 * n as f64), (1, 7.0 + 325.0 * n as f64)] {
            let want = if at < 4001.0 { at } else { 1000.0 + (at - 1000.0) % 3001.0 };
            assert_eq!(recording.sample_at(player.place(v)), want, "voice {v} after {n} blocks");
        }
    }
    assert_eq!((player.speed(0), player.speed(1)), (1.5, 3.25));
    assert_eq!(Recording::new(&sound, 0, 0, 1.0).sample_at(9 << 31), 4.5);
}

/// The speed glides from 1 to 4.7 and back over two changes of the copy: against the tone, against the kernel, and for a tone that is too high.
#[test]
fn a_glide_through_the_copies_adds_nothing() {
    for (quality, taps, edge, beta, below, _) in ALL {
        let all = Resampler::<1>::following(quality, 1.0, 4.7);
        let players = Player::<1>::new(quality, 1.0);
        for half in [12000, 72000] {
            let glide = |input: &dyn Fn(f64) -> f64| {
                let (following, places) = sweep(&all, half, input);
                let sound: Vec<f32> = (0..places[2 * half - 1].0 as usize + 200).map(|n| input(n as f64) as f32).collect();
                let recording = Recording::new(&sound, 0, 0, 4.7);
                let (mut player, mut out) = (players.sharing::<1>(1.0), vec![[0.0f32]; 2 * half]);
                player.move_to(0, 4.7, half as u32);
                player.process(&[&recording], &mut out[..half]);
                player.move_to(0, 1.0, half as u32);
                player.process(&[&recording], &mut out[half..]);
                (out.into_iter().map(|[y]| y).collect::<Vec<f32>>(), places, following)
            };
            let freq = 3000.0 / RATE;
            let (out, places, _) = glide(&sine(freq));
            let (level, rest) = tone_and_rest(&out[200..], |k| places[k + 200].0 * freq);
            println!("Player {quality:?} {half}: tone {level:.3} dB, rest {rest:.1} dB");
            assert!(level.abs() < 0.12 && rest < below + 12.0, "{quality:?} {half}: {level} {rest}");
            let tones = |n: f64| (0..12).map(|k| sine((700.0 + 1754.0 * k as f64) / RATE)(n) / 12.0).sum::<f64>();
            let (out, places, following) = glide(&tones);
            let chosen: Vec<usize> = (200..2 * half).step_by(half / 3000).collect();
            let want = exact(tones, &chosen.iter().map(|n| places[*n]).collect::<Vec<_>>(), (taps, edge, beta));
            let error = ratio(chosen.iter().zip(&want).map(|(n, want)| out[*n] as f64 - want), want.iter().copied());
            let error_f = ratio(chosen.iter().zip(&want).map(|(n, want)| following[*n] as f64 - want), want.iter().copied());
            println!("Player {quality:?} {half}: sum of tones against the kernel {error:.1} dB, following {error_f:.1} dB");
            // The kernel of this comparison is 8, 24 or 64 samples long for the speed 1 and no longer than it must be for others; those of the library are longer by up to 8 samples of
            // the copy, so near the edge of the band they are steeper than it.
            assert!(error < -22.0 && error_f < -26.0, "{quality:?} {half}: {error} {error_f}");
            let (out, places, _) = glide(&sine(11000.0 / RATE));
            let gone: Vec<f64> = out.iter().zip(&places).filter(|(_, (_, speed))| *speed > 3.0).map(|(y, _)| *y as f64).collect();
            let left = 10.0 * (2.0 * gone.iter().map(|y| y * y).sum::<f64>() / gone.len() as f64).log10();
            println!("Player {quality:?} {half}: a tone too high {left:.1} dB");
            assert!(left < below, "{quality:?} {half}: {left}");
        }
    }
}

/// Just below and just above a speed where the copy changes, the output is nearly the same, for noise with all tones in it.
#[test]
fn nothing_jumps_where_the_copy_changes() {
    let mut r = Random(4);
    let noise: Vec<f32> = (0..64000).map(|_| r.unit()).collect();
    let recording = Recording::new(&noise, 0, 0, 8.0);
    for (quality, ..) in ALL {
        let players = Player::<1>::new(quality, 1.0);
        for change in [1.0, 1.9375, 2.0, 3.875, 4.0, 7.75] {
            // The places part by a few millionths of a sample.
            let [a, b] = [0.0, 1e-9].map(|by| from_memory(&players, &recording, change + by, 4000));
            let error = ratio(a.iter().zip(&b).map(|(a, b)| (a - b) as f64), a.iter().map(|a| *a as f64));
            println!("{quality:?} at {change}: {error:.1} dB");
            assert!(error < -90.0, "{quality:?} {change}: {error}");
        }
    }
}
