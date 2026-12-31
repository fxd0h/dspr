// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 fxd0h <weimaraner@gmail.com>

//! The meter against the test signals of EBU Tech 3341 and Tech 3342 and of ITU-R BS.1770, its fast form against its plain one, and
//! against a meter written here in `f64` that keeps every block.

mod common;

use common::{Random, KINDS};
use dspr::*;

const RATE: usize = 48000;

/// A tone of 1000 Hz: for each part its seconds and the peak of each channel in dB of full scale.
fn tones<const N: usize>(parts: &[(f64, [f64; N])]) -> Vec<[f32; N]> {
    let mut sound = Vec::new();
    for (seconds, levels) in parts {
        for _ in 0..(seconds * RATE as f64).round() as usize {
            let phase = (sound.len() % 48) as f64 / 48.0 * std::f64::consts::TAU;
            sound.push(levels.map(|db| (10f64.powf(db / 20.0) * phase.sin()) as f32));
        }
    }
    sound
}

fn meter<const N: usize>(weights: [f32; N], sound: &[[f32; N]]) -> Loudness<N>
where
    Voices: Width<N>,
{
    let mut meter = Loudness::new(LoudnessSettings::BS1770_48000, weights);
    meter.measure(sound);
    meter
}

fn stereo(parts: &[(f64, f64)]) -> Loudness<2> {
    meter([1.0, 1.0], &tones(&parts.iter().map(|&(seconds, db)| (seconds, [db, db])).collect::<Vec<_>>()))
}

fn near(got: f64, want: f64, by: f64) {
    assert!((got - want).abs() <= by, "{got}, wanted {want}");
}

#[test]
fn tech_3341_steady_tones_read_their_level() {
    for level in [-23.0, -33.0] {
        let meter = stereo(&[(20.0, level)]);
        for got in [meter.momentary(), meter.short_term(), meter.integrated()] {
            near(got, level, 0.1);
        }
    }
}

#[test]
fn tech_3341_the_gates_leave_out_the_quiet_parts() {
    near(stereo(&[(10.0, -36.0), (60.0, -23.0), (10.0, -36.0)]).integrated(), -23.0, 0.1);
    near(stereo(&[(10.0, -72.0), (10.0, -36.0), (60.0, -23.0), (10.0, -36.0), (10.0, -72.0)]).integrated(), -23.0, 0.1);
    near(stereo(&[(20.0, -26.0), (20.1, -20.0), (20.0, -26.0)]).integrated(), -23.0, 0.1);
}

#[test]
fn tech_3341_five_channels_have_their_weights() {
    let sound = tones(&[(20.0, [-28.0, -28.0, -24.0, -30.0, -30.0, -200.0, -200.0, -200.0])]);
    near(meter([1.0, 1.0, 1.0, 1.41, 1.41, 0.0, 0.0, 0.0], &sound).integrated(), -23.0, 0.1);
}

#[test]
fn bs_1770_one_front_channel_at_full_scale() {
    let sound: Vec<[f32; 1]> = (0..10 * RATE).map(|n| [(n as f64 * 997.0 / RATE as f64 * std::f64::consts::TAU).sin() as f32]).collect();
    near(meter([1.0], &sound).integrated(), -3.01, 0.01);
}

#[test]
fn tech_3342_the_range_of_tones() {
    near(stereo(&[(20.0, -20.0), (20.0, -30.0)]).range(), 10.0, 1.0);
    near(stereo(&[(20.0, -20.0), (20.0, -15.0)]).range(), 5.0, 1.0);
    near(stereo(&[(20.0, -40.0), (20.0, -20.0)]).range(), 20.0, 1.0);
    near(stereo(&[(20.0, -50.0), (20.0, -35.0), (20.0, -20.0), (20.0, -35.0), (20.0, -50.0)]).range(), 15.0, 1.0);
}

#[test]
fn silence_has_no_loudness() {
    let meter = meter([1.0, 1.0], &vec![[0.0; 2]; 5 * RATE]);
    assert_eq!((meter.momentary(), meter.short_term(), meter.integrated(), meter.range()), (f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY, 0.0));
}

fn readings<const N: usize>(meter: &Loudness<N>) -> [u64; 4]
where
    Voices: Width<N>,
{
    [meter.momentary(), meter.short_term(), meter.integrated(), meter.range()].map(|x| if x.is_nan() { 1 } else { x.to_bits() })
}

fn forms<const N: usize>()
where
    Voices: Width<N>,
{
    let settings = LoudnessSettings { step: 97, momentary: 3, short: 7, ..LoudnessSettings::BS1770_48000 };
    let mut random = Random(0x9E37_79B9_7F4A_7C15);
    for kind in 0..KINDS {
        let weights = std::array::from_fn(|v| 1.0 + v as f32 / 8.0);
        let (mut fast, mut plain) = (Loudness::<N>::new(settings, weights), Loudness::<N>::new(settings, weights));
        let mut planar = fast.clone();
        for _ in 0..200 {
            let length = random.below(300);
            let block = random.block::<N>(kind, length);
            fast.measure(&block);
            plain.measure_plain(&block);
            let channels: [Vec<f32>; N] = std::array::from_fn(|v| block.iter().map(|frame| frame[v]).collect());
            planar.measure_planar(channels.each_ref().map(|c| c.as_slice()));
            assert_eq!(readings(&fast), readings(&plain), "{N} channels, kind {kind}");
            assert_eq!(readings(&fast), readings(&planar), "{N} channels, kind {kind}, planar");
        }
    }
}

#[test]
fn loudness_fast_and_plain_give_the_same_bits() {
    forms::<1>();
    forms::<2>();
    forms::<4>();
    forms::<8>();
    forms::<16>();
}

#[test]
fn loudness_does_not_depend_on_where_the_blocks_are_cut() {
    let mut random = Random(5);
    let sound = random.block::<8>(0, 100_000);
    let mut whole = Loudness::new(LoudnessSettings::BS1770_48000, [1.0; 8]);
    let mut pieces = whole.clone();
    whole.measure(&sound);
    let mut rest = sound.as_slice();
    while !rest.is_empty() {
        let (now, later) = rest.split_at(random.below(700).min(rest.len()));
        pieces.measure(now);
        rest = later;
    }
    assert_eq!(readings(&whole), readings(&pieces));
}

#[test]
fn loudness_a_channel_made_new_and_a_meter_made_new() {
    // Longer than the short window, so that all of the meter has been written.
    let loud = tones(&[(3.5, [-10.0, -10.0])]);
    let quiet = tones(&[(1.0, [-30.0, -30.0])]);
    let mut used = meter([1.0, 0.0], &loud);
    used.reset();
    used.measure(&quiet);
    assert_eq!(readings(&used), readings(&meter([1.0, 0.0], &quiet)));
    // A NaN stays in its channel until that channel is made new.
    used.measure(&[[f32::NAN, 0.0]]);
    used.measure(&quiet);
    assert!(used.momentary().is_nan());
    used.reset_voice(0);
    used.measure(&quiet);
    near(used.momentary(), -33.0, 0.1);
    used.set_weight(1, 1.0);
    used.measure(&quiet);
    near(used.momentary(), -30.0, 0.1);
}

#[test]
#[should_panic(expected = "a step or a window is empty")]
fn loudness_refuses_an_empty_step() {
    let _ = Loudness::new(LoudnessSettings { step: 0, ..LoudnessSettings::BS1770_48000 }, [1.0]);
}

/// The same formulas in `f64`, with every block kept: what the bins and the `f32` of the filters cost.
fn by_the_book(sound: &[[f32; 2]]) -> (f64, f64) {
    let mut filtered = vec![[0.0f64; 2]; sound.len()];
    for v in 0..2 {
        let mut past = [[0.0f64; 4]; 2];
        for (to, frame) in filtered.iter_mut().zip(sound) {
            let mut x = f64::from(frame[v]);
            for (p, k) in past.iter_mut().zip([
                [1.53512485958697, -2.69169618940638, 1.19839281085285, -1.69065929318241, 0.73248077421585],
                [1.0, -2.0, 1.0, -1.99004745483398, 0.99007225036621],
            ]) {
                let y = k[0] * x + k[1] * p[0] + k[2] * p[1] - k[3] * p[2] - k[4] * p[3];
                *p = [x, p[0], y, p[2]];
                x = y;
            }
            to[v] = x;
        }
    }
    let lufs = |z: f64| -0.691 + 10.0 * z.log10();
    let power = |z: &[f64]| z.iter().sum::<f64>() / z.len() as f64;
    let blocks = |steps: usize| -> Vec<f64> {
        (0..)
            .map(|n| n * 4800)
            .take_while(|at| at + steps * 4800 <= filtered.len())
            .map(|at| filtered[at..at + steps * 4800].iter().map(|f| f[0] * f[0] + f[1] * f[1]).sum::<f64>() / (steps * 4800) as f64)
            .filter(|&z| lufs(z) > -70.0)
            .collect()
    };
    let gated = |steps, below: f64| {
        let all = blocks(steps);
        let gate = lufs(power(&all)) - below;
        all.into_iter().filter(|&z| lufs(z) > gate).collect::<Vec<_>>()
    };
    let mut short = gated(30, 20.0);
    short.sort_by(f64::total_cmp);
    let at = |part: f64| lufs(short[((short.len() - 1) as f64 * part).round() as usize]);
    (lufs(power(&gated(4, 10.0))), at(0.95) - at(0.10))
}

#[test]
fn loudness_is_close_to_every_block_kept_in_f64() {
    let mut random = Random(11);
    // Noise, and a low tone that is near the high-pass, at levels that change every half second.
    let mut level = 0.0;
    let sound: Vec<[f32; 2]> = (0..60 * RATE)
        .map(|n| {
            if n % 24000 == 0 {
                level = 10f32.powf(-(random.below(60) as f32) / 20.0);
            }
            let low = (n as f32 * 40.0 / RATE as f32 * std::f32::consts::TAU).sin();
            [level * 0.5 * random.unit(), level * 0.5 * low]
        })
        .collect();
    let meter = meter([1.0, 1.0], &sound);
    let (integrated, range) = by_the_book(&sound);
    near(meter.integrated(), integrated, 0.02);
    near(meter.range(), range, 0.15);
}

/// The readings as fixed numbers: every machine must give them again.
#[test]
fn loudness_bits_are_the_written_ones() {
    let mut random = Random(77);
    let mut meter = Loudness::new(LoudnessSettings { step: 1000, momentary: 4, short: 30, ..LoudnessSettings::BS1770_48000 }, [1.0, 1.41, 0.5, 0.0]);
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for n in 0..100 {
        let loud = 2f32.powi(-((n / 7) % 9));
        let block: Vec<[f32; 4]> = random.block::<4>(0, 1777).into_iter().map(|f| f.map(|x| x * loud)).collect();
        meter.measure(&block);
        for bits in readings(&meter) {
            hash = (hash ^ bits).wrapping_mul(0x100_0000_01b3);
        }
    }
    assert_eq!(hash, 0xbcec_78de_0f73_9035, "{hash:#x}");
}
