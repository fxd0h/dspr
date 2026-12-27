// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 fxd0h <weimaraner@gmail.com>

//! What the resampler, the all-pass, the reverb and the head do, compared with theory and not with their own formulas.

mod common;
use common::Random;
use dspr::space::{doppler, seen_from, Distance, Fall};
use dspr::*;
use std::f64::consts::PI;

const RATE: f64 = 48000.0;

fn db(level: f64) -> f64 {
    20.0 * level.log10()
}

/// Level of the tone `freq` (a part of the sample rate) in a sound, and of all that is left without it, both in dB.
fn tone_and_rest(sound: &[f32], freq: f64) -> (f64, f64) {
    // A window (Blackman and Harris) keeps the ends out.
    let n = sound.len() as f64;
    let window = |k: f64| {
        let x = 2.0 * PI * k / n;
        0.35875 - 0.48829 * x.cos() + 0.14128 * (2.0 * x).cos() - 0.01168 * (3.0 * x).cos()
    };
    let (mut cc, mut cs, mut ss, mut yc, mut ys, mut all) = (0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
    for (k, y) in sound.iter().enumerate() {
        let (sin, cos) = (2.0 * PI * freq * k as f64).sin_cos();
        let (w, y) = (window(k as f64), *y as f64);
        (cc, cs, ss, yc, ys, all) = (cc + w * cos * cos, cs + w * cos * sin, ss + w * sin * sin, yc + w * y * cos, ys + w * y * sin, all + w);
    }
    // The best fitting tone.
    let low = cc * ss - cs * cs;
    let (c, s) = ((yc * ss - ys * cs) / low, (ys * cc - yc * cs) / low);
    let rest = sound.iter().enumerate().fold(0.0, |rest, (k, y)| {
        let (sin, cos) = (2.0 * PI * freq * k as f64).sin_cos();
        rest + window(k as f64) * (*y as f64 - c * cos - s * sin).powi(2)
    });
    (db(c.hypot(s)), 10.0 * (2.0 * rest / all).log10())
}

/// One tone at `freq` Hz, sampled at 48 kHz, played at a speed.
fn play(quality: Quality, made_for: f64, speed: f64, freq: f64) -> Vec<f32> {
    let mut resampler = Resampler::<1>::new(quality, made_for);
    resampler.move_to(0, speed, 0);
    let mut out = vec![[0.0f32]; 9000];
    let input: Vec<f32> = (0..resampler.needs(0, 9000)).map(|n| (2.0 * PI * freq / RATE * n as f64).sin() as f32).collect();
    resampler.process(&[&input], &mut out);
    out[800..].iter().map(|y| y[0]).collect()
}

/// The numbers of the table at `Quality`.
#[test]
fn resampler_keeps_tones_and_adds_little() {
    let table = [
        (Quality::Linear, [-1.3, -2.9, -4.3, -5.3], 0.1, -16.0),
        (Quality::Cubic, [-0.3, -1.2, -2.3, -3.3], 0.1, -17.0),
        (Quality::Quick, [0.0, -0.3, -1.7, -3.7], 0.06, -46.0),
        (Quality::Good, [0.0, 0.0, 0.0, -0.5], 0.06, -77.0),
        (Quality::Fine, [0.0, 0.0, 0.0, 0.0], 0.01, -100.0),
    ];
    let mut wrong = Vec::new();
    for (quality, levels, by, rest_below) in table {
        for speed in [44100.0 / 48000.0, 0.5123, 0.7321, 0.99] {
            let (mut most, mut missed) = (f64::MIN, false);
            for (freq, want) in [(1000.0, 0.0), (5000.0, f64::NAN), (10000.0, levels[0]), (15000.0, levels[1]), (18000.0, levels[2]), (20000.0, levels[3])] {
                let (level, rest) = tone_and_rest(&play(quality, 1.0, speed, freq), freq / RATE * speed);
                println!("{quality:?} speed {speed:.4} {freq:>7} Hz: level {level:7.3} dB, rest {rest:7.1} dB");
                missed |= (level - want).abs() > by + 0.05;
                if freq <= 15000.0 {
                    most = most.max(rest);
                }
            }
            if missed || most >= rest_below {
                wrong.push(format!("{quality:?} {speed}: levels off {missed}, rest {most:.1}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Twice as fast, with the filter for it: tones that have no place in the output are gone, those that have one stay.
#[test]
fn resampler_does_not_fold_high_tones_back() {
    for (quality, below) in [(Quality::Quick, -45.0), (Quality::Good, -74.0), (Quality::Fine, -98.0)] {
        for speed in [2.0, 3.3] {
            // The highest tone that fits comes out at 24 kHz.
            let fits = 24000.0 / speed;
            let level = |part: f64| {
                let sound = play(quality, speed, speed, fits * part);
                db((sound.iter().map(|y| (*y as f64).powi(2)).sum::<f64>() / sound.len() as f64 * 2.0).sqrt())
            };
            println!("{quality:?} speed {speed}: {:.2} dB at 0.6, {:.1} dB at 1.4", level(0.6), level(1.4));
            assert!(level(0.6).abs() < 0.3 && level(1.4) < below, "{quality:?} {speed}: {} {}", level(0.6), level(1.4));
        }
    }
    // Without it they come back: the test can tell.
    assert!(tone_and_rest(&play(Quality::Good, 1.0, 2.0, 16000.0), 1.0 / 3.0).0 > -1.0);
}

/// The table against the kernel itself, computed for each place: what the straight line between two rows costs.
#[test]
fn resampler_is_close_to_its_kernel() {
    let bessel = |x: f64| (1..60).rev().fold(1.0, |sum, k| 1.0 + sum * x * x / 4.0 / (k * k) as f64);
    let mut r = Random(3);
    let input: Vec<f32> = (0..3000).map(|_| r.unit()).collect();
    for (quality, taps, half, beta, below) in
        [(Quality::Quick, 8, 0.9, 4.0, -80.0), (Quality::Good, 24, 0.94, 7.0, -92.0), (Quality::Fine, 64, 0.95, 9.0, -115.0)]
    {
        let speed = 0.777;
        let mut out = vec![[0.0f32]; 3000];
        Resampler::<1>::new(quality, speed).process(&[&input], &mut out);
        let (mut far, mut all) = (0.0, 0.0);
        for (n, y) in out.iter().enumerate().skip(100) {
            let place = n as f64 * ((speed * 2f64.powi(32)).round() / 2f64.powi(32));
            let weights = (0..taps).map(|k| place.floor() as i64 - taps / 2 + 1 + k).map(|at| {
                let x = at as f64 - place;
                let sinc = if x == 0.0 { 1.0 } else { (PI * half * x).sin() / (PI * half * x) };
                (at, sinc * bessel(beta * (1.0 - (2.0 * x / taps as f64).powi(2)).max(0.0).sqrt()))
            });
            let (sum, weight) = weights.fold((0.0, 0.0), |(sum, weight), (at, w)| (sum + w * input[at as usize] as f64, weight + w));
            far += (*y.first().unwrap() as f64 - sum / weight).powi(2);
            all += (sum / weight).powi(2);
        }
        let error = 10.0 * f64::log10(far / all);
        println!("{quality:?}: {error:.1} dB");
        assert!(error < below, "{quality:?}: {error}");
    }
}

/// The pitch follows the speed all the way, and nothing jumps.
#[test]
fn resampler_moves_its_pitch_without_clicks() {
    let mut resampler = Resampler::<1>::new(Quality::Good, 1.0);
    resampler.move_to(0, 1.5, 48000);
    let input: Vec<f32> = (0..resampler.needs(0, 60000)).map(|n| (2.0 * PI * 500.0 / RATE * n as f64).sin() as f32).collect();
    let mut out = vec![[0.0f32]; 60000];
    resampler.process(&[&input], &mut out);
    // The speed is kept in steps of 1 / 2^32.
    let add = (0.5 * 2f64.powi(32) / 48000.0).floor() / 2f64.powi(32);
    let mut place = 0.0;
    for (n, y) in out.iter().enumerate() {
        let theory = (2.0 * PI * 500.0 / RATE * place).sin();
        assert!(n < 100 || (y[0] as f64 - theory).abs() < 2e-4, "sample {n}: {} and {theory}", y[0]);
        place += if n + 1 < 48000 { 1.0 + add * (n + 1) as f64 } else { 1.5 };
    }
    // Any numbers as speeds: only sound comes out.
    for speed in [f64::NAN, f64::INFINITY, -1.0, 0.0, 1e300, 1e-300] {
        let mut resampler = Resampler::<2>::new(Quality::Quick, speed);
        resampler.move_to(1, speed, 77);
        let mut out = [[0.0f32; 2]; 1000];
        resampler.process(&[&input, &input[..50]], &mut out);
        assert!(out.iter().flatten().all(|y| y.abs() < 1.5), "{speed}");
    }
}

#[test]
fn distance_and_pitch_follow_their_formulas() {
    let open = Distance::default();
    for (d, want) in [(0.0, 1.0), (1.0, 1.0), (2.0, 0.5), (10.0, 0.1), (1e9, 0.001), (f64::NAN, 1.0)] {
        assert!((open.gain(d) - want).abs() < 1e-15, "{d}");
    }
    let line = Distance { fall: Fall::Linear, nearest: 10.0, farthest: 110.0, rolloff: 1.0 };
    assert!((line.gain(35.0) - 0.75).abs() < 1e-15 && line.gain(111.0) == 0.0);
    let power = Distance { fall: Fall::Power, nearest: 2.0, farthest: 1e6, rolloff: 1.7 };
    for d in [2.0f64, 3.0, 77.7, 1e5] {
        assert!((power.gain(d) / (d / 2.0).powf(-1.7) - 1.0).abs() < 1e-13, "{d}");
    }
    let bad = [f64::NAN, f64::INFINITY, -1.0, 0.0, 1e300];
    for fall in [Fall::Inverse, Fall::Linear, Fall::Power] {
        for n in 0..625 {
            let [a, b, c, d] = [bad[n % 5], bad[n / 5 % 5], bad[n / 25 % 5], bad[n / 125]];
            let gain = Distance { fall, nearest: a, farthest: b, rolloff: c }.gain(d);
            assert!((0.0..=1.0).contains(&gain), "{fall:?} {a} {b} {c} {d}: {gain}");
        }
    }
    // A horn of a train at 30 m/s: the textbook's c / (c - v) and c / (c + v).
    let (still, east) = ([0.0; 3], [30.0, 0.0, 0.0]);
    let pitch = |x: f64| doppler(340.0, still, still, [x, 0.0, 0.0], east);
    assert!((pitch(-50.0) - 340.0 / 310.0).abs() < 1e-15 && (pitch(50.0) - 340.0 / 370.0).abs() < 1e-15);
    // The listener runs toward it.
    assert!((doppler(340.0, still, [-34.0, 0.0, 0.0], [-9.0, 0.0, 0.0], still) - 1.1).abs() < 1e-15);
    assert_eq!((pitch(0.0), doppler(340.0, still, still, [0.0, 5.0, 0.0], east)), (1.0, 1.0));
    // Faster than sound: held at 0.95 of it.
    let fast = |l: f64, s: f64| doppler(340.0, still, [l, 0.0, 0.0], [-9.0, 0.0, 0.0], [s, 0.0, 0.0]);
    assert!((fast(0.0, 900.0) - 20.0).abs() < 1e-12 && (fast(900.0, 0.0) - 0.05).abs() < 1e-12);
    for n in 0..3125 {
        let [a, b, c, d, e] = [bad[n % 5], bad[n / 5 % 5], bad[n / 25 % 5], bad[n / 125 % 5], bad[n / 625]];
        let pitch = doppler(a, still, [b, 1.0, c], [d, 2.0, 0.0], [e, 0.0, b]);
        assert!((0.025..=39.001).contains(&pitch), "{a} {b} {c} {d} {e}: {pitch}");
    }
    let seen = seen_from([1.0; 3], [0.0, 2.0, 0.0], [1.0, 4.0, 5.0]);
    assert!((seen.distance - 5.0).abs() < 1e-15 && (seen.side - 0.6).abs() < 1e-15);
    assert_eq!(seen_from([1.0; 3], [0.0, 2.0, 0.0], [1.0; 3]).side, 0.0);
}

/// The sum over an impulse answer at one frequency, as real and imaginary part.
fn at(answer: &[f64], freq: f64) -> [f64; 2] {
    answer.iter().enumerate().fold([0.0; 2], |[re, im], (n, y)| {
        let (sin, cos) = (2.0 * PI * freq / RATE * n as f64).sin_cos();
        [re + y * cos, im - y * sin]
    })
}

#[test]
fn all_pass_passes_all() {
    for (delay, gain) in [(1, 0.7), (3, -0.5), (149, 0.75)] {
        let mut click = vec![[0.0f32]; 20000];
        click[0] = [1.0];
        AllPass::<1>::new(200, delay, gain).process(&mut click);
        let click: Vec<f64> = click.iter().map(|y| y[0] as f64).collect();
        for freq in [10.0, 333.0, 5000.0, 23000.0] {
            let [re, im] = at(&click, freq);
            assert!((re.hypot(im) - 1.0).abs() < 1e-5, "{delay} {gain} {freq}: {}", re.hypot(im));
        }
    }
}

/// The energy near a frequency, for a piece of 40 ms every 10 ms, in dB. The window (Blackman and Harris) keeps tones that last longer out.
fn near(sound: &[f32], freq: f64) -> Vec<f64> {
    let window: Vec<f64> = (0..1920)
        .map(|n| {
            let x = 2.0 * PI * n as f64 / 1920.0;
            0.35875 - 0.48829 * x.cos() + 0.14128 * (2.0 * x).cos() - 0.01168 * (3.0 * x).cos()
        })
        .collect();
    let level = |from: usize| {
        let piece: Vec<f64> = sound[from..].iter().zip(&window).map(|(y, w)| *y as f64 * w).collect();
        10.0 * (-4..=4).map(|k| at(&piece, freq * (1.0 + 0.01 * k as f64)).iter().map(|x| x * x).sum::<f64>()).sum::<f64>().log10()
    };
    (0..sound.len() - 1920).step_by(480).map(level).collect()
}

/// Seconds for 60 dB, from the straight line that fits best between 5 and 45 dB below the beginning.
fn decay(levels: &[f64], seconds: f64) -> f64 {
    // The energy that is still to come (M. R. Schroeder, 1965).
    let mut rest = 0.0;
    let mut left: Vec<f64> = levels
        .iter()
        .rev()
        .map(|db| {
            rest += 10f64.powf(db / 10.0);
            10.0 * f64::log10(rest)
        })
        .collect();
    left.reverse();
    let points: Vec<(f64, f64)> = left.iter().enumerate().map(|(n, db)| (n as f64 * seconds, db - left[0])).filter(|p| (-45.0..-5.0).contains(&p.1)).collect();
    let n = points.len() as f64;
    let (x, y) = points.iter().fold((0.0, 0.0), |(x, y), p| (x + p.0 / n, y + p.1 / n));
    let (up, down) = points.iter().fold((0.0, 0.0), |(up, down), p| (up + (p.0 - x) * (p.1 - y), down + (p.0 - x).powi(2)));
    -60.0 * down / up
}

#[test]
fn reverb_lasts_as_long_as_it_should() {
    for (time, high_time, size) in [(0.5, 0.5, 0.5), (1.8, 0.9, 1.0), (6.0, 1.5, 1.0), (12.0, 12.0, 2.0)] {
        let settings = ReverbSettings { time, high_time, ..Default::default() };
        let mut block = vec![[0.0f32]; (time * RATE) as usize];
        block[0] = [1.0];
        Reverb::<1>::new(RATE, size, 0.0, settings).process(&mut block);
        let sound: Vec<f32> = block.iter().map(|y| y[0]).collect();
        let (low, high) = (decay(&near(&sound, 150.0), 0.01), decay(&near(&sound, 5000.0), 0.01));
        println!("asked {time} s and {high_time} s at 5 kHz, size {size}: {low:.3} s and {high:.3} s");
        assert!((low / time - 1.0).abs() < 0.08 && (high / high_time - 1.0).abs() < 0.08, "{time} {high_time}: {low} {high}");
    }
}

#[test]
fn reverb_is_dense_wide_and_level() {
    let settings = ReverbSettings::default();
    let mut room = Reverb::<2>::new(RATE, 1.0, 0.0, settings);
    room.move_to(1, ReverbSettings { other_side: true, ..settings }, 0);
    let mut block = vec![[0.0f32; 2]; 48000];
    block[0] = [1.0; 2];
    room.process(&mut block);
    let product = |a: usize, b: usize| block.iter().map(|y| y[a] as f64 * y[b] as f64).sum::<f64>();
    let alike = product(0, 1) / (product(0, 0) * product(1, 1)).sqrt();
    // Echo density (J. S. Abel and P. Huang, 2006): 1 when as many samples lie outside of one standard deviation as in noise.
    let piece = &block[7200..8200];
    let spread = (piece.iter().map(|y| (y[0] as f64).powi(2)).sum::<f64>() / 1000.0).sqrt();
    let density = piece.iter().filter(|y| y[0].abs() as f64 > spread).count() as f64 / 317.3;
    println!("left against right {alike:.3}; echo density after 150 ms {density:.2}");
    assert!(alike.abs() < 0.15 && density > 0.8, "{alike} {density}");

    // Noise at a level of 1 stays near it.
    for time in [0.3, 2.0, 20.0] {
        let mut r = Random(9);
        let mut noise: Vec<[f32; 1]> = (0..(time * 2.0 * RATE) as usize).map(|_| [r.unit() * 3f32.sqrt()]).collect();
        Reverb::<1>::new(RATE, 1.0, 0.0, ReverbSettings { time, high_time: time, ..settings }).process(&mut noise);
        let end = &noise[noise.len() / 2..];
        let level = 10.0 * (end.iter().map(|y| (y[0] as f64).powi(2)).sum::<f64>() / end.len() as f64).log10();
        println!("noise through {time} s: {level:.2} dB");
        assert!(level < 1.0 && level > -8.0, "{time}: {level}");
    }
}

/// Settings that jump everywhere must not make it loud, and settings that move must not click.
#[test]
fn reverb_takes_any_settings() {
    let bad = [f64::NAN, f64::INFINITY, -1.0, 0.0, 1e300, 1e-300, 0.5];
    let mut r = Random(12);
    let mut room = Reverb::<4>::new(RATE, f64::NAN, f64::NAN, ReverbSettings::default());
    for _ in 0..3000 {
        for v in 0..4 {
            let mut any = || bad[r.below(7)];
            let settings = ReverbSettings { time: any(), high_time: any(), high: any(), diffusion: any(), other_side: v > 1 };
            room.move_to(v, settings, (r.below(3) * 40) as u32);
        }
        let mut block = r.block::<4>(0, 100);
        room.process(&mut block);
        assert!(block.iter().flatten().all(|y| y.abs() < 40.0));
    }
    let tone: Vec<[f32; 1]> = (0..48000).map(|n| [(2.0 * PI * 100.0 / RATE * n as f64).sin() as f32]).collect();
    let bend = |samples: u32| {
        let mut room = Reverb::<1>::new(RATE, 1.0, 0.0, ReverbSettings::default());
        let mut block = tone.clone();
        room.process(&mut block[..24000]);
        room.move_to(0, ReverbSettings { time: 0.3, high_time: 0.1, other_side: true, ..Default::default() }, samples);
        room.process(&mut block[24000..]);
        block[23000..].windows(3).map(|y| (y[2][0] - 2.0 * y[1][0] + y[0][0]).abs()).fold(0.0, f32::max)
    };
    println!("largest bend: at once {}, in 4800 samples {}", bend(0), bend(4800));
    assert!(bend(4800) < 1e-3 && bend(0) > 1e-2);
}

/// Level and delay of each ear against the ball of the paper.
#[test]
fn head_is_the_ball_of_its_paper() {
    let time = 0.0875 / 343.2;
    for degrees in [-90.0f64, -50.0, -10.0, 0.0, 25.0, 60.0, 90.0] {
        let mut head = Head::<1>::new(RATE, 0.0875);
        head.move_to(0, degrees.to_radians().sin(), 1.0, 0);
        let mut click = vec![[0.0f32]; 4096];
        click[0] = [1.0];
        let mut sum = vec![[0.0f32; 2]; 4096];
        head.add(&click, &mut sum);
        for (ear, toward) in [-1.0, 1.0].into_iter().enumerate() {
            let answer: Vec<f64> = sum.iter().map(|y| y[ear] as f64).collect();
            let angle = 90.0 - toward * degrees;
            let high = 1.05 + 0.95 * (angle / 150.0 * PI).cos();
            for freq in [100.0, 500.0, 2000.0, 8000.0] {
                let [re, im] = at(&answer, freq);
                // The bilinear transform bends the frequency.
                let w = 2.0 * RATE * (PI * freq / RATE).tan() * time / 2.0;
                let theory = (1.0 + (high * w).powi(2)).sqrt() / (1.0 + w * w).sqrt();
                assert!((db(re.hypot(im)) - db(theory)).abs() < 0.05 + freq / 80_000.0, "{degrees} {ear} {freq}: {} {theory}", re.hypot(im));
                let turn = (high * w).atan() - w.atan();
                let radians = angle.to_radians();
                let way = if angle < 90.0 { 1.0 - radians.cos() } else { 1.0 + radians - PI / 2.0 };
                let want = turn - 2.0 * PI * freq * (time * way + 3.0 / RATE);
                let off = (im.atan2(re) - want).rem_euclid(2.0 * PI);
                assert!(off.min(2.0 * PI - off) < 0.02 * freq / 1000.0 + 1e-3, "{degrees} {ear} {freq}: phase off by {off}");
            }
        }
    }
}

#[test]
fn head_moves_without_clicks() {
    let tone: Vec<[f32; 1]> = (0..96000).map(|n| [(2.0 * PI * 200.0 / RATE * n as f64).sin() as f32]).collect();
    let bend = |samples: u32| {
        let mut head = Head::<1>::new(RATE, 0.0875);
        let mut sum = vec![[0.0f32; 2]; 96000];
        for (n, (tone, sum)) in tone.chunks(480).zip(sum.chunks_mut(480)).enumerate() {
            head.move_to(0, (n as f64 / 100.0 * PI).sin(), 1.0, samples);
            head.add(tone, sum);
        }
        (0..2).map(|ear| sum[1000..].windows(3).map(|y| (y[2][ear] - 2.0 * y[1][ear] + y[0][ear]).abs()).fold(0.0, f32::max)).fold(0.0, f32::max)
    };
    // The tone itself bends by (2 pi 200 / 48000)^2 = 0.0007.
    // A move of 960 samples is cut short by the next one after 480: it must go on from where it is.
    println!("largest bend: at once {}, moving {}, cut short {}", bend(0), bend(480), bend(960));
    assert!(bend(480) < 1.5e-3 && bend(960) < 1.5e-3 && bend(0) > 2e-3);
    let mut head = Head::<2>::new(f64::NAN, f64::INFINITY);
    for side in [f64::NAN, f64::INFINITY, -1e300] {
        head.move_to(0, side, 1.0, 5);
        let mut sum = [[0.0f32; 2]; 300];
        head.add(&[[1.0; 2]; 300], &mut sum);
        assert!(sum.iter().flatten().all(|y| y.abs() < 5.0));
    }
}

/// All numbers of 16 and 24 bits there and back, and any `f32` against the rule, done in whole numbers.
#[test]
fn samples_come_back_as_they_were() {
    let all: Vec<i16> = (i16::MIN..=i16::MAX).collect();
    let (mut sound, mut back) = (vec![0.0f32; 65536], vec![0i16; 65536]);
    samples::from_i16(&all, &mut sound);
    samples::to_i16(&sound, &mut back);
    assert_eq!(all, back);
    assert_eq!((sound[0], sound[65535]), (-1.0, 32767.0 / 32768.0));

    let all: Vec<i32> = (-(1 << 23)..1 << 23).collect();
    let packed: Vec<[u8; 3]> = all.iter().map(|x| [*x as u8, (x >> 8) as u8, (x >> 16) as u8]).collect();
    let (mut sound, mut other) = (vec![0.0f32; 1 << 24], vec![0.0f32; 1 << 24]);
    samples::from_i24(&packed, &mut sound);
    samples::from_i24_in_32(&all.iter().map(|x| x ^ 0x5A00_0000).collect::<Vec<_>>(), &mut other);
    assert!(sound == other && all.iter().zip(&sound).all(|(x, y)| *y as f64 == *x as f64 / 8388608.0));
    let (mut a, mut b) = (vec![[0; 3]; 1 << 24], vec![0; 1 << 24]);
    samples::to_i24(&sound, &mut a);
    samples::to_i24_in_32(&sound, &mut b);
    assert!(a == packed && b == all);

    let mut r = Random(31);
    for kind in 0..common::KINDS {
        let mut from: Vec<f32> = (0..50_000).map(|_| r.value(kind)).collect();
        // Ties, and numbers next to them.
        from.extend((0..50_000).map(|n| f32::from_bits(((r.below(65536) as f32 - 32768.0 + 0.5) / 32768.0).to_bits() + n % 3 - (n % 3 > 1) as u32 * 3)));
        let rule = |x: f32, bits: u32| -> i64 {
            let (scale, x) = (1i64 << (bits - 1), x as f64);
            let x = if x.is_nan() { 0.0 } else { (x * scale as f64).clamp(-scale as f64, scale as f64 - 1.0) };
            let (low, over) = (x.floor() as i64, x - x.floor());
            low + (over > 0.5 || over == 0.5 && low & 1 == 1) as i64
        };
        let (mut a, mut b) = (vec![0i16; from.len()], vec![0i32; from.len()]);
        samples::to_i16(&from, &mut a);
        samples::to_i24_in_32(&from, &mut b);
        for (n, x) in from.iter().enumerate() {
            assert_eq!((a[n] as i64, b[n] as i64), (rule(*x, 16), rule(*x, 24)), "{x:e}");
        }
    }
}

/// The answer of both ears to a click from a direction given in degrees: to the right from the front, and up.
fn heard(rate: f64, model: Model, turn: f64, height: f64) -> [Vec<f64>; 2] {
    let (turn, height) = (turn.to_radians(), height.to_radians());
    let mut ears = Ears::<1>::new(rate, model);
    ears.move_to(0, [turn.sin() * height.cos(), height.sin(), turn.cos() * height.cos()], 1.0, 0);
    let mut click = vec![[0.0f32]; 2048];
    click[0] = [1.0];
    let mut sum = vec![[0.0f32; 2]; 2048];
    ears.add(&click, &mut sum);
    [0, 1].map(|ear| sum.iter().map(|y| y[ear] as f64).collect())
}

fn level(answer: &[f64], freq: f64) -> f64 {
    let [re, im] = at(answer, freq);
    db(re.hypot(im))
}

#[test]
fn ears_tell_the_directions_apart() {
    let freqs: Vec<f64> = (0..30).map(|n| 300.0 * 50f64.powf(n as f64 / 29.0)).collect();
    let apart = |a: &[f64], b: &[f64]| (freqs.iter().map(|f| (level(a, *f) - level(b, *f)).powi(2)).sum::<f64>() / 30.0).sqrt();
    for model in [Model::Ku100, Model::Kemar] {
        let [front, back] = [0.0, 180.0].map(|turn| heard(RATE, model, turn, 0.0));
        println!("{model:?}: front against back {:.1} dB", apart(&front[1], &back[1]));
        assert!(apart(&front[1], &back[1]) > 3.0);
        // In the middle both ears hear the same, and left is right in a mirror.
        assert_eq!(front[0], front[1]);
        let ([left, right], [other_left, other_right]) = (heard(RATE, model, 50.0, 20.0), heard(RATE, model, -50.0, 20.0));
        assert!(left == other_right && right == other_left);
        // From the right: the left ear is later by 0.6 to 0.8 ms, and weaker.
        let [left, right] = heard(RATE, model, 90.0, 0.0);
        let first = |x: &[f64]| x.iter().position(|y| y.abs() > 0.15 * x.iter().fold(0.0, |m: f64, y| m.max(y.abs()))).unwrap() as f64;
        let late = (first(&left) - first(&right)) / 48.0;
        println!("{model:?}: left ear late by {late:.2} ms, weaker at 6 kHz by {:.1} dB", level(&right, 6000.0) - level(&left, 6000.0));
        assert!((0.55..0.85).contains(&late) && level(&right, 6000.0) - level(&left, 6000.0) > 10.0);
        // The notch of the outer ear climbs with the height of the sound.
        let notch = |height: f64| {
            let answer = &heard(RATE, model, 0.0, height)[1];
            (0..160).map(|n| 4500.0 + 50.0 * n as f64).min_by(|a, b| level(answer, *a).total_cmp(&level(answer, *b))).unwrap()
        };
        let notches = [-45.0, 0.0, 45.0].map(notch);
        println!("{model:?}: notch in front at heights of -45, 0 and 45 degrees: {notches:?} Hz");
        assert!(notches[0] < notches[1] && notches[1] + 1500.0 < notches[2]);
        // Other sample rates give the same levels.
        for rate in [44100.0, 96000.0] {
            let ([_, here], [_, there]) = (heard(RATE, model, 70.0, 30.0), heard(rate, model, 70.0, 30.0));
            for freq in [100.0, 1000.0, 5000.0, 12000.0, 15000.0] {
                let far = level(&here, freq) - level(&there, freq * RATE / rate);
                assert!(far.abs() < 0.7, "{model:?} {rate} {freq}: {far}");
            }
        }
    }
}

#[test]
fn listener_who_turns_hears_the_sound_turn() {
    let (up, sound) = ([0.0, 0.0, 1.0], [3.0, 4.0, 2.0]);
    let close = |a: [f64; 3], b: [f64; 3]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-12);
    assert!(close(space::direction([0.0; 3], [0.0, 7.0, 0.0], up, sound), [3.0, 2.0, 4.0]));
    // Looks to the right: what was right is in front, what was in front is left.
    assert!(close(space::direction([0.0; 3], [0.1, 0.0, 0.0], up, sound), [-4.0, 2.0, 3.0]));
    // Looks up a little, with `up` left as it was.
    let angle = 0.3f64;
    let [_, high, front] = space::direction([0.0; 3], [0.0, angle.cos(), angle.sin()], up, [0.0, 1.0, 0.0]);
    assert!((high + angle.sin()).abs() < 1e-12 && (front - angle.cos()).abs() < 1e-12);
    assert_eq!(space::direction([0.0; 3], [0.0; 3], up, sound)[0], 0.0);
}

/// Over the head in two seconds, from front to back, with a new direction every 5 ms.
#[test]
fn ears_move_without_clicks() {
    let tone: Vec<[f32; 1]> = (0..96000).map(|n| [(2.0 * PI * 200.0 / RATE * n as f64).sin() as f32]).collect();
    let bend = |samples: u32| {
        let mut ears = Ears::<1>::new(RATE, Model::Kemar);
        let mut sum = vec![[0.0f32; 2]; 96000];
        for (n, (tone, sum)) in tone.chunks(240).zip(sum.chunks_mut(240)).enumerate() {
            let angle = n as f64 / 400.0 * PI;
            ears.move_to(0, [0.3, angle.sin(), angle.cos()], 1.0, samples);
            ears.add(tone, sum);
        }
        (0..2).map(|ear| sum[1000..].windows(3).map(|y| (y[2][ear] - 2.0 * y[1][ear] + y[0][ear]).abs()).fold(0.0, f32::max)).fold(0.0, f32::max)
    };
    // The tone itself bends by 0.0007 times its level.
    // A move of 480 samples is cut short by the next one after 240: it must go on from where it is.
    println!("largest bend: at once {}, moving {}, cut short {}", bend(0), bend(240), bend(480));
    assert!(bend(240) < 1.4e-3 && bend(480) < 1.4e-3 && bend(0) > 2.0 * bend(240));
    // Any directions and settings: only sound comes out.
    let bad = [f64::NAN, f64::INFINITY, -1e300, 0.0, 1e-300, 1.0];
    let mut ears = Ears::<2>::new(f64::NAN, Model::Ku100);
    for n in 0..216 {
        ears.move_to(0, [bad[n % 6], bad[n / 6 % 6], bad[n / 36]], 1.0, 5);
        let mut sum = [[0.0f32; 2]; 100];
        ears.add(&[[1.0; 2]; 100], &mut sum);
        assert!(sum.iter().flatten().all(|y| y.abs() < 20.0));
    }
}
