// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 fxd0h <weimaraner@gmail.com>

//! Arithmetic on `f32` as exact integers with one rounding at the end, by the rules of a [`Mode`]. It uses no floating-point instruction, so it
//! can share no fault with the library. Every NaN is the same here.

use crate::modes::{Mode, ALTERNATE, INPUTS_TO_ZERO, TO_ZERO};

#[derive(Clone, Copy, PartialEq)]
enum Round {
    Nearest,
    Up,
    Down,
    Chop,
}

#[derive(Clone, Copy, PartialEq)]
enum Flush {
    No,
    /// If the exact result is below the normal range.
    Before,
    /// If the result, rounded to 24 bits without a lower end, is below the normal range.
    After,
}

#[derive(Clone, Copy)]
pub struct Exact {
    round: Round,
    flush: Flush,
    inputs_to_zero: bool,
}

fn signed(negative: bool, magnitude: f32) -> f32 {
    f32::from_bits(magnitude.to_bits() | (negative as u32) << 31)
}

/// Sign, whole number and power of two of a finite number.
fn parts(v: f32) -> (bool, u128, i32) {
    let (bits, exponent) = (v.to_bits(), (v.to_bits() >> 23 & 0xFF) as i32);
    let fraction = (bits & 0x7F_FFFF) as u128;
    if exponent == 0 {
        (bits >> 31 == 1, fraction, -149)
    } else {
        (bits >> 31 == 1, fraction | 0x80_0000, exponent - 150)
    }
}

impl Exact {
    pub fn new(mode: Mode) -> Exact {
        let (to_zero, alternate) = (mode.bits & TO_ZERO != 0, mode.bits & ALTERNATE != 0);
        Exact {
            round: [Round::Nearest, Round::Up, Round::Down, Round::Chop][(mode.bits >> 22 & 3) as usize],
            flush: match (to_zero, alternate) {
                (false, _) => Flush::No,
                (true, false) => Flush::Before,
                (true, true) => Flush::After,
            },
            inputs_to_zero: to_zero && !alternate || mode.bits & INPUTS_TO_ZERO != 0,
        }
    }

    /// An input as the instruction sees it.
    pub fn see(self, v: f32) -> f32 {
        if self.inputs_to_zero && v.is_subnormal() {
            signed(v.is_sign_negative(), 0.0)
        } else {
            v
        }
    }

    /// `whole`, one more if the part cut off asks for it. `half`: that part against one half; `None` if nothing was cut off.
    fn one_more(self, negative: bool, whole: u128, half: Option<core::cmp::Ordering>) -> u128 {
        let up = match (half, self.round) {
            (None, _) | (_, Round::Chop) => false,
            (Some(half), Round::Nearest) => half.is_gt() || half.is_eq() && whole & 1 == 1,
            (_, Round::Up) => !negative,
            (_, Round::Down) => negative,
        };
        whole + up as u128
    }

    /// Cuts the last `drop` bits off and rounds. `more`: the exact number lies a little above `m`.
    fn cut(self, negative: bool, m: u128, drop: i32, more: bool) -> u128 {
        if drop <= 0 {
            assert!(!more);
            return m << -drop;
        }
        if drop >= 128 {
            return self.one_more(negative, 0, Some(core::cmp::Ordering::Less));
        }
        let (rest, half) = (m & ((1 << drop) - 1), 1u128 << (drop - 1));
        let half =
            if rest == 0 && !more { None } else { Some(rest.cmp(&half).then(if more { core::cmp::Ordering::Greater } else { core::cmp::Ordering::Equal })) };
        self.one_more(negative, m >> drop, half)
    }

    /// `m 2^e`, or a little more, rounded.
    fn rounded(self, negative: bool, m: u128, e: i32, more: bool) -> f32 {
        if m == 0 {
            assert!(!more);
            return signed(negative, 0.0);
        }
        let top = e + 127 - m.leading_zeros() as i32;
        let small = match self.flush {
            Flush::No => false,
            Flush::Before => top < -126,
            Flush::After => top < -127 || top == -127 && self.cut(negative, m, top - 23 - e, more) < 1 << 24,
        };
        if small {
            return signed(negative, 0.0);
        }
        let step = (top - 23).max(-149);
        let whole = self.cut(negative, m, step - e, more);
        // The bits of `f32` go on from one power of two to the next, so the carry needs no care.
        let bits = whole as u64 + (((step + 149) as u64) << 23);
        if bits >= 0x7F80_0000 {
            let to_infinity = match self.round {
                Round::Nearest => true,
                Round::Chop => false,
                Round::Up => !negative,
                Round::Down => negative,
            };
            return signed(negative, if to_infinity { f32::INFINITY } else { f32::MAX });
        }
        signed(negative, f32::from_bits(bits as u32))
    }

    /// `p q + r`.
    pub fn fused(self, p: f32, q: f32, r: f32) -> f32 {
        let [p, q, r] = [p, q, r].map(|v| self.see(v));
        let sign = p.is_sign_negative() != q.is_sign_negative();
        let endless = p.is_infinite() || q.is_infinite();
        if p.is_nan() || q.is_nan() || r.is_nan() || endless && (p == 0.0 || q == 0.0) || endless && r.is_infinite() && r.is_sign_negative() != sign {
            return f32::NAN;
        }
        if endless {
            return signed(sign, f32::INFINITY);
        }
        if r.is_infinite() {
            return r;
        }
        let ((_, mp, ep), (_, mq, eq), (other, mr, er)) = (parts(p), parts(q), parts(r));
        let (product, e) = (mp * mq, ep + eq);
        let nothing = if sign == other { sign } else { self.round == Round::Down };
        match (product, mr) {
            (0, 0) => return signed(nothing, 0.0),
            (0, _) => return self.rounded(other, mr, er, false),
            (_, 0) => return self.rounded(sign, product, e, false),
            _ => {}
        }
        // The larger one with its top bit at 125, the other one on the same scale; what falls off its end is a little more than nothing.
        let level = |m: u128, e: i32| (m << (m.leading_zeros() - 2), e - (m.leading_zeros() as i32 - 2));
        let (a, b) = ((level(product, e), sign), (level(mr, er), other));
        let (((ma, ea), sa), ((mb, eb), sb)) = if (a.0 .1, a.0 .0) >= (b.0 .1, b.0 .0) { (a, b) } else { (b, a) };
        let shift = ea - eb;
        let (small, off) = if shift >= 128 { (0, true) } else { (mb >> shift, mb & ((1 << shift) - 1) != 0) };
        if sa == sb {
            return self.rounded(sa, ma + small, ea, off);
        }
        let left = ma - small - off as u128;
        if left == 0 && !off {
            return signed(self.round == Round::Down, 0.0);
        }
        self.rounded(sa, left, ea, off)
    }

    pub fn mul(self, p: f32, q: f32) -> f32 {
        let (p, q) = (self.see(p), self.see(q));
        let sign = p.is_sign_negative() != q.is_sign_negative();
        // A zero of the product's sign changes nothing, not even the sign of a zero.
        self.fused(p, q, signed(sign, 0.0))
    }

    pub fn add(self, p: f32, q: f32) -> f32 {
        self.fused(p, 1.0, q)
    }

    pub fn sub(self, p: f32, q: f32) -> f32 {
        self.fused(p, 1.0, -q)
    }

    pub fn div(self, p: f32, q: f32) -> f32 {
        let (p, q) = (self.see(p), self.see(q));
        let sign = p.is_sign_negative() != q.is_sign_negative();
        if p.is_nan() || q.is_nan() || p == 0.0 && q == 0.0 || p.is_infinite() && q.is_infinite() {
            return f32::NAN;
        }
        if p.is_infinite() || q == 0.0 {
            return signed(sign, f32::INFINITY);
        }
        if p == 0.0 || q.is_infinite() {
            return signed(sign, 0.0);
        }
        let ((_, mp, ep), (_, mq, eq)) = (parts(p), parts(q));
        let (long, shift) = (mp << 100, 100);
        self.rounded(sign, long / mq, ep - eq - shift, long % mq != 0)
    }

    pub fn above(self, a: f32, b: f32) -> bool {
        self.see(a) > self.see(b)
    }
    pub fn not_below(self, a: f32, b: f32) -> bool {
        self.see(a) >= self.see(b)
    }
    pub fn equal(self, a: f32, b: f32) -> bool {
        self.see(a) == self.see(b)
    }
}
