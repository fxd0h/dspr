// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 fxd0h <weimaraner@gmail.com>

//! What the functions do, checked without their formulas.

use crate::common::Random;
use crate::modes::{each_mode, MODES};
use crate::values::values;
use dspr::block::curve::Curve;
use dspr::block::{biquad, cascade, comb, curve, envelope, one_pole, Block, BLOCK};
use dspr::design;

const RESONANT: biquad::Coefficients = biquad::Coefficients { b0: 0.2, b1: 0.4, b2: 0.2, a1: -0.6, a2: 0.2 };

fn impulse() -> Block {
    let mut x = [0.0; BLOCK];
    x[0] = 1.0;
    x
}

/// A biquad in `f64`.
fn reference(c: &biquad::Coefficients, x: &[f64]) -> Vec<f64> {
    let [b0, b1, b2, a1, a2] = [c.b0, c.b1, c.b2, c.a1, c.a2].map(f64::from);
    let (mut past, mut out) = ([0.0; 4], vec![]);
    for x in x {
        let y = b0 * x + b1 * past[0] + b2 * past[1] - a1 * past[2] - a2 * past[3];
        past = [*x, past[0], y, past[2]];
        out.push(y);
    }
    out
}

#[test]
fn block_biquad_impulse_response() {
    let mut y = impulse();
    let exact = reference(&RESONANT, &y.map(f64::from));
    each_mode("biquad", |mode| {
        y = impulse();
        mode.run(|| biquad::fast(&mut y, &RESONANT, &mut [0.0; 4]));
        for (n, (got, exact)) in y.iter().zip(&exact).enumerate() {
            assert!((*got as f64 - exact).abs() < 2e-7, "{n}: {got} {exact}");
        }
    });
}

#[test]
fn block_cascade_is_two_filters_in_a_row() {
    let mut sound = [[0.0; BLOCK]; 4];
    sound[0] = impulse();
    sound[2] = values(&mut Random(3), 0);
    let input: Vec<f64> = sound.as_flattened().iter().map(|x| *x as f64).collect();
    for c in [RESONANT, design::low_pass(48000.0, 3000.0, design::FLAT), design::high_pass(48000.0, 5000.0, 2.0)] {
        let exact = reference(&c, &reference(&c, &input));
        let (mut one, mut state) = (sound, [0.0; 4]);
        one.iter_mut().for_each(|x| cascade::fast(x, &c, &mut state));
        for (n, (got, exact)) in one.as_flattened().iter().zip(&exact).enumerate() {
            assert!((*got as f64 - exact).abs() < 3e-6, "{n}: {got} {exact}");
        }
    }
}

#[test]
fn block_one_pole_impulse_response() {
    let mut y = impulse();
    one_pole::fast(&mut y, 0.3, 0.6, &mut [0.0; 4]);
    for (n, got) in y.iter().enumerate() {
        let exact = 0.3f32 as f64 * (-(0.6f32 as f64)).powi(n as i32);
        assert!((*got as f64 - exact).abs() < 1e-7, "{n}: {got} {exact}");
    }
}

/// The formula for the factors in the documentation: after the time the distance to a steady level is 1 %.
#[test]
fn block_envelope_leaves_one_percent_after_its_times() {
    let factor = |seconds: f64| 0.01f64.powf(1.0 / (48000.0 * seconds)) as f32;
    for time in [0.02, 0.1, 0.5] {
        for rise in [true, false] {
            let (attack, release) = if rise { (factor(time), factor(10.0)) } else { (factor(10.0), factor(time)) };
            let settings = envelope::Settings { attack, release, floor: 0.0 };
            let (from, to) = if rise { (0.0, 1.0) } else { (1.0, 0.0) };
            let samples = (48000.0 * time) as usize;
            let (mut state, mut level) = ([from; 4], vec![]);
            while level.len() < samples {
                let mut x = [to; BLOCK];
                envelope::fast(&mut x, &settings, &mut state);
                level.extend(x);
            }
            let left = (level[samples - 1] - to).abs();
            // The factor has a relative error of up to 3e-8 and is applied once for each sample.
            assert!((left as f64 / 0.01).ln().abs() < 6e-8 * samples as f64 + 1e-3, "{time} s: {left}");
        }
    }
}

#[test]
fn block_envelope_is_silent_below_its_floor() {
    let settings = envelope::Settings { attack: 0.0, release: 0.5, floor: 0.25 };
    let (mut x, mut state) = ([0.0; BLOCK], [1.0; 4]);
    envelope::fast(&mut x, &settings, &mut state);
    assert_eq!(x[..4], [0.5, 0.25, 0.0, 0.0]);
    // The memory goes on below the floor.
    let (mut x, mut state) = ([0.0; BLOCK], [1.0; 4]);
    envelope::fast(&mut x, &envelope::Settings { release: 0.99, ..settings }, &mut state);
    assert!(x[255] == 0.0 && state[0] > 0.07 && state == [state[0]; 4]);
    // A floor that is not a number silences all.
    let (mut x, mut state) = ([1.0; BLOCK], [1.0; 4]);
    envelope::fast(&mut x, &envelope::Settings { floor: f32::NAN, ..settings }, &mut state);
    assert_eq!((x, state), ([0.0; BLOCK], [1.0; 4]));
}

#[test]
fn block_comb_is_a_delay_without_feedback() {
    let x: Block = values(&mut Random(5), 0);
    for tap in 0..8usize {
        let mut y = x;
        assert_eq!(comb::fast(&mut y, tap as f32, 0.0, &mut [0; 8]), tap as u32);
        let delay = 8 - tap;
        for n in 0..BLOCK {
            assert_eq!(y[n], if n < delay { 0.0 } else { x[n - delay] }, "tap {tap}, sample {n}");
        }
    }
}

#[test]
fn block_curve_passes_its_points_and_is_a_line_with_middle_controls() {
    let points = [[0.0, 1.0], [2.0, 5.0], [6.0, -3.0]];
    let controls = [[1.0, 3.0], [4.0, 1.0]];
    let c = Curve::new(&points, &controls).unwrap();
    for [x, y] in points {
        assert_eq!(curve::fast(&c, x), y);
    }
    assert_eq!((curve::fast(&c, -1.0), curve::fast(&c, 9.0)), (1.0, -3.0));
    for n in 1..600 {
        let x = n as f32 / 100.0;
        let line = if x < 2.0 { 1.0 + 2.0 * x } else { 5.0 - 2.0 * (x - 2.0) };
        assert!((curve::fast(&c, x) - line).abs() < 2e-6, "{x}: {} {line}", curve::fast(&c, x));
        let part = (x >= 2.0) as usize;
        let arc = curve::arc(points[part], controls[part], points[part + 1], x);
        assert_eq!(arc.to_bits(), curve::fast(&c, x).to_bits(), "{x}");
    }
}

#[test]
fn block_curve_at_its_borders() {
    let points = [[0.0, 1.0], [1.0, 2.0], [f32::NAN, 3.0], [f32::NAN, 4.0]];
    let controls = [[0.5, 9.0]; 3];
    assert!(Curve::new(&[], &[]).is_none() && Curve::new(&[], &controls).is_none());
    assert!(Curve::new(&points, &controls[..2]).is_none() && Curve::new(&points, &controls).is_some());
    assert!(Curve::new(&points[..1], &[]).is_some() && Curve::new(&points[..2], &controls).is_some());
    for mode in &MODES[..3] {
        let both = |c: &Curve, x: f32| {
            let (a, b) = mode.run(|| (curve::fast(c, x), curve::plain(c, x)));
            assert!(crate::common::same(a, b));
            a
        };
        // No point is right of 5 and none is at 5: the first segment answers, with three points and with more.
        for count in 3..=4 {
            let c = Curve::new(&points[..count], &controls).unwrap();
            assert_eq!(both(&c, 5.0), mode.run(|| curve::arc(points[0], controls[0], points[1], 5.0)));
        }
        // One point: its value everywhere, and NaN if there is nothing to compare.
        let one = Curve::new(&points[1..2], &[]).unwrap();
        assert_eq!([-1.0, 1.0, 7.0, f32::INFINITY, f32::NEG_INFINITY].map(|x| both(&one, x)), [2.0; 5]);
        assert!(both(&one, f32::NAN).is_nan());
        assert!(both(&Curve::new(&points[2..3], &[]).unwrap(), 1.0).is_nan());
        // Two points at one place: the documentation names this answer.
        let step = [[1.0, 2.0], [1.0, 3.0], [4.0, 4.0]];
        assert_eq!(both(&Curve::new(&step, &controls).unwrap(), f32::NAN), 3.0);
        assert!(both(&Curve::new(&step[1..], &controls).unwrap(), f32::NAN).is_nan());
    }
}
