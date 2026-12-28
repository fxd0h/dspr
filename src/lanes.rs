// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 fxd0h <weimaraner@gmail.com>

//! Vectors of voices. One function is one rounding, in every form.

/// The steps that the fast forms are made of; each works on every lane apart.
pub trait Lanes: Copy {
    fn splat(value: f32) -> Self;
    /// Takes the first values of `from`.
    fn load(from: &[f32]) -> Self;
    fn store(self, to: &mut [f32]);
    fn add(self, other: Self) -> Self;
    fn sub(self, other: Self) -> Self;
    fn mul(self, other: Self) -> Self;
    fn div(self, other: Self) -> Self;
    /// `self * by + plus` with one rounding.
    fn fused(self, by: Self, plus: Self) -> Self;
    fn abs(self) -> Self;
    /// `yes` where `self >= other`, else `no`; `no` where one is a NaN.
    fn pick_ge(self, other: Self, yes: Self, no: Self) -> Self;
    /// The largest whole number that is not above `self`.
    fn floor(self) -> Self;
    /// Splits a positive number that is not below 1.2e-38 into `e` and `m` with `self = 2^e m` and m from 0.7071 to 1.4142.
    fn parts(self) -> (Self, Self);
    /// `2^self` for a whole number from -126 to 127.
    fn power(self) -> Self;
    /// All lanes as one number: lane v is added to lane v + N/2, and so on with the half that is left.
    fn sum(self) -> f32;
}

/// The bits of the square root of 1/2.
const ROOT_HALF: i32 = 0x3F35_04F3;

impl Lanes for f32 {
    #[inline(always)]
    fn splat(value: f32) -> f32 {
        value
    }
    #[inline(always)]
    fn load(from: &[f32]) -> f32 {
        from[0]
    }
    #[inline(always)]
    fn store(self, to: &mut [f32]) {
        to[0] = self;
    }
    #[inline(always)]
    fn sub(self, other: f32) -> f32 {
        self - other
    }
    #[inline(always)]
    fn mul(self, other: f32) -> f32 {
        self * other
    }
    #[inline(always)]
    fn div(self, other: f32) -> f32 {
        self / other
    }
    #[inline(always)]
    fn fused(self, by: f32, plus: f32) -> f32 {
        self.mul_add(by, plus)
    }
    #[inline(always)]
    fn abs(self) -> f32 {
        f32::abs(self)
    }
    #[inline(always)]
    fn pick_ge(self, other: f32, yes: f32, no: f32) -> f32 {
        if self >= other {
            yes
        } else {
            no
        }
    }
    #[inline(always)]
    fn floor(self) -> f32 {
        f32::floor(self)
    }
    #[inline(always)]
    fn parts(self) -> (f32, f32) {
        let bits = self.to_bits() as i32;
        let e = (bits - ROOT_HALF) >> 23;
        (e as f32, f32::from_bits((bits - (e << 23)) as u32))
    }
    #[inline(always)]
    fn power(self) -> f32 {
        f32::from_bits(((self as i32 + 127) << 23) as u32)
    }
    #[inline(always)]
    fn sum(self) -> f32 {
        self
    }
    #[inline(always)]
    fn add(self, other: f32) -> f32 {
        self + other
    }
}

/// Several vectors side by side.
impl<L: Lanes, const K: usize> Lanes for [L; K] {
    #[inline(always)]
    fn splat(value: f32) -> Self {
        [L::splat(value); K]
    }
    #[inline(always)]
    fn load(from: &[f32]) -> Self {
        let each = size_of::<L>() / 4;
        core::array::from_fn(|k| L::load(&from[k * each..][..each]))
    }
    #[inline(always)]
    fn store(self, to: &mut [f32]) {
        let each = size_of::<L>() / 4;
        for (k, lane) in self.into_iter().enumerate() {
            lane.store(&mut to[k * each..][..each]);
        }
    }
    #[inline(always)]
    fn sub(self, other: Self) -> Self {
        core::array::from_fn(|k| self[k].sub(other[k]))
    }
    #[inline(always)]
    fn mul(self, other: Self) -> Self {
        core::array::from_fn(|k| self[k].mul(other[k]))
    }
    #[inline(always)]
    fn div(self, other: Self) -> Self {
        core::array::from_fn(|k| self[k].div(other[k]))
    }
    #[inline(always)]
    fn fused(self, by: Self, plus: Self) -> Self {
        core::array::from_fn(|k| self[k].fused(by[k], plus[k]))
    }
    #[inline(always)]
    fn abs(self) -> Self {
        core::array::from_fn(|k| self[k].abs())
    }
    #[inline(always)]
    fn pick_ge(self, other: Self, yes: Self, no: Self) -> Self {
        core::array::from_fn(|k| self[k].pick_ge(other[k], yes[k], no[k]))
    }
    #[inline(always)]
    fn floor(self) -> Self {
        core::array::from_fn(|k| self[k].floor())
    }
    #[inline(always)]
    fn parts(self) -> (Self, Self) {
        let parts = self.map(L::parts);
        (parts.map(|(e, _)| e), parts.map(|(_, m)| m))
    }
    #[inline(always)]
    fn power(self) -> Self {
        self.map(L::power)
    }
    #[inline(always)]
    fn sum(mut self) -> f32 {
        let mut half = K / 2;
        while half > 0 {
            for k in 0..half {
                self[k] = self[k].add(self[k + half]);
            }
            half /= 2;
        }
        self[0].sum()
    }
    #[inline(always)]
    fn add(self, other: Self) -> Self {
        core::array::from_fn(|k| self[k].add(other[k]))
    }
}

#[cfg(target_arch = "aarch64")]
mod four {
    use super::Lanes;
    use core::arch::aarch64::*;

    macro_rules! neon {
        ($name:ident, $lanes:literal, $f:ty, $as_i:ident $as_f:ident, $dup:ident $load:ident $store:ident $add:ident $sub:ident $mul:ident $div:ident
            $fma:ident $abs:ident $ge:ident $select:ident $floor:ident, $dup_i:ident $add_i:ident $sub_i:ident $right:ident $left:ident $to_f:ident $to_i:ident,
            |$all:ident| $sum:expr) => {
            #[derive(Clone, Copy)]
            pub struct $name($f);

            // SAFETY, for this whole block: NEON belongs to every aarch64 target with floating point, and loads and stores go through slices
            // whose length was checked.
            impl Lanes for $name {
                #[inline(always)]
                fn splat(value: f32) -> Self {
                    $name(unsafe { $dup(value) })
                }
                #[inline(always)]
                fn load(from: &[f32]) -> Self {
                    let from = &from[..$lanes];
                    $name(unsafe { $load(from.as_ptr()) })
                }
                #[inline(always)]
                fn store(self, to: &mut [f32]) {
                    let to = &mut to[..$lanes];
                    unsafe { $store(to.as_mut_ptr(), self.0) }
                }
                #[inline(always)]
                fn add(self, other: Self) -> Self {
                    $name(unsafe { $add(self.0, other.0) })
                }
                #[inline(always)]
                fn sub(self, other: Self) -> Self {
                    $name(unsafe { $sub(self.0, other.0) })
                }
                #[inline(always)]
                fn mul(self, other: Self) -> Self {
                    $name(unsafe { $mul(self.0, other.0) })
                }
                #[inline(always)]
                fn div(self, other: Self) -> Self {
                    $name(unsafe { $div(self.0, other.0) })
                }
                #[inline(always)]
                fn fused(self, by: Self, plus: Self) -> Self {
                    $name(unsafe { $fma(plus.0, self.0, by.0) })
                }
                #[inline(always)]
                fn abs(self) -> Self {
                    $name(unsafe { $abs(self.0) })
                }
                #[inline(always)]
                fn pick_ge(self, other: Self, yes: Self, no: Self) -> Self {
                    $name(unsafe { $select($ge(self.0, other.0), yes.0, no.0) })
                }
                #[inline(always)]
                fn floor(self) -> Self {
                    $name(unsafe { $floor(self.0) })
                }
                #[inline(always)]
                fn parts(self) -> (Self, Self) {
                    unsafe {
                        let bits = $as_i(self.0);
                        let e = $right::<23>($sub_i(bits, $dup_i(super::ROOT_HALF)));
                        ($name($to_f(e)), $name($as_f($sub_i(bits, $left::<23>(e)))))
                    }
                }
                #[inline(always)]
                fn power(self) -> Self {
                    $name(unsafe { $as_f($left::<23>($add_i($to_i(self.0), $dup_i(127)))) })
                }
                #[inline(always)]
                fn sum(self) -> f32 {
                    let $all = self.0;
                    unsafe { $sum }
                }
            }
        };
    }
    neon!(F4, 4, float32x4_t, vreinterpretq_s32_f32 vreinterpretq_f32_s32, vdupq_n_f32 vld1q_f32 vst1q_f32 vaddq_f32 vsubq_f32 vmulq_f32 vdivq_f32
        vfmaq_f32 vabsq_f32 vcgeq_f32 vbslq_f32 vrndmq_f32, vdupq_n_s32 vaddq_s32 vsubq_s32 vshrq_n_s32 vshlq_n_s32 vcvtq_f32_s32 vcvtq_s32_f32,
        |all| vaddv_f32(vadd_f32(vget_low_f32(all), vget_high_f32(all))));
    neon!(F2, 2, float32x2_t, vreinterpret_s32_f32 vreinterpret_f32_s32, vdup_n_f32 vld1_f32 vst1_f32 vadd_f32 vsub_f32 vmul_f32 vdiv_f32
        vfma_f32 vabs_f32 vcge_f32 vbsl_f32 vrndm_f32, vdup_n_s32 vadd_s32 vsub_s32 vshr_n_s32 vshl_n_s32 vcvt_f32_s32 vcvt_s32_f32,
        |all| vaddv_f32(all));

    /// Rows to columns.
    #[inline(always)]
    pub fn transpose([a, b, c, d]: [F4; 4]) -> [F4; 4] {
        // SAFETY: moves between registers.
        unsafe {
            let (ac0, ac1) = (vzip1q_f32(a.0, c.0), vzip2q_f32(a.0, c.0));
            let (bd0, bd1) = (vzip1q_f32(b.0, d.0), vzip2q_f32(b.0, d.0));
            [F4(vzip1q_f32(ac0, bd0)), F4(vzip2q_f32(ac0, bd0)), F4(vzip1q_f32(ac1, bd1)), F4(vzip2q_f32(ac1, bd1))]
        }
    }

    /// `(r[0] + r[1]) + (r[2] + r[3])` of each row r.
    #[inline(always)]
    pub fn sums([a, b, c, d]: [F4; 4]) -> F4 {
        // SAFETY: works on registers.
        unsafe { F4(vpaddq_f32(vpaddq_f32(a.0, b.0), vpaddq_f32(c.0, d.0))) }
    }

    /// The first and the second numbers of four pairs.
    #[inline(always)]
    pub fn unzip([a, b, c, d]: [F2; 4]) -> [F4; 2] {
        // SAFETY: moves between registers.
        unsafe {
            let (ab, cd) = (vcombine_f32(a.0, b.0), vcombine_f32(c.0, d.0));
            [F4(vuzp1q_f32(ab, cd)), F4(vuzp2q_f32(ab, cd))]
        }
    }
}

#[cfg(not(target_arch = "aarch64"))]
mod four {
    pub type F4 = [f32; 4];
    pub type F2 = [f32; 2];

    /// Rows to columns.
    #[inline(always)]
    pub fn transpose(m: [F4; 4]) -> [F4; 4] {
        core::array::from_fn(|i| core::array::from_fn(|j| m[j][i]))
    }

    /// `(r[0] + r[1]) + (r[2] + r[3])` of each row r.
    #[inline(always)]
    pub fn sums(rows: [F4; 4]) -> F4 {
        let [a, b, c, d] = transpose(rows);
        core::array::from_fn(|k| (a[k] + b[k]) + (c[k] + d[k]))
    }

    /// The first and the second numbers of four pairs.
    #[inline(always)]
    pub fn unzip(pairs: [F2; 4]) -> [F4; 2] {
        core::array::from_fn(|i| core::array::from_fn(|j| pairs[j][i]))
    }
}

pub use four::{sums, transpose, unzip, F2, F4};

/// Carries the numbers of voices that work at once: `Voices: Width<N>` holds for N = 1, 2, 4, 8 and 16.
pub struct Voices;

/// `N` voices can work at once. Only this library implements it.
pub trait Width<const N: usize>: hidden::Vector<N> {}

pub(crate) mod hidden {
    pub trait Vector<const N: usize> {
        type V: super::Lanes;
    }
}

macro_rules! widths {
    ($($n:literal $v:ty;)*) => {$(
        impl hidden::Vector<$n> for Voices { type V = $v; }
        impl Width<$n> for Voices {}
    )*};
}
widths! { 1 f32; 2 F2; 4 F4; 8 [F4; 2]; 16 [F4; 4]; }

/// The vector for `N` voices.
pub type V<const N: usize> = <Voices as hidden::Vector<N>>::V;

/// The logarithm to base 2, for numbers that [`Lanes::parts`] takes. With `t = (m - 1) / (m + 1)` it is `e + 2/ln 2 (t + t^3/3 + t^5/5 + ...)`.
#[inline(always)]
pub fn log2<L: Lanes>(x: L) -> L {
    let one = L::splat(1.0);
    let (e, m) = x.parts();
    let t = m.sub(one).div(m.add(one));
    let z = t.mul(t);
    let s = LOG.iter().fold(L::splat(LOG_LAST), |s, k| s.fused(z, L::splat(*k)));
    s.fused(t, e)
}

/// 2^x, limited to x from -126 to 126. The Taylor series for the part behind the point.
#[inline(always)]
pub fn exp2<L: Lanes>(x: L) -> L {
    let (low, high) = (L::splat(-126.0), L::splat(126.0));
    let x = x.pick_ge(low, x, low);
    let x = high.pick_ge(x, x, high);
    let whole = x.add(L::splat(0.5)).floor();
    let part = x.sub(whole);
    let s = EXP.iter().fold(L::splat(EXP_LAST), |s, k| s.fused(part, L::splat(*k)));
    s.mul(whole.power())
}

const LOG_LAST: f32 = 2.0 / 9.0 * core::f32::consts::LOG2_E;
const LOG: [f32; 4] = {
    let k = 2.0 * core::f64::consts::LOG2_E;
    [(k / 7.0) as f32, (k / 5.0) as f32, (k / 3.0) as f32, k as f32]
};
const EXP_LAST: f32 = EXP_TERMS[5];
const EXP: [f32; 6] = [EXP_TERMS[4], EXP_TERMS[3], EXP_TERMS[2], EXP_TERMS[1], EXP_TERMS[0], 1.0];
/// (ln 2)^k / k! for k from 1 to 6.
const EXP_TERMS: [f32; 6] = {
    let (mut terms, mut term, mut k) = ([0.0; 6], 1.0, 0);
    while k < 6 {
        term *= core::f64::consts::LN_2 / (k + 1) as f64;
        terms[k] = term as f32;
        k += 1;
    }
    terms
};

/// [`log2`] for one number, with nothing that the plain forms may not use.
pub fn log2_plain(x: f32) -> f32 {
    let (e, m) = x.parts();
    let t = (m - 1.0) / (m + 1.0);
    let z = t * t;
    let s = LOG.iter().fold(LOG_LAST, |s, k| fused(s, z, *k));
    fused(s, t, e)
}

/// [`exp2`] for one number, with nothing that the plain forms may not use.
pub fn exp2_plain(x: f32) -> f32 {
    let x = if x >= -126.0 { x } else { -126.0 };
    let x = if x <= 126.0 { x } else { 126.0 };
    let whole = (x + 0.5).floor();
    let s = EXP.iter().fold(EXP_LAST, |s, k| fused(s, x - whole, *k));
    s * whole.power()
}

/// A loop in two forms.
pub trait Work {
    /// The fast form. It must be `#[inline(always)]`, so that it is compiled for the instructions of the place that calls it.
    fn fast(self);
    fn plain(self);
}

/// A loop that stands apart from those that call it: compiled once, in this library, and not again for each number of voices in each program. For Windows LLVM looks through a whole
/// function again for each loop in it, if the function has something to drop; with these loops in line that took over an hour. Only the fast form of a [`Work`] may call it.
macro_rules! apart {
    (fn $name:ident($($arg:ident: $type:ty),* $(,)?) $(-> $out:ty)? $body:block) => {
        #[inline(always)]
        fn $name($($arg: $type),*) $(-> $out)? {
            #[inline(never)]
            #[cfg_attr(target_arch = "x86_64", target_feature(enable = "avx2,fma"))]
            fn apart($($arg: $type),*) $(-> $out)? $body
            // SAFETY: `run` calls the fast form only where the two features are.
            #[cfg(target_arch = "x86_64")]
            return unsafe { apart($($arg),*) };
            #[cfg(not(target_arch = "x86_64"))]
            apart($($arg),*)
        }
    };
}
pub(crate) use apart;

/// Runs the fast form where the processor has a fused multiply-add, else the plain one. All ARM64 processors have it. On x86-64 it came with AVX2, so
/// the two are asked for together.
#[inline(always)]
pub fn run(job: impl Work) {
    if cfg!(any(target_arch = "aarch64", all(target_feature = "avx2", target_feature = "fma"))) {
        return job.fast();
    }
    #[cfg(target_arch = "x86_64")]
    if is_x86_feature_detected!("avx2") && is_x86_feature_detected!("fma") {
        #[target_feature(enable = "avx2,fma")]
        fn with_fma(job: impl Work) {
            job.fast();
        }
        // SAFETY: the two features were found.
        return unsafe { with_fma(job) };
    }
    job.plain();
}

/// `p * q + r` with one rounding, for the plain forms. Where the processor may not have it in one instruction, it is made from steps
/// that every processor has, and no function of the system is asked.
#[inline(always)]
pub fn fused(p: f32, q: f32, r: f32) -> f32 {
    if cfg!(any(target_arch = "aarch64", target_feature = "fma")) {
        p.mul_add(q, r)
    } else {
        fused_in_steps(p, q, r)
    }
}

/// The product of two `f32` is exact as an `f64`, the sum is not. Two roundings, to `f64` and then to `f32`, can differ from one. They do not if the
/// first one is "to odd": a sum that is not exact gets a last bit of 1. (S. Boldo and G. Melquiond, "Emulation of a FMA and
/// correctly rounded sums: proved algorithms using rounding to odd", 2008.)
fn fused_in_steps(p: f32, q: f32, r: f32) -> f32 {
    let (product, r) = (f64::from(p) * f64::from(q), f64::from(r));
    let sum = product + r;
    // What the sum lost (Knuth's TwoSum). NaN if something is infinite.
    let back = sum - product;
    let lost = (product - (sum - back)) + (r - back);
    let bits = sum.to_bits();
    if lost == 0.0 || lost.is_nan() || bits & 1 == 1 {
        return sum as f32;
    }
    // The last bit is 0, so the neighbour toward the exact sum is odd.
    let away = (lost > 0.0) == (sum > 0.0);
    f64::from_bits(if away { bits + 1 } else { bits - 1 }) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logarithm_and_power_are_close_and_the_same_in_both_forms() {
        for n in 0..2_000_000u32 {
            let x = f32::from_bits(0x0080_0000 + n * 1061);
            let log = log2_plain(x);
            assert!((log as f64 - (x as f64).log2()).abs() < 2e-7 * (log.abs() as f64).max(1.0), "log2 {x}: {log}");
            let mut four = [0.0; 4];
            log2(F4::load(&[x; 4])).store(&mut four);
            assert_eq!(four, [log; 4]);
            let x = n as f32 / 7800.0 - 128.0;
            let power = exp2_plain(x);
            assert!((power as f64 / (x as f64).clamp(-126.0, 126.0).exp2() - 1.0).abs() < 4e-7, "2^{x}: {power}");
            exp2(F4::load(&[x; 4])).store(&mut four);
            assert_eq!(four, [power; 4]);
        }
        assert_eq!([F4::load(&[1.0, 2.0, 4.0, 8.0]).sum(), [1.0f32, 2.0].sum()], [15.0, 3.0]);
    }

    #[test]
    fn fused_in_steps_is_one_rounding() {
        let mut s = 88172645463325252u64;
        let mut next = || {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            s >> 16
        };
        let mut twice = 0;
        for n in 0..4_000_000 {
            let [p, q, mut r] = [0; 3].map(|_| f32::from_bits(next() as u32));
            if n % 2 == 0 {
                // Near a tie: the exponent of r is close to that of the product, and p and q have few bits.
                let shift = next() % 40;
                let (p, q) = (f32::from_bits(p.to_bits() & 0xFFFF_F000), f32::from_bits(q.to_bits() & 0xFFFF_F000));
                r = p * q * f32::exp2(shift as f32 - 20.0);
                let (got, want) = (fused_in_steps(p, q, r), p.mul_add(q, r));
                assert!(got.to_bits() == want.to_bits() || got.is_nan() && want.is_nan(), "{p:e} {q:e} {r:e}: {got:e} {want:e}");
            }
            let (got, want) = (fused_in_steps(p, q, r), p.mul_add(q, r));
            assert!(got.to_bits() == want.to_bits() || got.is_nan() && want.is_nan(), "{p:e} {q:e} {r:e}: {got:e} {want:e}");
            twice += (((p as f64 * q as f64 + r as f64) as f32).to_bits() != want.to_bits() && !want.is_nan()) as u32;
        }
        // A product that is half of the last place of r, and a very little more or less: here two plain roundings go wrong. The two factors
        // are (1 + e)(1 - e) = 1 - e^2 or (1 + e)(1 + e), with e^2 below the last place of the f64 sum.
        for n in 0..1_000_000 {
            let r = f32::from_bits(0x3F80_0000 | next() as u32 & 0x7F_FFFF) * if n % 2 == 0 { 1.0 } else { -1.0 };
            let e = f32::exp2(-((15 + next() % 9) as f32));
            let half = f32::EPSILON / 2.0 * if n % 4 < 2 { 1.0 } else { -1.0 };
            let (p, q) = ((1.0 + e) * half, 1.0 - e);
            let (got, want) = (fused_in_steps(p, q, r), p.mul_add(q, r));
            assert_eq!(got.to_bits(), want.to_bits(), "{p:e} {q:e} {r:e}");
            twice += ((p as f64 * q as f64 + r as f64) as f32 != want) as u32;
        }
        assert!(twice > 100_000, "the test must meet cases where two roundings differ from one: {twice}");
    }
}
