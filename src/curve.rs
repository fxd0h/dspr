// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 fxd0h <weimaraner@gmail.com>

use crate::lanes::{fused, run, transpose, Lanes, Work, F4};

/// Reads values from a drawn curve, such as volume over distance or a volume that moves with time.
///
/// The curve goes through its points. Between two points lies one control point, which bends that part. Both ends of a part are joined
/// with its control point by straight lines; `a` lies on the first line and `b` on the second, both as far along as x lies between the two points,
/// and the result is taken from the line through `a` and `b`. If the control point lies in the middle between the two x, this is exactly
/// the quadratic Bézier arc of the three points. On the way of a straight line between the points the part is straight.
///
/// Left of the first point and right of the last one the curve keeps the value of that point; a NaN reads the first.
///
/// ```
/// use dspr::Curve;
///
/// // Full volume up to 1 m, none from 50 m on, and a bend towards the lower left between them.
/// let volume = Curve::new(&[[1.0, 1.0], [50.0, 0.0]], &[[10.0, 0.1]])?;
/// let mut block = [0.5, 5.0, 25.0, 80.0];
/// volume.read(&mut block);
/// assert_eq!((block[0], block[3]), (1.0, 0.0));
/// assert!(block[1] > block[2]);
/// # Ok::<(), dspr::CurveError>(())
/// ```
///
/// ```text
/// t = round(round(x - x0) / max(round(x1 - x0), 1e-6))
/// ax = fused(t, round(cx - x0), x0);  bx = fused(t, round(x1 - cx), cx);  ay and by in the same way
/// u = round(round(x - ax) / max(round(bx - ax), 1e-6)), limited to 0 ..= 1
/// value = fused(u, round(by - ay), ay)
/// ```
#[derive(Clone, Debug)]
pub struct Curve {
    /// x0, y0, cx, cy, x1, y1, 0, 0 for each part.
    parts: Vec<[f32; 8]>,
    first: [f32; 2],
    last: [f32; 2],
}

/// Why the points do not make a curve.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum CurveError {
    /// There must be at least one point.
    NoPoints,
    /// There must be one control point for each two neighbours: one fewer than points.
    ControlCount,
    /// A coordinate is infinite or not a number.
    NotFinite,
    /// The x of the points must grow from each to the next.
    Order,
}

impl core::fmt::Display for CurveError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            CurveError::NoPoints => "a curve needs at least one point",
            CurveError::ControlCount => "a curve needs one control point between each two points",
            CurveError::NotFinite => "a coordinate is infinite or not a number",
            CurveError::Order => "the x of the points must grow from each to the next",
        })
    }
}

impl std::error::Error for CurveError {}

/// Smallest divisor.
const LEAST: f32 = 1e-6;

impl Curve {
    /// A curve through `points`, each `[x, y]`, with one control point between each two. This allocates.
    pub fn new(points: &[[f32; 2]], controls: &[[f32; 2]]) -> Result<Curve, CurveError> {
        let (Some(first), Some(last)) = (points.first(), points.last()) else { return Err(CurveError::NoPoints) };
        if controls.len() + 1 != points.len() {
            return Err(CurveError::ControlCount);
        }
        if points.iter().chain(controls).flatten().any(|v| !v.is_finite()) {
            return Err(CurveError::NotFinite);
        }
        if points.windows(2).any(|two| two[0][0] >= two[1][0]) {
            return Err(CurveError::Order);
        }
        let part = |(two, c): (&[[f32; 2]], &[f32; 2])| [two[0][0], two[0][1], c[0], c[1], two[1][0], two[1][1], 0.0, 0.0];
        Ok(Curve { parts: points.windows(2).zip(controls).map(part).collect(), first: *first, last: *last })
    }

    /// A curve of straight lines through `points`.
    pub fn lines(points: &[[f32; 2]]) -> Result<Curve, CurveError> {
        let middle = |two: &[[f32; 2]]| [0, 1].map(|i| two[0][i] / 2.0 + two[1][i] / 2.0);
        Curve::new(points, &points.windows(2).map(middle).collect::<Vec<_>>())
    }

    /// Changes each x of a block of any length into the value there.
    pub fn read(&self, block: &mut [f32]) {
        run(Read(self, block));
    }

    /// The value at `x`: the same bits as [`read`](Curve::read), from the formulas line by line.
    pub fn read_plain(&self, x: f32) -> f32 {
        if x >= self.last[0] {
            return self.last[1];
        }
        if x <= self.first[0] || x.is_nan() {
            return self.first[1];
        }
        let mut part = 0;
        while x >= self.parts[part][4] {
            part += 1;
        }
        let [x0, y0, cx, cy, x1, y1, ..] = self.parts[part];
        let at_least = |v: f32| if v >= LEAST { v } else { LEAST };
        let t = (x - x0) / at_least(x1 - x0);
        let ax = fused(t, cx - x0, x0);
        let bx = fused(t, x1 - cx, cx);
        let ay = fused(t, cy - y0, y0);
        let by = fused(t, y1 - cy, cy);
        let u = (x - ax) / at_least(bx - ax);
        let u = if u >= 1.0 { 1.0 } else { u };
        let u = if u >= 0.0 { u } else { 0.0 };
        fused(u, by - ay, ay)
    }

    /// The part that holds x; for an x outside, one of the two at the ends.
    #[inline(always)]
    fn part(&self, x: f32) -> &[f32; 8] {
        // Few parts: counting the ends that x has passed needs no branch that can go wrong.
        let part =
            if self.parts.len() <= 8 { self.parts.iter().map(|part| (x >= part[4]) as usize).sum() } else { self.parts.partition_point(|part| x >= part[4]) };
        &self.parts[part.min(self.parts.len() - 1)]
    }
}

struct Read<'a>(&'a Curve, &'a mut [f32]);

impl Work for Read<'_> {
    #[inline(always)]
    fn fast(self) {
        let Read(curve, block) = self;
        if curve.parts.is_empty() {
            return block.fill(curve.first[1]);
        }
        let all = F4::splat;
        let (first, last) = (curve.first.map(all), curve.last.map(all));
        let four = |xs: &[f32; 4]| {
            let parts = xs.map(|x| curve.part(x));
            let [x0, y0, cx, cy] = transpose(parts.map(|part| F4::load(&part[..4])));
            let [x1, y1, _, _] = transpose(parts.map(|part| F4::load(&part[4..])));
            let x = F4::load(xs);
            let at_least = |v: F4| v.pick_ge(all(LEAST), v, all(LEAST));
            let t = x.sub(x0).div(at_least(x1.sub(x0)));
            let ax = t.fused(cx.sub(x0), x0);
            let bx = t.fused(x1.sub(cx), cx);
            let ay = t.fused(cy.sub(y0), y0);
            let by = t.fused(y1.sub(cy), cy);
            let u = x.sub(ax).div(at_least(bx.sub(ax)));
            let u = u.pick_ge(all(1.0), all(1.0), u);
            let u = u.pick_ge(all(0.0), u, all(0.0));
            let y = u.fused(by.sub(ay), ay);
            // The first line catches a NaN, the second the first point itself.
            let y = x.pick_ge(first[0], y, first[1]);
            let y = first[0].pick_ge(x, first[1], y);
            x.pick_ge(last[0], last[1], y)
        };
        let (fours, rest) = block.as_chunks_mut::<4>();
        for xs in fours {
            four(xs).store(xs);
        }
        if !rest.is_empty() {
            let mut xs = [0.0; 4];
            xs[..rest.len()].copy_from_slice(rest);
            let y = four(&xs);
            y.store(&mut xs);
            rest.copy_from_slice(&xs[..rest.len()]);
        }
    }

    fn plain(self) {
        self.1.iter_mut().for_each(|x| *x = self.0.read_plain(*x));
    }
}
