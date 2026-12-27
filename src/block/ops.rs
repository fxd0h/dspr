// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 fxd0h <weimaraner@gmail.com>

//! One function = one machine instruction = one rounding.
//!
//! Why inline assembly and not `a * b + c` or the `core::arch` intrinsics: Rust and LLVM assume the
//! default floating-point mode. Audio threads often use another one (subnormal results become
//! zero, alternate NaN rules). In that mode some rewrites that are correct by default change bits:
//!
//! * `a - b >= 0` may become `a >= b`, which is different when the difference is flushed to zero;
//! * flipping or clearing the sign bit may become FNEG / FABS, which leave the sign of a NaN alone
//!   when the alternate rules are on;
//! * the factors of a product may be swapped, which selects another NaN payload;
//! * intrinsics with known arguments may be computed at compile time in the default mode.
//!
//! An `asm!` block with one instruction cannot be fused, split, swapped or folded. The blocks are
//! `pure`, so they may still be moved out of loops. That is safe because nothing here changes the mode.
//!
//! Loads, stores, lane moves and ordered comparisons between two values have no such problem and use
//! normal Rust or intrinsics.

use core::arch::{aarch64::*, asm};

macro_rules! binary {
    ($(#[$doc:meta])* $name:ident, $ty:ty, $text:literal) => {
        $(#[$doc])*
        #[inline(always)]
        pub fn $name(a: $ty, b: $ty) -> $ty {
            let r: $ty;
            // SAFETY: one register-to-register instruction of the base architecture.
            unsafe {
                asm!($text, r = lateout(vreg) r, a = in(vreg) a, b = in(vreg) b,
                    options(pure, nomem, nostack, preserves_flags));
            }
            r
        }
    };
}

macro_rules! unary {
    ($(#[$doc:meta])* $name:ident, $ty:ty, $text:literal) => {
        $(#[$doc])*
        #[inline(always)]
        pub fn $name(a: $ty) -> $ty {
            let r: $ty;
            // SAFETY: one register-to-register instruction of the base architecture.
            unsafe {
                asm!($text, r = lateout(vreg) r, a = in(vreg) a,
                    options(pure, nomem, nostack, preserves_flags));
            }
            r
        }
    };
}

macro_rules! accumulate {
    ($(#[$doc:meta])* $name:ident, $ty:ty, $by:ty, $text:literal) => {
        $(#[$doc])*
        #[inline(always)]
        pub fn $name(p: $ty, q: $by, r: $ty) -> $ty {
            let mut d = r;
            // SAFETY: one register-to-register instruction of the base architecture.
            unsafe {
                asm!($text, d = inout(vreg) d, p = in(vreg) p, q = in(vreg) q,
                    options(pure, nomem, nostack, preserves_flags));
            }
            d
        }
    };
}

// ---- one value ----
binary!(/// `R(a + b)`
    add, f32, "fadd {r:s}, {a:s}, {b:s}");
binary!(/// `R(a - b)`
    sub, f32, "fsub {r:s}, {a:s}, {b:s}");
binary!(/// `R(a * b)`
    mul, f32, "fmul {r:s}, {a:s}, {b:s}");
binary!(/// `R(a / b)`
    div, f32, "fdiv {r:s}, {a:s}, {b:s}");
binary!(/// All ones if `a >= b`, else all zeros. Zeros if one is NaN.
    mask_ge, f32, "fcmge {r:s}, {a:s}, {b:s}");
binary!(/// All ones if `a > b`, else all zeros. Zeros if one is NaN.
    mask_gt, f32, "fcmgt {r:s}, {a:s}, {b:s}");
binary!(xor, f32, "eor {r:v}.8b, {a:v}.8b, {b:v}.8b");
unary!(/// Largest integer that is not above `a`.
    floor, f32, "frintm {r:s}, {a:s}");
unary!(/// `-a` by the rules of the mode: with the alternate ones a NaN keeps its sign, as it does inside [`fused_sub`].
    minus, f32, "fneg {r:s}, {a:s}");

/// `-a`: the sign bit flipped, also for a NaN.
#[inline(always)]
pub fn neg(a: f32) -> f32 {
    xor(a, f32::from_bits(0x8000_0000))
}

/// `R(p*q + r)`, one rounding.
#[inline(always)]
pub fn fused(p: f32, q: f32, r: f32) -> f32 {
    let d: f32;
    // SAFETY: one register-to-register instruction of the base architecture.
    unsafe {
        asm!("fmadd {d:s}, {p:s}, {q:s}, {r:s}", d = lateout(vreg) d, p = in(vreg) p,
            q = in(vreg) q, r = in(vreg) r, options(pure, nomem, nostack, preserves_flags));
    }
    d
}

/// `R(r - p*q)`, one rounding.
#[inline(always)]
pub fn fused_sub(p: f32, q: f32, r: f32) -> f32 {
    let d: f32;
    // SAFETY: one register-to-register instruction of the base architecture.
    unsafe {
        asm!("fmsub {d:s}, {p:s}, {q:s}, {r:s}", d = lateout(vreg) d, p = in(vreg) p,
            q = in(vreg) q, r = in(vreg) r, options(pure, nomem, nostack, preserves_flags));
    }
    d
}

/// `R(p*q - r)`, one rounding.
#[inline(always)]
pub fn fused_less(p: f32, q: f32, r: f32) -> f32 {
    let d: f32;
    // SAFETY: one register-to-register instruction of the base architecture.
    unsafe {
        asm!("fnmsub {d:s}, {p:s}, {q:s}, {r:s}", d = lateout(vreg) d, p = in(vreg) p,
            q = in(vreg) q, r = in(vreg) r, options(pure, nomem, nostack, preserves_flags));
    }
    d
}

/// Whether `R(-v) = -R(v)` in the mode of this thread: true to nearest and toward zero, false up and down.
#[inline(always)]
pub fn rounds_both_signs_alike() -> bool {
    let mode: u64;
    // SAFETY: reads the control register of the thread. Not `pure`, so it stays behind a change of the mode.
    unsafe { asm!("mrs {}, fpcr", out(reg) mode, options(nomem, nostack, preserves_flags)) };
    matches!(mode >> 22 & 3, 0 | 3)
}

/// `yes` where the mask is ones, `no` where it is zeros.
#[inline(always)]
pub fn select(mask: f32, yes: f32, no: f32) -> f32 {
    let mut d = mask;
    // SAFETY: one register-to-register instruction of the base architecture.
    unsafe {
        asm!("bsl {d:v}.8b, {y:v}.8b, {n:v}.8b", d = inout(vreg) d, y = in(vreg) yes,
            n = in(vreg) no, options(pure, nomem, nostack, preserves_flags));
    }
    d
}

// ---- two lanes ----
binary!(sub2, float32x2_t, "fsub {r:v}.2s, {a:v}.2s, {b:v}.2s");
binary!(mul2, float32x2_t, "fmul {r:v}.2s, {a:v}.2s, {b:v}.2s");
binary!(div2, float32x2_t, "fdiv {r:v}.2s, {a:v}.2s, {b:v}.2s");
accumulate!(/// `R(p*q + r)` per lane.
    fused2, float32x2_t, float32x2_t, "fmla {d:v}.2s, {p:v}.2s, {q:v}.2s");
accumulate!(/// `R(r - p*q)` per lane.
    fused_sub2, float32x2_t, float32x2_t, "fmls {d:v}.2s, {p:v}.2s, {q:v}.2s");

// ---- four lanes ----
binary!(add4, float32x4_t, "fadd {r:v}.4s, {a:v}.4s, {b:v}.4s");
binary!(sub4, float32x4_t, "fsub {r:v}.4s, {a:v}.4s, {b:v}.4s");
binary!(mul4, float32x4_t, "fmul {r:v}.4s, {a:v}.4s, {b:v}.4s");
accumulate!(/// `R(p*q + r)` per lane.
    fused4, float32x4_t, float32x4_t, "fmla {d:v}.4s, {p:v}.4s, {q:v}.4s");
accumulate!(/// `R(r - p*q)` per lane.
    fused_sub4, float32x4_t, float32x4_t, "fmls {d:v}.4s, {p:v}.4s, {q:v}.4s");
accumulate!(/// `R(p*q[0] + r)` per lane of p.
    fused4_lane0, float32x4_t, float32x4_t, "fmla {d:v}.4s, {p:v}.4s, {q:v}.s[0]");
accumulate!(/// `R(p*q[1] + r)` per lane of p.
    fused4_lane1, float32x4_t, float32x4_t, "fmla {d:v}.4s, {p:v}.4s, {q:v}.s[1]");
accumulate!(/// `R(p*q[2] + r)` per lane of p.
    fused4_lane2, float32x4_t, float32x4_t, "fmla {d:v}.4s, {p:v}.4s, {q:v}.s[2]");
accumulate!(/// `R(p*q[3] + r)` per lane of p.
    fused4_lane3, float32x4_t, float32x4_t, "fmla {d:v}.4s, {p:v}.4s, {q:v}.s[3]");

/// Rows to columns.
#[inline(always)]
pub fn transpose([a, b, c, d]: [float32x4_t; 4]) -> [float32x4_t; 4] {
    // SAFETY: lane moves.
    unsafe {
        let (ac0, ac1) = (vzip1q_f32(a, c), vzip2q_f32(a, c));
        let (bd0, bd1) = (vzip1q_f32(b, d), vzip2q_f32(b, d));
        [vzip1q_f32(ac0, bd0), vzip2q_f32(ac0, bd0), vzip1q_f32(ac1, bd1), vzip2q_f32(ac1, bd1)]
    }
}

/// Four floats as one vector, lane 0 first.
#[inline(always)]
pub fn vector(lanes: [f32; 4]) -> float32x4_t {
    // SAFETY: the array is 16 readable bytes.
    unsafe { vld1q_f32(lanes.as_ptr()) }
}

/// Four samples from place n of four buffers, turned: vector k holds sample n+k of each.
///
/// # Safety
/// The four floats from n on must be readable in each.
#[inline(always)]
pub unsafe fn load_turned([a, b, c, d]: [*mut f32; 4], n: usize) -> [float32x4_t; 4] {
    // SAFETY: as the caller says.
    unsafe { transpose([vld1q_f32(a.add(n)), vld1q_f32(b.add(n)), vld1q_f32(c.add(n)), vld1q_f32(d.add(n))]) }
}

/// The way back.
///
/// # Safety
/// The four floats from n on must be writable in each.
#[inline(always)]
pub unsafe fn store_turned([a, b, c, d]: [*mut f32; 4], n: usize, rows: [float32x4_t; 4]) {
    let columns = transpose(rows);
    // SAFETY: as the caller says.
    unsafe {
        vst1q_f32(a.add(n), columns[0]);
        vst1q_f32(b.add(n), columns[1]);
        vst1q_f32(c.add(n), columns[2]);
        vst1q_f32(d.add(n), columns[3]);
    }
}

/// Eight binary16 values to binary32. Exact.
#[inline(always)]
pub fn widen(half: &[u16; 8]) -> [f32; 8] {
    let mut out = [0f32; 8];
    // SAFETY: reads 16 bytes of `half`, writes 32 bytes of `out`; the conversion is base Armv8.
    unsafe {
        let h = vld1q_u16(half.as_ptr());
        let (lo, hi): (float32x4_t, float32x4_t);
        asm!("fcvtl {lo:v}.4s, {h:v}.4h", "fcvtl2 {hi:v}.4s, {h:v}.8h",
            lo = out(vreg) lo, hi = lateout(vreg) hi, h = in(vreg) h,
            options(pure, nomem, nostack, preserves_flags));
        vst1q_f32(out.as_mut_ptr(), lo);
        vst1q_f32(out.as_mut_ptr().add(4), hi);
    }
    out
}

/// Eight binary32 values to binary16, always toward zero.
///
/// The conversion instruction would follow the thread's rounding mode, which we may not change.
/// So the bits are made with integer steps.
#[inline(always)]
pub fn narrow_toward_zero(v: &[f32; 8]) -> [u16; 8] {
    // SAFETY: base Armv8 instructions on values; the two loads read the 32 bytes of `v`.
    unsafe {
        let four = |v: float32x4_t| -> uint16x4_t {
            // Magnitude without the sign bit. As assembly, or it may become FABS (see the top).
            let mut m: uint32x4_t = vreinterpretq_u32_f32(v);
            asm!("bic {m:v}.4s, #0x80, lsl #24", m = inout(vreg) m,
                options(pure, nomem, nostack, preserves_flags));
            // Normal results: move the exponent bias from 127 to 15 and cut 13 bits.
            // The limit is 65504, the largest finite binary16.
            let limited = vminq_u32(m, vdupq_n_u32(0x477F_E000));
            let normal = vshrq_n_u32::<13>(vsubq_u32(limited, vdupq_n_u32(0x3800_0000)));
            // Subnormal results count steps of 2^-24. This conversion always cuts toward zero.
            let small: uint32x4_t;
            asm!("fcvtzu {s:v}.4s, {m:v}.4s, #24", s = lateout(vreg) small, m = in(vreg) m,
                options(pure, nomem, nostack, preserves_flags));
            let mut r = vbslq_u32(vcltq_u32(m, vdupq_n_u32(0x3880_0000)), small, normal);
            // Infinity stays. A NaN stays, quiet, with the top bits of its payload.
            let infinity = vdupq_n_u32(0x7F80_0000);
            let payload = vandq_u32(vshrq_n_u32::<13>(m), vdupq_n_u32(0x3FF));
            r = vbslq_u32(vceqq_u32(m, infinity), vdupq_n_u32(0x7C00), r);
            r = vbslq_u32(vcgtq_u32(m, infinity), vorrq_u32(payload, vdupq_n_u32(0x7E00)), r);
            let sign = vshlq_n_u32::<15>(vshrq_n_u32::<31>(vreinterpretq_u32_f32(v)));
            vmovn_u32(vorrq_u32(r, sign))
        };
        let lo = four(vld1q_f32(v.as_ptr()));
        let hi = four(vld1q_f32(v.as_ptr().add(4)));
        let mut out = [0u16; 8];
        vst1q_u16(out.as_mut_ptr(), vcombine_u16(lo, hi));
        out
    }
}
