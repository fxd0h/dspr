// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 fxd0h <weimaraner@gmail.com>

//! The three forms of each function give the same bits over many blocks, and the filters do what their names say.
use dspr::*;

struct Random(u64);
impl Random {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 40) as f32 / 8388608.0 - 1.0
    }
    /// Loud, silent and very small blocks in turn.
    fn block(&mut self, n: usize) -> Block {
        let level = [1.0, 0.0, 1e-20, 1e-39, 1000.0][n % 5];
        std::array::from_fn(|_| self.next() * level)
    }
}
fn bits(b: &[f32]) -> Vec<u32> {
    b.iter().map(|x| x.to_bits()).collect()
}
const V: usize = 8;

/// Runs all forms over the same input: `one(form, block, voice)` for single calls, `all` for the call with 8 voices.
fn same(mut plain: impl FnMut(&mut Block, usize), mut fast: impl FnMut(&mut Block, usize), mut all: impl FnMut([&mut Block; V])) {
    let mut r = Random(0x9E37_79B9_7F4A_7C15);
    let mut loud = 0;
    for n in 0..400 {
        let input: [Block; V] = std::array::from_fn(|v| r.block(n + v));
        let (mut a, mut b, mut c) = (input, input, input);
        for v in 0..V {
            plain(&mut a[v], v);
            fast(&mut b[v], v);
        }
        all(c.each_mut());
        for v in 0..V {
            assert_eq!(bits(&a[v]), bits(&b[v]), "plain against fast, block {n}, voice {v}");
            assert_eq!(bits(&a[v]), bits(&c[v]), "plain against voices, block {n}, voice {v}");
            loud += a[v].iter().filter(|x| x.abs() > 1e-3).count();
        }
    }
    assert!(loud > 100_000, "the test ran on silence");
}

#[test]
fn biquad_forms_agree() {
    let c: [_; V] = std::array::from_fn(|v| match v % 3 {
        0 => design::low_pass(200.0 * (v + 1) as f64, 48000.0, 0.7071),
        1 => design::high_pass(90.0 * v as f64, 48000.0, 1.0),
        _ => design::peak(1500.0, 48000.0, 2.0, 6.0),
    });
    let (mut a, mut b, mut d) = ([[0.0; 4]; V], [[0.0; 4]; V], [[0.0; 4]; V]);
    same(|x, v| biquad::plain(x, &c[v], &mut a[v]), |x, v| biquad::fast(x, &c[v], &mut b[v]), |x| biquad::voices(x, &c, d.each_mut()));
}
#[test]
fn one_pole_forms_agree() {
    let (p, q): ([f32; V], [f32; V]) = (std::array::from_fn(|v| 0.1 * (v + 1) as f32), std::array::from_fn(|v| 0.1 * (v + 1) as f32 - 1.0));
    let (mut a, mut b, mut d) = ([[0.0; 4]; V], [[0.0; 4]; V], [[0.0; 4]; V]);
    same(|x, v| one_pole::plain(x, p[v], q[v], &mut a[v]), |x, v| one_pole::fast(x, p[v], q[v], &mut b[v]), |x| one_pole::voices(x, &p, &q, d.each_mut()));
}
#[test]
fn envelope_forms_agree() {
    let (p, q): ([f32; V], [f32; V]) = (std::array::from_fn(|v| 0.001 * (v + 1) as f32), std::array::from_fn(|v| 0.05 * (v + 1) as f32));
    let (mut a, mut b, mut d) = ([[0.0; 4]; V], [[0.0; 4]; V], [[0.0; 4]; V]);
    same(|x, v| envelope::plain(x, p[v], q[v], &mut a[v]), |x, v| envelope::fast(x, p[v], q[v], &mut b[v]), |x| envelope::voices(x, &p, &q, d.each_mut()));
}
#[test]
fn comb_forms_agree() {
    let (p, q): ([f32; V], [f32; V]) = (std::array::from_fn(|v| 1.25 + 0.7 * v as f32), std::array::from_fn(|v| 0.1 * v as f32));
    let (mut a, mut b, mut d) = ([[0; 8]; V], [[0; 8]; V], [[0; 8]; V]);
    same(
        |x, v| { comb::plain(x, p[v], q[v], &mut a[v]); },
        |x, v| { comb::fast(x, p[v], q[v], &mut b[v]); },
        |x| { comb::voices(x, &p, &q, d.each_mut()); },
    );
}

/// Level of a sine after the filter, divided by the level before it.
fn gain(c: &biquad::Coefficients, frequency: f64) -> f64 {
    let (mut state, mut before, mut after) = ([0.0; 4], 0.0, 0.0);
    for n in 0..200 {
        let mut block: Block = std::array::from_fn(|i| (2.0 * std::f64::consts::PI * frequency * (n * BLOCK + i) as f64 / 48000.0).sin() as f32);
        let level = |b: &Block| b.iter().map(|x| *x as f64 * *x as f64).sum::<f64>();
        let input = level(&block);
        biquad::fast(&mut block, c, &mut state);
        if n >= 50 {
            before += input;
            after += level(&block);
        }
    }
    (after / before).sqrt()
}
#[test]
fn filters_do_what_their_names_say() {
    let q = std::f64::consts::FRAC_1_SQRT_2;
    let near = |a: f64, b: f64| assert!((a - b).abs() < 0.005 * b.max(0.2), "{a} is not {b}");
    let low = design::low_pass(1000.0, 48000.0, q);
    near(gain(&low, 50.0), 1.0);
    near(gain(&low, 1000.0), q);
    assert!(gain(&low, 10000.0) < 0.01);
    let high = design::high_pass(1000.0, 48000.0, q);
    near(gain(&high, 15000.0), 1.0);
    near(gain(&high, 1000.0), q);
    assert!(gain(&high, 50.0) < 0.01);
    let peak = design::peak(1000.0, 48000.0, 1.0, 6.0);
    near(gain(&peak, 1000.0), 10f64.powf(0.3));
    near(gain(&peak, 20.0), 1.0);
}
