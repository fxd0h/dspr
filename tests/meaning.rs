// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 fxd0h <weimaraner@gmail.com>

//! What the effects do, compared with theory and not with their own formulas.

mod common;
use common::Random;
use dspr::design::{self, Coefficients};
use dspr::{frames, Biquad, Comb, Curve, CurveError, Effect, Envelope, OnePole};
use std::f64::consts::PI;

const RATE: f64 = 48000.0;

/// The level of a steady tone after the effect, from its answer to a single 1 (a Fourier sum).
fn measured(effect: &mut dyn Effect<1>, freqs: &[f64]) -> Vec<f64> {
    let mut answer = vec![0.0f32; 1 << 17];
    answer[0] = 1.0;
    effect.process(frames::of(&mut answer));
    let level = |freq: &f64| {
        let w = 2.0 * PI * freq / RATE;
        let (re, im) = answer.iter().enumerate().fold((0.0, 0.0), |(re, im), (n, y)| {
            let (sin, cos) = (w * n as f64).sin_cos();
            (re + *y as f64 * cos, im - *y as f64 * sin)
        });
        re.hypot(im)
    };
    freqs.iter().map(level).collect()
}

fn db(level: f64) -> f64 {
    20.0 * level.log10()
}

/// The analogue filters that the designs stand for, as levels at the frequency `w` (1 = the filter's own), with `q` and `a` = 10^(gain/40).
type Analogue = fn(w: f64, q: f64, a: f64) -> f64;

/// |n0 + n1 s + n2 s^2| at s = i w.
fn at(w: f64, [n0, n1, n2]: [f64; 3]) -> f64 {
    (n0 - n2 * w * w).hypot(n1 * w)
}

/// The bilinear transform bends the frequencies, and does nothing else.
#[test]
fn biquad_designs_have_the_levels_of_their_analogue_filters() {
    type Design = fn(f64, f64, f64) -> Coefficients;
    let designs: [(&str, Design, Analogue); 8] = [
        ("low_pass", |f, q, _| design::low_pass(RATE, f, q), |w, q, _| 1.0 / at(w, [1.0, 1.0 / q, 1.0])),
        ("high_pass", |f, q, _| design::high_pass(RATE, f, q), |w, q, _| w * w / at(w, [1.0, 1.0 / q, 1.0])),
        ("band_pass", |f, q, _| design::band_pass(RATE, f, q), |w, q, _| w / q / at(w, [1.0, 1.0 / q, 1.0])),
        ("notch", |f, q, _| design::notch(RATE, f, q), |w, q, _| at(w, [1.0, 0.0, 1.0]) / at(w, [1.0, 1.0 / q, 1.0])),
        ("all_pass", |f, q, _| design::all_pass(RATE, f, q), |_, _, _| 1.0),
        ("peak", |f, q, g| design::peak(RATE, f, q, g), |w, q, a| at(w, [1.0, a / q, 1.0]) / at(w, [1.0, 1.0 / a / q, 1.0])),
        ("low_shelf", |f, q, g| design::low_shelf(RATE, f, q, g), |w, q, a| a * at(w, [a, a.sqrt() / q, 1.0]) / at(w, [1.0, a.sqrt() / q, a])),
        ("high_shelf", |f, q, g| design::high_shelf(RATE, f, q, g), |w, q, a| a * at(w, [1.0, a.sqrt() / q, a]) / at(w, [a, a.sqrt() / q, 1.0])),
    ];
    for (name, design, analogue) in designs {
        for (freq, q, gain) in [(200.0, design::FLAT, 6.0), (1000.0, design::FLAT, -12.0), (1000.0, 8.0, 12.0), (9000.0, 1.3, -3.0), (20000.0, 0.5, 9.0)] {
            let settings = design(freq, q, gain);
            let bent = |f: f64| (PI * f / RATE).tan();
            let freqs = [30.0, 100.0, 200.0, 400.0, 950.0, 1000.0, 1100.0, 3000.0, 9000.0, 15000.0, 20000.0, 23000.0];
            for (f, level) in freqs.iter().zip(measured(&mut Biquad::<1>::new(settings), &freqs)) {
                let theory = analogue(bent(*f) / bent(freq), q, 10f64.powf(gain / 40.0));
                assert!((level - theory).abs() < 4e-4 * theory.max(1.0), "{name} {freq} {q} {gain} at {f}: {level} and {theory}");
                assert!((settings.response(RATE, *f) - theory).abs() < 4e-4 * theory.max(1.0), "{name}: response at {f}");
            }
        }
    }
}

/// The limits that the documentation of `design` names.
#[test]
fn low_frequencies_miss_by_no_more_than_documented() {
    let worst =
        |freq: f64| (0..200).map(|n| db(design::low_pass(RATE, freq * (1.0 + n as f64 / 1000.0), design::FLAT).response(RATE, 0.0)).abs()).fold(0.0, f64::max);
    println!("worst gain error of a low-pass for steady values: 5 Hz {:.3} dB, 20 Hz {:.3} dB, 100 Hz {:.4} dB", worst(5.0), worst(20.0), worst(100.0));
    assert!(worst(20.0) < 0.15 && worst(5.0) < 2.2);
}

#[test]
fn strange_settings_give_filters_that_do_not_grow() {
    for (rate, freq, q) in [
        (48000.0, 0.0, 1.0),
        (48000.0, 1e9, 1.0),
        (48000.0, -5.0, -1.0),
        (48000.0, f64::NAN, f64::NAN),
        (0.0, 100.0, 0.0),
        (48000.0, 5.0, 1e9),
        (48000.0, 9000.0, 1000.0),
    ] {
        for c in [design::low_pass(rate, freq, q), design::high_pass(rate, freq, q), design::peak(rate, freq, q, 1e9), design::high_shelf(rate, freq, q, -90.0)]
        {
            assert!([c.b0, c.b1, c.b2].iter().all(|b| b.is_finite()), "{c:?}");
            assert!(c.a2 < 1.0 && (c.a1.abs() as f64) < 1.0 + c.a2 as f64, "{c:?} is not stable");
        }
    }
}

#[test]
fn one_pole_halves_its_steady_level_when_it_should() {
    for freq in [20.0, 300.0, 5000.0] {
        let mut sound = vec![1.0f32; 48000];
        OnePole::<1>::new(design::one_pole_low_pass(RATE, freq)).process(frames::of(&mut sound));
        // An RC low-pass that starts at 0 reaches 1 - 1/e after 1 / (2 pi f) seconds.
        let n = (RATE / (2.0 * PI * freq)).round();
        let theory = 1.0 - (-2.0 * PI * freq * n / RATE).exp();
        let got = sound[n as usize - 1] as f64;
        assert!((got - theory).abs() < 1e-4, "{freq}: {got} and {theory}");
        assert!((sound[47999] - 1.0).abs() < 1e-3);
    }
}

#[test]
fn envelope_leaves_one_percent_after_its_times() {
    for rate in [44100.0, 48000.0, 96000.0] {
        for (attack, release) in [(0.002, 0.05), (0.1, 0.5)] {
            let (up, down) = ((rate * attack) as usize, (rate * release) as usize);
            let mut sound: Vec<[f32; 2]> = (0..up).map(|n| [if n % 2 == 0 { 1.0 } else { -1.0 }, 1.0]).collect();
            let mut envelope = Envelope::new(rate, attack, release);
            envelope.process(&mut sound);
            let [level, other] = sound[up - 1];
            assert_eq!(level, other, "the sign must not matter");
            assert!((level - 0.99).abs() < 3e-4, "attack {attack} at {rate}: {level}");
            let mut quiet = vec![[0.0; 2]; down];
            envelope.process(&mut quiet);
            assert!((quiet[down - 1][0] / level - 0.01).abs() < 3e-4, "release {release} at {rate}: {}", quiet[down - 1][0]);
        }
    }
    // No time at all: the level itself.
    let mut sound = [[0.5], [-0.25], [1.0]];
    Envelope::new(48000.0, 0.0, 0.0).process(&mut sound);
    assert_eq!(sound, [[0.5], [0.25], [1.0]]);
}

#[test]
fn comb_delays_by_the_samples_that_were_asked_for() {
    let sound: Vec<[f32; 1]> = Random(9).block(0, 2000);
    for delay in [1, 2, 3, 4, 5, 63, 64, 254, 255, 700, 1022] {
        let mut out = sound.clone();
        Comb::<1>::new(1000, delay as f32, 0.0).process(&mut out);
        for n in 0..2000 {
            assert_eq!(out[n], if n < delay { [0.0] } else { sound[n - delay] }, "delay {delay}, sample {n}");
        }
    }
    // Between two samples, with feedback: 1 comes back halved between samples 2 and 3, and again after the same way.
    let mut out = [[0.0f32]; 8];
    out[0] = [1.0];
    Comb::<1>::new(10, 2.5, 0.5).process(&mut out);
    assert_eq!(out.map(|[y]| y), [0.0, 0.0, 0.5, 0.5, 0.125, 0.25, 0.15625, 0.09375]);
}

#[test]
fn comb_keeps_the_delay_in_its_range() {
    let mut comb = Comb::<1>::new(1000, 0.0, 0.0);
    assert_eq!(comb.longest(), 1022);
    for (delay, real) in [(f32::NAN, 1), (-3.0, 1), (0.5, 1), (1022.0, 1022), (1022.5, 1022), (1023.0, 1022), (1e30, 1022), (f32::INFINITY, 1022)] {
        comb.reset();
        comb.set(0, delay, 0.0);
        let mut out = vec![[0.0]; 1100];
        out[0] = [1.0];
        comb.process(&mut out);
        assert_eq!(out.iter().position(|y| *y == [1.0]), Some(real), "{delay}");
    }
}

#[test]
fn curve_is_the_arc_of_its_three_points() {
    let curve = Curve::new(&[[0.0, 1.0], [2.0, 5.0], [6.0, -3.0]], &[[1.0, 6.0], [4.0, 1.0]]).unwrap();
    for (p, c) in [([[0.0, 1.0], [2.0, 5.0]], [1.0, 6.0]), ([[2.0, 5.0], [6.0, -3.0]], [4.0, 1.0])] {
        for n in 1..1000 {
            let t = n as f32 / 1000.0;
            let arc = |i: usize| (1.0 - t) * (1.0 - t) * p[0][i] + 2.0 * t * (1.0 - t) * c[i] + t * t * p[1][i];
            assert!((curve.read_plain(arc(0)) - arc(1)).abs() < 1e-5, "{t}");
        }
    }
    let ends = [(0.0, 1.0), (2.0, 5.0), (6.0, -3.0), (-9.0, 1.0), (99.0, -3.0), (f32::NAN, 1.0)];
    for (x, y) in ends {
        assert_eq!(curve.read_plain(x), y);
    }
    let line = Curve::lines(&[[1.0, 0.0], [3.0, 1.0]]).unwrap();
    assert!((line.read_plain(1.5) - 0.25).abs() < 1e-6);
}

#[test]
fn curve_refuses_points_that_make_none() {
    let no = |points: &[[f32; 2]], controls: &[[f32; 2]]| Curve::new(points, controls).unwrap_err();
    assert_eq!(no(&[], &[]), CurveError::NoPoints);
    assert_eq!(no(&[[0.0, 0.0], [1.0, 0.0]], &[]), CurveError::ControlCount);
    assert_eq!(no(&[[0.0, 0.0], [1.0, f32::NAN]], &[[0.5, 0.0]]), CurveError::NotFinite);
    assert_eq!(no(&[[0.0, 0.0], [0.0, 1.0]], &[[0.0, 0.0]]), CurveError::Order);
    let mut one = [5.0, f32::NAN, -5.0];
    Curve::new(&[[0.0, 7.0]], &[]).unwrap().read(&mut one);
    assert_eq!(one, [7.0; 3]);
}
