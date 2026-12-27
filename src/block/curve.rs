// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 fxd0h <weimaraner@gmail.com>

//! Curve with control points: reads a value from a drawn curve, such as volume over distance.
//!
//! The curve is a list of points. Between two neighbours there is one control point, which bends the segment (a quadratic Bezier arc).
//! The arc is built with straight lines: `a` lies on the line from the left point to the control point, `b` on the line from the control
//! point to the right point, and the result lies between `a` and `b`, at the place where the abscissa is the wanted one.
//!
//! Left of the first point and right of the last one the curve keeps the value of that point. The points should be sorted by x. If they are
//! not, or if some are not numbers, the result has no meaning, but it is still the same in both forms. A NaN as abscissa gives a NaN, except
//! where the first two points have the same x: there it gives the value of the second.
//!
//! With `q` the abscissa and the segment from `(x0, y0)` over `(cx, cy)` to `(x1, y1)`:
//!
//! ```text
//! t  = round(round(q - x0) / max(round(x1 - x0), 1e-6))
//! ax = fused(t, round(cx - x0), x0);  bx = fused(t, round(x1 - cx), cx);  ay and by in the same way
//! u  = round(round(q - ax) / max(round(bx - ax), 1e-6)), limited to 0 ..= 1
//! value = fused(u, round(by - ay), ay)
//! ```
//!
//! ```
//! use dspr::block::curve::{self, Curve};
//!
//! let points = [[1.0, 1.0], [50.0, 0.0]];
//! let controls = [[10.0, 0.1]];
//! let volume = Curve::new(&points, &controls).unwrap();
//! assert_eq!(curve::fast(&volume, 0.5), 1.0);
//! assert_eq!(curve::fast(&volume, 25.0), curve::arc(points[0], controls[0], points[1], 25.0));
//! ```

use super::ops::*;
use core::arch::aarch64::*;

/// Smallest divisor, 1e-6.
const EPSILON: f32 = f32::from_bits(0x3586_37BD);

/// Points `[x, y]` and the control points between them. It borrows both, so making one costs nothing.
#[derive(Clone, Copy, Debug)]
pub struct Curve<'a> {
    /// At least one.
    points: &'a [[f32; 2]],
    /// At least one fewer than points.
    controls: &'a [[f32; 2]],
}

impl<'a> Curve<'a> {
    /// `controls[j]` lies between `points[j]` and `points[j + 1]`; more than needed are not read. `None` if there is no point, or if there are
    /// fewer control points than gaps between points.
    #[inline]
    pub fn new(points: &'a [[f32; 2]], controls: &'a [[f32; 2]]) -> Option<Curve<'a>> {
        (!points.is_empty() && controls.len() >= points.len() - 1).then_some(Curve { points, controls })
    }

    /// The right end of the segment that holds `q`: the first point right of `q`, else the last point at `q`, else point 1. With two points or
    /// more it is a point; with one it is not.
    // The number of the point is the answer, not only the way to it.
    #[allow(clippy::needless_range_loop)]
    #[inline(always)]
    fn segment_end(&self, q: f32) -> usize {
        for j in 1..self.points.len() {
            if self.points[j][0] > q {
                return j;
            }
        }
        for j in (1..self.points.len()).rev() {
            if self.points[j][0] == q {
                return j;
            }
        }
        1
    }
}

/// `x`, moved to an end of the curve if the rounded difference says that it is not inside.
#[inline(always)]
fn clamp_to_ends(x: f32, first: f32, last: f32) -> f32 {
    let p = if sub(x, last) >= 0.0 { last } else { x };
    if sub(first, p) >= 0.0 {
        first
    } else {
        p
    }
}

/// The rules, one at a time.
// `clamp` is another rule for a NaN, and might not use the comparisons of this mode.
#[allow(clippy::manual_clamp)]
pub fn plain(curve: &Curve, x: f32) -> f32 {
    let points = curve.points;
    let (first, last) = (points[0], points[points.len() - 1]);
    if first[0] >= x {
        return first[1];
    }
    if x >= last[0] {
        return last[1];
    }
    if points.len() == 1 {
        // One of the two is not a number.
        return f32::NAN;
    }
    let q = clamp_to_ends(x, first[0], last[0]);
    let h = curve.segment_end(q);
    let ([xl, yl], [cx, cy], [xh, yh]) = (points[h - 1], curve.controls[h - 1], points[h]);
    if xh == xl {
        return if xh > q { yl } else { yh };
    }
    let at_least = |w: f32| if w < EPSILON { EPSILON } else { w };
    let t = div(sub(q, xl), at_least(sub(xh, xl)));
    let a = fused(t, sub(cx, xl), xl);
    let b = fused(t, sub(xh, cx), cx);
    let u = div(sub(q, a), at_least(sub(b, a)));
    let v = if u > 1.0 {
        1.0
    } else if u < 0.0 {
        0.0
    } else {
        u
    };
    let ya = fused(t, sub(cy, yl), yl);
    let yb = fused(t, sub(yh, cy), cy);
    fused(v, sub(yb, ya), ya)
}

/// The same value with the shortest path that the formulas allow.
///
/// The corner cases of the abscissa are a branch that is practically never taken, so that the division does not wait for them. Three points, the
/// usual count, find their segment without a branch.
#[inline]
pub fn fast(curve: &Curve, x: f32) -> f32 {
    let Curve { points, controls } = *curve;
    let count = points.len();
    // SAFETY: `new` lets no curve without a point through.
    let (first, last) = unsafe { (*points.get_unchecked(0), *points.get_unchecked(count - 1)) };
    if first[0] >= x {
        return first[1];
    }
    if x >= last[0] {
        return last[1];
    }
    let mut q = x;
    if (sub(x, last[0]) >= 0.0) | (sub(first[0], x) >= 0.0) {
        q = corner(x, first[0], last[0]);
    }
    let h = if count == 3 && last[0] > q {
        2 - (points[1][0] > q) as usize
    } else if count == 1 {
        return f32::NAN;
    } else {
        curve.segment_end(q)
    };
    // SAFETY: there are two points or more here, so 1 <= h < count: `segment_end` gives 1 or a place it has looked at, and with three points h is
    // 1 or 2. `new` made sure of count - 1 control points or more. The compiler cannot see the last of these, and would check each time.
    let (left, control, right) = unsafe { (*points.get_unchecked(h - 1), *controls.get_unchecked(h - 1), *points.get_unchecked(h)) };
    arc(left, control, right, q)
}

/// The value at `x` in one segment, for a caller that finds the segment itself: the last part of the reading. It does not look whether `x` lies
/// between the ends, only limits the last weight to 0 ..= 1. If both ends have the same x, it gives the left value for an `x` before them, else the right one.
///
/// A point is a pair (x, y) in memory, so one two-lane step does both coordinates.
#[inline]
pub fn arc(left: [f32; 2], control: [f32; 2], right: [f32; 2], x: f32) -> f32 {
    if right[0] == left[0] {
        return if right[0] > x { left[1] } else { right[1] };
    }
    // SAFETY: loads from arrays of two; moves, comparisons and selects on values.
    unsafe {
        let [left, control, right] = [vld1_f32(left.as_ptr()), vld1_f32(control.as_ptr()), vld1_f32(right.as_ptr())];
        // The weight in both lanes, made that way so that no copy is needed after the division.
        let (xl2, xh2) = (vdup_lane_f32::<0>(left), vdup_lane_f32::<0>(right));
        let width = sub2(xh2, xl2);
        let epsilon = vdup_n_f32(EPSILON);
        let width = vbsl_f32(vclt_f32(width, epsilon), epsilon, width);
        let t = div2(sub2(vdup_n_f32(x), xl2), width);

        let a = fused2(t, sub2(control, left), left);
        let b = fused2(t, sub2(right, control), control);
        let ab = sub2(b, a);

        let width = vget_lane_f32::<0>(ab);
        let width = select(mask_gt(EPSILON, width), EPSILON, width);
        let u = div(sub(x, vget_lane_f32::<0>(a)), width);
        let v = if u > 1.0 { 1.0 } else { u };
        let v = if u < 0.0 { 0.0 } else { v };
        fused(v, vget_lane_f32::<1>(ab), vget_lane_f32::<1>(a))
    }
}

#[cold]
#[inline(never)]
fn corner(x: f32, first: f32, last: f32) -> f32 {
    clamp_to_ends(x, first, last)
}
