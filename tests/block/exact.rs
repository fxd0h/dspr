// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 fxd0h <weimaraner@gmail.com>

//! `fast` against a slow model with exact arithmetic, in every mode. The model follows the formulas of the documentation step by step and shares no
//! arithmetic with the library.

use crate::common::Random;
use crate::model::Exact;
use crate::modes::{each_mode, Mode};
use crate::same_bits::envelope_settings;
use crate::values::*;
use dspr::block::{biquad, cascade, comb, curve, envelope, one_pole, Block, BLOCK};
use std::array::from_fn;
use std::hint::black_box;

fn cases(what: &str, count: usize, seed: u64, mut f: impl FnMut(Mode, Exact, &mut Random, usize, &mut Tally)) {
    each_mode(what, |mode| {
        let (mut r, mut tally) = (Random(seed), Tally::default());
        for n in 0..count {
            f(mode, Exact::new(mode), &mut r, n % KINDS, &mut tally);
        }
        tally.print(&format!("{what} against the exact model, {}", mode.name));
    });
}

#[test]
fn block_model_agrees_with_the_processor() {
    cases("single steps", 200_000, 20, |mode, m, r, kind, tally| {
        let [p, q, mut c]: [f32; 3] = values(r, kind);
        if r.below(3) == 0 {
            // Close to the product, so that most of it goes away.
            c = -p * q * (1.0 + r.below(5) as f32 * f32::EPSILON);
        }
        let found = mode.run(|| {
            let (p, q, c) = black_box((p, q, c));
            [p.mul_add(q, c), p * q, p + c, p - c, p / q, (p >= q) as u8 as f32, (p > q) as u8 as f32, (p == q) as u8 as f32]
        });
        let is = |yes: bool| yes as u8 as f32;
        let exact = [m.fused(p, q, c), m.mul(p, q), m.add(p, c), m.sub(p, c), m.div(p, q), is(m.not_below(p, q)), is(m.above(p, q)), is(m.equal(p, q))];
        tally.compare(&format!("{p:e} {q:e} {c:e}, {}", mode.name), &found, &exact);
    });
}

#[test]
fn block_biquad_is_exact() {
    cases("biquad", 600, 21, |mode, m, r, kind, tally| {
        let c = coefficients(r, kind);
        let biquad::Coefficients { b0, b1, b2, a1, a2 } = c;
        let mut state: biquad::State = values(r, kind);
        let [y1, y2, x1, x2] = state;
        let mut x: Block = values(r, kind);
        // Sound with two old values before it.
        let sound: Vec<f32> = [x2, x1].into_iter().chain(x).collect();
        let mut y = vec![y2, y1];
        // k[i][e] is the part of the term e in the output n+i. Terms: x[n+3] ... x[n-2], y[n-1], y[n-2].
        let (m1, m2) = (-a1, -a2);
        let s = [[0.0, 0.0, b0, b1, b2, 0.0, m2, 0.0], [0.0, b0, b1, b2, 0.0, 0.0, 0.0, 0.0], [b0, b1, b2, 0.0, 0.0, 0.0, 0.0, 0.0]];
        let mut k = [[0.0, 0.0, 0.0, b0, b1, b2, m1, m2]; 4];
        for e in 0..8 {
            k[1][e] = m.fused(k[0][e], m1, s[0][e]);
            k[2][e] = m.fused(k[0][e], m2, m.fused(k[1][e], m1, s[1][e]));
            k[3][e] = m.fused(k[1][e], m2, m.fused(k[2][e], m1, s[2][e]));
        }
        for n in (2..BLOCK + 2).step_by(4) {
            let four: [f32; 4] = from_fn(|i| {
                let k = k[i];
                let low = m.fused(k[2], sound[n + 1], m.fused(sound[n + 3], k[0], m.fused(k[6], y[n - 1], m.mul(sound[n - 1], k[4]))));
                let high = m.fused(k[3], sound[n], m.fused(sound[n + 2], k[1], m.fused(k[7], y[n - 2], m.mul(sound[n - 2], k[5]))));
                m.add(high, low)
            });
            y.extend(four);
        }
        mode.run(|| biquad::fast(&mut x, &c, &mut state));
        tally.compare("output", &x, &y[2..]);
        tally.compare("state", &state, &[y[BLOCK + 1], y[BLOCK], sound[BLOCK + 1], sound[BLOCK]]);
    });
}

#[test]
fn block_cascade_is_exact() {
    cases("cascade", 900, 27, |mode, m, r, kind, tally| {
        let c = coefficients(r, kind);
        let biquad::Coefficients { b0, b1, b2, a1, a2 } = c;
        let begin: cascade::State = values(r, kind);
        let input: Block = values(r, kind);
        let mut s = begin;
        let mut y = [0.0; BLOCK];
        for n in 0..BLOCK {
            let x = input[n];
            let w = m.fused(x, b0, s[0]);
            y[n] = m.fused(w, b0, s[2]);
            // `r - p q` is `(-p) q + r`: in exact arithmetic the place of the sign does not matter.
            s = [
                m.fused(-w, a1, m.fused(x, b1, s[1])),
                m.fused(b2, x, -m.mul(w, a2)),
                m.fused(-y[n], a1, m.fused(w, b1, s[3])),
                m.fused(b2, w, -m.mul(y[n], a2)),
            ];
        }
        let (mut fast, mut plain) = ((input, begin), (input, begin));
        mode.run(|| {
            cascade::fast(&mut fast.0, &c, &mut fast.1);
            cascade::plain(&mut plain.0, &c, &mut plain.1);
        });
        tally.compare("output", &fast.0, &y);
        tally.compare("state", &fast.1, &s);
        tally.compare("plain output", &plain.0, &y);
        tally.compare("plain state", &plain.1, &s);
    });
}

#[test]
fn block_one_pole_is_exact() {
    cases("one-pole", 900, 22, |mode, m, r, kind, tally| {
        let (a, b) = (setting(r, kind, 1.0), setting(r, kind, 1.0));
        let mut state: one_pole::State = values(r, kind);
        let mut x: Block = values(r, kind);
        let mul = |p, q| m.mul(p, q);
        let o = mul(b, 0.0);
        let (z, q) = (-o, mul(-o, b));
        let (a1, a2, a3) = (m.sub(a, o), m.sub(a, q), m.fused(q, b, a));
        let bb = mul(b, b);
        // For x[n+3], x[n+2], x[n+1], x[n], y[n-1].
        let parts = [
            [0.0, 0.0, 0.0, a, -b],
            [z, z, a1, mul(-a, b), bb],
            [mul(o, b), a2, mul(-a1, b), mul(mul(a, b), b), mul(-bb, b)],
            [a3, mul(-a2, b), mul(mul(a1, b), b), mul(mul(mul(-a, b), b), b), mul(mul(bb, b), b)],
        ];
        let (mut y, mut last) = (vec![], state[0]);
        for x in x.chunks(4) {
            for k in parts {
                y.push(m.fused(k[4], last, m.fused(k[3], x[0], m.fused(k[2], x[1], m.fused(k[1], x[2], mul(x[3], k[0]))))));
            }
            last = y[y.len() - 1];
        }
        mode.run(|| one_pole::fast(&mut x, a, b, &mut state));
        tally.compare("output", &x, &y);
        tally.compare("state", &state, &[last; 4]);
    });
}

#[test]
fn block_envelope_is_exact() {
    cases("envelope", 1500, 23, |mode, m, r, kind, tally| {
        let settings = envelope_settings(r, kind);
        let mut state: envelope::State = values(r, kind);
        let mut x: Block = values(r, kind);
        if r.below(2) == 0 {
            x.iter_mut().for_each(|v| *v = v.abs());
        }
        let mut p = state[0];
        let y = x.map(|x| {
            let c = if m.not_below(p, x) { settings.release } else { settings.attack };
            p = m.fused(c, m.sub(p, x), x);
            if m.not_below(p, settings.floor) {
                p
            } else {
                0.0
            }
        });
        mode.run(|| envelope::fast(&mut x, &settings, &mut state));
        tally.compare("output", &x, &y);
        tally.compare("state", &state, &[p; 4]);
    });
}

fn from_half(h: u16) -> f32 {
    let (sign, exponent, fraction) = (h >> 15 == 1, h as u32 >> 10 & 31, h as u32 & 0x3FF);
    let magnitude = match exponent {
        0 => fraction as f32 * 2f32.powi(-24),
        31 => f32::from_bits(0x7F80_0000 | fraction << 13),
        _ => f32::from_bits((exponent + 112) << 23 | fraction << 13),
    };
    if sign {
        -magnitude
    } else {
        magnitude
    }
}

/// Toward zero. Not for a NaN.
fn to_half(v: f32) -> u16 {
    let size = v.abs() as f64;
    // The largest half that is not above: they are in order of their bits.
    let bits = if v.is_infinite() {
        0x7C00
    } else {
        let (mut low, mut high) = (0u16, 0x7C00);
        while high - low > 1 {
            let middle = (low + high) / 2;
            if from_half(middle) as f64 <= size {
                low = middle;
            } else {
                high = middle;
            }
        }
        low
    };
    bits | (v.is_sign_negative() as u16) << 15
}

/// A NaN in a ring stays one, quiet, with its sign and the top of its other bits.
fn check_half(got: u16, v: f32, what: &str) {
    if v.is_nan() {
        assert_eq!(got, (v.to_bits() >> 16) as u16 & 0x8000 | 0x7E00 | (v.to_bits() >> 13) as u16 & 0x3FF, "{what}");
    } else {
        assert_eq!(got, to_half(v), "{what}: {v:e}");
    }
}

#[test]
fn block_comb_is_exact() {
    cases("comb", 2400, 24, |mode, m, r, kind, tally| {
        let (tap, gain) = (tap(r), setting(r, kind, 0.9));
        let mut state: comb::Ring = from_fn(|_| if kind == 0 { 0x3000 + r.below(0xC00) as u16 } else { r.bits() as u16 });
        let mut ring = state.map(from_half);
        let mut x: Block = values(r, kind);
        let d = m.see(tap).abs();
        let whole = if d < 2147483648.0 { d as u32 } else { 0x8000_0000 };
        let part = m.sub(d, d.floor());
        let mut y = [0.0; BLOCK];
        for n in 0..BLOCK {
            let at = whole as usize + n;
            let (t0, t1) = (ring[at % 8], ring[(at + 1) % 8]);
            y[n] = m.fused(part, m.sub(t1, t0), t0);
            ring[n % 8] = m.fused(y[n], gain, x[n]);
        }
        let found = mode.run(|| comb::fast(&mut x, tap, gain, &mut state));
        assert_eq!(found, whole);
        tally.compare("output", &x, &y);
        for (got, exact) in state.iter().zip(ring) {
            if exact.is_nan() {
                assert_eq!(got & 0x7E00, 0x7E00, "ring {got:#x} is not a quiet NaN");
            } else {
                check_half(*got, exact, "ring");
            }
        }
    });
}

/// With no gain the ring holds the last eight inputs. Slot 0 stays zero, since the last output still reads it.
#[test]
fn block_ring_holds_every_size() {
    each_mode("ring", |mode| {
        let r = &mut Random(25);
        let through = |x: &mut Block, ring: &mut comb::Ring| mode.run(|| comb::fast(x, 0.0, 0.0, ring));
        for n in 0..70_000 {
            // Any bits, sizes around the range of 16 bits, and the places where one rule ends and the next begins.
            let v: [f32; 7] = from_fn(|_| match n % 3 {
                0 => f32::from_bits(r.bits()),
                1 => f32::from_bits((95 + r.below(52) as u32) << 23 | r.bits() & 0x807F_FFFF),
                _ => {
                    let edge = [0x3880_0000u32, 0x3380_0000, 0x477F_E000, 0x4780_0000, 0x7F80_0000, 0x0080_0000][r.below(6)];
                    f32::from_bits((edge + r.below(5) as u32 - 2) | (r.bits() & 0x8000_0000))
                }
            });
            let mut x = [0.0; BLOCK];
            x[BLOCK - 7..].copy_from_slice(&v);
            let mut ring = [0; 8];
            through(&mut x, &mut ring);
            let m = Exact::new(mode);
            assert_eq!(ring[0], 0);
            for (got, v) in ring[1..].iter().zip(v) {
                // The value went through `fused(y, 0, v)`.
                let v = if v.is_nan() { f32::from_bits(v.to_bits() | 0x40_0000) } else { m.fused(0.0, 0.0, v) };
                check_half(*got, v, mode.name);
            }
        }
        // All halves on their way to the output: tap 0 reads slot 0, then 1, and so on, before they are written.
        for first in (0..=0xFFFFu16).step_by(8) {
            let halves: comb::Ring = from_fn(|k| first + k as u16);
            let mut x = [0.0; BLOCK];
            through(&mut x, &mut halves.clone());
            for (got, half) in x.iter().zip(halves.map(from_half)) {
                // Infinity minus infinity is on the way, so only finite halves come out as they are.
                assert!(if half.is_finite() { *got == half } else { got.is_nan() }, "{half:e} {got:e}, {}", mode.name);
            }
        }
    });
}

#[test]
fn block_curve_is_exact() {
    cases("curve", 60_000, 26, |mode, m, r, kind, tally| {
        let drawn = drawn(r, kind);
        let (curve, Drawn(points, controls, x)) = (drawn.curve(), &drawn);
        let (x, count) = (*x, points.len());
        let (first, last) = (points[0], points[count - 1]);
        let exact = if m.not_below(first[0], x) {
            first[1]
        } else if m.not_below(x, last[0]) {
            last[1]
        } else if count == 1 {
            f32::NAN
        } else {
            let q = if m.not_below(m.sub(x, last[0]), 0.0) { last[0] } else { x };
            let q = if m.not_below(m.sub(first[0], q), 0.0) { first[0] } else { q };
            let after = (1..count).find(|j| m.above(points[*j][0], q));
            let h = after.or((1..count).rev().find(|j| m.equal(points[*j][0], q))).unwrap_or(1);
            arc(m, points[h - 1], controls[h - 1], points[h], q)
        };
        tally.compare("value", &[mode.run(|| curve::fast(&curve, x))], &[exact]);
        if count > 1 {
            let (a, c, b) = (points[0], controls[0], points[1]);
            tally.compare("arc", &[mode.run(|| curve::arc(a, c, b, x))], &[arc(m, a, c, b, x)]);
        }
    });
}

fn arc(m: Exact, [xl, yl]: [f32; 2], [cx, cy]: [f32; 2], [xh, yh]: [f32; 2], q: f32) -> f32 {
    if m.equal(xh, xl) {
        return if m.above(xh, q) { yl } else { yh };
    }
    let least = f32::from_bits(0x3586_37BD);
    let at_least = |w| if m.above(least, w) { least } else { w };
    let t = m.div(m.sub(q, xl), at_least(m.sub(xh, xl)));
    let (ax, bx) = (m.fused(t, m.sub(cx, xl), xl), m.fused(t, m.sub(xh, cx), cx));
    let (ay, by) = (m.fused(t, m.sub(cy, yl), yl), m.fused(t, m.sub(yh, cy), cy));
    let u = m.div(m.sub(q, ax), at_least(m.sub(bx, ax)));
    let u = if m.above(u, 1.0) {
        1.0
    } else if m.above(0.0, u) {
        0.0
    } else {
        u
    };
    m.fused(u, m.sub(by, ay), ay)
}
